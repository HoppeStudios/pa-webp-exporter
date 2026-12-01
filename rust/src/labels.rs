//! Precomputed label offsets, tested against the candle geometry through each
//! label's visible lifetime. Layout may inspect future geometry; prices, fills
//! and P&L are still displayed only when their timestamps are reached.
use crate::{
    model::{Display, Fill},
    replay::Replay,
};
use std::collections::BTreeMap;
pub const HALF_W: f64 = 76.;
pub const HALF_H: f64 = 12.5;
const GAP: f64 = 8.;
const NX: usize = 181;
const NY: usize = 121;
#[derive(Clone, Copy)]
struct Rect {
    l: f64,
    t: f64,
    r: f64,
    b: f64,
}
struct Geometry {
    stamp: i64,
    span: f64,
    low: f64,
    high: f64,
    right: f64,
    boxes: Vec<Rect>,
}
impl Geometry {
    fn x(&self, r: &Replay, t: i64) -> f64 {
        77. + (self.right - 77.) * ((t - r.begin) as f64 / 60_000_000.) / self.span
    }
    fn y(&self, p: f64) -> f64 {
        642. - (p - self.low) / (self.high - self.low) * (642. - 292.)
    }
}
fn geometry(r: &Replay, index: usize, visible: &Display) -> Geometry {
    let f = r.frame(index);
    let right = if visible.pnl { 1095. } else { 1410. };
    let mut g = Geometry {
        stamp: f.stamp,
        span: f.span,
        low: f.low,
        high: f.high,
        right,
        boxes: vec![],
    };
    let cw = ((right - 77.) / f.span * 0.58).clamp(1.05, 11.);
    for (i, b) in f.bars.iter().enumerate() {
        let minute = if i + 1 == f.bars.len() {
            (i as f64 + 0.5).min(f.elapsed)
        } else {
            i as f64 + 0.5
        };
        let x = 77. + (right - 77.) * minute / f.span;
        g.boxes.push(Rect {
            l: x - cw / 2. - 1.,
            r: x + cw / 2. + 1.,
            t: g.y(b.high),
            b: g.y(b.low),
        });
    }
    for fill in f.fills.iter().filter(|fill| {
        if fill.is_entry {
            visible.entries
        } else {
            visible.exits
        }
    }) {
        let x = g.x(r, fill.timestamp);
        let y = g.y(fill.price);
        g.boxes.push(Rect {
            l: x - 7.,
            r: x + 7.,
            t: y - 7.,
            b: y + 7.,
        });
    }
    g
}
struct Mask {
    diff: Vec<i32>,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}
impl Mask {
    fn new() -> Self {
        Self {
            diff: vec![0; (NX + 1) * (NY + 1)],
            min_x: -180.,
            max_x: 180.,
            min_y: -120.,
            max_y: 120.,
        }
    }
    fn block(&mut self, rect: Rect) {
        let x0 = ((rect.l + 180.) / 2.).ceil().max(0.) as usize;
        let x1 = ((rect.r + 180.) / 2.).floor().min((NX - 1) as f64) as isize;
        let y0 = ((rect.t + 120.) / 2.).ceil().max(0.) as usize;
        let y1 = ((rect.b + 120.) / 2.).floor().min((NY - 1) as f64) as isize;
        if x1 < 0 || y1 < 0 || x0 >= NX || y0 >= NY || x0 > x1 as usize || y0 > y1 as usize {
            return;
        }
        let (x1, y1) = (x1 as usize + 1, y1 as usize + 1);
        let stride = NX + 1;
        self.diff[y0 * stride + x0] += 1;
        self.diff[y0 * stride + x1] -= 1;
        self.diff[y1 * stride + x0] -= 1;
        self.diff[y1 * stride + x1] += 1;
    }
    fn include(&mut self, r: &Replay, g: &Geometry, fill: &Fill) {
        let (x, y) = (g.x(r, fill.timestamp), g.y(fill.price));
        self.min_x = self.min_x.max(79. + HALF_W - x);
        self.max_x = self.max_x.min(g.right - 2. - HALF_W - x);
        self.min_y = self.min_y.max(270. + HALF_H - y);
        self.max_y = self.max_y.min(650. - HALF_H - y);
        for rect in &g.boxes {
            self.block(Rect {
                l: rect.l - x - HALF_W - GAP,
                r: rect.r - x + HALF_W + GAP,
                t: rect.t - y - HALF_H - GAP,
                b: rect.b - y + HALF_H + GAP,
            });
        }
    }
    fn candidates(mut self) -> Vec<(f64, f64)> {
        let mut out = vec![];
        let stride = NX + 1;
        for iy in 0..NY {
            for ix in 0..NX {
                let i = iy * stride + ix;
                if ix > 0 {
                    self.diff[i] += self.diff[i - 1];
                }
                if iy > 0 {
                    self.diff[i] += self.diff[i - stride];
                }
                if ix > 0 && iy > 0 {
                    self.diff[i] -= self.diff[i - stride - 1];
                }
                let (x, y) = (ix as f64 * 2. - 180., iy as f64 * 2. - 120.);
                if self.diff[i] == 0
                    && x >= self.min_x
                    && x <= self.max_x
                    && y >= self.min_y
                    && y <= self.max_y
                {
                    out.push((x, y));
                }
            }
        }
        let cost = |(x, y): (f64, f64)| {
            (x.abs() - HALF_W).max(0.).hypot((y.abs() - HALF_H).max(0.)) + x.hypot(y) * 0.02
        };
        out.sort_by(|a, b| cost(*a).total_cmp(&cost(*b)));
        out.truncate(4096);
        out
    }
}
pub struct Plan {
    offsets: BTreeMap<i64, Vec<(f64, f64)>>,
}
#[cfg(test)]
pub(crate) fn assert_clear_through_replay(r: &Replay) {
    let visible = &r.options.display;
    let plan = Plan::new(r, visible);
    for index in 0..r.snapshots.len() {
        let frame = r.frame(index);
        let g = geometry(r, index, visible);
        let mut placed = vec![];
        for fill in frame.fills.iter().skip(frame.fills.len().saturating_sub(8)) {
            let (x, y) = plan
                .anchor(r, index, visible, fill, &mut placed)
                .expect("label fits near the fill");
            let label = Rect {
                l: x - HALF_W,
                t: y,
                r: x + HALF_W,
                b: y + 2. * HALF_H,
            };
            for obstacle in &g.boxes {
                assert!(
                    label.r + GAP <= obstacle.l
                        || label.l - GAP >= obstacle.r
                        || label.b + GAP <= obstacle.t
                        || label.t - GAP >= obstacle.b,
                    "label intersects candle or marker at frame {index}"
                );
            }
            let marker = (g.x(r, fill.timestamp), g.y(fill.price));
            let distance = (marker.0 - label.l.max(marker.0.min(label.r)))
                .hypot(marker.1 - label.t.max(marker.1.min(label.b)));
            assert!(distance < 170., "label moved too far from its marker");
        }
    }
}
impl Plan {
    pub fn new(r: &Replay, visible: &Display) -> Self {
        let frames: Vec<_> = (0..r.snapshots.len())
            .map(|i| geometry(r, i, visible))
            .collect();
        let fills: Vec<_> = r
            .fills
            .iter()
            .filter(|f| {
                if f.is_entry {
                    visible.entries
                } else {
                    visible.exits
                }
            })
            .collect();
        let mut offsets = BTreeMap::new();
        for (i, fill) in fills.iter().enumerate() {
            let stop = fills.get(i + 8).map(|f| f.timestamp).unwrap_or(i64::MAX);
            let mut mask = Mask::new();
            for frame in frames
                .iter()
                .filter(|g| g.stamp >= fill.timestamp && g.stamp < stop)
            {
                mask.include(r, frame, fill);
            }
            offsets.insert(fill.key, mask.candidates());
        }
        Self { offsets }
    }
    pub fn anchor(
        &self,
        r: &Replay,
        index: usize,
        visible: &Display,
        fill: &Fill,
        placed: &mut Vec<(f64, f64)>,
    ) -> Option<(f64, f64)> {
        let g = geometry(r, index, visible);
        let (x, y) = (g.x(r, fill.timestamp), g.y(fill.price));
        let clear = |(dx, dy): (f64, f64)| {
            !placed.iter().any(|&(px, py)| {
                (x + dx - px).abs() < 2. * HALF_W + 6. && (y + dy - py).abs() < 2. * HALF_H + 6.
            })
        };
        let global = self
            .offsets
            .get(&fill.key)
            .and_then(|list| list.iter().copied().find(|&p| clear(p)));
        // A very crowded session can have no fixed offset throughout its lifetime.
        // Recompute the nearest clear location for that frame, never cover candles.
        let offset = global.or_else(|| {
            let mut mask = Mask::new();
            mask.include(r, &g, fill);
            mask.candidates().into_iter().find(|&p| clear(p))
        });
        offset.map(|(dx, dy)| {
            let result = (x + dx, y + dy - HALF_H);
            placed.push((result.0, result.1 + HALF_H));
            result
        })
    }
}
