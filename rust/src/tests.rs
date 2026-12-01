use crate::{decode, export, model::*, replay::Replay};
use std::sync::atomic::AtomicBool;
#[test]
fn points_include_contract_quantity_and_recorded_fees() {
    let fills = vec![
        Fill {
            account_id: 0,
            account_name: String::new(),
            account_kind: AccountKind::Unknown,
            timestamp: 10,
            price: 100.,
            quantity: 2,
            direction: 1,
            fees: 2.,
            key: 1,
            is_entry: true,
            position_after: Some(2),
        },
        Fill {
            account_id: 0,
            account_name: String::new(),
            account_kind: AccountKind::Unknown,
            timestamp: 20,
            price: 110.,
            quantity: 2,
            direction: -1,
            fees: 2.,
            key: 2,
            is_entry: false,
            position_after: Some(0),
        },
    ];
    let mut pnl = crate::pnl::Pnl::new(fills, 0, 100., 2.).unwrap();
    let state = pnl.advance(20, 110.).unwrap();
    assert_eq!(state.total, 36.);
    let points = state.points(2.);
    assert_eq!(points.realized, 20.);
    assert_eq!(points.fees, 2.);
    assert_eq!(points.total, 18.);
}
fn fixture() -> Replay {
    let session = Session {
        contract: "MNQ 12-26".into(),
        day: chrono::NaiveDate::from_ymd_opt(2026, 9, 21).unwrap(),
        source: "fixture".into(),
        files: vec![],
        bytes: 0,
    };
    let options = Options {
        duration: 15,
        width: 960,
        resources: crate::resources::Resources {
            cpu_percent: 100,
            gpu_percent: 0,
            renderer: crate::resources::RenderMode::Cpu,
        },
        close: "09:32".into(),
        ..Default::default()
    };
    let (begin, _) = session.bounds(&options).unwrap();
    let ticks = [
        (0, 100.),
        (20, 101.),
        (30, 99.),
        (60, 104.),
        (90, 105.),
        (110, 106.),
    ]
    .into_iter()
    .map(|(s, p)| Tick {
        t: begin + s * 1_000_000,
        p,
        v: 1,
    })
    .collect();
    let fills = vec![
        Fill {
            account_id: 0,
            account_name: String::new(),
            account_kind: AccountKind::Unknown,
            timestamp: begin + 10_000_000,
            price: 100.,
            quantity: 1,
            direction: 1,
            fees: 1.,
            key: 1,
            is_entry: true,
            position_after: Some(1),
        },
        Fill {
            account_id: 0,
            account_name: String::new(),
            account_kind: AccountKind::Unknown,
            timestamp: begin + 90_000_000,
            price: 105.,
            quantity: 1,
            direction: -1,
            fees: 1.,
            key: 2,
            is_entry: false,
            position_after: Some(0),
        },
    ];
    Replay::new(session, options, ticks, vec![], fills, true).unwrap()
}
#[test]
fn opposite_accounts_never_match_each_others_positions() {
    let r = fixture();
    let make = |id, name: &str, sec, price, quantity, direction, entry, position, fees| Fill {
        account_id: id,
        account_name: name.into(),
        account_kind: if id == 1 {
            AccountKind::Sim
        } else {
            AccountKind::Live
        },
        timestamp: r.begin + sec * 1_000_000,
        price,
        quantity,
        direction,
        fees,
        key: sec,
        is_entry: entry,
        position_after: Some(position),
    };
    let fills = vec![
        make(1, "Sim101", 10, 100., 1, 1, true, 1, 1.),
        make(2, "Manual live", 20, 100., 2, -1, true, -2, 2.),
        make(1, "Sim101", 90, 110., 1, -1, false, 0, 1.),
        make(2, "Manual live", 100, 105., 2, 1, false, 0, 2.),
    ];
    let r = Replay::new(r.session, r.options, r.ticks, vec![], fills, true).unwrap();
    assert_eq!(r.accounts.len(), 2);
    assert_eq!(r.accounts[0].states.last().unwrap().total, 18.);
    assert_eq!(r.accounts[1].states.last().unwrap().total, -24.);
    assert_eq!(r.final_state().total, -6.);
    assert_eq!(r.matches.len(), 2);
    assert!(r.matches.iter().all(|m| m.entry < m.exit));
    for (i, s) in r.snapshots.iter().enumerate() {
        assert_eq!(
            s.state.total,
            r.accounts.iter().map(|a| a.states[i].total).sum::<f64>()
        );
    }
    let svg = crate::render::Renderer::new().svg(&r, r.snapshots.len() - 1, &r.options.display);
    assert!(svg.contains("COMBINED P&amp;L") && svg.contains("A1 SIM") && svg.contains("A2 LIVE"));
    assert!(svg.contains("#77c8ff"));
    let mut display = r.options.display.clone();
    display.combined_pnl = false;
    assert!(!crate::render::Renderer::new()
        .svg(&r, r.snapshots.len() - 1, &display)
        .contains("COMBINED P&amp;L"));
}
#[test]
fn preview_timing_matches_export_holds_and_boundaries() {
    let r = fixture();
    let mut ms = 0;
    for (i, duration) in r.durations.iter().enumerate() {
        assert_eq!(r.preview_index((ms + 1) as f64 / 1000.), i);
        ms += duration;
    }
    assert_eq!(r.preview_index(-1.), 0);
    assert_eq!(r.preview_index(15.), r.snapshots.len() - 1);
}
#[test]
fn labels_do_not_appear_before_fills_and_markers_have_one_pixel_outlines() {
    let r = fixture();
    let painter = crate::render::Renderer::new();
    assert!(!painter.svg(&r, 0, &r.options.display).contains("L1 +1"));
    let svg = painter.svg(&r, r.snapshots.len() - 1, &r.options.display);
    assert!(svg.contains("L1 +1") && svg.contains("EXIT 1"));
    assert!(!svg.contains("TICK DATA / EXPANDING VIEW"));
    assert!(svg.contains("stroke='#ffffff' stroke-width='1.25'"));
    crate::labels::assert_clear_through_replay(&r);
}

#[test]
fn account_type_detection_is_conservative_and_manual_choice_persists() {
    assert_eq!(crate::data::account_kind("Sim101"), AccountKind::Sim);
    assert_eq!(crate::data::account_kind("Playback101"), AccountKind::Sim);
    assert_eq!(
        crate::data::account_kind("123456-real-looking"),
        AccountKind::Unknown
    );
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = crate::settings::Settings::default();
    prefs.account_types.insert(42, AccountKind::Live);
    prefs.save(dir.path()).unwrap();
    assert_eq!(
        crate::settings::Settings::load(dir.path()).account_types[&42],
        AccountKind::Live
    );
}
#[test]
fn no_future_price_or_candle() {
    let r = fixture();
    let i = r
        .snapshots
        .iter()
        .position(|s| s.stamp >= r.begin + 30_000_000)
        .unwrap();
    let frame = r.frame(i);
    assert_eq!(frame.mark.unwrap().p, 99.);
    assert_eq!(frame.bars[0].high, 101.);
    assert_eq!(frame.bars[0].low, 99.);
    assert_eq!(frame.fills.len(), 1);
    assert_eq!(frame.state.total, -3.);
}
#[test]
fn chart_ranges_only_expand_and_event_instants_survive() {
    let r = fixture();
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut span = 0.;
    for i in 0..r.snapshots.len() {
        let frame = r.frame(i);
        assert!(frame.low <= lo && frame.high >= hi && frame.span >= span);
        lo = frame.low;
        hi = frame.high;
        span = frame.span;
    }
    for stride in [1, 2, 3, 6] {
        let ids = export::indices(&r, stride);
        assert!(r.event_indices.iter().all(|i| ids.contains(i)))
    }
    assert_eq!(r.durations.iter().sum::<i32>(), 15_000);
    assert_eq!(r.final_state().total, 8.);
}
#[test]
fn dst_cash_boundaries() {
    let mut r = fixture();
    let s = &mut r.session;
    let (options, _) = (r.options.clone(), 0);
    s.day = chrono::NaiveDate::from_ymd_opt(2026, 9, 21).unwrap();
    let a = s.bounds(&options).unwrap().0;
    s.day = chrono::NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
    let b = s.bounds(&options).unwrap().0;
    assert_eq!(
        a.rem_euclid(86_400_000_000),
        13 * 3_600_000_000 + 30 * 60_000_000
    );
    assert_eq!(
        b.rem_euclid(86_400_000_000),
        14 * 3_600_000_000 + 30 * 60_000_000
    );
}
#[test]
fn missing_minutes_refused() {
    let r = fixture();
    assert!(Replay::new(
        r.session,
        r.options,
        r.ticks[..3].to_vec(),
        vec![],
        vec![],
        false
    )
    .is_err());
}
#[test]
fn cancellation_preserves_existing_output() {
    let r = fixture();
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("kept.webp");
    std::fs::write(&output, b"user file").unwrap();
    assert!(export::export(&r, &output, true, &AtomicBool::new(true), &|_, _| {}).is_err());
    assert_eq!(std::fs::read(output).unwrap(), b"user file");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}
#[test]
fn actual_webp_roundtrip_and_pnl() {
    let r = fixture();
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("test.webp");
    let result = export::export(&r, &output, false, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!(result["duration_ms"], 15_000);
    assert_eq!(result["pnl"], 8.);
    assert!(result["bytes"].as_u64().unwrap() < 10_000_000);
    assert!(export::export(&r, &output, false, &AtomicBool::new(false), &|_, _| {}).is_err());
}
#[test]
fn known_nrd_record_and_count_refusal() {
    let mut raw = vec![0_u8; 3520];
    let o = 160;
    raw[o + 8..o + 12].copy_from_slice(&1_i32.to_le_bytes());
    for off in [12, 20, 28, 36] {
        raw[o + off..o + off + 8].copy_from_slice(&100_f64.to_le_bytes())
    }
    raw[o + 44..o + 52].copy_from_slice(&0.25_f64.to_le_bytes());
    raw[o + 56..o + 64].copy_from_slice(&EPOCH.to_le_bytes());
    raw[o + 72..o + 80].copy_from_slice(&1_i64.to_le_bytes());
    raw.extend([0x20, 0x40, 0xc0, 1]);
    let ticks = decode::nrd(&raw).unwrap();
    assert_eq!(ticks.len(), 1);
    assert_eq!(ticks[0].p, 100.);
    assert_eq!(ticks[0].t, 0);
    raw[o + 8..o + 12].copy_from_slice(&2_i32.to_le_bytes());
    assert!(decode::nrd(&raw).is_err());
}
