//! PROTOTYPE variant B (round 2) — "Simple Steps".
//!
//! For beginners and non-coders. Four numbered steps, one big button per
//! screen, no jargon: writers are "helpers", the judge is "the checker",
//! parameters are "checks". Everything technical sits behind "More options".

use crate::common::*;
use crate::state::*;
use eframe::egui::{self, Color32, FontId, RichText, Stroke};

const BG: Color32 = Color32::from_rgb(248, 249, 252);
const CARD: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(30, 34, 46);
const SOFT: Color32 = Color32::from_rgb(105, 112, 130);
const BLUE: Color32 = Color32::from_rgb(52, 100, 230);
const GREEN: Color32 = Color32::from_rgb(30, 150, 90);
const AMBER: Color32 = Color32::from_rgb(200, 130, 20);
const RED: Color32 = Color32::from_rgb(200, 60, 50);
const MARK: Color32 = Color32::from_rgb(255, 232, 160);

pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = CARD;
    v.selection.bg_fill = Color32::from_rgb(210, 225, 255);
    v.window_corner_radius = egui::CornerRadius::same(16);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = egui::CornerRadius::same(10);
    }
    v
}

#[derive(Default)]
pub struct SimpleSteps {
    /// 0 = paste, 1 = helpers (only while in Setup).
    setup_step: usize,
    more_options: bool,
    show_changes: bool,
    show_checks: bool,
    help_open: bool,
    add_open: bool,
    palette_open: bool,
    palette_q: String,
    price_edit: Option<(usize, String)>,
    focus: bool,
}

impl SimpleSteps {
    pub fn ui(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let ctx = ui.ctx().clone();
        if palette_key(&ctx) {
            self.palette_open = !self.palette_open;
            self.palette_q.clear();
        }
        if let Some(a) = global_keys(&ctx, st) {
            match st.run_action(a) {
                Some(ActionId::AddWriter) => self.add_open = true,
                Some(ActionId::Help) => self.help_open = !self.help_open,
                Some(ActionId::WritingDesk) => self.focus = !self.focus,
                _ => {}
            }
        }
        ui.style_mut().spacing.item_spacing = egui::vec2(10.0, 10.0);
        ui.style_mut().spacing.button_padding = egui::vec2(14.0, 8.0);

        if !self.focus {
            egui::Panel::top("s-top").frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(28, 18))).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("✨ Deslop").size(22.0).strong().color(INK));
                    ui.add_space(30.0);
                    self.progress(ui, st);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(RichText::new("?  How does this work").size(15.0)).clicked() {
                            self.help_open = true;
                        }
                    });
                });
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let w = 780.0_f32.min(ui.available_width() - 40.0);
                let pad = ((ui.available_width() - w) / 2.0).max(20.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add_space(20.0);
                        match st.phase {
                            Phase::Setup if self.setup_step == 0 => self.step_paste(ui, st),
                            Phase::Setup => self.step_helpers(ui, st),
                            Phase::Running | Phase::Validating => self.step_working(ui, st),
                            Phase::Result => self.step_done(ui, st),
                        }
                        ui.add_space(120.0);
                    });
                });
            });
        });
        self.dialogs(&ctx, st);
    }

    fn progress(&self, ui: &mut egui::Ui, st: &State) {
        let cur = match st.phase {
            Phase::Setup => self.setup_step,
            Phase::Running | Phase::Validating => 2,
            Phase::Result => 3,
        };
        for (i, name) in ["Paste", "Helpers", "Clean up", "Done"].iter().enumerate() {
            let (bg, fg) = if i < cur { (GREEN, Color32::WHITE) } else if i == cur { (BLUE, Color32::WHITE) } else { (Color32::from_gray(225), SOFT) };
            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, bg);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, if i < cur { "✓".to_string() } else { (i + 1).to_string() }, FontId::proportional(14.0), fg);
            ui.label(RichText::new(*name).size(15.0).color(if i == cur { INK } else { SOFT }).strong());
            if i < 3 {
                ui.label(RichText::new("──").color(Color32::from_gray(200)));
            }
        }
    }

    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::new()
            .fill(CARD)
            .corner_radius(16)
            .inner_margin(24)
            .stroke(Stroke::new(1.0, Color32::from_gray(228)))
            .shadow(egui::Shadow { offset: [0, 2], blur: 12, spread: 0, color: Color32::from_black_alpha(10) })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui)
            })
            .inner
    }

    fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32) -> egui::Response {
        ui.add(egui::Button::new(RichText::new(text).size(18.0).strong().color(Color32::WHITE)).fill(fill).corner_radius(12).min_size(egui::vec2(260.0, 50.0)))
    }

    fn title(ui: &mut egui::Ui, t: &str, sub: &str) {
        ui.label(RichText::new(t).size(30.0).strong().color(INK));
        ui.label(RichText::new(sub).size(16.0).color(SOFT));
        ui.add_space(8.0);
    }

    // ---- step 1 --------------------------------------------------------------

    fn step_paste(&mut self, ui: &mut egui::Ui, st: &mut State) {
        Self::title(ui, "Paste the text you want to clean up", "We remove tired phrases like “seamless” and “in today's fast-paced world”, without changing what you mean.");
        Self::card(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut st.draft).font(FontId::proportional(17.0)).desired_rows(14).desired_width(f32::INFINITY).frame(egui::Frame::NONE).hint_text("Paste or type here…"));
            ui.separator();
            ui.horizontal(|ui| {
                let n = st.draft.split_whitespace().count();
                ui.label(RichText::new(format!("{n} words")).color(SOFT));
                if ui.link("Open a file instead").clicked() {
                    st.run_action(ActionId::LoadFile);
                }
            });
        });
        let spotted = tells_in(&st.draft);
        if !spotted.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("👀  We already spot {} phrases that sound machine-written. You'll see them fixed in step 3.", spotted.len())).size(15.0).color(SOFT));
        }
        ui.add_space(10.0);
        let ok = !st.draft.trim().is_empty();
        if ui.add_enabled(ok, egui::Button::new(RichText::new("Next: choose helpers  →").size(18.0).strong().color(Color32::WHITE)).fill(BLUE).corner_radius(12).min_size(egui::vec2(260.0, 50.0))).clicked() {
            self.setup_step = 1;
        }
    }

    // ---- step 2 --------------------------------------------------------------

    fn step_helpers(&mut self, ui: &mut egui::Ui, st: &mut State) {
        Self::title(ui, "Choose your helpers", "Helpers are AI models that suggest rewrites. A separate checker makes sure every rewrite keeps your meaning. You pay each AI provider for what its helper uses.");
        let mut remove = None;
        for i in 0..st.writers.len() {
            let w = st.writers[i].clone();
            Self::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🤖").size(26.0));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(w.short()).size(18.0).strong().color(INK));
                        let cost = match &w.price {
                            Some(p) if p == "free" => "Free".to_string(),
                            Some(p) => format!("Costs {p} per million words (in / out)"),
                            None => "We don't know what this helper costs".into(),
                        };
                        ui.label(RichText::new(format!("from {} · {cost}", w.provider())).color(if w.price.is_none() { AMBER } else { SOFT }));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Remove").clicked() {
                            remove = Some(i);
                        }
                        match &w.test {
                            TestStatus::Ok(_) => ui.label(RichText::new("✓ Ready").color(GREEN).strong()),
                            TestStatus::Error(e) => ui.label(RichText::new(format!("✗ Couldn't connect: {e}")).color(RED)),
                            _ => ui.label(""),
                        };
                    });
                });
                if w.price.is_none() {
                    egui::Frame::new().fill(Color32::from_rgb(255, 246, 225)).corner_radius(10).inner_margin(12).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("To keep track of your spending, tell us the price — or say it's free.").color(INK));
                        ui.horizontal(|ui| {
                            let buf = match &mut self.price_edit {
                                Some((k, b)) if *k == i => b,
                                _ => {
                                    self.price_edit = Some((i, String::new()));
                                    &mut self.price_edit.as_mut().unwrap().1
                                }
                            };
                            ui.add(egui::TextEdit::singleline(buf).hint_text("e.g. 0.27 / 1.10").desired_width(160.0));
                            let b = buf.clone();
                            if ui.button("Save price").clicked() && !b.is_empty() {
                                st.writers[i].price = Some(format!("${b}"));
                                self.price_edit = None;
                            }
                            if ui.button("It's free").clicked() {
                                st.writers[i].price = Some("free".into());
                                self.price_edit = None;
                            }
                        });
                    });
                }
            });
            ui.add_space(4.0);
        }
        if let Some(i) = remove {
            st.writers.remove(i);
        }
        ui.horizontal(|ui| {
            if ui.button(RichText::new("＋  Add a helper").size(16.0)).clicked() {
                self.add_open = true;
            }
            if ui.button(RichText::new("Check my helpers work").size(16.0)).clicked() {
                st.test_team();
            }
        });

        ui.add_space(8.0);
        let arrow = if self.more_options { "▾" } else { "▸" };
        if ui.link(RichText::new(format!("{arrow} More options (optional)")).size(15.0)).clicked() {
            self.more_options = !self.more_options;
        }
        if self.more_options {
            Self::card(ui, |ui| {
                ui.label(RichText::new("How hard each helper thinks").strong());
                ui.label(RichText::new("More thinking can be slower and cost more. “Default” is fine for most texts.").color(SOFT));
                for i in 0..st.writers.len() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(st.writers[i].short().to_string()).color(INK));
                        for e in EFFORTS {
                            if ui.selectable_label(st.writers[i].effort == *e, *e).clicked() {
                                st.writers[i].effort = e.to_string();
                            }
                        }
                    });
                }
                ui.separator();
                ui.label(RichText::new("Backup helper").strong());
                ui.label(RichText::new(format!(
                    "If a paragraph gets stuck, {} rewrites single sentences. It costs more but is only used when needed.",
                    st.fallback.as_ref().map(|f| f.short()).unwrap_or("no one")
                )).color(SOFT));
                ui.separator();
                ui.label(RichText::new("What kind of text is this?").strong());
                ui.horizontal(|ui| {
                    if ui.selectable_label(st.profile == "general", "Everyday writing").clicked() { st.profile = "general" }
                    if ui.selectable_label(st.profile == "academic", "Academic paper").clicked() { st.profile = "academic" }
                });
            });
        }

        ui.add_space(14.0);
        let problems = st.problems();
        for p in &problems {
            ui.label(RichText::new(format!("⚠  {}", p.replace("Press p to enter one.", "Add its price above."))).color(AMBER));
        }
        ui.horizontal(|ui| {
            if ui.button(RichText::new("←  Back").size(16.0)).clicked() {
                self.setup_step = 0;
            }
            let start = ui.add_enabled(problems.is_empty(), egui::Button::new(RichText::new("✨  Start cleaning up").size(18.0).strong().color(Color32::WHITE)).fill(GREEN).corner_radius(12).min_size(egui::vec2(260.0, 50.0)));
            if start.clicked() {
                st.start_run();
            }
        });
    }

    // ---- step 3 --------------------------------------------------------------

    fn step_working(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let validating = st.phase == Phase::Validating;
        Self::title(
            ui,
            if validating { "Almost there: one last full check…" } else { "Cleaning up your text…" },
            "Helpers suggest rewrites. Each one is checked. Only rewrites that keep your meaning are used.",
        );
        // Overall progress: problems fixed out of problems found at the start.
        let total: usize = st.units.iter().map(|u| u.failing_at_start(&st.params)).sum::<usize>().max(1);
        let left: usize = st.units.iter().map(|u| u.failing(&st.params)).sum();
        let frac = if validating { 1.0 } else { 1.0 - left as f32 / total as f32 };
        Self::card(ui, |ui| {
            ui.add(egui::ProgressBar::new(frac.clamp(0.02, 1.0)).desired_height(16.0).fill(BLUE).corner_radius(8));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} of {total} problems fixed", total - left.min(total))).size(16.0).strong().color(INK));
                ui.label(RichText::new(format!("· round {} · {} spent so far", st.round, fmt_cost(st.cost))).color(SOFT));
            });
            if let Some(t) = st.tries.iter().rev().find(|t| !matches!(t.stage, Stage::Done(_))) {
                let w = st.writers.get(t.writer).map(|w| w.short()).unwrap_or("A helper");
                ui.label(RichText::new(format!("Right now: {w} is working on paragraph {} — {}…", t.unit + 1, plain_stage(t.stage))).italics().color(BLUE));
            }
        });
        ui.add_space(6.0);
        for u in &st.units {
            Self::card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon, head, col) = if u.frozen {
                        ("🔒", format!("Paragraph {} — code, left exactly as it is", u.index + 1), SOFT)
                    } else if u.passed {
                        ("✅", format!("Paragraph {} — done", u.index + 1), GREEN)
                    } else {
                        let n = u.failing(&st.params);
                        ("⏳", format!("Paragraph {} — fixing {n} thing{}", u.index + 1, if n == 1 { "" } else { "s" }), AMBER)
                    };
                    ui.label(RichText::new(icon).size(20.0));
                    ui.label(RichText::new(head).size(17.0).strong().color(col));
                });
                if !u.frozen && !u.passed {
                    let names: Vec<&str> = st.params.iter().zip(&u.scores).filter(|(p, s)| **s < p.floor).map(|(p, _)| plain_check(&p.id).0).collect();
                    ui.label(RichText::new(names.join(" · ")).color(SOFT));
                }
                if self.show_changes {
                    ui.label(diff_job(u.original(), u.best(), FontId::proportional(15.0), INK, GREEN, RED));
                } else {
                    ui.label(RichText::new(u.best()).size(15.0).color(INK));
                }
            });
            ui.add_space(4.0);
        }
        ui.checkbox(&mut self.show_changes, "Show what changed (green = added, red = removed)");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if st.stop_requested {
                ui.label(RichText::new("Stopping after this round…").color(AMBER));
            } else if Self::big_button(ui, "Stop and keep what's done", Color32::from_gray(90)).clicked() {
                st.stop_after_round();
            }
            if ui.link("Stop right now").clicked() {
                st.stop_now();
            }
        });
    }

    // ---- step 4 --------------------------------------------------------------

    fn step_done(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let pass = st.outcome == Some(Outcome::Pass);
        if pass {
            Self::title(ui, "✅  All done! Your text passed every check.", "Every rewrite kept your meaning, and the whole text passed all 31 checks.");
        } else {
            Self::title(ui, "⏸  Stopped early", "Here is the best version so far. It still means exactly what yours did, but some checks didn't pass yet.");
        }
        ui.columns(2, |c| {
            c[0].label(RichText::new("Before").size(16.0).strong().color(SOFT));
            Self::card(&mut c[0], |ui| {
                ui.label(tell_job(&st.input_text(), FontId::proportional(15.0), INK, MARK));
            });
            c[1].label(RichText::new("After").size(16.0).strong().color(GREEN));
            Self::card(&mut c[1], |ui| {
                ui.label(RichText::new(st.result_text()).size(15.0).color(INK));
            });
        });
        ui.label(RichText::new(format!(
            "Highlighted phrases were removed. {} words → {} words · cost {}",
            st.input_text().split_whitespace().count(),
            st.result_text().split_whitespace().count(),
            fmt_cost(st.cost)
        )).color(SOFT));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if Self::big_button(ui, "📋  Copy text", BLUE).clicked() {
                st.run_action(ActionId::Copy);
            }
            if ui.button(RichText::new("Save as a file").size(16.0)).clicked() {
                st.run_action(ActionId::Save);
            }
        });
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Clean up another text").size(15.0)).clicked() {
                self.setup_step = 0;
                st.back_to_setup(false);
            }
            if ui.button(RichText::new("Edit this and run again").size(15.0)).clicked() {
                self.setup_step = 0;
                st.back_to_setup(true);
            }
        });
        ui.add_space(10.0);
        let arrow = if self.show_checks { "▾" } else { "▸" };
        if ui.link(RichText::new(format!("{arrow} What did we check?")).size(15.0)).clicked() {
            self.show_checks = !self.show_checks;
        }
        if self.show_checks {
            Self::card(ui, |ui| {
                egui::Grid::new("s-checks").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                    for (k, p) in st.params.iter().enumerate() {
                        let ok = st.doc_score(k) >= p.floor;
                        let (name, meaning) = plain_check(&p.id);
                        ui.label(RichText::new(if ok { "✓" } else { "✗" }).color(if ok { GREEN } else { RED }).strong());
                        ui.label(RichText::new(name).color(INK)).on_hover_text(meaning);
                        ui.end_row();
                    }
                });
            });
        }
    }

    // ---- dialogs ---------------------------------------------------------------

    fn dialogs(&mut self, ctx: &egui::Context, st: &mut State) {
        if self.add_open {
            let r = egui::Modal::new(egui::Id::new("s-add")).show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(RichText::new("Add a helper").size(22.0).strong());
                ui.label(RichText::new("Pick one. If you're not sure, a cheap all-rounder is a good start.").color(SOFT));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    for m in CATALOG {
                        let on = st.writers.iter().any(|w| w.model == m.model);
                        let r = ui.add(egui::Button::new(
                            RichText::new(format!("{}   ·   {}{}", m.model.rsplit('/').next().unwrap_or(m.model), model_tag(m), if on { "   (already added)" } else { "" })).size(15.0),
                        ).min_size(egui::vec2(ui.available_width(), 36.0)));
                        if r.clicked() {
                            st.add_writer(m);
                            self.add_open = false;
                        }
                    }
                });
                if ui.button("Cancel").clicked() {
                    self.add_open = false;
                }
            });
            if r.should_close() {
                self.add_open = false;
            }
        }
        if self.help_open {
            let r = egui::Modal::new(egui::Id::new("s-help")).show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(RichText::new("How does this work?").size(22.0).strong());
                for (n, t) in [
                    ("1", "You paste your text. Code, quotes, numbers and links are protected and never change."),
                    ("2", "Helpers (AI models) suggest rewrites of one paragraph at a time."),
                    ("3", "A separate checker reads each rewrite. If it changed your meaning, it's thrown away."),
                    ("4", "Rewrites that keep the meaning are scored on 31 checks, like “no buzzwords” or “gets to the point”."),
                    ("5", "When every check passes on the whole text, you're done. You only ever get a version that means what yours did."),
                ] {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(n).strong().color(BLUE).size(18.0));
                        ui.label(RichText::new(t).size(15.0));
                    });
                }
                ui.separator();
                ui.label(RichText::new("Does it cost money?").strong());
                ui.label("Helpers and the checker are paid AI services. The app shows what it spends as it goes; small texts usually cost a few cents.");
                ui.label(RichText::new("Shortcuts: ⌘R start · ⌘K find any action · F8 focus on the text").color(SOFT).small());
                if ui.button("Got it").clicked() {
                    self.help_open = false;
                }
            });
            if r.should_close() {
                self.help_open = false;
            }
        }
        if self.palette_open {
            let mut chosen = None;
            let r = egui::Modal::new(egui::Id::new("s-palette")).show(ctx, |ui| {
                ui.set_width(440.0);
                chosen = palette_body(ui, &mut self.palette_q);
            });
            if r.should_close() {
                self.palette_open = false;
            }
            if let Some(a) = chosen {
                self.palette_open = false;
                match st.run_action(a) {
                    Some(ActionId::AddWriter) => self.add_open = true,
                    Some(ActionId::Help) => self.help_open = true,
                    Some(ActionId::WritingDesk) => self.focus = !self.focus,
                    _ => {}
                }
            }
        }
    }
}
