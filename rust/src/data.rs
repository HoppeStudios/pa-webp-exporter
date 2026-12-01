use crate::{decode, model::*};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
pub fn default_root() -> PathBuf {
    documents().join("NinjaTrader 8")
}
pub fn documents() -> PathBuf {
    #[cfg(windows)]
    unsafe {
        use std::{
            ffi::{c_void, OsString},
            os::windows::ffi::OsStringExt,
        };
        #[repr(C)]
        struct Guid {
            a: u32,
            b: u16,
            c: u16,
            d: [u8; 8],
        }
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHGetKnownFolderPath(
                id: *const Guid,
                flags: u32,
                token: *mut c_void,
                path: *mut *mut u16,
            ) -> i32;
        }
        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoTaskMemFree(p: *mut c_void);
        }
        let id = Guid {
            a: 0xfdd39ad0,
            b: 0x238f,
            c: 0x46af,
            d: [0xad, 0xb4, 0x6c, 0x85, 0x48, 0x03, 0x69, 0xc7],
        };
        let mut path = std::ptr::null_mut();
        if SHGetKnownFolderPath(&id, 0, std::ptr::null_mut(), &mut path) >= 0 && !path.is_null() {
            let mut length = 0;
            while *path.add(length) != 0 && length < 32768 {
                length += 1;
            }
            let result = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
                path, length,
            )));
            CoTaskMemFree(path as *mut c_void);
            return result;
        }
    }
    PathBuf::from(
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .unwrap_or_else(|| ".".into()),
    )
    .join("Documents")
}
pub fn instruments(root: &Path) -> Result<Vec<String>> {
    let mut symbols = std::collections::BTreeSet::new();
    for kind in ["tick", "replay"] {
        let folder = root.join("db").join(kind);
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some((symbol, expiry)) = name.rsplit_once(' ') {
                if expiry.len() == 5
                    && expiry.as_bytes()[2] == b'-'
                    && fs::read_dir(entry.path())?.filter_map(|e| e.ok()).any(|e| {
                        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                        name.ends_with(".nrd") || name.ends_with(".last.ncd")
                    })
                {
                    symbols.insert(symbol.to_owned());
                }
            }
        }
    }
    Ok(symbols.into_iter().collect())
}
pub fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
    Ok(())
}
pub fn discover(root: &Path, symbol: &str) -> Result<Vec<Session>> {
    market(symbol)?;
    let mut result = BTreeMap::new();
    for kind in ["tick", "replay"] {
        let folder = root.join("db").join(kind);
        if !folder.is_dir() {
            continue;
        };
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let contract = entry.file_name().to_string_lossy().to_string();
            let Some((name, expiry)) = contract.split_once(' ') else {
                continue;
            };
            if name != symbol
                || expiry.len() != 5
                || expiry.as_bytes()[2] != b'-'
                || !expiry
                    .bytes()
                    .enumerate()
                    .all(|(i, b)| i == 2 || b.is_ascii_digit())
            {
                continue;
            };
            let mut groups: BTreeMap<NaiveDate, Vec<PathBuf>> = BTreeMap::new();
            if !entry.path().is_dir() {
                continue;
            };
            for file in fs::read_dir(entry.path())? {
                let file = file?;
                let name = file.file_name().to_string_lossy().to_string();
                let valid = if kind == "replay" {
                    name.len() == 12 && name.ends_with(".nrd")
                } else {
                    name.len() == 21 && name.ends_with(".Last.ncd")
                };
                if !valid || !name.as_bytes()[..8].iter().all(|b| b.is_ascii_digit()) {
                    continue;
                };
                if let Ok(day) = NaiveDate::parse_from_str(&name[..8], "%Y%m%d") {
                    if file.metadata()?.len() > if kind == "replay" { 3520 } else { 28 } {
                        groups.entry(day).or_default().push(file.path())
                    }
                }
            }
            for (day, mut files) in groups {
                files.sort();
                let bytes = files
                    .iter()
                    .map(|p| fs::metadata(p).map(|m| m.len()))
                    .collect::<std::io::Result<Vec<_>>>()?
                    .iter()
                    .sum();
                result.insert(
                    (day, contract.clone()),
                    Session {
                        contract: contract.clone(),
                        day,
                        source: if kind == "replay" {
                            "Market Replay"
                        } else {
                            "Historical ticks"
                        }
                        .into(),
                        files,
                        bytes,
                    },
                );
            }
        }
    }
    let mut sessions: Vec<_> = result.into_values().collect();
    sessions.sort_by(|a, b| b.day.cmp(&a.day).then(b.bytes.cmp(&a.bytes)));
    Ok(sessions)
}
#[derive(Clone, Debug, Serialize)]
pub struct SourceFile {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}
pub fn read_tape(
    session: &Session,
    root: &Path,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<(Vec<Tick>, Vec<SourceFile>)> {
    let mut ticks = vec![];
    let mut provenance = vec![];
    let tz = options.source_timezone.parse()?;
    for path in &session.files {
        check(cancel)?;
        let before = fs::metadata(path)?;
        let raw = fs::read(path)?;
        let after = fs::metadata(path)?;
        ensure!(
            before.len() == after.len()
                && before.modified()? == after.modified()?
                && raw.len() as u64 == after.len(),
            "Source changed during read; wait for its download"
        );
        let digest = Sha256::digest(&raw);
        if session.source == "Market Replay" {
            let stem = path.file_stem().unwrap().to_string_lossy();
            let prefix = format!("{}-{}.pending", session.contract, stem);
            let pending = root.join("AutoReplayDownloader").join(&prefix);
            ensure!(!pending.exists(), "Native source download is unfinished");
            let receipt = pending.with_extension("pending.receipt");
            if receipt.exists() {
                ensure!(
                    fs::read_to_string(receipt)?.trim()
                        == format!(
                            "v1:{}",
                            base64::engine::general_purpose::STANDARD.encode(digest)
                        ),
                    "Native source receipt does not match"
                )
            };
            ticks.extend(decode::nrd(&raw)?)
        } else {
            ticks.extend(decode::ncd(&raw, tz)?)
        }
        provenance.push(SourceFile {
            name: path.file_name().unwrap().to_string_lossy().into(),
            bytes: raw.len() as u64,
            sha256: format!("{digest:x}"),
        });
    }
    check(cancel)?;
    Ok((ticks, provenance))
}
fn database(root: &Path) -> Result<Connection> {
    let file = root.join("db/NinjaTrader.sqlite");
    ensure!(
        file.is_file(),
        "No native execution database in the selected folder"
    );
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.pragma_update(None, "query_only", true)?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    Ok(db)
}
#[derive(Clone, Debug, Serialize)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub kind: AccountKind,
}
pub fn account_kind(name: &str) -> AccountKind {
    // NT8 built-in simulation names are recognizable. Provider or live-looking
    // account names alone cannot prove that real money was used.
    let lower = name.to_ascii_lowercase();
    if ["sim", "playback"].iter().any(|prefix| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|tail| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()))
    }) {
        AccountKind::Sim
    } else {
        AccountKind::Unknown
    }
}
const QUERY:&str="SELECT e.Id,e.Account,e.Time,e.Price,e.Quantity,e.MarketPosition,e.Position,e.IsEntry,e.Commission,e.Fee,m.PointValue,m.Currency,a.Denomination,i.Expiry FROM Executions e JOIN Instruments i ON e.Instrument=i.Id JOIN MasterInstruments m ON i.MasterInstrument=m.Id JOIN Accounts a ON a.Id=e.Account WHERE m.Name=?1 AND i.Expiry>0 AND e.Time<?2 ORDER BY e.Time,e.Id";
struct Row {
    account: i64,
    fill: Fill,
    pv: f64,
    currency: i64,
    denomination: i64,
    expiry: i64,
}
fn rows(root: &Path, session: &Session, options: &Options) -> Result<Vec<Row>> {
    let (_, end) = session.bounds(options)?;
    let market = session.market()?;
    let db = database(root)?;
    let mut query = db.prepare(QUERY)?;
    let mapped = query.query_map((&market.symbol, end * 10 + EPOCH), |r| {
        Ok(Row {
            account: r.get(1)?,
            fill: Fill {
                account_id: r.get(1)?,
                account_name: String::new(),
                account_kind: AccountKind::Unknown,
                key: r.get(0)?,
                timestamp: (r.get::<_, i64>(2)? - EPOCH).div_euclid(10),
                price: r.get(3)?,
                quantity: r.get(4)?,
                direction: match r.get::<_, i64>(5)? {
                    0 => 1,
                    1 => -1,
                    _ => 0,
                },
                position_after: r.get(6)?,
                is_entry: r.get::<_, bool>(7)?,
                fees: r.get::<_, Option<f64>>(8)?.unwrap_or(0.)
                    + r.get::<_, Option<f64>>(9)?.unwrap_or(0.),
            },
            pv: r.get(10)?,
            currency: r.get(11)?,
            denomination: r.get(12)?,
            expiry: r.get(13)?,
        })
    })?;
    let expiry = session
        .contract
        .split_once(' ')
        .context("Exact expiry required")?
        .1;
    let month: u32 = expiry[..2].parse()?;
    let year = 2000 + expiry[3..].parse::<i32>()?;
    let mut result = vec![];
    for row in mapped {
        let row = row?;
        if let Some(date) =
            chrono::DateTime::from_timestamp_micros((row.expiry - EPOCH).div_euclid(10))
        {
            if date.month() == month && date.year() == year {
                result.push(row)
            }
        }
    }
    Ok(result)
}
pub fn accounts(root: &Path, session: &Session, options: &Options) -> Result<Vec<Account>> {
    let (begin, _) = session.bounds(options)?;
    let ids: std::collections::BTreeSet<_> = rows(root, session, options)?
        .iter()
        .filter(|r| r.fill.timestamp >= begin)
        .map(|r| r.account)
        .collect();
    let db = database(root)?;
    let mut out = vec![];
    for id in ids {
        let (name, native_name): (String, String) = db.query_row(
            "SELECT COALESCE(NULLIF(DisplayName,''),Name),Name FROM Accounts WHERE Id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let kind = options
            .account_types
            .get(&id)
            .cloned()
            .unwrap_or_else(|| account_kind(&native_name));
        out.push(Account { id, name, kind })
    }
    Ok(out)
}
pub fn fills(root: &Path, session: &Session, options: &Options) -> Result<(Vec<Fill>, bool)> {
    if options.account == "none" {
        return Ok((vec![], false));
    };
    let found = accounts(root, session, options)?;
    let ids: std::collections::BTreeSet<i64> = if options.account == "auto" {
        if found.is_empty() {
            return Ok((vec![], false));
        };
        ensure!(
            found.len() == 1,
            "Multiple accounts traded this session; select one account explicitly"
        );
        [found[0].id].into()
    } else if options.account == "all" {
        found.iter().map(|a| a.id).collect()
    } else {
        options
            .account
            .split(',')
            .map(|s| s.trim().parse::<i64>())
            .collect::<std::result::Result<_, _>>()
            .context("Choose native accounts or Price only")?
    };
    ensure!(
        ids.len() <= 8,
        "Select at most eight accounts for a readable replay"
    );
    let market = session.market()?;
    let mut fills = vec![];
    for mut row in rows(root, session, options)? {
        if !ids.contains(&row.account) {
            continue;
        };
        ensure!(
            row.currency == row.denomination,
            "Account currency differs; use Price only instead of guessing FX"
        );
        ensure!(
            (row.pv - market.pv).abs() < 1e-8,
            "Native point value differs from instrument profile"
        );
        ensure!(
            row.fill.direction != 0,
            "Unknown recorded execution direction"
        );
        row.fill.account_name = found
            .iter()
            .find(|a| a.id == row.account)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("Account {}", row.account));
        row.fill.account_kind = found
            .iter()
            .find(|a| a.id == row.account)
            .map(|a| a.kind.clone())
            .unwrap_or(AccountKind::Unknown);
        fills.push(row.fill)
    }
    if fills.is_empty() {
        bail!("No recorded executions for the selected account/contract")
    };
    Ok((fills, true))
}
pub fn tick_digest(ticks: &[Tick]) -> String {
    let mut digest = Sha256::new();
    for t in ticks {
        digest.update(t.t.to_le_bytes())
    }
    for t in ticks {
        digest.update(t.p.to_le_bytes())
    }
    for t in ticks {
        digest.update(t.v.to_le_bytes())
    }
    format!("{:x}", digest.finalize())
}
