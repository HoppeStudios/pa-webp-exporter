use crate::{
    data::{self, SourceFile},
    model::*,
    pnl::{Match, Pnl, State},
};
use anyhow::{ensure, Result};
use std::sync::atomic::AtomicBool;
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: i64,
}
#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub stamp: i64,
    pub state: State,
}
#[derive(Clone, Debug)]
pub struct AccountReplay {
    pub id: i64,
    pub name: String,
    pub kind: AccountKind,
    pub states: Vec<State>,
}
#[derive(Clone, Debug)]
pub struct Replay {
    pub accounts: Vec<AccountReplay>,
    pub session: Session,
    pub options: Options,
    pub market: Market,
    pub ticks: Vec<Tick>,
    pub source_files: Vec<SourceFile>,
    pub fills: Vec<Fill>,
    pub overlay: bool,
    pub begin: i64,
    pub end: i64,
    pub minute_count: usize,
    pub bounds: Vec<usize>,
    pub bars: Vec<Bar>,
    pub highs: Vec<f64>,
    pub lows: Vec<f64>,
    pub snapshots: Vec<Snapshot>,
    pub durations: Vec<i32>,
    pub event_indices: std::collections::BTreeSet<usize>,
    pub matches: Vec<Match>,
    pub price_step: f64,
}
pub struct Frame<'a> {
    pub stamp: i64,
    pub elapsed: f64,
    pub span: f64,
    pub progress: f64,
    pub mark: Option<Tick>,
    pub low: f64,
    pub high: f64,
    pub bars: Vec<Bar>,
    pub fills: Vec<&'a Fill>,
    pub matches: Vec<&'a Match>,
    pub state: State,
}
pub fn prepare(
    root: &std::path::Path,
    session: Session,
    options: Options,
    cancel: &AtomicBool,
) -> Result<Replay> {
    options.validate()?;
    let (ticks, source_files) = data::read_tape(&session, root, &options, cancel)?;
    let (fills, overlay) = data::fills(root, &session, &options)?;
    data::check(cancel)?;
    Replay::new(session, options, ticks, source_files, fills, overlay)
}
impl Replay {
    pub fn preview_index(&self, seconds: f64) -> usize {
        let target = (seconds.max(0.) * 1000.) as i64;
        let mut elapsed = 0_i64;
        for (i, duration) in self.durations.iter().enumerate() {
            elapsed += i64::from(*duration);
            if target < elapsed {
                return i;
            }
        }
        self.durations.len() - 1
    }
    pub fn new(
        session: Session,
        options: Options,
        mut ticks: Vec<Tick>,
        source_files: Vec<SourceFile>,
        all_fills: Vec<Fill>,
        overlay: bool,
    ) -> Result<Self> {
        let (begin, end) = session.bounds(&options)?;
        let market = session.market()?;
        ticks.retain(|t| t.t >= begin && t.t < end);
        ensure!(
            ticks.len() >= 2 && ticks.windows(2).all(|p| p[0].t <= p[1].t),
            "No usable chronological cash-session Last ticks"
        );
        ensure!(
            ticks.iter().all(|t| t.p.is_finite() && t.v >= 0),
            "Invalid recorded price or volume"
        );
        let minute_count = ((end - begin + 59_999_999) / 60_000_000) as usize;
        let bounds: Vec<_> = (0..=minute_count)
            .map(|i| ticks.partition_point(|t| t.t < begin + i as i64 * 60_000_000))
            .collect();
        ensure!(
            bounds.windows(2).all(|b| b[0] < b[1]),
            "Archive has missing cash-session minutes; complete the download"
        );
        let bars = bounds.windows(2).map(|b| bar(&ticks[b[0]..b[1]])).collect();
        let mut highs = Vec::with_capacity(ticks.len());
        let mut lows = Vec::with_capacity(ticks.len());
        let (mut high, mut low) = (ticks[0].p, ticks[0].p);
        for t in &ticks {
            high = high.max(t.p);
            low = low.min(t.p);
            highs.push(high);
            lows.push(low)
        }
        let fills: Vec<_> = all_fills
            .iter()
            .filter(|f| f.timestamp >= begin && f.timestamp < end)
            .cloned()
            .collect();
        ensure!(
            fills.len() <= 500,
            "Too many fills; select Price only or a smaller window"
        );
        let mut stamps = std::collections::BTreeSet::from([begin, ticks[0].t, end]);
        let count = (options.duration as i64 * 10).clamp(100, 1800);
        for n in 0..=count {
            stamps.insert(begin + ((end - begin) as i128 * n as i128 / count as i128) as i64);
        }
        for f in &fills {
            stamps.insert(f.timestamp);
        }
        let stamps: Vec<_> = stamps.into_iter().collect();
        let events: std::collections::BTreeSet<_> = fills.iter().map(|f| f.timestamp).collect();
        let hold =
            450.min((options.duration * 1000) as i32 * 22 / 100 / events.len().max(1) as i32);
        let holds = 2400 + hold * events.len() as i32;
        let remaining = options.duration as i32 * 1000 - holds;
        let regular = stamps.len() - events.len() - 2;
        let base = 20.max(remaining / regular.max(1) as i32);
        let mut durations: Vec<_> = stamps
            .iter()
            .map(|s| {
                if *s == begin {
                    600
                } else if *s == end {
                    1800
                } else if events.contains(s) {
                    hold
                } else {
                    base
                }
            })
            .collect();
        let total: i32 = durations.iter().sum();
        *durations.last_mut().unwrap() += options.duration as i32 * 1000 - total;
        ensure!(
            durations.iter().all(|d| *d > 0),
            "Choose a longer duration for this many fills"
        );
        let event_indices = stamps
            .iter()
            .enumerate()
            .filter(|(_, s)| events.contains(s))
            .map(|(i, _)| i)
            .collect();
        // Each account owns its FIFO book and cash-open baseline. Opposite positions
        // in separate accounts must never close or validate one another.
        let mut grouped = std::collections::BTreeMap::<i64, Vec<Fill>>::new();
        for fill in all_fills.into_iter().filter(|f| f.timestamp < end) {
            grouped.entry(fill.account_id).or_default().push(fill);
        }
        ensure!(grouped.len() <= 8, "Select at most eight accounts");
        let mut snapshots: Vec<_> = stamps
            .iter()
            .map(|&stamp| Snapshot {
                stamp,
                state: State::default(),
            })
            .collect();
        let mut accounts = vec![];
        let mut matches = vec![];
        for (id, account_fills) in grouped {
            let name = account_fills[0].account_name.clone();
            let kind = account_fills[0].account_kind.clone();
            let mut pnl = Pnl::new(account_fills, begin, ticks[0].p, market.pv)?;
            let mut states = vec![];
            for snapshot in &mut snapshots {
                let i = ticks
                    .partition_point(|t| t.t <= snapshot.stamp)
                    .saturating_sub(1);
                let state = pnl.advance(snapshot.stamp, ticks[i].p)?;
                snapshot.state.realized += state.realized;
                snapshot.state.unrealized += state.unrealized;
                snapshot.state.fees += state.fees;
                snapshot.state.total += state.total;
                snapshot.state.position += state.position;
                states.push(state);
            }
            matches.extend(pnl.matches().into_iter().filter(|m| m.exit >= begin));
            accounts.push(AccountReplay {
                id,
                name,
                kind,
                states,
            });
        }
        let raw = ticks[0].p.abs() * 0.0008;
        let magnitude = 10_f64.powf(raw.max(0.0001).log10().floor());
        let step = [1., 2.5, 5., 10.]
            .into_iter()
            .find(|n| n * magnitude >= raw)
            .unwrap()
            * magnitude;
        let price_step = step.max(market.tick * 4.);
        Ok(Self {
            accounts,
            session,
            options,
            market,
            ticks,
            source_files,
            fills,
            overlay,
            begin,
            end,
            minute_count,
            bounds,
            bars,
            highs,
            lows,
            snapshots,
            durations,
            event_indices,
            matches,
            price_step,
        })
    }
    pub fn clock(&self, stamp: i64, seconds: bool) -> String {
        utc(stamp)
            .with_timezone(&self.market.zone)
            .format(if seconds { "%H:%M:%S" } else { "%H:%M" })
            .to_string()
    }
    pub fn final_state(&self) -> State {
        self.snapshots.last().unwrap().state
    }
    pub fn frame(&self, index: usize) -> Frame<'_> {
        let snap = self.snapshots[index];
        let stamp = snap.stamp;
        let elapsed = (stamp - self.begin) as f64 / 60_000_000.;
        let j = self
            .ticks
            .partition_point(|t| t.t <= stamp)
            .saturating_sub(1);
        let has_price = stamp >= self.ticks[0].t;
        let current = (elapsed as usize).min(self.minute_count - 1);
        let mut bars = self.bars[..=current].to_vec();
        if stamp < self.end {
            let start = self.bounds[current];
            if has_price && j >= start {
                bars[current] = bar(&self.ticks[start..=j]);
            } else {
                bars.truncate(current)
            }
        }
        let fills: Vec<_> = self.fills.iter().filter(|f| f.timestamp <= stamp).collect();
        let mut low = self.lows[j];
        let mut high = self.highs[j];
        for fill in &fills {
            low = low.min(fill.price);
            high = high.max(fill.price)
        }
        let step = self.price_step;
        Frame {
            stamp,
            elapsed,
            span: (self.minute_count as f64).min(35_f64.max(elapsed + 12.)),
            progress: (stamp - self.begin) as f64 / (self.end - self.begin) as f64,
            mark: has_price.then_some(self.ticks[j]),
            low: ((low - step * 1.1) / step).floor() * step,
            high: ((high + step * 2.) / step).ceil() * step,
            bars,
            fills,
            matches: self.matches.iter().filter(|m| m.exit <= stamp).collect(),
            state: snap.state,
        }
    }
}
fn bar(ticks: &[Tick]) -> Bar {
    Bar {
        open: ticks[0].p,
        high: ticks.iter().map(|t| t.p).fold(f64::NEG_INFINITY, f64::max),
        low: ticks.iter().map(|t| t.p).fold(f64::INFINITY, f64::min),
        close: ticks.last().unwrap().p,
        volume: ticks.iter().map(|t| t.v).sum(),
    }
}
