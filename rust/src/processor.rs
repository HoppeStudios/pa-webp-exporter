//! Portable, lossless Last-trade CSV and minute OHLCV datasets from the same verified decoder.
use crate::{data, model::*, rollover};
use anyhow::{ensure, Context, Result};
use chrono::SecondsFormat;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::Path,
    sync::atomic::AtomicBool,
};

pub fn unique_file(folder: &Path, stem: &str, extension: &str) -> std::path::PathBuf {
    let mut path = folder.join(format!("{stem}.{extension}"));
    let mut suffix = 2;
    while path.exists() || path.with_extension("replay.json").exists() {
        path = folder.join(format!("{stem}-{suffix}.{extension}"));
        suffix += 1
    }
    path
}
fn file_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        };
        digest.update(&buffer[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}
fn timestamp(t: i64) -> String {
    utc(t).to_rfc3339_opts(SecondsFormat::Micros, true)
}
struct Writer {
    file: BufWriter<File>,
    rows: u64,
}
impl Writer {
    fn new(path: &Path, header: &str) -> Result<Self> {
        let mut file = BufWriter::with_capacity(256 * 1024, File::create(path)?);
        writeln!(file, "{header}")?;
        Ok(Self { file, rows: 0 })
    }
    fn finish(mut self) -> Result<u64> {
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        Ok(self.rows)
    }
}
pub fn convert(
    root: &Path,
    session: &Session,
    options: &Options,
    output: &Path,
    cash_only: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(String, f32),
) -> Result<Value> {
    data::check(cancel)?;
    let (ticks, sources) = data::read_tape(session, root, options, cancel)?;
    write_dataset(
        session, options, output, cash_only, cancel, progress, ticks, sources,
    )
}
fn write_dataset(
    session: &Session,
    options: &Options,
    output: &Path,
    cash_only: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(String, f32),
    mut ticks: Vec<Tick>,
    sources: Vec<data::SourceFile>,
) -> Result<Value> {
    if cash_only {
        let (begin, end) = session.bounds(options)?;
        ticks.retain(|t| t.t >= begin && t.t < end)
    }
    ensure!(
        !ticks.is_empty(),
        "No recorded Last ticks for this interval"
    );
    ensure!(
        ticks.windows(2).all(|p| p[0].t <= p[1].t),
        "Source ticks are not chronological"
    );
    ensure!(
        ticks.iter().all(|t| t.p.is_finite()
            && t.v >= 0
            && chrono::DateTime::from_timestamp_micros(t.t).is_some()),
        "Invalid source price, volume or timestamp"
    );
    fs::create_dir_all(output)?;
    let stage = tempfile::Builder::new()
        .prefix(".nt8-processing-")
        .tempdir_in(output)?;
    let symbol = session.market()?.symbol;
    let mut tick_csv = Writer::new(
        &stage.path().join("ticks.csv"),
        "timestamp_utc,timestamp_us,symbol,contract,price,volume",
    )?;
    let mut bars = Writer::new(
        &stage.path().join("bars-1m.csv"),
        "timestamp_utc,timestamp_us,symbol,contract,open,high,low,close,volume,trade_count",
    )?;
    let mut bucket = None;
    let (mut open, mut high, mut low, mut close, mut volume, mut count) =
        (0_f64, 0_f64, 0_f64, 0_f64, 0_i64, 0_u64);
    for (i, tick) in ticks.iter().enumerate() {
        if i % 4096 == 0 {
            data::check(cancel)?;
            progress(
                format!("Converting {} · {} ticks", session.key(), i),
                0.15 + 0.75 * i as f32 / ticks.len() as f32,
            )
        }
        writeln!(
            tick_csv.file,
            "{},{},{},{},{},{}",
            timestamp(tick.t),
            tick.t,
            symbol,
            session.contract,
            tick.p,
            tick.v
        )?;
        tick_csv.rows += 1;
        let minute = tick.t.div_euclid(60_000_000) * 60_000_000;
        if bucket != Some(minute) {
            if let Some(previous) = bucket {
                writeln!(
                    bars.file,
                    "{},{},{},{},{},{},{},{},{},{}",
                    timestamp(previous),
                    previous,
                    symbol,
                    session.contract,
                    open,
                    high,
                    low,
                    close,
                    volume,
                    count
                )?;
                bars.rows += 1;
            };
            bucket = Some(minute);
            open = tick.p;
            high = tick.p;
            low = tick.p;
            volume = 0;
            count = 0;
        }
        high = high.max(tick.p);
        low = low.min(tick.p);
        close = tick.p;
        volume = volume
            .checked_add(tick.v)
            .context("Minute volume overflow")?;
        count += 1;
    }
    if let Some(minute) = bucket {
        writeln!(
            bars.file,
            "{},{},{},{},{},{},{},{},{},{}",
            timestamp(minute),
            minute,
            symbol,
            session.contract,
            open,
            high,
            low,
            close,
            volume,
            count
        )?;
        bars.rows += 1;
    }
    let tick_rows = tick_csv.finish()?;
    let bar_rows = bars.finish()?;
    data::check(cancel)?;
    let manifest = json!({"schema_version":1,"application_version":env!("CARGO_PKG_VERSION"),"complete":true,"format":"UTF-8 CSV","series":"Last","contract":session.contract,"date":session.day,"source":session.source,"scope":if cash_only{"cash interval"}else{"full recorded day"},"timezone":"UTC","source_timezone":options.source_timezone,"rollover_policy":rollover::POLICY,"tick_rows":tick_rows,"bar_rows":bar_rows,"tick_sha256":data::tick_digest(&ticks),"source_files":sources,"files":{"ticks.csv":file_hash(&stage.path().join("ticks.csv"))?,"bars-1m.csv":file_hash(&stage.path().join("bars-1m.csv"))?},"first_timestamp_us":ticks[0].t,"last_timestamp_us":ticks.last().unwrap().t,"bar_timestamp":"start of UTC minute; missing minutes are not filled"});
    crate::settings::atomic_json(&stage.path().join("manifest.json"), &manifest)?;
    data::check(cancel)?;
    let stem = format!(
        "{}-{}-{}",
        session.contract.replace(' ', "-"),
        session.day,
        if cash_only { "cash" } else { "full" }
    );
    let mut destination = output.join(&stem);
    let mut suffix = 2;
    while destination.exists() {
        destination = output.join(format!("{stem}-{suffix}"));
        suffix += 1
    }
    fs::rename(stage.path(), &destination)?;
    progress(
        format!("Converted {} ticks / {} minute bars", tick_rows, bar_rows),
        1.,
    );
    Ok(
        json!({"path":destination,"ticks":tick_rows,"bars":bar_rows,"contract":session.contract,"date":session.day,"tick_sha256":manifest["tick_sha256"]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_preserves_tick_precision_aggregates_minutes_and_cancels_atomically() {
        let session = Session {
            contract: "MNQ 09-26".into(),
            day: chrono::NaiveDate::from_ymd_opt(2026, 8, 3).unwrap(),
            source: "fixture".into(),
            files: vec![],
            bytes: 0,
        };
        let options = Options::default();
        let begin = session.bounds(&options).unwrap().0;
        let ticks = vec![
            Tick {
                t: begin + 123,
                p: 100.25,
                v: 2,
            },
            Tick {
                t: begin + 500000,
                p: 101.,
                v: 3,
            },
            Tick {
                t: begin + 900000,
                p: 99.75,
                v: 4,
            },
            Tick {
                t: begin + 60000000,
                p: 102.5,
                v: 5,
            },
        ];
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let result = write_dataset(
            &session,
            &options,
            dir.path(),
            true,
            &cancel,
            &|_, _| {},
            ticks.clone(),
            vec![],
        )
        .unwrap();
        assert_eq!(result["ticks"], 4);
        assert_eq!(result["bars"], 2);
        let folder = std::path::PathBuf::from(result["path"].as_str().unwrap());
        let csv = fs::read_to_string(folder.join("ticks.csv")).unwrap();
        assert!(csv.contains("2026-08-03T13:30:00.000123Z"));
        assert!(csv.contains(&format!(",{},{},MNQ 09-26,100.25,2", begin + 123, "MNQ")));
        let bars = fs::read_to_string(folder.join("bars-1m.csv")).unwrap();
        assert!(bars.contains(",100.25,101,99.75,99.75,9,3"));
        let manifest: Value =
            serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["tick_sha256"], data::tick_digest(&ticks));
        let result = write_dataset(
            &session,
            &options,
            dir.path(),
            true,
            &cancel,
            &|_, _| cancel.store(true, std::sync::atomic::Ordering::Relaxed),
            ticks,
            vec![],
        );
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[test]
    fn unique_output_preserves_report_names() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("replay.replay.json"), b"keep").unwrap();
        assert_eq!(
            unique_file(dir.path(), "replay", "webp")
                .file_name()
                .unwrap(),
            "replay-2.webp"
        );
    }
}
