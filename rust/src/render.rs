use crate::{
    model::{utc, PnlUnits},
    replay::Replay,
};
use anyhow::{Context, Result};
use resvg::{tiny_skia, usvg};
use std::{fmt::Write, sync::Arc};
const BG: &str = "#0b1018";
const PANEL: &str = "#111a25";
const TEXT: &str = "#edf2f5";
const MUTED: &str = "#8594a5";
const GREEN: &str = "#a9e86c";
const RED: &str = "#ec867d";
const BLUE: &str = "#91b9e0";
pub fn account_color(index: usize) -> &'static str {
    [
        "#a9e86c", "#77c8ff", "#d8a4ff", "#ffbd6d", "#64dfc9", "#ff91b6", "#e2dd80", "#b0bfff",
    ][index % 8]
}
fn short(text: &str, count: usize) -> String {
    if text.chars().count() > count {
        text.chars()
            .take(count.saturating_sub(1))
            .chain(['…'])
            .collect()
    } else {
        text.into()
    }
}
pub fn number(value: f64, places: usize) -> String {
    let raw = format!("{:.*}", places, value.abs());
    let (a, b) = raw.split_once('.').unwrap_or((&raw, ""));
    let mut out = String::new();
    for (i, c) in a.chars().enumerate() {
        if i > 0 && (a.len() - i) % 3 == 0 {
            out.push(',')
        };
        out.push(c)
    }
    if places > 0 {
        out.push('.');
        out.push_str(b)
    }
    if value < 0. {
        out.insert(0, '-')
    };
    out
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
struct Svg(String, f64);
impl Svg {
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: &str, r: f64) {
        let _ = write!(
            self.0,
            "<rect x='{x:.2}' y='{y:.2}' width='{:.2}' height='{:.2}' rx='{r}' fill='{color}'/>",
            w.max(0.),
            h.max(0.)
        );
    }
    fn text(
        &mut self,
        x: f64,
        y: f64,
        text: impl AsRef<str>,
        size: f64,
        color: &str,
        mono: bool,
        anchor: &str,
    ) {
        let _=write!(self.0,"<text x='{x:.2}' y='{:.2}' font-family='{}' font-size='{size}' fill='{color}' text-anchor='{anchor}'>{}</text>",y+size*0.84,if mono{"Roboto Mono"}else{"Noto Sans"},escape(text.as_ref()));
    }
    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, color: &str, width: f64, dashed: bool) {
        let _=write!(self.0,"<path d='M{x1:.2} {y1:.2} L{x2:.2} {y2:.2}' stroke='{color}' stroke-width='{width}' {} />",if dashed{"stroke-dasharray='4 7'"}else{""});
    }
    fn circle(&mut self, x: f64, y: f64, r: f64, color: &str) {
        let _ = write!(
            self.0,
            "<circle cx='{x:.2}' cy='{y:.2}' r='{r}' fill='{color}'/>"
        );
    }
    fn polygon(&mut self, points: &[(f64, f64)], color: &str) {
        self.0.push_str("<polygon points='");
        for (x, y) in points {
            let _ = write!(self.0, "{x:.2},{y:.2} ");
        }
        let _ = write!(
            self.0,
            "' fill='{color}' stroke='#ffffff' stroke-width='{}' stroke-linejoin='round'/>",
            self.1
        );
    }
}
pub struct Renderer {
    fontdb: Arc<usvg::fontdb::Database>,
    labels: std::cell::RefCell<Option<(String, crate::labels::Plan)>>,
}
pub struct Raster {
    cpu: Renderer,
    gpu: Option<crate::gpu::Gpu>,
    pub description: String,
}
impl Raster {
    pub fn cpu() -> Self {
        Self {
            cpu: Renderer::new(),
            gpu: None,
            description: "CPU / resvg".into(),
        }
    }
    pub fn new(resources: &crate::resources::Resources) -> Result<Self> {
        use crate::resources::RenderMode;
        let mut raster = Self::cpu();
        if resources.renderer != RenderMode::Cpu && resources.gpu_percent > 0 {
            match crate::gpu::Gpu::new() {
                Ok(gpu) => {
                    raster.description = format!("GPU / {}", gpu.description);
                    raster.gpu = Some(gpu);
                }
                Err(error) if resources.renderer == RenderMode::Auto => {
                    raster.description = format!("CPU fallback / {error:#}");
                }
                Err(error) => return Err(error),
            }
        } else if resources.renderer == RenderMode::Gpu {
            anyhow::bail!("GPU budget is 0%. Increase it or select Auto / CPU rendering");
        }
        Ok(raster)
    }
    pub fn render_visible(
        &mut self,
        r: &Replay,
        index: usize,
        width: u32,
        visible: &crate::model::Display,
    ) -> Result<tiny_skia::Pixmap> {
        if let Some(gpu) = &mut self.gpu {
            gpu.render(&self.cpu.tree(r, index, visible, width)?, width)
        } else {
            self.cpu.render_visible(r, index, width, visible)
        }
    }
    pub fn render(&mut self, r: &Replay, index: usize, width: u32) -> Result<tiny_skia::Pixmap> {
        self.render_visible(r, index, width, &r.options.display)
    }
    pub fn is_gpu(&self) -> bool {
        self.gpu.is_some()
    }
}
impl Renderer {
    pub fn new() -> Self {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(include_bytes!("../assets/NotoSans.ttf").to_vec());
        fonts.load_font_data(include_bytes!("../assets/RobotoMono.ttf").to_vec());
        Self {
            fontdb: Arc::new(fonts),
            labels: Default::default(),
        }
    }
    pub fn render_visible(
        &self,
        replay: &Replay,
        index: usize,
        width: u32,
        visible: &crate::model::Display,
    ) -> Result<tiny_skia::Pixmap> {
        let tree = self.tree(replay, index, visible, width)?;
        let mut image =
            tiny_skia::Pixmap::new(width, width * 9 / 16).context("Invalid chart dimensions")?;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(width as f32 / 1600., width as f32 / 1600.),
            &mut image.as_mut(),
        );
        Ok(image)
    }
    fn tree(
        &self,
        replay: &Replay,
        index: usize,
        visible: &crate::model::Display,
        width: u32,
    ) -> Result<usvg::Tree> {
        let svg = self.svg_scaled(replay, index, visible, width);
        let options = usvg::Options {
            font_family: "Noto Sans".into(),
            fontdb: self.fontdb.clone(),
            ..Default::default()
        };
        usvg::Tree::from_str(&svg, &options).context("Chart rendering failed")
    }
    #[cfg(test)]
    pub(crate) fn svg(&self, r: &Replay, index: usize, visible: &crate::model::Display) -> String {
        self.svg_scaled(r, index, visible, 1280)
    }
    fn svg_scaled(
        &self,
        r: &Replay,
        index: usize,
        visible: &crate::model::Display,
        width: u32,
    ) -> String {
        let f = r.frame(index);
        let m = &r.market;
        let x1 = if visible.pnl { 1095. } else { 1410. };
        let grid_right = x1 + 25.;
        let symbol = m.currency;
        let currency = match symbol {
            "EUR" => "€",
            "GBP" => "£",
            _ => "$",
        };
        let money = |v: f64| {
            format!(
                "{}{}{}",
                if v > 0. {
                    "+"
                } else if v < 0. {
                    "-"
                } else {
                    ""
                },
                currency,
                number(v.abs(), 2)
            )
        };
        let mut d=Svg(format!("<svg xmlns='http://www.w3.org/2000/svg' width='1600' height='900' viewBox='0 0 1600 900'><defs><clipPath id='plot'><rect x='60' y='268' width='{}' height='418'/></clipPath></defs>",grid_right+8.-60.),1600./width as f64);
        d.rect(0., 0., 1600., 900., BG, 0.);
        d.rect(58., 45., 4., 32., GREEN, 2.);
        d.text(77., 48., "CASH SESSION / REPLAY", 17., MUTED, true, "start");
        d.text(
            58.,
            91.,
            &m.symbol,
            if m.symbol.len() <= 4 { 65. } else { 50. },
            TEXT,
            false,
            "start",
        );
        d.text(
            240.,
            112.,
            r.session.day.format("%d %b %Y").to_string().to_uppercase(),
            27.,
            TEXT,
            true,
            "start",
        );
        d.text(
            242.,
            151.,
            format!("{}  /  {}", r.session.contract, m.title),
            16.,
            MUTED,
            false,
            "start",
        );
        let badge = if f.stamp == r.end {
            "CASH CLOSE"
        } else {
            "RECORDED SESSION"
        };
        let badge_left = 1409.5 - (badge.len() as f64 * 8.4 + 22.) / 2.;
        d.rect(1279., 48., 261., 38., PANEL, 19.);
        d.circle(badge_left + 4., 67., 4., GREEN);
        d.text(badge_left + 20., 61., badge, 14., TEXT, true, "start");
        d.text(
            1540.,
            113.,
            format!("{} — {}", r.clock(r.begin, false), r.clock(r.end, false)),
            23.,
            TEXT,
            true,
            "end",
        );
        let zone = utc(f.stamp).with_timezone(&m.zone).format("%Z").to_string();
        let city = if m.zone == chrono_tz::Europe::Berlin {
            "BERLIN"
        } else if m.zone == chrono_tz::Europe::London {
            "LONDON"
        } else {
            "NEW YORK"
        };
        d.text(
            1540.,
            149.,
            format!("{city} / {zone}"),
            14.,
            MUTED,
            true,
            "end",
        );
        d.line(60., 199., 1540., 199., "#202c39", 1., false);
        d.text(60., 226., "PRICE ACTION", 15., MUTED, true, "start");
        d.circle(x1 - 12., 239., 4., GREEN);
        d.text(x1 + 2., 227., "1 MIN", 15., TEXT, true, "start");
        let (x0, yt, yb) = (77., 292., 642.);
        let xx = |minutes: f64| x0 + (x1 - x0) * minutes / f.span;
        let yy = |price: f64| yb - (price - f.low) / (f.high - f.low) * (yb - yt);
        for n in 0..5 {
            let price = f.low + n as f64 * (f.high - f.low) / 4.;
            let y = yy(price);
            d.line(x0, y, grid_right, y, "#202c39", 1., false);
            d.text(
                grid_right + 13.,
                y - 7.,
                if f.mark.is_some() {
                    number(price, if price.fract().abs() < 1e-8 { 0 } else { 2 })
                } else {
                    "—".into()
                },
                14.,
                MUTED,
                true,
                "start",
            );
        }
        let gap = if f.span <= 45. {
            5
        } else if f.span <= 90. {
            10
        } else if f.span <= 210. {
            30
        } else {
            60
        };
        let mut minutes: Vec<_> = (0..=f.span as usize).step_by(gap).collect();
        if f.span == r.minute_count as f64 && f.span - *minutes.last().unwrap_or(&0) as f64 >= 15. {
            minutes.push(r.minute_count)
        };
        for minute in minutes {
            let x = xx(minute as f64);
            d.line(x, yt - 7., x, yb + 10., "#17222f", 1., false);
            d.text(
                x,
                676.,
                r.clock(r.begin + minute as i64 * 60_000_000, false),
                15.,
                MUTED,
                true,
                "middle",
            );
        }
        d.0.push_str("<g clip-path='url(#plot)'>");
        let volume_max = f.bars.iter().map(|b| b.volume).max().unwrap_or(1).max(1) as f64;
        let cw = ((x1 - x0) / f.span * 0.58).clamp(1.05, 11.);
        for (i, b) in f.bars.iter().enumerate() {
            let center = if i == f.bars.len() - 1 {
                (i as f64 + 0.5).min(f.elapsed)
            } else {
                i as f64 + 0.5
            };
            let x = xx(center);
            let color = if b.close >= b.open { GREEN } else { RED };
            d.line(x, yy(b.high), x, yy(b.low), color, 1., false);
            let top = yy(b.open).min(yy(b.close));
            let bottom = yy(b.open).max(yy(b.close));
            d.rect(x - cw / 2., top, cw, (bottom - top).max(1.), color, 0.);
            if visible.volume {
                let vh = 25. * b.volume as f64 / volume_max;
                d.rect(
                    x - cw / 2.,
                    651. - vh,
                    cw,
                    vh,
                    if b.close >= b.open {
                        "#293b35"
                    } else {
                        "#3c3033"
                    },
                    0.,
                );
            }
        }
        if visible.connections && visible.entries && visible.exits {
            for matched in &f.matches {
                d.line(
                    xx(((matched.entry - r.begin) as f64 / 60_000_000.).max(0.)),
                    yy(matched.entry_price),
                    xx((matched.exit - r.begin) as f64 / 60_000_000.),
                    yy(matched.exit_price),
                    if r.accounts.len() > 1 && visible.account_colors {
                        account_color(
                            r.accounts
                                .iter()
                                .position(|a| a.id == matched.account_id)
                                .unwrap_or(0),
                        )
                    } else if matched.gain >= 0. {
                        "#536b49"
                    } else {
                        "#744f48"
                    },
                    0.8,
                    true,
                );
            }
        }
        let multi = r.accounts.len() > 1;
        let mut label_positions = vec![];
        let key = format!(
            "{}-{}-{}-{}-{}-{}",
            r.session.key(),
            r.ticks.len(),
            r.fills.len(),
            visible.pnl,
            visible.entries,
            visible.exits
        );
        let mut layout = self.labels.borrow_mut();
        if layout.as_ref().is_none_or(|(k, _)| *k != key) {
            *layout = Some((key, crate::labels::Plan::new(r, visible)));
        }
        let label_plan = &layout.as_ref().unwrap().1;
        let visible_fills: Vec<_> = f
            .fills
            .iter()
            .filter(|fill| {
                if fill.is_entry {
                    visible.entries
                } else {
                    visible.exits
                }
            })
            .collect();
        let label_start = visible_fills.len().saturating_sub(8);
        let mut entry = 0;
        let mut shown = 0;
        for fill in &f.fills {
            if (fill.is_entry && !visible.entries) || (!fill.is_entry && !visible.exits) {
                continue;
            }
            let x = xx((fill.timestamp - r.begin) as f64 / 60_000_000.);
            let y = yy(fill.price);
            let ai = r
                .accounts
                .iter()
                .position(|a| a.id == fill.account_id)
                .unwrap_or(0);
            let color = if multi && visible.account_colors {
                account_color(ai)
            } else if !fill.is_entry {
                BLUE
            } else if fill.direction == 1 {
                GREEN
            } else {
                RED
            };
            if fill.is_entry {
                entry += 1;
                let sign = if fill.direction == 1 { -1. } else { 1. };
                d.polygon(
                    &[
                        (x, y + sign * 6.),
                        (x - 6., y - sign * 5.),
                        (x + 6., y - sign * 5.),
                    ],
                    color,
                );
            } else {
                d.polygon(&[(x, y - 6.), (x + 6., y), (x, y + 6.), (x - 6., y)], color);
            }
            if visible.labels && shown >= label_start {
                let Some((lx, ly)) =
                    label_plan.anchor(r, index, visible, fill, &mut label_positions)
                else {
                    shown += 1;
                    continue;
                };
                let (ex, ey) = (x.clamp(lx - 72., lx + 72.), y.clamp(ly, ly + 25.));
                let (vx, vy) = (ex - x, ey - y);
                let distance = vx.hypot(vy).max(1.);
                d.line(
                    x + vx / distance * 9.,
                    y + vy / distance * 9.,
                    ex,
                    ey,
                    "#526777",
                    0.8,
                    false,
                );
                d.rect(lx - 76., ly, 152., 25., "#1b2b38", 5.);
                let tag = if multi && visible.account_labels {
                    format!("A{} ", ai + 1)
                } else {
                    String::new()
                };
                let action = if fill.is_entry {
                    format!(
                        "{}{} +{}",
                        if fill.direction == 1 { "L" } else { "S" },
                        entry,
                        fill.quantity
                    )
                } else {
                    format!("EXIT {}", fill.quantity)
                };
                d.text(
                    lx,
                    ly + 3.,
                    format!("{tag}{action} · {}", r.clock(fill.timestamp, false)),
                    11.,
                    color,
                    true,
                    "middle",
                );
            }
            shown += 1;
        }
        if let Some(mark) = f.mark {
            let x = xx(f.elapsed);
            let y = yy(mark.p);
            d.line(x, yt - 9., x, yb + 11., "#50657b", 0.8, false);
            d.circle(x, y, 3.5, TEXT);
            d.line(x + 5., y, grid_right, y, "#526777", 0.8, true)
        }
        d.0.push_str("</g>");
        if visible.clock {
            let tx = xx(f.elapsed).clamp(x0 + 42., x1 - 42.);
            d.rect(tx - 43., 701., 86., 27., "#263341", 6.);
            d.text(tx, 704., r.clock(f.stamp, false), 14., TEXT, true, "middle");
        }
        d.text(
            60.,
            733.,
            f.mark
                .map(|m| format!("LAST  {}", number(m.p, 2)))
                .unwrap_or_else(|| "AWAITING OPENING TICK".into()),
            14.,
            TEXT,
            true,
            "start",
        );
        if !visible.pnl && visible.clock {
            d.text(
                1540.,
                733.,
                format!("REPLAY {}", r.clock(f.stamp, true)),
                12.,
                MUTED,
                true,
                "end",
            );
        }
        if visible.pnl {
            let points = |v: f64| {
                format!(
                    "{}{} pts",
                    if v > 0. {
                        "+"
                    } else if v < 0. {
                        "-"
                    } else {
                        ""
                    },
                    number(v.abs() / m.pv, 2)
                )
            };
            let row_value = |v: f64, fees: bool| {
                let money_value = if fees {
                    format!("{currency}{}", number(v, 2))
                } else {
                    money(v)
                };
                let point_value = if fees {
                    format!("{} pts", number(v / m.pv, 2))
                } else {
                    points(v)
                };
                match visible.pnl_units {
                    PnlUnits::Money => money_value,
                    PnlUnits::Points => point_value,
                    PnlUnits::Both => format!("{money_value} / {}p", number(v / m.pv, 2)),
                }
            };
            if multi {
                d.rect(1230., 226., 310., 519., PANEL, 18.);
                d.text(
                    1255.,
                    248.,
                    if visible.combined_pnl {
                        "COMBINED P&L"
                    } else {
                        "ACCOUNT P&L"
                    },
                    15.,
                    MUTED,
                    true,
                    "start",
                );
                if visible.combined_pnl {
                    d.text(
                        1255.,
                        280.,
                        if visible.pnl_units == PnlUnits::Points {
                            points(f.state.total)
                        } else {
                            money(f.state.total)
                        },
                        32.,
                        if f.state.total >= 0. { GREEN } else { RED },
                        true,
                        "start",
                    );
                    if visible.pnl_units == PnlUnits::Both {
                        d.text(1255., 320., points(f.state.total), 16., TEXT, true, "start");
                    }
                    let kinds: std::collections::BTreeSet<_> =
                        r.accounts.iter().map(|a| a.kind.label()).collect();
                    d.text(
                        1255.,
                        345.,
                        format!(
                            "{} / net recorded fees",
                            kinds.into_iter().collect::<Vec<_>>().join(" + ")
                        ),
                        11.,
                        MUTED,
                        false,
                        "start",
                    );
                }
                let top = if visible.combined_pnl { 376. } else { 286. };
                let bottom = if visible.clock { 645. } else { 718. };
                let gap = ((bottom - top) / r.accounts.len() as f64).min(59.);
                for (ai, account) in r.accounts.iter().enumerate() {
                    let state = account.states[index];
                    let y = top + ai as f64 * gap;
                    let color = if visible.account_colors {
                        account_color(ai)
                    } else {
                        TEXT
                    };
                    let name = if account.name.is_empty() {
                        format!("Account {}", account.id)
                    } else {
                        account.name.clone()
                    };
                    let kind = if account.kind.label() == "UNCLASSIFIED" {
                        "UNCLASSIFIED"
                    } else {
                        account.kind.label()
                    };
                    d.circle(1259., y + 7., 3., color);
                    d.text(
                        1270.,
                        y,
                        short(&format!("A{} {kind} · {name}", ai + 1), 28),
                        12.,
                        color,
                        false,
                        "start",
                    );
                    d.text(
                        1255.,
                        y + 18.,
                        row_value(state.total, false),
                        if visible.pnl_units == PnlUnits::Both {
                            11.
                        } else {
                            13.
                        },
                        TEXT,
                        true,
                        "start",
                    );
                    d.text(
                        1515.,
                        y + 18.,
                        if state.position == 0 {
                            "FLAT".into()
                        } else {
                            format!("{:+}", state.position)
                        },
                        11.,
                        MUTED,
                        true,
                        "end",
                    );
                }
                if visible.clock {
                    d.line(1255., 664., 1515., 664., "#202c39", 1., false);
                    d.text(1255., 675., "REPLAY CLOCK", 11., MUTED, true, "start");
                    d.text(
                        1255.,
                        695.,
                        r.clock(f.stamp, true),
                        25.,
                        TEXT,
                        true,
                        "start",
                    );
                    d.text(1515., 708., &zone, 12., MUTED, true, "end");
                }
            } else {
                d.rect(
                    1230.,
                    226.,
                    310.,
                    if visible.clock { 519. } else { 416. },
                    PANEL,
                    18.,
                );
                d.text(1255., 252., "SESSION P&L", 15., MUTED, true, "start");
                if let Some(account) = r.accounts.first() {
                    d.text(
                        1255.,
                        407.,
                        short(&format!("{} · {}", account.kind.label(), account.name), 34),
                        10.,
                        MUTED,
                        false,
                        "start",
                    );
                }
                d.text(
                    1254.,
                    290.,
                    if r.overlay {
                        if visible.pnl_units == PnlUnits::Points {
                            points(f.state.total)
                        } else {
                            money(f.state.total)
                        }
                    } else {
                        "—".into()
                    },
                    37.,
                    if f.state.total >= 0. { GREEN } else { RED },
                    true,
                    "start",
                );
                if r.overlay && visible.pnl_units == PnlUnits::Both {
                    d.text(
                        1255.,
                        334.,
                        points(f.state.total),
                        18.,
                        if f.state.total >= 0. { GREEN } else { RED },
                        true,
                        "start",
                    );
                }
                d.text(
                    1255.,
                    352.,
                    if r.overlay {
                        "Realized + open change"
                    } else {
                        "Price action only"
                    },
                    17.,
                    TEXT,
                    false,
                    "start",
                );
                d.text(
                    1255.,
                    383.,
                    if r.overlay {
                        if visible.pnl_units == PnlUnits::Points {
                            "Position-size weighted points".into()
                        } else if visible.pnl_units == PnlUnits::Both {
                            format!("{} + points / recorded fees", m.currency)
                        } else {
                            format!("{} / recorded fees", m.currency)
                        }
                    } else {
                        "Select an account to include fills".into()
                    },
                    14.,
                    MUTED,
                    false,
                    "start",
                );
                d.line(1255., 422., 1515., 422., "#202c39", 1., false);
                let position = f.state.position;
                let position_text = if position > 0 {
                    format!("LONG {position}")
                } else if position < 0 {
                    format!("SHORT {}", -position)
                } else {
                    "FLAT".into()
                };
                for (y, label, value) in [
                    (445., "Realized", row_value(f.state.realized, false)),
                    (482., "Open change", row_value(f.state.unrealized, false)),
                    (519., "Fees", row_value(f.state.fees, true)),
                    (556., "Position", position_text),
                ] {
                    d.text(1255., y, label, 15., MUTED, false, "start");
                    d.text(
                        1515.,
                        y,
                        if r.overlay { value } else { "—".into() },
                        if visible.pnl_units == PnlUnits::Both && label != "Position" {
                            12.
                        } else {
                            16.
                        },
                        TEXT,
                        true,
                        "end",
                    );
                }
                if let Some(fill) = f.fills.iter().rev().find(|f| {
                    if f.is_entry {
                        visible.entries
                    } else {
                        visible.exits
                    }
                }) {
                    d.text(
                        1255.,
                        606.,
                        format!(
                            "{} {}  @ {}",
                            if fill.is_entry { "ENTRY" } else { "EXIT" },
                            fill.quantity,
                            number(fill.price, 2)
                        ),
                        13.,
                        if fill.is_entry { GREEN } else { BLUE },
                        true,
                        "start",
                    )
                } else {
                    d.text(
                        1255.,
                        606.,
                        if r.overlay {
                            if !visible.entries && !visible.exits {
                                "TRADE MARKERS HIDDEN"
                            } else {
                                "NO VISIBLE FILLS IN SESSION"
                            }
                        } else {
                            "TRADE OVERLAY OFF"
                        },
                        12.,
                        MUTED,
                        true,
                        "start",
                    )
                };
                if visible.clock {
                    d.line(1255., 637., 1515., 637., "#202c39", 1., false);
                    d.text(1255., 653., "REPLAY CLOCK", 13., MUTED, true, "start");
                    d.text(
                        1255.,
                        678.,
                        r.clock(f.stamp, true),
                        28.,
                        TEXT,
                        true,
                        "start",
                    );
                    d.text(1515., 691., &zone, 14., MUTED, true, "end");
                }
            }
        }
        if visible.timeline {
            d.line(60., 777., 1540., 777., "#202c39", 1., false);
            d.text(60., 797., "CASH OPEN", 12., MUTED, true, "start");
            d.text(1540., 797., "CASH CLOSE", 12., MUTED, true, "end");
            let px = 60. + 1480. * f.progress;
            d.line(60., 842., 1540., 842., "#263340", 3., false);
            d.line(60., 842., px, 842., GREEN, 3., false);
            let mut ticks = vec![0];
            ticks.extend((90..r.minute_count).step_by(60));
            ticks.push(r.minute_count);
            for minute in ticks {
                let x = 60. + 1480. * minute as f64 / r.minute_count as f64;
                d.line(x, 838., x, 846., MUTED, 1., false);
                d.text(
                    x,
                    859.,
                    r.clock(r.begin + minute as i64 * 60_000_000, false),
                    12.,
                    MUTED,
                    true,
                    "middle",
                );
            }
            d.circle(px, 842., 6., GREEN);
            if visible.clock {
                d.text(
                    px.clamp(84., 1516.),
                    811.,
                    r.clock(f.stamp, false),
                    14.,
                    GREEN,
                    true,
                    "middle",
                );
            }
        }
        d.0.push_str("</svg>");
        d.0
    }
}
