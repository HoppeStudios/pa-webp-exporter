//! Select one exact, recorded contract for each trading day without price splicing.
use crate::model::Session;
use chrono::{Datelike, NaiveDate};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

fn expiry(session: &Session) -> Option<NaiveDate> {
    let (_, suffix) = session.contract.split_once(' ')?;
    let (month, year) = suffix.split_once('-')?;
    NaiveDate::from_ymd_opt(2000 + year.parse::<i32>().ok()?, month.parse().ok()?, 1)
}
fn activity(session: &Session) -> u64 {
    if session.source == "Market Replay" {
        let Some(path) = session.files.first() else {
            return 0;
        };
        let mut bytes = [0u8; 4];
        if let Ok(mut file) = File::open(path) {
            if file.seek(SeekFrom::Start(168)).is_ok() && file.read_exact(&mut bytes).is_ok() {
                return i32::from_le_bytes(bytes).max(0) as u64;
            }
        }
        0
    } else {
        session.bytes
    }
}
/// Highest Last-trade activity wins. Expired months are excluded when a live month exists.
/// Historical-only ties prefer the nearest available expiry; no ticks/contracts are merged.
pub fn select(sessions: &[Session], day: NaiveDate) -> Option<usize> {
    let mut candidates: Vec<_> = sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.day == day)
        .map(|(i, s)| (i, activity(s)))
        .filter(|(_, score)| *score > 0)
        .collect();
    let month = NaiveDate::from_ymd_opt(day.year(), day.month(), 1)?;
    let has_current = candidates
        .iter()
        .any(|(i, _)| expiry(&sessions[*i]).is_some_and(|e| e >= month));
    if has_current {
        candidates.retain(|(i, _)| expiry(&sessions[*i]).is_some_and(|e| e >= month))
    }
    candidates.sort_by(|(ai, a), (bi, b)| {
        b.cmp(a)
            .then_with(|| expiry(&sessions[*ai]).cmp(&expiry(&sessions[*bi])))
            .then(ai.cmp(bi))
    });
    candidates.first().map(|(i, _)| *i)
}
pub fn daily(sessions: &[Session]) -> Vec<Session> {
    let days: std::collections::BTreeSet<_> = sessions.iter().map(|s| s.day).collect();
    days.into_iter()
        .filter_map(|day| select(sessions, day).map(|i| sessions[i].clone()))
        .collect()
}
pub const POLICY:&str="One exact contract per date: highest recorded Last-trade count for replay, recorded tick bytes for historical-only archives; expired months excluded when a current month exists. No back-adjustment or contract splicing.";

#[cfg(test)]
mod tests {
    use super::*;
    fn session(folder: &std::path::Path, contract: &str, count: i32) -> Session {
        let path = folder.join(contract);
        let mut bytes = vec![0; 3524];
        bytes[168..172].copy_from_slice(&count.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        Session {
            contract: contract.into(),
            day: NaiveDate::from_ymd_opt(2026, 9, 10).unwrap(),
            source: "Market Replay".into(),
            files: vec![path],
            bytes: 3524,
        }
    }
    #[test]
    fn rolls_when_recorded_activity_changes() {
        let dir = tempfile::tempdir().unwrap();
        let a = session(dir.path(), "MNQ 09-26", 500);
        let b = session(dir.path(), "MNQ 12-26", 900);
        let day = a.day;
        let sessions = vec![a, b];
        assert_eq!(select(&sessions, day), Some(1));
        assert_eq!(daily(&sessions).len(), 1);
    }
    #[test]
    fn unavailable_date_has_no_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let a = session(dir.path(), "MNQ 09-26", 500);
        assert!(select(&[a], NaiveDate::from_ymd_opt(2026, 9, 11).unwrap()).is_none());
    }
}
