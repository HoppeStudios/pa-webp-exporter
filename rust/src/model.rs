use anyhow::{bail, Context, Result};
use chrono::{NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub const EPOCH: i64 = 621355968000000000;
#[derive(Clone, Debug)]
pub struct Market {
    pub symbol: String,
    pub title: &'static str,
    pub zone: Tz,
    pub open: &'static str,
    pub close: &'static str,
    pub pv: f64,
    pub currency: &'static str,
    pub tick: f64,
}
pub fn market(symbol: &str) -> Result<Market> {
    let (title, pv, tick) = match symbol {
        "MNQ" => ("Micro E-mini Nasdaq-100", 2., 0.25),
        "NQ" => ("E-mini Nasdaq-100", 20., 0.25),
        "MES" => ("Micro E-mini S&P 500", 5., 0.25),
        "ES" => ("E-mini S&P 500", 50., 0.25),
        "MYM" => ("Micro E-mini Dow", 0.5, 1.),
        "YM" => ("E-mini Dow", 5., 1.),
        "FDAX" => ("DAX", 25., 1.),
        "FDXM" => ("Mini DAX", 5., 1.),
        "FDXS" => ("Micro DAX", 1., 1.),
        "Z" => ("FTSE 100", 10., 0.5),
        _ => bail!("Unsupported instrument"),
    };
    let (zone, open, close, currency) = if symbol.starts_with("FD") {
        (chrono_tz::Europe::Berlin, "09:00", "17:30", "EUR")
    } else if symbol == "Z" {
        (chrono_tz::Europe::London, "08:00", "16:30", "GBP")
    } else {
        (chrono_tz::America::New_York, "09:30", "16:00", "USD")
    };
    Ok(Market {
        symbol: symbol.into(),
        title,
        zone,
        open,
        close,
        pv,
        currency,
        tick,
    })
}
#[derive(Clone, Debug, Serialize)]
pub struct Session {
    pub contract: String,
    pub day: NaiveDate,
    pub source: String,
    pub files: Vec<PathBuf>,
    pub bytes: u64,
}
impl Session {
    pub fn market(&self) -> Result<Market> {
        market(
            self.contract
                .split_whitespace()
                .next()
                .context("Missing contract")?,
        )
    }
    pub fn bounds(&self, options: &Options) -> Result<(i64, i64)> {
        let m = self.market()?;
        let parse = |s: &str| -> Result<i64> {
            let time = NaiveTime::parse_from_str(s, "%H:%M").context("Use HH:MM for cash hours")?;
            Ok(m.zone
                .from_local_datetime(&self.day.and_time(time))
                .single()
                .context("Cash time is ambiguous or invalid")?
                .timestamp_micros())
        };
        let begin = parse(&options.open)?;
        let end = parse(&options.close)?;
        if end <= begin {
            bail!("Cash close must be after cash open")
        };
        Ok((begin, end))
    }
    pub fn key(&self) -> String {
        format!("{} / {}", self.contract, self.day)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub t: i64,
    pub p: f64,
    pub v: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Sim,
    Live,
    Unknown,
}
impl AccountKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Sim => "SIM",
            Self::Live => "LIVE",
            Self::Unknown => "UNCLASSIFIED",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fill {
    #[serde(default)]
    pub account_id: i64,
    #[serde(default)]
    pub account_name: String,
    #[serde(default = "unknown_account")]
    pub account_kind: AccountKind,
    pub timestamp: i64,
    pub price: f64,
    pub quantity: i64,
    pub direction: i64,
    pub fees: f64,
    pub key: i64,
    pub is_entry: bool,
    pub position_after: Option<i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Options {
    #[serde(default)]
    pub resources: crate::resources::Resources,
    #[serde(default)]
    pub account_types: std::collections::BTreeMap<i64, AccountKind>,
    pub duration: u32,
    pub width: u32,
    pub open: String,
    pub close: String,
    pub source_timezone: String,
    pub account: String,
    pub display: Display,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            resources: Default::default(),
            account_types: Default::default(),
            duration: 70,
            width: 1280,
            open: "09:30".into(),
            close: "16:00".into(),
            source_timezone: "Europe/Budapest".into(),
            account: "auto".into(),
            display: Display::default(),
        }
    }
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        self.resources.validate()?;
        if !(5..=600).contains(&self.duration) || ![960, 1120, 1280, 1600].contains(&self.width) {
            bail!("Use 5–600 seconds and a supported export width")
        };
        let _: Tz = self
            .source_timezone
            .parse()
            .context("Unknown historical source timezone")?;
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum PnlUnits {
    Money,
    Points,
    Both,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Display {
    pub combined_pnl: bool,
    pub account_colors: bool,
    pub account_labels: bool,
    pub entries: bool,
    pub exits: bool,
    pub pnl: bool,
    pub volume: bool,
    pub clock: bool,
    pub timeline: bool,
    pub labels: bool,
    pub connections: bool,
    pub pnl_units: PnlUnits,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            combined_pnl: true,
            account_colors: true,
            account_labels: true,
            entries: true,
            exits: true,
            pnl: true,
            volume: true,
            clock: true,
            timeline: true,
            labels: true,
            connections: true,
            pnl_units: PnlUnits::Money,
        }
    }
}
pub fn unknown_account() -> AccountKind {
    AccountKind::Unknown
}
pub fn utc(t: i64) -> chrono::DateTime<Utc> {
    chrono::DateTime::from_timestamp_micros(t).unwrap()
}
