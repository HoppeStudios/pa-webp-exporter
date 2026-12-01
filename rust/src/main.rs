#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod data;
mod decode;
mod export;
mod gpu;
mod gui;
mod labels;
mod model;
mod pnl;
mod processor;
mod render;
mod replay;
mod resources;
mod rollover;
mod settings;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod update;
use anyhow::{ensure, Context, Result};
use clap::{Args, Parser, Subcommand};
use model::*;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::atomic::AtomicBool};

#[derive(Parser)]
#[command(version, about = "Native recorded price action to animated WebP")]
struct Cli {
    #[arg(long, global = true)]
    settings_root: Option<PathBuf>,
    #[arg(long, global = true)]
    result_file: Option<PathBuf>,
    #[arg(long)]
    build_info: bool,
    #[arg(long)]
    date: Option<String>,
    #[arg(long)]
    instrument: Option<String>,
    #[arg(long)]
    preview: bool,
    #[command(subcommand)]
    command: Option<Command>,
}
#[derive(Args, Clone)]
struct Request {
    #[arg(long, default_value_os_t = data::default_root())]
    root: PathBuf,
    #[arg(long, default_value = "MNQ")]
    instrument: String,
    #[arg(long)]
    date: chrono::NaiveDate,
    #[arg(long)]
    contract: Option<String>,
    #[arg(long, default_value = "auto")]
    account: String,
    #[arg(long, default_value_t = 60)]
    cpu_limit: u8,
    #[arg(long, default_value_t = 60)]
    gpu_limit: u8,
    #[arg(long, value_enum, default_value_t=resources::RenderMode::Auto)]
    renderer: resources::RenderMode,
    #[arg(long, default_value_t = 70)]
    duration: u32,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long)]
    cash_open: Option<String>,
    #[arg(long)]
    cash_close: Option<String>,
    #[arg(long, default_value = "Europe/Budapest")]
    source_timezone: String,
    #[arg(long, default_value = "auto")]
    source: String,
    #[arg(long)]
    hide_entries: bool,
    #[arg(long)]
    hide_exits: bool,
    #[arg(long)]
    hide_pnl: bool,
    #[arg(long)]
    hide_volume: bool,
    #[arg(long)]
    hide_clock: bool,
    #[arg(long)]
    hide_timeline: bool,
    #[arg(long)]
    hide_labels: bool,
    #[arg(long, value_enum, default_value_t=PnlUnits::Money)]
    pnl_units: PnlUnits,
}
#[derive(Subcommand)]
enum Command {
    Process {
        #[arg(long, default_value_os_t = data::default_root())]
        root: PathBuf,
        #[arg(long, default_value = "MNQ")]
        instrument: String,
        #[arg(long)]
        date: Option<chrono::NaiveDate>,
        #[arg(long)]
        all_dates: bool,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        cash_only: bool,
        #[arg(long, default_value = "Europe/Budapest")]
        source_timezone: String,
    },
    Licenses {
        #[arg(long)]
        output: PathBuf,
    },
    List {
        #[arg(long, default_value_os_t = data::default_root())]
        root: PathBuf,
        #[arg(long, default_value = "MNQ")]
        instrument: String,
    },
    Accounts(Request),
    Inspect(Request),
    Preview {
        #[command(flatten)]
        request: Request,
        #[arg(long)]
        output: PathBuf,
    },
    Export {
        #[command(flatten)]
        request: Request,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
}
fn selection(request: &Request) -> Result<(Session, Options)> {
    let mut sessions = data::discover(&request.root, &request.instrument)?;
    sessions.retain(|s| {
        s.day == request.date && request.contract.as_ref().is_none_or(|c| c == &s.contract)
    });
    let selected = if request.contract.is_some() {
        ensure!(
            sessions.len() == 1,
            "Choose one available exact contract/date"
        );
        0
    } else {
        rollover::select(&sessions, request.date).context("No recorded contract for this date")?
    };
    let mut session = sessions.remove(selected);
    let m = session.market()?;
    if request.source == "historical" {
        let folder = request.root.join("db/tick").join(&session.contract);
        let prefix = session.day.format("%Y%m%d").to_string();
        let mut files = vec![];
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&prefix) && name.ends_with(".Last.ncd") {
                files.push(entry.path())
            }
        }
        files.sort();
        ensure!(
            !files.is_empty(),
            "No historical Tick Last files for this session"
        );
        session.files = files;
        session.source = "Historical ticks".into();
    } else {
        ensure!(
            request.source == "auto",
            "Use auto or historical for source"
        )
    };
    let options = Options {
        resources: resources::Resources {
            cpu_percent: request.cpu_limit,
            gpu_percent: request.gpu_limit,
            renderer: request.renderer,
        },
        account_types: Default::default(),
        duration: request.duration,
        width: request.width,
        open: request.cash_open.clone().unwrap_or_else(|| m.open.into()),
        close: request.cash_close.clone().unwrap_or_else(|| m.close.into()),
        source_timezone: request.source_timezone.clone(),
        account: request.account.clone(),
        display: Display {
            entries: !request.hide_entries,
            exits: !request.hide_exits,
            pnl: !request.hide_pnl,
            volume: !request.hide_volume,
            clock: !request.hide_clock,
            timeline: !request.hide_timeline,
            labels: !request.hide_labels,
            pnl_units: request.pnl_units,
            ..Default::default()
        },
    };
    options.validate()?;
    Ok((session, options))
}
fn execute(cli: &Cli, root: &std::path::Path) -> Result<Value> {
    if cli.build_info {
        return Ok(json!({"version":env!("CARGO_PKG_VERSION"),"engine":"Rust","standalone":true}));
    };
    match &cli.command {
        Some(Command::Process {
            root: source_root,
            instrument,
            date,
            all_dates,
            output,
            cash_only,
            source_timezone,
        }) => {
            let _lock = settings::RuntimeLock::acquire(root)?;
            let sessions = data::discover(source_root, instrument)?;
            let selected = if *all_dates {
                ensure!(date.is_none(), "Use --date or --all-dates");
                rollover::daily(&sessions)
            } else {
                let date = date.context("Select --date or --all-dates")?;
                vec![sessions[rollover::select(&sessions, date)
                    .context("No recorded contract for this date")?]
                .clone()]
            };
            ensure!(
                !selected.is_empty(),
                "No recorded dates for this instrument"
            );
            let market = market(instrument)?;
            let options = Options {
                account: "none".into(),
                source_timezone: source_timezone.clone(),
                open: market.open.into(),
                close: market.close.into(),
                ..Default::default()
            };
            let cancel = AtomicBool::new(false);
            let mut results = vec![];
            for session in selected {
                results.push(processor::convert(
                    source_root,
                    &session,
                    &options,
                    output,
                    *cash_only,
                    &cancel,
                    &|message, progress| {
                        println!("{}", json!({"message":message,"progress":progress}))
                    },
                )?)
            }
            Ok(json!({"completed":results.len(),"results":results}))
        }
        Some(Command::Licenses { output }) => {
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?
            };
            std::fs::write(output, include_str!("../assets/THIRD_PARTY.txt"))?;
            Ok(json!({"path":output}))
        }
        Some(Command::List { root, instrument }) => {
            Ok(serde_json::to_value(data::discover(root, instrument)?)?)
        }
        Some(Command::Accounts(request)) => {
            let (session, options) = selection(request)?;
            Ok(serde_json::to_value(data::accounts(
                &request.root,
                &session,
                &options,
            )?)?)
        }
        Some(Command::Inspect(request)) => {
            let _lock = settings::RuntimeLock::acquire(root)?;
            let (session, options) = selection(request)?;
            let replay = replay::prepare(&request.root, session, options, &AtomicBool::new(false))?;
            Ok(
                json!({"version":env!("CARGO_PKG_VERSION"),"tick_count":replay.ticks.len(),"tick_sha256":data::tick_digest(&replay.ticks),"minutes":replay.minute_count,"session":replay.session.key(),"source":replay.session.source,"fills":replay.fills.len(),"final_pnl":if replay.overlay{Some(replay.final_state())}else{None}}),
            )
        }
        Some(Command::Preview { request, output }) => {
            let _lock = settings::RuntimeLock::acquire(root)?;
            let (session, options) = selection(request)?;
            let replay = replay::prepare(&request.root, session, options, &AtomicBool::new(false))?;
            std::fs::create_dir_all(output.parent().context("Choose preview folder")?)?;
            render::Raster::new(&replay.options.resources)?
                .render(&replay, replay.snapshots.len() - 1, replay.options.width)?
                .save_png(output)?;
            Ok(
                json!({"path":output,"tick_count":replay.ticks.len(),"final_pnl":if replay.overlay{Some(replay.final_state())}else{None}}),
            )
        }
        Some(Command::Export {
            request,
            output,
            overwrite,
        }) => {
            let _lock = settings::RuntimeLock::acquire(root)?;
            let (session, options) = selection(request)?;
            let replay = replay::prepare(&request.root, session, options, &AtomicBool::new(false))?;
            export::export(
                &replay,
                output,
                *overwrite,
                &AtomicBool::new(false),
                &|message, progress| {
                    println!("{}", json!({"message":message,"progress":progress}));
                },
            )
        }
        None => match settings::RuntimeLock::acquire(root) {
            Ok(lock) => {
                gui::run(
                    root.to_path_buf(),
                    lock,
                    cli.date.clone(),
                    cli.instrument.clone(),
                    cli.preview,
                )?;
                Ok(json!({"state":"closed"}))
            }
            Err(_) => {
                std::fs::write(
                    root.join("native-show.request"),
                    chrono::Utc::now().to_rfc3339(),
                )?;
                Ok(json!({"state":"existing_window_requested"}))
            }
        },
    }
}
fn main() {
    let cli = Cli::parse();
    let root = cli.settings_root.clone().unwrap_or_else(settings::root);
    let result = execute(&cli, &root);
    let value = match &result {
        Ok(value) => value.clone(),
        Err(error) => json!({"state":"failed","error":format!("{error:#}")}),
    };
    if let Some(path) = &cli.result_file {
        let _ = settings::atomic_json(path, &value);
    }
    println!("{value}");
    if let Err(error) = result {
        let _ = std::fs::create_dir_all(&root);
        let _ = std::fs::write(root.join("native-error.log"), format!("{error:#}"));
        if cli.command.is_none() && !cli.build_info {
            rfd::MessageDialog::new()
                .set_title("PA WebP Exporter")
                .set_description(format!("{error:#}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        std::process::exit(1)
    }
}
