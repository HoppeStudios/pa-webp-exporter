use crate::{data, render::Raster, replay::Replay, resources};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path, sync::atomic::AtomicBool};
use webp_animation::{Decoder, Encoder, EncoderOptions, EncodingConfig, EncodingType};
pub fn indices(replay: &Replay, stride: usize) -> Vec<usize> {
    let mut out = replay.event_indices.clone();
    out.extend((0..replay.snapshots.len()).step_by(stride));
    out.insert(replay.snapshots.len() - 1);
    out.into_iter().collect()
}
pub fn export(
    replay: &Replay,
    destination: &Path,
    overwrite: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(String, f32),
) -> Result<Value> {
    ensure!(
        destination
            .extension()
            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("webp")),
        "Choose a .webp file"
    );
    let parent = destination.parent().context("Choose an output folder")?;
    std::fs::create_dir_all(parent)?;
    let report_path = destination.with_extension("replay.json");
    ensure!(
        overwrite || (!destination.exists() && !report_path.exists()),
        "Output already exists; choose another name or explicitly allow replacement"
    );
    data::check(cancel)?;
    let _cpu_limit = resources::CpuLimit::apply(replay.options.resources.cpu_percent)?;
    let mut renderer = Raster::new(&replay.options.resources)?;
    progress(
        format!(
            "{} · CPU cap {}% / GPU duty {}%",
            renderer.description,
            replay.options.resources.cpu_percent,
            replay.options.resources.gpu_percent
        ),
        0.10,
    );
    let mut chosen = None;
    for (stride, width, lossless) in [
        (1, replay.options.width, true),
        (2, replay.options.width, true),
        (3, replay.options.width, true),
        (3, replay.options.width, false),
        (4, 960, false),
        (6, 960, false),
    ] {
        let selected = indices(replay, stride);
        let height = width * 9 / 16;
        let config = EncodingConfig {
            quality: if lossless { 60. } else { 82. },
            encoding_type: if lossless {
                EncodingType::Lossless
            } else {
                EncodingType::new_lossy()
            },
            ..Default::default()
        };
        let mut encoder = Encoder::new_with_options(
            (width, height),
            EncoderOptions {
                kmin: 9,
                kmax: 17,
                encoding_config: Some(config),
                ..Default::default()
            },
        )?;
        let mut clock = 0;
        let mut samples = vec![];
        for (n, index) in selected.iter().enumerate() {
            data::check(cancel)?;
            let frame = replay.frame(*index);
            ensure!(
                frame.mark.is_none_or(|t| t.t <= frame.stamp),
                "Future price detected"
            );
            let gpu_start = std::time::Instant::now();
            let image = renderer.render(replay, *index, width)?;
            if renderer.is_gpu() {
                resources::pace(gpu_start, replay.options.resources.gpu_percent, cancel)?;
            }
            if n == 0
                || n == selected.len() / 2
                || n + 1 == selected.len()
                || replay.event_indices.contains(index) && samples.len() < 20
            {
                samples.push((clock, image.data().to_vec()))
            };
            encoder.add_frame(image.data(), clock)?;
            let next = selected
                .get(n + 1)
                .copied()
                .unwrap_or(replay.snapshots.len());
            clock += replay.durations[*index..next].iter().sum::<i32>();
            if n % 10 == 0 {
                progress(
                    format!("Rendering and encoding {} / {}", n + 1, selected.len()),
                    0.12 + 0.79 * n as f32 / selected.len() as f32,
                )
            }
        }
        data::check(cancel)?;
        let blob = encoder.finalize(clock)?;
        if blob.len() < 9_900_000 {
            chosen = Some((
                blob.to_vec(),
                width,
                height,
                stride,
                lossless,
                samples,
                clock,
            ));
            break;
        };
        progress("Optimizing motion density for the 10 MB limit".into(), 0.12);
    }
    let Some((blob, width, height, stride, lossless, samples, total)) = chosen else {
        bail!("Could not fit this replay under 10 MB; choose a shorter duration")
    };
    progress("Verifying the complete animation".into(), 0.94);
    let decoder = Decoder::new(&blob)?;
    let (mut frames, mut start, mut checked) = (0, 0, 0);
    for frame in decoder {
        data::check(cancel)?;
        ensure!(
            frame.dimensions() == (width, height),
            "Encoded dimensions differ"
        );
        for (time, expected) in &samples {
            if *time >= start && *time < frame.timestamp() {
                if lossless {
                    ensure!(
                        frame.data() == expected,
                        "An encoded event frame differs from its chart"
                    )
                } else {
                    let mse = frame
                        .data()
                        .iter()
                        .zip(expected)
                        .map(|(a, b)| (*a as f64 - *b as f64).powi(2))
                        .sum::<f64>()
                        / expected.len() as f64;
                    ensure!(mse < 900., "Encoded event quality check failed")
                };
                checked += 1
            }
        }
        start = frame.timestamp();
        frames += 1;
    }
    ensure!(
        frames >= 2
            && start == total
            && total == replay.options.duration as i32 * 1000
            && checked == samples.len(),
        "Animation duration or event-frame verification failed"
    );
    let sha = format!("{:x}", Sha256::digest(&blob));
    let audits:Vec<_>=replay.snapshots.iter().enumerate().map(|(i,s)|{let f=replay.frame(i);json!({"clock_utc_us":s.stamp,"last_tick_utc_us":f.mark.map(|t|t.t),"last_price":f.mark.map(|t|t.p),"state":if replay.overlay{Some(s.state)}else{None},"accounts":replay.accounts.iter().map(|a|json!({"id":a.id,"state":a.states[i]})).collect::<Vec<_>>()})}).collect();
    let report = json!({"schema_version":1,"application_version":env!("CARGO_PKG_VERSION"),"engine":"Rust","session":replay.session.key(),"timezone":replay.market.zone.name(),"opening":replay.clock(replay.begin,false),"closing":replay.clock(replay.end,false),"currency":replay.market.currency,"point_value":replay.market.pv,"source":replay.session.source,"source_files":replay.source_files,"tick_count":replay.ticks.len(),"tick_sha256":data::tick_digest(&replay.ticks),"minute_count":replay.minute_count,"fills":replay.fills,"final_pnl":if replay.overlay{Some(replay.final_state())}else{None},"trade_overlay":replay.overlay,"file_bytes":blob.len(),"sha256":sha,"sampling_stride":stride,"lossless":lossless,"output":{"frames":frames,"duration_ms":total,"width":width,"height":height},"frames":audits,"pnl_mode":"Session equity change from first cash tick; recorded fees only"});
    let mut report = report;
    report["resources"] = json!({"requested":replay.options.resources,"rasterizer":renderer.description,"gpu_used":renderer.is_gpu(),"webp_encoder":"CPU / libwebp","cpu_control":"Windows Job hard cap during encoding","gpu_control":"render/readback submission duty cycle; not a device-wide utilization cap"});
    report["accounts"] = json!(replay.accounts.iter().enumerate().map(|(i,a)| json!({
        "id":a.id,"name":a.name,"kind":a.kind,"tag":format!("A{}",i+1),"color":crate::render::account_color(i),
        "classification_source":if replay.options.account_types.contains_key(&a.id) {"user override"} else {"native built-in name or unclassified"},
        "final_pnl":a.states.last(),"final_pnl_points":a.states.last().map(|s|s.points(replay.market.pv))
    })).collect::<Vec<_>>());
    report["combined_pnl_displayed"] = json!(replay.options.display.combined_pnl);
    report["display"] = serde_json::to_value(&replay.options.display)?;
    report["final_pnl_points"] = if replay.overlay {
        serde_json::to_value(replay.final_state().points(replay.market.pv))?
    } else {
        Value::Null
    };
    let mut image_tmp = tempfile::NamedTempFile::new_in(parent)?;
    image_tmp.write_all(&blob)?;
    image_tmp.as_file().sync_all()?;
    let mut report_tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut report_tmp, &report)?;
    report_tmp.as_file().sync_all()?;
    data::check(cancel)?;
    if overwrite {
        image_tmp.persist(destination)?;
        report_tmp.persist(&report_path)?;
    } else {
        image_tmp.persist_noclobber(destination)?;
        if let Err(error) = report_tmp.persist_noclobber(&report_path) {
            std::fs::remove_file(destination)?;
            return Err(error.into());
        }
    }
    progress("WebP saved".into(), 1.);
    Ok(
        json!({"path":destination,"report":report_path,"bytes":blob.len(),"frames":frames,"duration_ms":total,"width":width,"height":height,"pnl":if replay.overlay{Some(replay.final_state().total)}else{None},"currency":replay.market.currency,"sha256":sha}),
    )
}
