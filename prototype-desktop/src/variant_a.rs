//! PROTOTYPE variant A — "Control Room".
//!
//! A dense, docked pro tool in the spirit of a DAW or trading terminal.
//! Everything is visible at once: team inspector on the left, document in the
//! centre, 31 floor gauges on the right, writers / funnel / log docked below,
//! a status bar that never moves. Dialogs are floating windows.

use crate::common::*;
use crate::state::*;
use eframe::egui::{self, Color32, FontId, RichText, Stroke};

const BG: Color32 = Color32::from_rgb(18, 20, 24);
const PANEL: Color32 = Color32::from_rgb(26, 29, 35);
const LINE: Color32 = Color32::from_rgb(44, 48, 58);
const ACCENT: Color32 = Color32::from_rgb(0, 200, 170);
const RED: Color32 = Color32::from_rgb(240, 90, 90);
const AMBER: Color32 = Color32::from_rgb(240, 180, 60);
const DIM: Color32 = Color32::from_rgb(130, 136, 150);

pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = Color32::from_rgb(30, 33, 40);
    v.extreme_bg_color = BG;
    v.faint_bg_color = Color32::from_rgb(32, 35, 42);
    v.selection.bg_fill = Color32::from_rgb(0, 110, 95);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = egui::CornerRadius::same(3);
    v
}

#[derive(PartialEq, Clone, Copy, Default)]
enum DockTab {
    #[default]
    Writers,
    Progress,
    Log,
}

#[derive(Default)]
pub struct ControlRoom {
    dock: DockTab,
    picker: PickerState,
    palette_open: bool,
    palette_q: String,
    help_open: bool,
    help_topic: usize,
    desk_open: bool,
    price_edit: Option<(usize, String)>,
    result_dismissed: bool,
    param_filter_failing: bool,
}

impl ControlRoom {
    pub fn ui(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let ctx = ui.ctx().clone();
        if palette_key(&ctx) {
            self.palette_open = !self.palette_open;
            self.palette_q.clear();
        }
        if let Some(a) = global_keys(&ctx, st) {
            self.act(st, a);
        }
        if st.phase != Phase::Result {
            self.result_dismissed = false;
        }

        self.menu_bar(ui, st);
        self.status_bar(ui, st);
        self.inspector(ui, st);
        self.parameters(ui, st);
        self.dock(ui, st);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(12))
            .show(ui, |ui| self.document(ui, st));

        self.windows(&ctx, st);
    }

    fn act(&mut self, st: &mut State, a: ActionId) {
        match st.run_action(a) {
            Some(ActionId::AddWriter) => {
                self.picker.open = true;
                self.picker.for_fallback = false;
            }
            Some(ActionId::WritingDesk) => self.desk_open = !self.desk_open,
            Some(ActionId::Help) => self.help_open = !self.help_open,
            _ => {}
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, st: &mut State) {
        egui::Panel::top("a-menu").frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(8, 4))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("◆ deslop").color(ACCENT).strong().monospace());
                ui.separator();
                let mut chosen = None;
                ui.menu_button("File", |ui| {
                    if ui.button("Load text file…   Ctrl+O").clicked() { chosen = Some(ActionId::LoadFile) }
                    if ui.button("Copy result        C").clicked() { chosen = Some(ActionId::Copy) }
                    if ui.button("Save result…       W").clicked() { chosen = Some(ActionId::Save) }
                });
                ui.menu_button("Team", |ui| {
                    if ui.button("Add writer…       Ctrl+N").clicked() { chosen = Some(ActionId::AddWriter) }
                    if ui.button("Test team          Ctrl+T").clicked() { chosen = Some(ActionId::TestTeam) }
                });
                ui.menu_button("Run", |ui| {
                    if ui.button("Start run          Ctrl+R").clicked() { chosen = Some(ActionId::StartRun) }
                    if ui.button("Stop after round   S").clicked() { chosen = Some(ActionId::StopAfterRound) }
                    if ui.button("Stop now           X").clicked() { chosen = Some(ActionId::StopNow) }
                    ui.separator();
                    if ui.button("Use result as draft U").clicked() { chosen = Some(ActionId::Reuse) }
                    if ui.button("Back to setup      B").clicked() { chosen = Some(ActionId::BackToSetup) }
                });
                ui.menu_button("View", |ui| {
                    for v in [TextView::FromInput, TextView::FromLast, TextView::Clean] {
                        if ui.radio(st.view == v, v.label()).clicked() { st.view = v }
                    }
                    ui.separator();
                    if ui.button("Writing desk       F8").clicked() { chosen = Some(ActionId::WritingDesk) }
                });
                ui.menu_button("Help", |ui| {
                    if ui.button("How to use the app F1").clicked() { chosen = Some(ActionId::Help) }
                    if ui.button("Actions…           ⌘K / F2").clicked() { self.palette_open = true }
                });
                if let Some(a) = chosen {
                    self.act(st, a);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new("⌘K  Actions").monospace()).clicked() {
                        self.palette_open = true;
                    }
                    ui.weak("judge typesafe/jev-1.14-20261014 · profile ");
                });
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, st: &mut State) {
        egui::Panel::bottom("a-status").exact_size(28.0).frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(10, 4))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let (txt, col) = match (st.phase, st.outcome) {
                    (Phase::Setup, _) => ("● SETUP", DIM),
                    (Phase::Running, _) if st.stop_requested => ("● STOPPING", AMBER),
                    (Phase::Running, _) => ("● RUNNING", ACCENT),
                    (Phase::Validating, _) => ("● FINAL VALIDATION", AMBER),
                    (Phase::Result, Some(Outcome::Pass)) => ("● PASS", ACCENT),
                    (Phase::Result, _) => ("● INCOMPLETE", AMBER),
                };
                ui.label(RichText::new(txt).color(col).monospace().strong());
                let m = |ui: &mut egui::Ui, k: &str, v: String| {
                    ui.separator();
                    ui.label(RichText::new(k).color(DIM).monospace().small());
                    ui.label(RichText::new(v).monospace());
                };
                m(ui, "T", fmt_time(st.now()));
                m(ui, "ROUND", st.round.to_string());
                m(ui, "TRIES", format!("{} ({} live)", st.tries.len(), st.active_tries()));
                m(ui, "BELOW FLOOR", format!("{}/31", st.failing_params()));
                m(ui, "MEAN", format!("{:.2}", st.mean_score()));
                m(ui, "COST", fmt_cost(st.cost));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if st.phase == Phase::Running {
                        if ui.button(RichText::new("■ Stop now  X").color(RED)).clicked() { st.stop_now() }
                        if ui.button("⏸ Stop after round  S").clicked() { st.stop_after_round() }
                    }
                });
            });
        });
    }

    fn inspector(&mut self, ui: &mut egui::Ui, st: &mut State) {
        egui::Panel::left("a-inspector").resizable(true).default_size(330.0).frame(egui::Frame::new().fill(PANEL).inner_margin(10)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                section(ui, "WRITER TEAM", &format!("{}", st.writers.len()));
                let running = st.phase != Phase::Setup;
                let mut remove = None;
                for i in 0..st.writers.len() {
                    let w = st.writers[i].clone();
                    let (dot, col, tip) = match &w.test {
                        TestStatus::Untested => ("○", DIM, "not tested".to_string()),
                        TestStatus::Testing => ("◌", AMBER, "testing".to_string()),
                        TestStatus::Ok(ms) => ("●", ACCENT, format!("answered in {ms} ms")),
                        TestStatus::Error(e) => ("●", RED, e.clone()),
                    };
                    egui::Frame::new().fill(BG).inner_margin(6).corner_radius(3).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(dot).color(col)).on_hover_text(tip);
                            ui.label(RichText::new(w.short()).monospace());
                            ui.label(RichText::new(w.provider()).small().color(provider_color(w.provider())));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add_enabled(!running, egui::Button::new("×").small()).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            let mut effort = w.effort.clone();
                            egui::ComboBox::from_id_salt(("a-effort", i)).width(90.0).selected_text(format!("effort: {effort}")).show_ui(ui, |ui| {
                                for e in EFFORTS {
                                    ui.selectable_value(&mut effort, e.to_string(), *e);
                                }
                            });
                            st.writers[i].effort = effort;
                            match (&mut self.price_edit, &w.price) {
                                (Some((k, buf)), _) if *k == i => {
                                    let r = ui.add(egui::TextEdit::singleline(buf).desired_width(90.0).hint_text("0.1 / 0.5"));
                                    if r.lost_focus() {
                                        st.writers[i].price = Some(if buf.is_empty() { "free".into() } else { buf.clone() });
                                        self.price_edit = None;
                                    }
                                }
                                (_, Some(p)) => {
                                    if ui.small_button(RichText::new(p).small()).on_hover_text("Press p to change the price").clicked() {
                                        self.price_edit = Some((i, String::new()));
                                    }
                                }
                                (_, None) => {
                                    if ui.small_button(RichText::new("⚠ set price").color(AMBER).small()).clicked() {
                                        self.price_edit = Some((i, String::new()));
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
                if let Some(i) = remove {
                    st.writers.remove(i);
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!running, egui::Button::new("+ Add writer  ⌘N")).clicked() {
                        self.picker.open = true;
                        self.picker.for_fallback = false;
                    }
                    if ui.button("Test team  ⌘T").clicked() { st.test_team() }
                });

                ui.add_space(10.0);
                section(ui, "FALLBACK WRITER", "escalation");
                ui.horizontal(|ui| {
                    match &st.fallback {
                        Some(f) => ui.label(RichText::new(f.short()).monospace()),
                        None => ui.weak("none — a stalled unit keeps its team"),
                    };
                    if ui.small_button("Choose…").clicked() {
                        self.picker.open = true;
                        self.picker.for_fallback = true;
                    }
                });

                ui.add_space(10.0);
                section(ui, "PROFILE", "");
                ui.horizontal(|ui| {
                    for p in PROFILES {
                        if ui.selectable_label(st.profile == *p, *p).clicked() { st.profile = p }
                    }
                });

                ui.add_space(10.0);
                section(ui, "UNITS", "");
                for u in &st.units {
                    let sel = st.selected_unit == u.index;
                    let (badge, col) = if u.frozen {
                        ("FROZEN", DIM)
                    } else if u.passed {
                        ("PASS", ACCENT)
                    } else {
                        ("EDIT", AMBER)
                    };
                    let r = ui.selectable_label(sel, RichText::new(format!(
                        "U{}  {:>3} words  {}  {}",
                        u.index + 1,
                        u.words(),
                        badge,
                        if u.frozen { String::new() } else { format!("{} below", u.failing(&st.params)) }
                    )).monospace().color(col));
                    if r.clicked() {
                        st.selected_unit = u.index;
                        st.selected_try = None;
                    }
                }

                ui.add_space(14.0);
                let problems = st.problems();
                if st.phase == Phase::Setup {
                    if !problems.is_empty() {
                        section(ui, "FIX BEFORE RUNNING", &problems.len().to_string());
                        for p in &problems {
                            ui.label(RichText::new(format!("× {p}")).color(RED).small());
                        }
                        ui.add_space(6.0);
                    }
                    let b = egui::Button::new(RichText::new("▶  START RUN   ⌘R").strong().color(BG)).fill(ACCENT).min_size(egui::vec2(ui.available_width(), 34.0));
                    if ui.add(b).clicked() { st.start_run() }
                }
            });
        });
    }

    fn parameters(&mut self, ui: &mut egui::Ui, st: &mut State) {
        egui::Panel::right("a-params").resizable(true).default_size(300.0).frame(egui::Frame::new().fill(PANEL).inner_margin(10)).show(ui, |ui| {
            section(ui, "PARAMETERS", &format!("{} / 31 below floor", st.failing_params()));
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.param_filter_failing, "failing only");
                ui.weak(format!("mean {:.2} · approves nothing", st.mean_score()));
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut group = String::new();
                for k in 0..st.params.len() {
                    let p = &st.params[k];
                    let score = if st.phase == Phase::Setup { f32::NAN } else { st.doc_score(k) };
                    let fail = score < p.floor;
                    if self.param_filter_failing && !fail {
                        continue;
                    }
                    if p.group != group {
                        group = p.group.clone();
                        ui.add_space(4.0);
                        ui.label(RichText::new(group.to_uppercase()).small().color(DIM));
                    }
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.text(rect.left_center(), egui::Align2::LEFT_CENTER, &p.id, FontId::monospace(11.0), if fail { RED } else { Color32::from_gray(200) });
                    let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 150.0, rect.top() + 5.0), egui::pos2(rect.right() - 36.0, rect.bottom() - 5.0));
                    painter.rect_filled(bar, 2, BG);
                    if score.is_finite() {
                        let mut fill = bar;
                        fill.set_width(bar.width() * score.clamp(0.0, 1.0));
                        painter.rect_filled(fill, 2, if fail { RED } else { ACCENT });
                        painter.text(rect.right_center(), egui::Align2::RIGHT_CENTER, format!("{score:.2}"), FontId::monospace(11.0), if fail { RED } else { DIM });
                    }
                    let fx = bar.left() + bar.width() * p.floor;
                    painter.line_segment([egui::pos2(fx, bar.top() - 3.0), egui::pos2(fx, bar.bottom() + 3.0)], Stroke::new(1.5, Color32::WHITE));
                    resp.on_hover_ui(|ui| {
                        ui.strong(format!("{} — {}", p.id, p.label));
                        ui.label(format!("Floor {:.2}", p.floor));
                        ui.label(RichText::new(&p.question).italics());
                        ui.label(format!("Fix: {}", p.fix));
                    });
                }
            });
        });
    }

    fn dock(&mut self, ui: &mut egui::Ui, st: &mut State) {
        egui::Panel::bottom("a-dock").resizable(true).default_size(230.0).frame(egui::Frame::new().fill(PANEL).inner_margin(8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (t, name) in [(DockTab::Writers, "Writers at work"), (DockTab::Progress, "Try progress"), (DockTab::Log, "Log")] {
                    ui.selectable_value(&mut self.dock, t, RichText::new(name).monospace());
                }
            });
            ui.separator();
            match self.dock {
                DockTab::Writers => writers_table(ui, st),
                DockTab::Progress => progress(ui, st),
                DockTab::Log => {
                    egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                        for l in &st.log {
                            ui.label(RichText::new(format!("{}  {}", fmt_time(l.t), l.text)).monospace().small());
                        }
                        if st.log.is_empty() {
                            ui.weak("The log fills when a run starts.");
                        }
                    });
                }
            }
        });
    }

    fn document(&mut self, ui: &mut egui::Ui, st: &mut State) {
        if st.phase == Phase::Setup {
            ui.horizontal(|ui| {
                ui.label(RichText::new("DRAFT").monospace().color(DIM));
                ui.weak(format!("{} words · paste or ⌘O to load · F8 writing desk", st.draft.split_whitespace().count()));
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut st.draft).code_editor().desired_width(f32::INFINITY).desired_rows(30).font(FontId::monospace(14.0)));
            });
            return;
        }
        ui.horizontal(|ui| {
            for u in &st.units {
                let col = if u.frozen { DIM } else if u.passed { ACCENT } else { AMBER };
                if ui.selectable_label(st.selected_unit == u.index, RichText::new(format!(" U{} ", u.index + 1)).color(col).monospace()).clicked() {
                    st.selected_unit = u.index;
                    st.selected_try = None;
                }
            }
            ui.separator();
            for v in [TextView::FromInput, TextView::FromLast, TextView::Clean] {
                if ui.selectable_label(st.view == v, v.label()).clicked() { st.view = v }
            }
            ui.weak("V cycles");
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(t) = st.selected_try {
                let t = &st.tries[t];
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("TRY #{} · U{} · {} · {}", t.id, t.unit + 1, st.writers.get(t.writer).map(|w| w.short()).unwrap_or("?"), t.focus)).monospace().color(stage_color(t.stage)));
                    if ui.small_button("× back to best text").clicked() {
                        st.selected_try = None;
                    }
                });
                ui.label(try_job(st, t, FontId::proportional(16.0), Color32::from_gray(225), ACCENT, RED));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{} — {}", t.stage.label(), t.note)).color(DIM));
                return;
            }
            for u in &st.units {
                let sel = u.index == st.selected_unit;
                let stroke = if sel { Stroke::new(1.0, ACCENT) } else { Stroke::new(1.0, LINE) };
                egui::Frame::new().stroke(stroke).inner_margin(10).corner_radius(3).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("U{}", u.index + 1)).monospace().color(DIM));
                        if u.frozen {
                            ui.label(RichText::new("frozen · protected material").small().color(DIM));
                        } else {
                            ui.label(RichText::new(format!("{} below floor", u.failing(&st.params))).small().color(if u.passed { ACCENT } else { AMBER }));
                        }
                    });
                    ui.label(unit_job(st, u, FontId::proportional(16.0), Color32::from_gray(225), ACCENT, RED));
                });
                ui.add_space(6.0);
            }
        });
    }

    fn windows(&mut self, ctx: &egui::Context, st: &mut State) {
        if self.picker.open {
            let mut open = true;
            egui::Window::new(if self.picker.for_fallback { "Choose fallback writer" } else { "Add writers" })
                .open(&mut open)
                .default_width(640.0)
                .collapsible(false)
                .show(ctx, |ui| {
                    picker_body(ui, st, &mut self.picker);
                });
            if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.picker.open = false;
            }
        }
        if self.palette_open {
            let mut chosen = None;
            egui::Window::new("Actions")
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
                .fixed_size(egui::vec2(460.0, 0.0))
                .collapsible(false)
                .title_bar(false)
                .show(ctx, |ui| {
                    ui.label(RichText::new("ACTIONS").monospace().color(DIM));
                    chosen = palette_body(ui, &mut self.palette_q);
                });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.palette_open = false;
            }
            if let Some(a) = chosen {
                self.palette_open = false;
                self.act(st, a);
            }
        }
        if self.help_open {
            let mut open = true;
            egui::Window::new("How to use the app").open(&mut open).default_size(egui::vec2(620.0, 320.0)).show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(180.0);
                        for (i, (t, _)) in HELP.iter().enumerate() {
                            ui.selectable_value(&mut self.help_topic, i, *t);
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.heading(HELP[self.help_topic].0);
                        ui.label(HELP[self.help_topic].1);
                    });
                });
            });
            self.help_open = open;
        }
        if self.desk_open {
            egui::Window::new("Writing desk")
                .title_bar(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .fixed_size(egui::vec2(720.0, 600.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("WRITING DESK").monospace().color(DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Close  F8").clicked() { self.desk_open = false }
                            ui.weak(format!("{} words", st.draft.split_whitespace().count()));
                        });
                    });
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(&mut st.draft).font(FontId::proportional(17.0)).desired_width(f32::INFINITY).desired_rows(28).frame(egui::Frame::NONE));
                    });
                });
        }
        if st.phase == Phase::Result && !self.result_dismissed {
            let outcome = st.outcome.unwrap_or(Outcome::Incomplete);
            let col = if outcome == Outcome::Pass { ACCENT } else { AMBER };
            egui::Window::new("Run result").collapsible(false).anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -40.0)).fixed_size(egui::vec2(420.0, 0.0)).show(ctx, |ui| {
                ui.label(RichText::new(outcome.label()).size(34.0).strong().color(col).monospace());
                ui.label(match outcome {
                    Outcome::Pass => "Every parameter, the content gates and the meaning audit passed on the returned document.",
                    _ => "The run ended before final validation could decide. You get the best text that passed the meaning audit.",
                });
                ui.add_space(6.0);
                egui::Grid::new("a-result").num_columns(2).show(ui, |ui| {
                    ui.weak("Rounds"); ui.label(st.round.to_string()); ui.end_row();
                    ui.weak("Tries"); ui.label(st.tries.len().to_string()); ui.end_row();
                    ui.weak("Cost recorded"); ui.label(fmt_cost(st.cost)); ui.end_row();
                    ui.weak("Words"); ui.label(format!("{} → {}", st.input_text().split_whitespace().count(), st.result_text().split_whitespace().count())); ui.end_row();
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Copy  C").clicked() { st.run_action(ActionId::Copy); }
                    if ui.button("Save…  W").clicked() { st.run_action(ActionId::Save); }
                    if ui.button("Use as draft  U").clicked() { st.back_to_setup(true) }
                    if ui.button("Back  B").clicked() { st.back_to_setup(false) }
                    if ui.button("Inspect").clicked() { self.result_dismissed = true }
                });
            });
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str, right: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).monospace().small().strong().color(DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(right).monospace().small().color(DIM)));
    });
    ui.separator();
}

fn writers_table(ui: &mut egui::Ui, st: &mut State) {
    egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
        egui::Grid::new("a-tries").striped(true).num_columns(8).spacing([12.0, 3.0]).show(ui, |ui| {
            for h in ["#", "RND", "UNIT", "WRITER", "FOCUS", "PIPELINE", "STAGE", "NOTE"] {
                ui.label(RichText::new(h).monospace().small().color(DIM));
            }
            ui.end_row();
            let mut select = None;
            for t in st.tries.iter() {
                let col = stage_color(t.stage);
                if ui.selectable_label(st.selected_try == Some(t.id), RichText::new(format!("{:>3}", t.id)).monospace()).clicked() {
                    select = Some(t.id);
                }
                ui.label(RichText::new(t.round.to_string()).monospace());
                ui.label(RichText::new(format!("U{}", t.unit + 1)).monospace());
                ui.label(RichText::new(st.writers.get(t.writer).map(|w| w.short()).unwrap_or("?")).monospace());
                ui.label(RichText::new(t.focus).monospace().small());
                let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 12.0), egui::Sense::hover());
                for s in 0..5 {
                    let c = rect.left_center() + egui::vec2(8.0 + s as f32 * 18.0, 0.0);
                    let reached = s <= t.stage.step();
                    let live = !matches!(t.stage, Stage::Done(_)) && s == t.stage.step();
                    let fill = if live {
                        col.gamma_multiply(0.5 + 0.5 * (st.wall() * 6.0).sin().abs())
                    } else if reached { col } else { LINE };
                    ui.painter().circle_filled(c, 4.5, fill);
                }
                ui.label(RichText::new(t.stage.label()).monospace().small().color(col));
                ui.label(RichText::new(&t.note).small().color(DIM));
                ui.end_row();
            }
            if let Some(id) = select {
                st.selected_try = Some(id);
                st.selected_unit = st.tries[id].unit;
            }
        });
        if st.tries.is_empty() {
            ui.weak("No tries yet. Each row will be one writer call for one unit: writing → gates → screen → meaning audit → scored.");
        }
    });
}

fn progress(ui: &mut egui::Ui, st: &State) {
    let stages = st.stage_counts();
    let names = ["writing", "gates", "screen", "meaning audit", "scored"];
    let total = stages[0].max(1) as f32;
    ui.columns(2, |cols| {
        cols[0].label(RichText::new("REACHED EACH STAGE").monospace().small().color(DIM));
        for (i, n) in names.iter().enumerate() {
            bar(&mut cols[0], n, stages[i], total, Color32::from_rgb(90, 160, 240));
        }
        cols[1].label(RichText::new("WHERE THE TRIES ENDED").monospace().small().color(DIM));
        for (e, c) in st.ending_counts() {
            bar(&mut cols[1], e.label(), c, total, ending_color(e));
        }
    });
}

fn bar(ui: &mut egui::Ui, name: &str, n: usize, total: f32, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.text(rect.left_center(), egui::Align2::LEFT_CENTER, name, FontId::monospace(11.0), Color32::from_gray(200));
    let b = egui::Rect::from_min_max(egui::pos2(rect.left() + 110.0, rect.top() + 4.0), egui::pos2(rect.right() - 40.0, rect.bottom() - 4.0));
    p.rect_filled(b, 2, BG);
    let mut f = b;
    f.set_width(b.width() * (n as f32 / total).min(1.0));
    p.rect_filled(f, 2, col);
    p.text(rect.right_center(), egui::Align2::RIGHT_CENTER, n.to_string(), FontId::monospace(11.0), DIM);
}
