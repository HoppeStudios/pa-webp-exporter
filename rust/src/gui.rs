use crate::{
    data, export,
    model::*,
    processor,
    render::Raster,
    replay, rollover,
    settings::{RuntimeLock, Settings},
};
use anyhow::Result;
use chrono::{Datelike, Months, NaiveDate};
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
const GREEN: Color32 = Color32::from_rgb(169, 232, 108);
const BG: Color32 = Color32::from_rgb(11, 16, 24);
const PANEL: Color32 = Color32::from_rgb(17, 26, 37);
fn toggle(ui: &mut egui::Ui, value: &mut bool, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        text.into(),
        egui::FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    let (rect, mut response) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 42., 24.), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, text)
    });
    let pill = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 15., rect.center().y),
        egui::vec2(30., 16.),
    );
    let accent = if ui.is_enabled() {
        GREEN
    } else {
        Color32::from_rgb(78, 98, 78)
    };
    ui.painter().rect(
        pill,
        8.,
        if *value {
            Color32::from_rgb(49, 77, 43)
        } else {
            Color32::from_rgb(20, 33, 45)
        },
        egui::Stroke::new(
            if response.hovered() { 1.5_f32 } else { 1_f32 },
            if *value || response.hovered() {
                accent
            } else {
                Color32::from_rgb(65, 84, 101)
            },
        ),
    );
    ui.painter().circle_filled(
        egui::pos2(
            if *value {
                pill.right() - 8.
            } else {
                pill.left() + 8.
            },
            pill.center().y,
        ),
        5.,
        if *value {
            accent
        } else {
            Color32::from_rgb(116, 134, 148)
        },
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 39., rect.center().y - galley.size().y / 2.),
        galley,
        ui.visuals().text_color(),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
enum Event {
    Progress(String, f32),
    Preview(Arc<replay::Replay>, Vec<u8>, u32, u32, Raster),
    Saved(Value),
    Processed(Value),
    Error(String),
    Idle,
}
trait Emit {
    fn send_event(&self, event: Event) -> Result<()>;
}
impl Emit for mpsc::Sender<Event> {
    fn send_event(&self, event: Event) -> Result<()> {
        self.send(event)
            .map_err(|_| anyhow::anyhow!("Exporter window closed"))
    }
}
pub struct App {
    root: PathBuf,
    prefs: Settings,
    _lock: RuntimeLock,
    sessions: Vec<Session>,
    selected: usize,
    instrument: String,
    instruments: std::collections::BTreeSet<String>,
    available_instruments: Vec<String>,
    instrument_search: String,
    batch_sessions: Vec<Session>,
    account: String,
    accounts: Vec<data::Account>,
    open: String,
    close: String,
    status: String,
    detail: String,
    progress: f32,
    busy: bool,
    closing: bool,
    cancel: Arc<AtomicBool>,
    sender: mpsc::Sender<Event>,
    receiver: mpsc::Receiver<Event>,
    texture: Option<egui::TextureHandle>,
    preview: Option<Arc<replay::Replay>>,
    requested_day: Option<String>,
    preview_on_open: bool,
    selected_day: NaiveDate,
    calendar_month: NaiveDate,
    initialized: bool,
    processor_open: bool,
    process_all: bool,
    process_cash_only: bool,
    playing: bool,
    play_seconds: f64,
    play_started: Option<Instant>,
    preview_index: usize,
    painter: Raster,
    settings_open: bool,
    resource_preset: usize,
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        root: PathBuf,
        lock: RuntimeLock,
        day: Option<String>,
        symbol: Option<String>,
        preview_on_open: bool,
    ) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = PANEL;
        style.visuals.selection.bg_fill = Color32::from_rgb(74, 108, 49);
        style.spacing.item_spacing = egui::vec2(9., 10.);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 42, 57);
        style.spacing.button_padding = egui::vec2(11., 6.);
        style.spacing.interact_size.y = 28.;
        style.visuals.selection.bg_fill = Color32::from_rgb(49, 77, 43);
        style.visuals.selection.stroke = egui::Stroke::new(1.2_f32, GREEN);
        for (widget, fill, border) in [
            (
                &mut style.visuals.widgets.inactive,
                Color32::from_rgb(24, 38, 51),
                Color32::from_rgb(61, 86, 103),
            ),
            (
                &mut style.visuals.widgets.hovered,
                Color32::from_rgb(39, 62, 54),
                GREEN,
            ),
            (
                &mut style.visuals.widgets.active,
                Color32::from_rgb(53, 83, 48),
                GREEN,
            ),
            (
                &mut style.visuals.widgets.open,
                Color32::from_rgb(33, 54, 49),
                GREEN,
            ),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = egui::Stroke::new(1_f32, border);
            widget.fg_stroke = egui::Stroke::new(1.4_f32, Color32::from_rgb(231, 241, 239));
            widget.rounding = egui::Rounding::same(7.);
            widget.expansion = 0.;
        }
        cc.egui_ctx.set_style(style);
        let prefs = Settings::load(&root);
        let day = day.or_else(|| (!prefs.last_date.is_empty()).then(|| prefs.last_date.clone()));
        let selected_day = day
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        let instrument = symbol.unwrap_or_else(|| prefs.instrument.clone());
        let resource_preset = prefs.resources.preset();
        let instruments = if prefs.instruments.is_empty() {
            [instrument.clone()].into()
        } else {
            prefs.instruments.iter().cloned().collect()
        };
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            root,
            prefs,
            _lock: lock,
            sessions: vec![],
            selected: 0,
            instrument,
            instruments,
            available_instruments: vec![],
            instrument_search: String::new(),
            batch_sessions: vec![],
            account: "auto".into(),
            accounts: vec![],
            open: "09:30".into(),
            close: "16:00".into(),
            status: "Choose a recorded session.".into(),
            detail: "Cash session / local recorded data".into(),
            progress: 0.,
            busy: false,
            closing: false,
            cancel: Arc::new(AtomicBool::new(false)),
            sender,
            receiver,
            texture: None,
            preview: None,
            requested_day: day,
            preview_on_open,
            selected_day,
            calendar_month: selected_day.with_day(1).unwrap(),
            initialized: false,
            processor_open: false,
            process_all: false,
            process_cash_only: false,
            playing: false,
            play_seconds: 0.,
            play_started: None,
            preview_index: 0,
            painter: Raster::cpu(),
            settings_open: false,
            resource_preset,
        };
        app.scan();
        app
    }
    fn scan(&mut self) {
        self.available_instruments = data::instruments(&self.prefs.native_root).unwrap_or_default();
        self.batch_sessions.clear();
        if self.instruments.is_empty() {
            self.sessions.clear();
            self.selected = usize::MAX;
            self.selection_changed();
            self.status = "Choose one or more downloaded instruments.".into();
            return;
        }
        for symbol in &self.instruments {
            if let Ok(sessions) = data::discover(&self.prefs.native_root, symbol) {
                self.batch_sessions.extend(sessions);
            }
        }
        match data::discover(&self.prefs.native_root, &self.instrument) {
            Ok(sessions) => {
                self.sessions = sessions;
                if !self.initialized && self.requested_day.is_none() {
                    if let Some(latest) = self.sessions.first() {
                        self.selected_day = latest.day;
                    }
                }
                self.requested_day = None;
                self.selected =
                    rollover::select(&self.sessions, self.selected_day).unwrap_or(usize::MAX);
                if !self.initialized {
                    self.calendar_month = self.selected_day.with_day(1).unwrap();
                }
                self.initialized = true;
                if let Ok(m) = market(&self.instrument) {
                    self.open = m.open.into();
                    self.close = m.close.into()
                };
                self.selection_changed();
            }
            Err(error) => {
                self.sessions.clear();
                self.selected = usize::MAX;
                self.selection_changed();
                self.status = format!("{error:#}")
            }
        }
    }
    fn selection_changed(&mut self) {
        self.playing = false;
        self.play_started = None;
        self.texture = None;
        self.preview = None;
        self.account = "auto".into();
        if let Some(session) = self.sessions.get(self.selected) {
            self.status = format!("{} · {}", session.key(), session.source);
            let options = self.options();
            match data::accounts(&self.prefs.native_root, session, &options) {
                Ok(accounts) => {
                    self.accounts = accounts;
                    if self.accounts.is_empty() {
                        self.account = "none".into()
                    } else if self.accounts.len() > 1 {
                        self.account = "all".into()
                    }
                }
                Err(_) => {
                    self.accounts.clear();
                    self.account = "none".into()
                }
            }
        } else {
            self.accounts.clear();
            self.status = format!(
                "No recorded {} data for {}.",
                self.instrument, self.selected_day
            )
        }
    }
    fn options(&self) -> Options {
        Options {
            resources: self.prefs.resources.clone(),
            account_types: self.prefs.account_types.clone(),
            duration: self.prefs.duration,
            width: self.prefs.width,
            open: self.open.clone(),
            close: self.close.clone(),
            source_timezone: self.prefs.source_timezone.clone(),
            account: self.account.clone(),
            display: self.prefs.display.clone(),
        }
    }
    fn account_picker(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.account == "none", "Price only")
                .clicked()
            {
                self.account = "none".into();
            }
            if ui
                .selectable_label(self.account == "all", "All accounts")
                .clicked()
            {
                self.account = "all".into();
            }
        });
        let mut selected: std::collections::BTreeSet<i64> = match self.account.as_str() {
            "all" | "auto" => self.accounts.iter().map(|a| a.id).collect(),
            "none" => Default::default(),
            s => s.split(',').filter_map(|s| s.parse().ok()).collect(),
        };
        let mut changed = false;
        let mut type_changed = false;
        ui.collapsing(
            format!("{} account(s) selected / account types", selected.len()),
            |ui| {
                for account in &self.accounts {
                    ui.push_id(account.id, |ui| {
                        let mut included = selected.contains(&account.id);
                        if toggle(ui, &mut included, &account.name).changed() {
                            if included && selected.len() < 8 {
                                selected.insert(account.id);
                            } else {
                                selected.remove(&account.id);
                            }
                            changed = true;
                        }
                        ui.horizontal(|ui| {
                            ui.small(format!("#{}", account.id));
                            let manual = self.prefs.account_types.get(&account.id);
                            let mut choice = match manual {
                                None => 0,
                                Some(AccountKind::Sim) => 1,
                                Some(AccountKind::Live) => 2,
                                Some(AccountKind::Unknown) => 3,
                            };
                            let before = choice;
                            egui::ComboBox::from_id_salt("kind")
                                .width(173.)
                                .selected_text(if choice == 0 {
                                    format!("Auto: {}", account.kind.label())
                                } else {
                                    ["", "SIM (manual)", "LIVE (manual)", "Unclassified"][choice]
                                        .into()
                                })
                                .show_ui(ui, |ui| {
                                    for (i, label) in [
                                        "Automatic",
                                        "SIM (manual)",
                                        "LIVE (manual)",
                                        "Unclassified",
                                    ]
                                    .iter()
                                    .enumerate()
                                    {
                                        ui.selectable_value(&mut choice, i, *label);
                                    }
                                });
                            if choice != before {
                                if choice == 0 {
                                    self.prefs.account_types.remove(&account.id);
                                } else {
                                    self.prefs.account_types.insert(
                                        account.id,
                                        [
                                            AccountKind::Unknown,
                                            AccountKind::Sim,
                                            AccountKind::Live,
                                            AccountKind::Unknown,
                                        ][choice],
                                    );
                                }
                                type_changed = true;
                            }
                        });
                    });
                }
                ui.small(
                    "Up to 8 accounts. Unknown types stay unclassified; manual choices are saved.",
                );
            },
        );
        if changed {
            self.account = if selected.is_empty() {
                "none".into()
            } else {
                selected
                    .iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
        }
        if type_changed {
            if let Some(session) = self.sessions.get(self.selected) {
                if let Ok(accounts) =
                    data::accounts(&self.prefs.native_root, session, &self.options())
                {
                    self.accounts = accounts;
                }
            }
            self.preview = None;
            self.texture = None;
            self.save();
        }
    }
    fn instrument_picker(&mut self, ui: &mut egui::Ui) {
        let before = self.instruments.clone();
        let active_before = self.instrument.clone();
        let popup = ui.make_persistent_id("downloaded-instruments");
        let mut anchor = None;
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.instrument_search)
                    .desired_width(225.)
                    .hint_text("Search or type MNQ, NQ…"),
            );
            if response.gained_focus() || response.changed() {
                ui.memory_mut(|m| m.open_popup(popup));
            }
            if ui.button("⌄").clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup));
            }
            anchor = Some(response);
        });
        let query = self.instrument_search.to_ascii_uppercase();
        if query.contains([',', ';', ' ']) {
            let parsed: std::collections::BTreeSet<_> = query
                .split([',', ';', ' '])
                .filter(|t| !t.is_empty())
                .filter(|t| self.available_instruments.iter().any(|s| s == *t))
                .map(str::to_owned)
                .collect();
            if !parsed.is_empty() {
                self.instruments = parsed;
            }
        }
        let last = query.rsplit([',', ';']).next().unwrap_or("").trim();
        egui::popup_below_widget(
            ui,
            popup,
            anchor.as_ref().unwrap(),
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(260.);
                ui.small("Downloaded instruments · choose several");
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        for symbol in self
                            .available_instruments
                            .iter()
                            .filter(|s| last.is_empty() || s.contains(last))
                        {
                            let mut included = self.instruments.contains(symbol);
                            if toggle(ui, &mut included, symbol).changed() {
                                if included {
                                    self.instruments.insert(symbol.clone());
                                    self.instrument = symbol.clone();
                                } else {
                                    self.instruments.remove(symbol);
                                }
                            }
                        }
                        if self.available_instruments.is_empty() {
                            ui.label("No downloaded instrument folders found.");
                        }
                    });
            },
        );
        ui.horizontal_wrapped(|ui| {
            for symbol in self.instruments.clone() {
                if ui
                    .small_button(format!("{symbol} ×"))
                    .on_hover_text("Remove from batch")
                    .clicked()
                {
                    self.instruments.remove(&symbol);
                }
            }
        });
        if self.instruments.len() > 1 {
            egui::ComboBox::from_id_salt("preview-instrument")
                .selected_text(format!("Preview: {}", self.instrument))
                .width(260.)
                .show_ui(ui, |ui| {
                    for symbol in &self.instruments {
                        ui.selectable_value(&mut self.instrument, symbol.clone(), symbol);
                    }
                });
            ui.small("Export saves a separate WebP per instrument.");
        }
        if !self.instruments.contains(&self.instrument) {
            if let Some(symbol) = self.instruments.first() {
                self.instrument = symbol.clone();
            }
        }
        if before != self.instruments
            || active_before != self.instrument
            || self.sessions.first().is_some_and(|s| {
                s.contract.split_whitespace().next() != Some(self.instrument.as_str())
            })
        {
            self.scan();
            self.save();
        }
    }
    fn choose_day(&mut self, day: NaiveDate) {
        self.selected_day = day;
        self.selected = rollover::select(&self.sessions, day).unwrap_or(usize::MAX);
        self.selection_changed();
    }
    fn calendar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.small_button("‹").clicked() {
                if let Some(month) = self.calendar_month.checked_sub_months(Months::new(1)) {
                    self.calendar_month = month
                }
            };
            ui.label(RichText::new(self.calendar_month.format("%B %Y").to_string()).strong());
            if ui.small_button("›").clicked() {
                if let Some(month) = self.calendar_month.checked_add_months(Months::new(1)) {
                    self.calendar_month = month
                }
            };
        });
        let days: std::collections::BTreeSet<_> =
            self.batch_sessions.iter().map(|s| s.day).collect();
        let start = self.calendar_month.weekday().num_days_from_monday() as i64;
        let mut selected = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
            egui::Grid::new("session-calendar")
                .num_columns(7)
                .spacing([4., 4.])
                .show(ui, |ui| {
                    for name in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                        ui.add_sized([32., 20.], egui::Label::new(RichText::new(name).small()));
                    }
                    ui.end_row();
                    for cell in 0..42 {
                        let date = self.calendar_month + chrono::Duration::days(cell - start);
                        if date.month() != self.calendar_month.month() {
                            ui.add_sized([32., 26.], egui::Label::new(""));
                        } else {
                            let recorded = days.contains(&date);
                            let is_selected = date == self.selected_day;
                            let button = egui::Button::new(
                                RichText::new(date.day().to_string()).color(if is_selected {
                                    BG
                                } else if recorded {
                                    GREEN
                                } else {
                                    Color32::DARK_GRAY
                                }),
                            )
                            .min_size(egui::vec2(32., 26.))
                            .fill(if is_selected {
                                GREEN
                            } else {
                                PANEL
                            });
                            if ui
                                .add_enabled(recorded, button)
                                .on_hover_text(if recorded {
                                    format!("Recorded data · {date}")
                                } else {
                                    format!("No recorded data · {date}")
                                })
                                .clicked()
                            {
                                selected = Some(date)
                            }
                        };
                        if cell % 7 == 6 {
                            ui.end_row()
                        }
                    }
                });
        });
        if let Some(day) = selected {
            self.choose_day(day)
        }
        ui.small(format!("Selected: {}", self.selected_day));
        if let Some(session) = self.sessions.get(self.selected) {
            ui.small(format!("Auto contract: {}", session.contract))
                .on_hover_text(rollover::POLICY);
        } else {
            ui.colored_label(
                Color32::from_rgb(236, 134, 125),
                "No recorded data on this date",
            );
        }
    }
    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("session-settings")
            .exact_width(330.)
            .resizable(false)
            .frame(egui::Frame::none().fill(PANEL).inner_margin(16.))
            .show(ctx, |ui| {
                let form_height = (ui.available_height() - 145.).max(100.);
                ui.add_enabled_ui(!self.busy, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("session-scroll")
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                        )
                        .max_height(form_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label("NinjaTrader data");
                            let mut path = self.prefs.native_root.to_string_lossy().to_string();
                            ui.horizontal(|ui| {
                                if ui
                                    .add(egui::TextEdit::singleline(&mut path).desired_width(225.))
                                    .lost_focus()
                                    && path != self.prefs.native_root.to_string_lossy()
                                {
                                    self.prefs.native_root = PathBuf::from(&path);
                                    self.scan()
                                };
                                if ui.button("…").clicked() {
                                    if let Some(folder) = rfd::FileDialog::new()
                                        .set_directory(&self.prefs.native_root)
                                        .pick_folder()
                                    {
                                        self.prefs.native_root = folder;
                                        self.scan()
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Instrument");
                                if ui.small_button("Refresh").clicked() {
                                    self.scan()
                                }
                            });
                            self.instrument_picker(ui);
                            ui.separator();
                            self.calendar(ui);
                            ui.separator();
                            ui.label("Trade overlay");
                            self.account_picker(ui);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label("Cash open");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.open)
                                            .desired_width(120.),
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.label("Cash close");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.close)
                                            .desired_width(120.),
                                    );
                                });
                            });
                            if let Ok(m) = market(&self.instrument) {
                                ui.small(m.zone.name());
                            }
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label("Length");
                                    ui.add(
                                        egui::DragValue::new(&mut self.prefs.duration)
                                            .range(5..=600)
                                            .suffix(" sec"),
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.label("Width");
                                    egui::ComboBox::from_id_salt("width")
                                        .selected_text(self.prefs.width.to_string())
                                        .width(115.)
                                        .show_ui(ui, |ui| {
                                            for width in [960, 1120, 1280, 1600] {
                                                ui.selectable_value(
                                                    &mut self.prefs.width,
                                                    width,
                                                    width.to_string(),
                                                );
                                            }
                                        });
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label("P&L:");
                                ui.selectable_value(
                                    &mut self.prefs.display.pnl_units,
                                    PnlUnits::Money,
                                    "Money",
                                );
                                ui.selectable_value(
                                    &mut self.prefs.display.pnl_units,
                                    PnlUnits::Points,
                                    "Points",
                                );
                                ui.selectable_value(
                                    &mut self.prefs.display.pnl_units,
                                    PnlUnits::Both,
                                    "Both",
                                );
                            })
                            .response
                            .on_hover_text("Points include position size and recorded fees.");
                            ui.label(RichText::new("Show in replay").strong());
                            ui.horizontal(|ui| {
                                toggle(ui, &mut self.prefs.display.entries, "Entries");
                                toggle(ui, &mut self.prefs.display.exits, "Exits");
                            });
                            ui.horizontal(|ui| {
                                toggle(ui, &mut self.prefs.display.pnl, "P&L");
                                toggle(ui, &mut self.prefs.display.volume, "Volume");
                            });
                            ui.horizontal(|ui| {
                                toggle(ui, &mut self.prefs.display.clock, "Clock");
                                toggle(ui, &mut self.prefs.display.timeline, "Timeline");
                            });
                            ui.collapsing("More display options", |ui| {
                                toggle(
                                    ui,
                                    &mut self.prefs.display.combined_pnl,
                                    "Combined account P&L",
                                );
                                toggle(
                                    ui,
                                    &mut self.prefs.display.account_colors,
                                    "Account colors",
                                );
                                toggle(
                                    ui,
                                    &mut self.prefs.display.account_labels,
                                    "Account tags on fills",
                                );
                                toggle(ui, &mut self.prefs.display.labels, "Trade labels");
                                toggle(
                                    ui,
                                    &mut self.prefs.display.connections,
                                    "Entry / exit connections",
                                );
                            });
                            ui.collapsing("Output folder", |ui| {
                                ui.small(self.prefs.output_directory.to_string_lossy());
                                if ui.button("Choose export folder…").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_directory(&self.prefs.output_directory)
                                        .pick_folder()
                                    {
                                        self.prefs.output_directory = path;
                                        self.save()
                                    }
                                }
                            });
                            ui.collapsing("Historical source timezone", |ui| {
                                ui.text_edit_singleline(&mut self.prefs.source_timezone);
                            });
                            ui.add_space(8.);
                        });
                });
                ui.add_space(8.);
                ui.small("WebP under 10 MB · saves to your output folder");
                let ready = !self.busy
                    && self.sessions.get(self.selected).is_some()
                    && self.prefs.resources.cpu_percent > 0;
                let export_ready = !self.busy
                    && self.prefs.resources.cpu_percent > 0
                    && self
                        .batch_sessions
                        .iter()
                        .any(|s| s.day == self.selected_day);
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new("Preview layout")
                            .min_size(egui::vec2(ui.available_width(), 33.)),
                    )
                    .clicked()
                {
                    self.start(None)
                };
                if ui
                    .add_enabled(
                        export_ready,
                        egui::Button::new(RichText::new("▶  Export WebP").color(BG).strong())
                            .fill(GREEN)
                            .min_size(egui::vec2(ui.available_width(), 39.))
                            .stroke(egui::Stroke::new(1_f32, Color32::from_rgb(201, 255, 158))),
                    )
                    .on_hover_text(self.prefs.output_directory.to_string_lossy())
                    .clicked()
                {
                    self.export()
                };
            });
    }
    fn start_processor(&mut self) {
        if self.busy {
            return;
        };
        let sessions: Vec<Session> = if self.process_all {
            self.instruments
                .iter()
                .flat_map(|symbol| {
                    let sessions: Vec<_> = self
                        .batch_sessions
                        .iter()
                        .filter(|s| s.contract.split_whitespace().next() == Some(symbol.as_str()))
                        .cloned()
                        .collect();
                    rollover::daily(&sessions)
                })
                .collect()
        } else {
            self.instruments
                .iter()
                .filter_map(|symbol| {
                    let sessions: Vec<_> = self
                        .batch_sessions
                        .iter()
                        .filter(|s| s.contract.split_whitespace().next() == Some(symbol.as_str()))
                        .cloned()
                        .collect();
                    rollover::select(&sessions, self.selected_day).map(|i| sessions[i].clone())
                })
                .collect()
        };
        if sessions.is_empty() {
            return;
        };
        let root = self.prefs.native_root.clone();
        let output = self.prefs.processed_directory.clone();
        let options = self.options();
        let cash = self.process_cash_only;
        self.busy = true;
        self.progress = 0.;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let sender = self.sender.clone();
        self.status = "Converting recorded NT8 trades to CSV…".into();
        std::thread::spawn(move || {
            let work = || -> Result<()> {
                let mut results = vec![];
                let mut errors = vec![];
                let total = sessions.len();
                for (i, session) in sessions.iter().enumerate() {
                    data::check(&cancel)?;
                    let progress = |s, p| {
                        let _ =
                            sender.send_event(Event::Progress(s, (i as f32 + p) / total as f32));
                    };
                    match processor::convert(
                        &root, session, &options, &output, cash, &cancel, &progress,
                    ) {
                        Ok(result) => results.push(result),
                        Err(error) => {
                            data::check(&cancel)?;
                            errors.push(serde_json::json!({"session":session.key(),"error":format!("{error:#}")}));
                        }
                    }
                }
                let summary = serde_json::json!({"completed":results.len(),"failed":errors.len(),"results":results,"errors":errors});
                let report = processor::unique_file(
                    &output,
                    &format!("processing-{}", chrono::Utc::now().format("%Y%m%dT%H%M%SZ")),
                    "json",
                );
                crate::settings::atomic_json(&report, &summary)?;
                sender.send_event(Event::Processed(summary))?;
                Ok(())
            };
            if let Err(error) = work() {
                let _ = sender.send_event(Event::Error(format!("{error:#}")));
            }
            let _ = sender.send_event(Event::Idle);
        });
    }
    fn processor_dialog(&mut self, ctx: &egui::Context) {
        if !self.processor_open {
            return;
        };
        let mut open = self.processor_open;
        let mut run = false;
        egui::Window::new("NT8 data processor")
            .open(&mut open)
            .resizable(false)
            .default_width(510.)
            .show(ctx, |ui| {
                ui.label("Convert recorded Last trades into standard CSV data.");
                ui.small(
                    "Ticks + one-minute OHLCV bars · UTC timestamps · original files stay intact",
                );
                ui.separator();
                ui.label(format!(
                    "Instruments: {}",
                    self.instruments
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                ui.label(format!("Selected date: {}", self.selected_day));
                ui.add_enabled_ui(!self.busy, |ui| {
                    toggle(
                        ui,
                        &mut self.process_all,
                        "All recorded dates for selected instruments",
                    );
                    toggle(
                        ui,
                        &mut self.process_cash_only,
                        "Only the selected cash hours",
                    );
                    ui.small(if self.process_cash_only {
                        format!("{} – {} · instrument timezone", self.open, self.close)
                    } else {
                        "Includes all ticks in each recorded source day".into()
                    });
                    ui.label("Output folder");
                    let mut path = self.prefs.processed_directory.to_string_lossy().to_string();
                    if ui.text_edit_singleline(&mut path).changed() {
                        self.prefs.processed_directory = PathBuf::from(path)
                    };
                    if ui.button("Choose folder…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_directory(&self.prefs.processed_directory)
                            .pick_folder()
                        {
                            self.prefs.processed_directory = path
                        }
                    };
                    let available = if self.process_all {
                        !self.sessions.is_empty()
                    } else {
                        self.sessions.get(self.selected).is_some()
                    };
                    if ui
                        .add_enabled(
                            available,
                            egui::Button::new(RichText::new("Convert to CSV").color(BG))
                                .fill(GREEN),
                        )
                        .clicked()
                    {
                        run = true
                    }
                });
                if self.busy {
                    ui.label(
                        "Processing in the background. Use Cancel in the main window to stop.",
                    );
                }
            });
        self.processor_open = open;
        if run {
            self.start_processor()
        }
    }
    fn start(&mut self, output: Option<(PathBuf, bool)>) {
        if self.busy {
            return;
        };
        if self.prefs.resources.cpu_percent == 0 {
            self.status = "CPU budget is 0%. Increase it in Settings to preview or export.".into();
            return;
        }
        let Some(session) = self.sessions.get(self.selected).cloned() else {
            return;
        };
        let options = self.options();
        if let Err(error) = options.validate() {
            self.status = error.to_string();
            return;
        };
        self.busy = true;
        self.progress = 0.;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.status = "Reading and verifying the recorded session…".into();
        let cancel = self.cancel.clone();
        let root = self.prefs.native_root.clone();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let work = || -> Result<()> {
                let replay = Arc::new(replay::prepare(&root, session, options, &cancel)?);
                let mut painter = Raster::new(&replay.options.resources)?;
                let image =
                    painter.render(&replay, replay.snapshots.len() - 1, replay.options.width)?;
                let width = image.width();
                let height = image.height();
                sender.send_event(Event::Preview(
                    replay.clone(),
                    image.data().to_vec(),
                    width,
                    height,
                    painter,
                ))?;
                if let Some((destination, overwrite)) = output {
                    let progress = |s, p| {
                        let _ = sender.send_event(Event::Progress(s, p));
                    };
                    let result =
                        export::export(&replay, &destination, overwrite, &cancel, &progress)?;
                    sender.send_event(Event::Saved(result))?;
                } else {
                    sender.send_event(Event::Progress("Preview ready".into(), 1.))?
                };
                Ok(())
            };
            if let Err(error) = work() {
                let _ = sender.send_event(Event::Error(format!("{error:#}")));
            }
            let _ = sender.send_event(Event::Idle);
        });
    }
    fn export(&mut self) {
        if self.instruments.len() > 1 {
            self.export_batch();
            return;
        }
        let Some(session) = self.sessions.get(self.selected) else {
            return;
        };
        let stem = format!("{}-{}", session.contract.replace(' ', "-"), session.day);
        let output = processor::unique_file(&self.prefs.output_directory, &stem, "webp");
        self.start(Some((output, false)));
    }
    fn export_batch(&mut self) {
        if self.busy || self.prefs.resources.cpu_percent == 0 {
            return;
        }
        let day = self.selected_day;
        let symbols = self.instruments.clone();
        let available = self.batch_sessions.clone();
        let base = self.options();
        let root = self.prefs.native_root.clone();
        let output = self.prefs.output_directory.clone();
        let active = self.instrument.clone();
        let sender = self.sender.clone();
        self.busy = true;
        self.progress = 0.;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        std::thread::spawn(move || {
            let work = || -> Result<()> {
                std::fs::create_dir_all(&output)?;
                let mut results = vec![];
                let mut failed = vec![];
                for (n, symbol) in symbols.iter().enumerate() {
                    data::check(&cancel)?;
                    let one = || -> Result<Value> {
                        let sessions: Vec<_> = available
                            .iter()
                            .filter(|s| {
                                s.contract.split_whitespace().next() == Some(symbol.as_str())
                            })
                            .cloned()
                            .collect();
                        let i = rollover::select(&sessions, day).ok_or_else(|| {
                            anyhow::anyhow!("No recorded data for {symbol} on {day}")
                        })?;
                        let session = sessions[i].clone();
                        let mut options = base.clone();
                        if *symbol != active {
                            let m = session.market()?;
                            options.open = m.open.into();
                            options.close = m.close.into();
                        }
                        let accounts =
                            data::accounts(&root, &session, &options).unwrap_or_default();
                        if accounts.is_empty() {
                            options.account = "none".into();
                        } else if !["none", "all", "auto"].contains(&options.account.as_str()) {
                            let ids: Vec<_> = options
                                .account
                                .split(',')
                                .filter(|id| accounts.iter().any(|a| a.id.to_string() == *id))
                                .map(str::to_owned)
                                .collect();
                            options.account = if ids.is_empty() {
                                "none".into()
                            } else {
                                ids.join(",")
                            };
                        }
                        let replay = replay::prepare(&root, session.clone(), options, &cancel)?;
                        let destination = processor::unique_file(
                            &output,
                            &format!("{}-{}", session.contract.replace(' ', "-"), day),
                            "webp",
                        );
                        export::export(&replay, &destination, false, &cancel, &|message, p| {
                            let _ = sender.send_event(Event::Progress(
                                format!("{symbol} · {message}"),
                                (n as f32 + p) / symbols.len() as f32,
                            ));
                        })
                    };
                    match one() {
                        Ok(result) => results.push(result),
                        Err(error) => {
                            data::check(&cancel)?;
                            failed.push(serde_json::json!({"instrument":symbol,"error":format!("{error:#}")}));
                        }
                    }
                }
                let summary = serde_json::json!({"date":day,"completed":results.len(),"failed":failed.len(),"results":results,"errors":failed});
                let path = processor::unique_file(&output, &format!("batch-{day}"), "json");
                crate::settings::atomic_json(&path, &summary)?;
                sender.send_event(Event::Progress(
                    format!(
                        "Exported {} instrument(s), {} failed · {}",
                        summary["completed"],
                        summary["failed"],
                        output.display()
                    ),
                    1.,
                ))?;
                Ok(())
            };
            if let Err(error) = work() {
                let _ = sender.send_event(Event::Error(format!("{error:#}")));
            }
            let _ = sender.send_event(Event::Idle);
        });
    }
    fn save(&mut self) {
        self.prefs.instruments = self.instruments.iter().cloned().collect();
        self.prefs.instrument = self.instrument.clone();
        if let Some(s) = self.sessions.get(self.selected) {
            self.prefs.last_date = s.day.to_string()
        };
        let _ = self.prefs.save(&self.root);
    }
    fn resource_settings(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let before = self.prefs.resources.clone();
        egui::Window::new("Settings / rendering and encoding").open(&mut open).resizable(false).default_width(430.).show(ctx,|ui| {
            ui.add_enabled_ui(!self.busy,|ui| {
                ui.label("Resource preset");
                let old=self.resource_preset;
                egui::ComboBox::from_id_salt("resource-preset").width(390.)
                    .selected_text(["Quiet · CPU 25% / GPU 25%","Balanced · CPU 60% / GPU 60%","Maximum · CPU 100% / GPU 100%","Custom"][self.resource_preset])
                    .show_ui(ui,|ui| {for (i,label) in ["Quiet","Balanced","Maximum","Custom"].iter().enumerate() {ui.selectable_value(&mut self.resource_preset,i,*label);}});
                if old!=self.resource_preset && self.resource_preset<3 {
                    let percent=[25,60,100][self.resource_preset];self.prefs.resources.cpu_percent=percent;self.prefs.resources.gpu_percent=percent;
                }
                ui.add_enabled_ui(self.resource_preset==3,|ui| {
                    ui.label("CPU limit");
                    ui.add(egui::Slider::new(&mut self.prefs.resources.cpu_percent,0..=100).suffix("%"));
                    ui.label("GPU render duty budget");
                    ui.add(egui::Slider::new(&mut self.prefs.resources.gpu_percent,0..=100).suffix("%"));
                });
                ui.separator();ui.label("Chart rasterizer");
                egui::ComboBox::from_id_salt("raster-mode").width(390.)
                    .selected_text(match self.prefs.resources.renderer {crate::resources::RenderMode::Auto=>"Auto · GPU, with CPU fallback",crate::resources::RenderMode::Gpu=>"GPU required",crate::resources::RenderMode::Cpu=>"CPU only"})
                    .show_ui(ui,|ui| {
                        ui.selectable_value(&mut self.prefs.resources.renderer,crate::resources::RenderMode::Auto,"Auto · GPU, with CPU fallback");
                        ui.selectable_value(&mut self.prefs.resources.renderer,crate::resources::RenderMode::Gpu,"GPU required");
                        ui.selectable_value(&mut self.prefs.resources.renderer,crate::resources::RenderMode::Cpu,"CPU only");
                    });
            });
            ui.add_space(8.);ui.small(format!("Current preview: {}",self.painter.description));
            ui.label("CPU: Windows process cap during export. 0% pauses new previews/exports. WebP encoding still runs on CPU.");
            ui.label("GPU: portable DirectX 12 / Vulkan rendering, with pauses between render submissions. 0% disables GPU work. This is a duty budget, not a device-wide utilization cap.");
            ui.small("Settings take effect on the next Preview / Export. Other applications are never limited.");
        });
        self.settings_open = open;
        if self.prefs.resources != before {
            self.save();
        }
    }
    fn preview_at(&mut self, ctx: &egui::Context, seconds: f64) {
        let Some(replay) = &self.preview else {
            return;
        };
        let index = replay.preview_index(seconds);
        match self.painter.render_visible(
            replay,
            index,
            self.prefs.width.min(1120),
            &self.prefs.display,
        ) {
            Ok(image) => {
                self.texture = Some(ctx.load_texture(
                    "replay-preview",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.data(),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
                self.preview_index = index;
            }
            Err(error) => {
                self.status = format!("{error:#}");
                self.playing = false;
            }
        }
    }
    fn player(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.preview.is_none() {
            return;
        };
        let duration = self.preview.as_ref().unwrap().options.duration as f64;
        let mut seconds = self.play_seconds
            + self
                .play_started
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.);
        if seconds >= duration {
            seconds = duration;
            self.play_seconds = duration;
            self.playing = false;
            self.play_started = None;
        }
        let before = seconds;
        ui.horizontal(|ui| {
            if ui
                .button(if self.playing {
                    "Ⅱ  Pause"
                } else {
                    "▶  Play"
                })
                .clicked()
            {
                if self.playing {
                    self.play_seconds = seconds;
                    self.play_started = None;
                    self.playing = false;
                } else {
                    if seconds >= duration {
                        seconds = 0.;
                    }
                    self.play_seconds = seconds;
                    self.play_started = Some(Instant::now());
                    self.playing = true;
                }
            }
            if ui.button("↺  Restart").clicked() {
                seconds = 0.;
                self.play_seconds = 0.;
                self.play_started = self.playing.then(Instant::now);
            }
            let response =
                ui.add(egui::Slider::new(&mut seconds, 0.0..=duration).show_value(false));
            if response.changed() {
                self.play_seconds = seconds;
                self.play_started = self.playing.then(Instant::now);
            }
            ui.small(format!("{:.1} / {} s", seconds, duration as u32));
        });
        let index = self.preview.as_ref().unwrap().preview_index(seconds);
        if index != self.preview_index || before != seconds {
            self.preview_at(ctx, seconds);
        }
        if self.playing {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
    fn events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Progress(message, progress) => {
                    self.status = message;
                    self.progress = progress
                }
                Event::Preview(replay, bytes, width, height, painter) => {
                    self.painter = painter;
                    self.playing = false;
                    self.play_started = None;
                    self.play_seconds = replay.options.duration as f64;
                    self.preview_index = replay.snapshots.len() - 1;
                    let color = egui::ColorImage::from_rgba_unmultiplied(
                        [width as usize, height as usize],
                        &bytes,
                    );
                    self.texture = Some(ctx.load_texture(
                        "replay-preview",
                        color,
                        egui::TextureOptions::LINEAR,
                    ));
                    self.detail = format!(
                        "{} · {} recorded ticks · {} candles{}",
                        replay.session.source,
                        replay.ticks.len(),
                        replay.minute_count,
                        if replay.overlay {
                            format!(
                                " · final P&L {} {}",
                                replay.market.currency,
                                crate::render::number(replay.final_state().total, 2)
                            )
                        } else {
                            " · price only".into()
                        }
                    );
                    self.preview = Some(replay);
                }
                Event::Saved(value) => {
                    self.status = format!(
                        "Saved {:.2} MB · {}",
                        value["bytes"].as_u64().unwrap_or(0) as f64 / 1e6,
                        value["path"].as_str().unwrap_or("")
                    );
                    self.save()
                }
                Event::Processed(value) => {
                    self.status = format!(
                        "Converted {} date(s), {} failed · {}",
                        value["completed"],
                        value["failed"],
                        self.prefs.processed_directory.display()
                    );
                    self.save();
                }
                Event::Error(error) => {
                    self.status = if error.contains("Cancelled") {
                        "Cancelled. No unfinished WebP was published.".into()
                    } else {
                        error
                    };
                }
                Event::Idle => {
                    self.busy = false;
                    if self.closing {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let previous_display = self.prefs.display.clone();
        let previous_accounts = self.account.clone();
        self.events(ctx);
        if self.root.join("native-show.request").exists() {
            let _ = std::fs::remove_file(self.root.join("native-show.request"));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.busy {
                self.closing = true;
                self.cancel.store(true, Ordering::Relaxed);
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose)
            } else {
                self.save()
            }
        }
        egui::TopBottomPanel::top("custom-header")
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(16., 8.)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (response, _) = ui.allocate_painter(
                        egui::vec2((ui.available_width() - 350.).max(60.), 30.),
                        egui::Sense::click_and_drag(),
                    );
                    ui.painter().text(
                        response.rect.left_center(),
                        egui::Align2::LEFT_CENTER,
                        "PA WebP Exporter",
                        egui::FontId::proportional(17.),
                        Color32::WHITE,
                    );
                    if response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag)
                    };
                    if ui.button("Data processor").clicked() {
                        self.processor_open = true;
                    }
                    if ui.button("Settings").clicked() {
                        self.settings_open = true;
                    }
                    if ui.button("—").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
                    };
                    if ui.button("□").clicked() {
                        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized))
                    };
                    if ui.button("×").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                    }
                });
            });
        egui::TopBottomPanel::bottom("progress")
            .frame(egui::Frame::none().fill(BG).inner_margin(16.))
            .show(ctx, |ui| {
                ui.label(&self.status);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(self.progress)
                            .desired_width((ui.available_width() - 95.).max(100.))
                            .fill(GREEN),
                    );
                    if ui
                        .add_enabled(self.busy, egui::Button::new("Cancel"))
                        .clicked()
                    {
                        self.cancel.store(true, Ordering::Relaxed);
                        self.status = "Cancelling…".into()
                    }
                });
            });
        self.sidebar(ctx);
        self.processor_dialog(ctx);
        self.resource_settings(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(20.))
            .show(ctx, |ui| {
                ui.small("REPLAY PREVIEW");
                self.player(ui, ctx);
                ui.add_space(14.);
                let size = ui.available_size() - egui::vec2(0., 36.);
                if let Some(texture) = &self.texture {
                    let ratio = texture.size_vec2().x / texture.size_vec2().y;
                    let width = size.x.min(size.y * ratio).max(1.);
                    let height = width / ratio;
                    let remaining = (size.y - height).max(0.) / 2.;
                    ui.add_space(remaining);
                    ui.horizontal(|ui| {
                        ui.add_space((size.x - width).max(0.) / 2.);
                        ui.add(
                            egui::Image::new(texture).fit_to_exact_size(egui::vec2(width, height)),
                        );
                    });
                    ui.add_space(remaining + 10.);
                    ui.small(&self.detail);
                } else {
                    egui::Frame::none().fill(PANEL).show(ui, |ui| {
                        ui.set_min_size(size);
                        ui.centered_and_justified(|ui| {
                            ui.label("Choose a recorded session and preview your replay.")
                        });
                    });
                }
            });
        if previous_accounts != self.account && !self.busy {
            self.preview = None;
            self.texture = None;
        }
        if previous_display != self.prefs.display && !self.busy {
            if let Some(replay) = &self.preview {
                match self.painter.render_visible(
                    replay,
                    self.preview_index,
                    self.prefs.width,
                    &self.prefs.display,
                ) {
                    Ok(image) => {
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [image.width() as usize, image.height() as usize],
                            image.data(),
                        );
                        self.texture = Some(ctx.load_texture(
                            "replay-preview",
                            color,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    Err(error) => self.status = format!("{error:#}"),
                }
            }
        }
        if self.preview_on_open && !self.busy && self.sessions.get(self.selected).is_some() {
            self.preview_on_open = false;
            self.start(None)
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}
pub fn run(
    root: PathBuf,
    lock: RuntimeLock,
    day: Option<String>,
    instrument: Option<String>,
    preview: bool,
) -> Result<()> {
    let icon = image::load_from_memory(include_bytes!("../assets/app.png"))?.into_rgba8();
    let icon = egui::IconData {
        rgba: icon.into_raw(),
        width: 256,
        height: 256,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360., 860.])
            .with_min_inner_size([1040., 700.])
            .with_decorations(false)
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };
    eframe::run_native(
        "PA WebP Exporter",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, root, lock, day, instrument, preview)))),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}
