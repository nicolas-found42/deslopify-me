//! PROTOTYPE variant C (round 2) — "Guided Studio".
//!
//! Beginner-friendly but deeply detailed. A five-stage journey across the
//! top, an "Explain this" panel on the left that describes whatever you
//! hover, a plain-English live story of every attempt on the right, and a
//! rich centre: spotted phrases, helper cards with a readiness checklist,
//! an animated attempt pipeline, per-paragraph progress, a 31-check board,
//! an itemised final check, and a before/after report. A coach-mark tour
//! walks a first-time user through every region.

use crate::common::*;
use crate::state::*;
use eframe::egui::{self, Color32, FontId, Rect, Response, RichText, Stroke, pos2, vec2};

const BG: Color32 = Color32::from_rgb(244, 246, 251);
const CARD: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(28, 32, 48);
const SOFT: Color32 = Color32::from_rgb(100, 108, 130);
const LINE: Color32 = Color32::from_rgb(226, 230, 240);
const INDIGO: Color32 = Color32::from_rgb(88, 86, 214);
const TEAL: Color32 = Color32::from_rgb(20, 160, 150);
const AMBER: Color32 = Color32::from_rgb(220, 140, 20);
const ROSE: Color32 = Color32::from_rgb(214, 70, 90);
const MARK: Color32 = Color32::from_rgb(255, 230, 150);

pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::light();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = CARD;
    v.selection.bg_fill = Color32::from_rgb(220, 218, 255);
    v.window_corner_radius = egui::CornerRadius::same(14);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = egui::CornerRadius::same(8);
    }
    v
}

/// (key, title, what it is, why it matters)
const EXPLAIN: &[(&str, &str, &str, &str)] = &[
    ("stage1", "Step 1 · Your text", "Paste the text you want to improve. Yellow highlights show phrases that often make writing sound machine-made.", "Seeing the problems first helps you judge the result later."),
    ("stage2", "Step 2 · Your helpers", "Helpers are AI models that suggest rewrites. You choose which ones, how hard they think, and tell the app their price.", "Several cheap helpers working together usually beat one expensive one, and the app counts every cent."),
    ("stage3", "Step 3 · Watch it work", "Helpers rewrite one part at a time. Every attempt passes through safety checks, a meaning check and scoring. You can watch each one.", "Nothing is accepted on trust: an attempt that changes your meaning is thrown away."),
    ("stage4", "Step 4 · Final check", "When every part passes, the whole text is put back together and checked again from scratch.", "Two parts can pass alone but clash together, like both starting the same way."),
    ("stage5", "Step 5 · Your result", "Compare before and after, see what was removed, and copy or save the result.", "You always get the safest version: one that means exactly what yours did."),
    ("helper", "Helper", "An AI model that proposes a rewritten version of one part of your text. Helpers never decide anything.", "Keeping writing and judging separate stops a model from approving its own work."),
    ("checker", "Checker", "A separate AI that answers precise yes/no questions about the text, such as “Does this use buzzwords?”, with a confidence from 0 to 1.", "Its answers are turned into pass or fail by fixed rules, not by another prompt."),
    ("check", "Check", "One question about your writing, like “No buzzwords” or “Gets to the point”. There are 31.", "A text only passes when all 31 pass. A good average is not enough."),
    ("passline", "Pass line", "The lowest score a check accepts. The white tick on each bar is its pass line.", "Bars to the right of the tick pass. Scores near the line are re-checked so one shaky reading can't decide."),
    ("part", "Part", "Your text is split at paragraph breaks into parts of about 220 words. Each part is worked on separately.", "Small pieces get precise edits instead of a full rewrite."),
    ("protected", "Protected text", "Code, quotes, citations, links, numbers and headings. They must come back exactly the same.", "A part made only of protected text is never sent to a helper."),
    ("round", "Round", "One batch of attempts: every helper tries every unfinished part once.", "Rounds repeat until every part passes or you stop."),
    ("attempt", "Attempt", "One helper's rewrite of one part. It moves through the pipeline and stops at the first check it fails.", "Most attempts fail somewhere. That's normal and cheap."),
    ("pipeline", "The attempt pipeline", "Write → Safety check (numbers, code, nothing lost) → Meaning check (same claims, both directions) → Score (all 31 checks).", "Cheap checks run first, so bad attempts cost almost nothing."),
    ("story", "Live story", "Every attempt, told in plain words as it finishes: who tried what, where it stopped, and why.", "Lets you see why a run is slow or stuck without reading logs."),
    ("cost", "Cost", "Helpers charge per million tokens (about 750,000 words) read and written. The app adds up every call.", "You can stop at any time and keep the best safe version."),
    ("backup", "Backup helper", "A stronger model that rewrites single sentences when a part is stuck for two rounds.", "It's pricier, so it's only called when needed."),
    ("best", "Best version", "For each part, the attempt with the fewest failing checks that still kept your meaning.", "The final text is built from these."),
];

fn explain(key: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    EXPLAIN.iter().find(|e| e.0 == key)
}

const TOUR: &[(&str, &str, usize)] = &[
    ("Your journey", "These five steps take you from pasting text to taking the result. Green ticks show what's done; you can click any step you've reached.", 0),
    ("Explain this", "Hover anything with a dotted underline or ⓘ and this panel explains it in plain words. The glossary below lists every term.", 1),
    ("Your workspace", "The main area changes with each step. Right now it shows the step you're on.", 2),
    ("Live story", "While the helpers work, every attempt is told here as a short story: who tried what, and what happened.", 3),
    ("Need anything?", "⌘K finds any action by name. You can restart this tour from the top bar at any time.", 0),
];

#[derive(PartialEq, Clone, Copy)]
enum StoryFilter {
    All,
    Wins,
    Problems,
}

pub struct GuidedStudio {
    stage: usize,
    last_phase: Phase,
    hover: Option<&'static str>,
    shown: &'static str,
    tour: Option<usize>,
    regions: [Rect; 4],
    filter: StoryFilter,
    spot_mode: bool,
    picker: PickerState,
    palette_open: bool,
    palette_q: String,
    price_edit: Option<(usize, String)>,
    compare_changes: bool,
    focus_part: Option<usize>,
}

impl Default for GuidedStudio {
    fn default() -> Self {
        GuidedStudio {
            stage: 0,
            last_phase: Phase::Setup,
            hover: None,
            shown: "stage1",
            tour: Some(0),
            regions: [Rect::NOTHING; 4],
            filter: StoryFilter::All,
            spot_mode: true,
            picker: PickerState::default(),
            palette_open: false,
            palette_q: String::new(),
            price_edit: None,
            compare_changes: true,
            focus_part: None,
        }
    }
}

impl GuidedStudio {
    pub fn ui(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let ctx = ui.ctx().clone();
        // Follow the run: jump to the stage that matches what's happening.
        if st.phase != self.last_phase {
            self.stage = match st.phase {
                Phase::Setup => 0,
                Phase::Running => 2,
                Phase::Validating => 3,
                Phase::Result => 4,
            };
            if st.phase != Phase::Setup {
                self.tour = None;
            }
            self.last_phase = st.phase;
        }
        if palette_key(&ctx) {
            self.palette_open = !self.palette_open;
            self.palette_q.clear();
        }
        if let Some(a) = global_keys(&ctx, st) {
            self.act(st, a);
        }
        // Explainer shows what was hovered last frame, else the current stage.
        self.shown = self.hover.take().unwrap_or(["stage1", "stage2", "stage3", "stage4", "stage5"][self.stage]);

        self.journey(ui, st);
        self.story(ui, st);
        self.explainer(ui);
        let r = egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(18)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                match self.stage {
                    0 => self.s_text(ui, st),
                    1 => self.s_helpers(ui, st),
                    2 => self.s_work(ui, st),
                    3 => self.s_final(ui, st),
                    _ => self.s_result(ui, st),
                }
                ui.add_space(90.0);
            });
        });
        self.regions[2] = r.response.rect;
        self.windows(&ctx, st);
        self.tour_overlay(&ctx);
    }

    fn act(&mut self, st: &mut State, a: ActionId) {
        match st.run_action(a) {
            Some(ActionId::AddWriter) => {
                self.picker.open = true;
                self.picker.for_fallback = false;
            }
            Some(ActionId::Help) => self.tour = Some(0),
            Some(ActionId::WritingDesk) => self.stage = 0,
            _ => {}
        }
    }

    /// Mark a widget as explainable: hovering it fills the Explain panel.
    fn tip(&mut self, r: &Response, key: &'static str) {
        if r.hovered() {
            self.hover = Some(key);
        }
    }

    fn term(&mut self, ui: &mut egui::Ui, text: &str, key: &'static str) {
        let r = ui.add(egui::Label::new(RichText::new(format!("{text} ⓘ")).color(INDIGO).underline()).sense(egui::Sense::hover()));
        self.tip(&r, key);
    }

    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
        egui::Frame::new().fill(CARD).corner_radius(12).inner_margin(16).stroke(Stroke::new(1.0, LINE)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
    }

    fn h(ui: &mut egui::Ui, t: &str) {
        ui.label(RichText::new(t).size(17.0).strong().color(INK));
    }

    // ---- journey bar -------------------------------------------------------------

    fn journey(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let r = egui::Panel::top("g-journey").frame(egui::Frame::new().fill(CARD).inner_margin(egui::Margin::symmetric(16, 10)).stroke(Stroke::new(1.0, LINE))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("◐ Deslop Studio").size(19.0).strong().color(INDIGO));
                ui.add_space(14.0);
                let n_problems = st.problems().len();
                let reached = match st.phase {
                    Phase::Setup => 1,
                    Phase::Running => 2,
                    Phase::Validating => 3,
                    Phase::Result => 4,
                };
                let subs = [
                    format!("{} words", st.draft.split_whitespace().count()),
                    if n_problems == 0 { format!("{} ready", st.writers.len()) } else { format!("{n_problems} to fix") },
                    if st.phase == Phase::Setup { "not started".into() } else { format!("round {}", st.round) },
                    match st.phase { Phase::Validating => "checking…".into(), Phase::Result => "done".into(), _ => "waiting".into() },
                    st.outcome.map(|o| o.label().to_string()).unwrap_or_else(|| "—".into()),
                ];
                let names = ["Your text", "Your helpers", "Watch it work", "Final check", "Your result"];
                for i in 0..5 {
                    let done = i < reached && !(i == 1 && n_problems > 0) || (st.phase == Phase::Result && i < 4);
                    let cur = i == self.stage;
                    let enabled = i <= reached;
                    let (fill, fg) = if cur { (INDIGO, Color32::WHITE) } else if done { (Color32::from_rgb(225, 245, 238), TEAL) } else { (BG, SOFT) };
                    let warn = i == 1 && n_problems > 0;
                    let txt = format!("{} {}\n{}", if done && !cur { "✓".to_string() } else { (i + 1).to_string() }, names[i], subs[i]);
                    let b = egui::Button::new(RichText::new(txt).color(if warn && !cur { AMBER } else { fg })).fill(fill).min_size(vec2(150.0, 44.0));
                    let resp = ui.add_enabled(enabled, b);
                    self.tip(&resp, ["stage1", "stage2", "stage3", "stage4", "stage5"][i]);
                    if resp.clicked() {
                        self.stage = i;
                    }
                    if i < 4 {
                        ui.label(RichText::new("→").color(SOFT));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⌘K").on_hover_text("Find any action").clicked() {
                        self.palette_open = true;
                    }
                    if ui.button("🧭 Take the tour").clicked() {
                        self.tour = Some(0);
                    }
                });
            });
        });
        self.regions[0] = r.response.rect;
    }

    // ---- left: explainer + glossary ------------------------------------------------

    fn explainer(&mut self, ui: &mut egui::Ui) {
        let r = egui::Panel::left("g-explain").exact_size(290.0).frame(egui::Frame::new().fill(BG).inner_margin(14)).show(ui, |ui| {
            ui.label(RichText::new("EXPLAIN THIS").small().strong().color(SOFT));
            if let Some((_, title, what, why)) = explain(self.shown) {
                egui::Frame::new().fill(Color32::from_rgb(238, 237, 255)).corner_radius(12).inner_margin(14).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(*title).size(17.0).strong().color(INDIGO));
                    ui.label(RichText::new(*what).color(INK));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Why it matters").small().strong().color(SOFT));
                    ui.label(RichText::new(*why).color(SOFT));
                });
            }
            ui.add_space(10.0);
            ui.label(RichText::new("GLOSSARY").small().strong().color(SOFT));
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (key, title, _, _) in EXPLAIN.iter().skip(5) {
                    let sel = self.shown == *key;
                    let r = ui.selectable_label(sel, RichText::new(*title).color(if sel { INDIGO } else { INK }));
                    self.tip(&r, key);
                }
            });
        });
        self.regions[1] = r.response.rect;
    }

    // ---- right: live story ------------------------------------------------------------

    fn story(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let r = egui::Panel::right("g-story").exact_size(330.0).frame(egui::Frame::new().fill(CARD).inner_margin(14).stroke(Stroke::new(1.0, LINE))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let r = ui.label(RichText::new("📖 Live story").size(17.0).strong().color(INK));
                self.tip(&r, "story");
            });
            ui.horizontal(|ui| {
                for (f, n) in [(StoryFilter::All, "Everything"), (StoryFilter::Wins, "Improvements"), (StoryFilter::Problems, "Problems")] {
                    if ui.selectable_label(self.filter == f, n).clicked() {
                        self.filter = f;
                    }
                }
            });
            ui.separator();
            if st.tries.is_empty() {
                ui.label(RichText::new("Nothing yet. When the helpers start, each attempt will appear here as a short story.").color(SOFT));
                return;
            }
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                let mut last_round = 0;
                let mut select = None;
                for t in &st.tries {
                    let keep = match self.filter {
                        StoryFilter::All => true,
                        StoryFilter::Wins => t.improved,
                        StoryFilter::Problems => matches!(t.stage, Stage::Done(e) if e != Ending::Scored),
                    };
                    if !keep {
                        continue;
                    }
                    if t.round != last_round {
                        last_round = t.round;
                        ui.label(RichText::new(format!("Round {}", t.round)).small().strong().color(SOFT));
                    }
                    let w = st.writers.get(t.writer).map(|w| w.short()).unwrap_or("a helper");
                    let (icon, col) = match t.stage {
                        Stage::Done(Ending::Scored) if t.improved => ("⭐", TEAL),
                        Stage::Done(Ending::Scored) => ("✔", TEAL),
                        Stage::Done(_) => ("✗", ROSE),
                        _ => ("⏳", INDIGO),
                    };
                    let body = match t.stage {
                        Stage::Done(Ending::Scored) if t.improved => format!("{w} rewrote part {} ({}). It kept the meaning and is the new best version — {} checks left to pass.", t.unit + 1, t.focus, t.failing_after),
                        Stage::Done(Ending::Scored) => format!("{w} rewrote part {} ({}). Meaning kept, but it wasn't better than the current best.", t.unit + 1, t.focus),
                        Stage::Done(e) => format!("{w} tried part {} ({}). Thrown away: {}. {}", t.unit + 1, t.focus, plain_ending(e), if e == Ending::Meaning || e == Ending::Gates { t.note.clone() } else { String::new() }),
                        s => format!("{w} is working on part {} ({}): {}…", t.unit + 1, t.focus, plain_stage(s)),
                    };
                    let r = egui::Frame::new().fill(if st.selected_try == Some(t.id) { Color32::from_rgb(238, 237, 255) } else { CARD }).corner_radius(8).inner_margin(6).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(icon).color(col));
                            ui.add(egui::Label::new(RichText::new(body).color(INK).size(13.0)).wrap());
                        });
                    }).response.interact(egui::Sense::click());
                    if r.clicked() {
                        select = Some(t.id);
                    }
                }
                if let Some(id) = select {
                    st.selected_try = Some(id);
                    self.focus_part = Some(st.tries[id].unit);
                }
            });
        });
        self.regions[3] = r.response.rect;
    }

    // ---- stage 1: your text --------------------------------------------------------------

    fn s_text(&mut self, ui: &mut egui::Ui, st: &mut State) {
        ui.label(RichText::new("Your text").size(26.0).strong().color(INK));
        ui.label(RichText::new("Paste it below. Highlighted phrases are what the checks will most likely flag.").color(SOFT));
        ui.horizontal(|ui| {
            if ui.selectable_label(self.spot_mode, "👀 Show spotted phrases").clicked() { self.spot_mode = true }
            if ui.selectable_label(!self.spot_mode, "✏️ Edit text").clicked() { self.spot_mode = false }
            if ui.button("📂 Open a file").clicked() { st.run_action(ActionId::LoadFile); }
        });
        ui.columns(2, |c| {
            Self::card(&mut c[0], |ui| {
                if self.spot_mode {
                    ui.label(tell_job(&st.draft, FontId::proportional(16.0), INK, MARK));
                } else {
                    ui.add(egui::TextEdit::multiline(&mut st.draft).font(FontId::proportional(16.0)).desired_rows(16).desired_width(f32::INFINITY).frame(egui::Frame::NONE));
                }
            });
            let spotted = tells_in(&st.draft);
            Self::card(&mut c[1], |ui| {
                Self::h(ui, &format!("{} phrases spotted", spotted.len()));
                for (phrase, kind, why) in spotted {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new("●").color(AMBER));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("“{phrase}”")).italics().color(INK));
                            ui.label(RichText::new(format!("{kind} — {why}")).small().color(SOFT));
                        });
                    });
                }
            });
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                Self::h(ui, "How your text will be split");
                self.term(ui, "parts", "part");
                self.term(ui, "protected text", "protected");
            });
            ui.horizontal_wrapped(|ui| {
                for u in &st.units {
                    egui::Frame::new().fill(if u.frozen { Color32::from_gray(238) } else { Color32::from_rgb(238, 237, 255) }).corner_radius(8).inner_margin(10).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("Part {}", u.index + 1)).strong().color(if u.frozen { SOFT } else { INDIGO }));
                            ui.label(RichText::new(if u.frozen { format!("🔒 code · {} words · never changed", u.words()) } else { format!("{} words · {} spotted", u.words(), tells_in(u.original()).len()) }).small().color(SOFT));
                        });
                    });
                }
            });
        });
        ui.add_space(8.0);
        if ui.add(egui::Button::new(RichText::new("Next: choose your helpers →").size(16.0).strong().color(Color32::WHITE)).fill(INDIGO).min_size(vec2(260.0, 44.0))).clicked() {
            self.stage = 1;
        }
    }

    // ---- stage 2: helpers ---------------------------------------------------------------------

    fn s_helpers(&mut self, ui: &mut egui::Ui, st: &mut State) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Your helpers").size(26.0).strong().color(INK));
            self.term(ui, "what's a helper?", "helper");
        });
        ui.label(RichText::new("Each helper suggests rewrites. A separate checker judges them, so helpers never approve their own work.").color(SOFT));
        let running = st.phase != Phase::Setup;
        ui.columns(2, |c| {
            let mut remove = None;
            for i in 0..st.writers.len() {
                let w = st.writers[i].clone();
                let col = i % 2;
                Self::card(&mut c[col], |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 20.0, provider_color(w.provider()));
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "🤖", FontId::proportional(18.0), Color32::WHITE);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(w.short()).size(16.0).strong().color(INK));
                            ui.label(RichText::new(format!("via {} · {}", w.provider(), CATALOG.iter().find(|m| m.model == w.model).map(model_tag).unwrap_or(""))).small().color(SOFT));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if ui.add_enabled(!running, egui::Button::new("Remove").small()).clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                    ui.separator();
                    egui::Grid::new(("g-h", i)).num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                        ui.label(RichText::new("Thinking").color(SOFT));
                        ui.horizontal(|ui| {
                            for e in EFFORTS {
                                if ui.selectable_label(st.writers[i].effort == *e, *e).clicked() {
                                    st.writers[i].effort = e.to_string();
                                }
                            }
                        });
                        ui.end_row();
                        let r = ui.label(RichText::new("Price ⓘ").color(SOFT));
                        self.tip(&r, "cost");
                        ui.horizontal(|ui| match &mut self.price_edit {
                            Some((k, buf)) if *k == i => {
                                ui.add(egui::TextEdit::singleline(buf).desired_width(110.0).hint_text("0.27 / 1.10"));
                                if ui.button("Save").clicked() {
                                    st.writers[i].price = Some(if buf.is_empty() { "free".into() } else { format!("${buf}") });
                                    self.price_edit = None;
                                }
                            }
                            _ => match &w.price {
                                Some(p) => {
                                    ui.label(RichText::new(format!("{p} per million tokens in / out")).color(INK));
                                    if ui.small_button("change").clicked() {
                                        self.price_edit = Some((i, String::new()));
                                    }
                                }
                                None => {
                                    ui.label(RichText::new("⚠ unknown").color(AMBER));
                                    if ui.small_button("enter price").clicked() {
                                        self.price_edit = Some((i, String::new()));
                                    }
                                    if ui.small_button("it's free").clicked() {
                                        st.writers[i].price = Some("free".into());
                                    }
                                }
                            },
                        });
                        ui.end_row();
                        ui.label(RichText::new("Connection").color(SOFT));
                        match &w.test {
                            TestStatus::Ok(ms) => ui.label(RichText::new(format!("✓ answered in {ms} ms")).color(TEAL)),
                            TestStatus::Error(e) => ui.label(RichText::new(format!("✗ {e}")).color(ROSE)),
                            _ => ui.label(RichText::new("not tested yet").color(SOFT)),
                        };
                        ui.end_row();
                    });
                });
                c[col].add_space(8.0);
            }
            if let Some(i) = remove {
                st.writers.remove(i);
            }
            let col = st.writers.len() % 2;
            Self::card(&mut c[col], |ui| {
                ui.vertical_centered(|ui| {
                    if ui.add_enabled(!running, egui::Button::new(RichText::new("＋ Add a helper").size(16.0))).clicked() {
                        self.picker.open = true;
                        self.picker.for_fallback = false;
                    }
                    ui.label(RichText::new("Tip: two or three cheap helpers from different providers work well.").small().color(SOFT));
                });
            });
        });
        ui.add_space(8.0);
        ui.columns(3, |c| {
            Self::card(&mut c[0], |ui| {
                let r = ui.label(RichText::new("🛟 Backup helper ⓘ").size(15.0).strong().color(INK));
                self.tip(&r, "backup");
                ui.label(RichText::new(st.fallback.as_ref().map(|f| f.short().to_string()).unwrap_or_else(|| "none".into())).color(INDIGO));
                ui.label(RichText::new("Steps in after 2 rounds without progress, one sentence at a time.").small().color(SOFT));
                if ui.small_button("Choose another").clicked() {
                    self.picker.open = true;
                    self.picker.for_fallback = true;
                }
            });
            Self::card(&mut c[1], |ui| {
                ui.label(RichText::new("📄 Kind of text").size(15.0).strong().color(INK));
                if ui.radio(st.profile == "general", "Everyday writing").clicked() { st.profile = "general" }
                if ui.radio(st.profile == "academic", "Academic paper").clicked() { st.profile = "academic" }
                ui.label(RichText::new("Academic mode keeps hedges, citations and field terms more strictly.").small().color(SOFT));
            });
            Self::card(&mut c[2], |ui| {
                let r = ui.label(RichText::new("💰 Expected cost ⓘ").size(15.0).strong().color(INK));
                self.tip(&r, "cost");
                let words = st.draft.split_whitespace().count() as f32;
                ui.label(RichText::new(format!("about ${:.2} – ${:.2}", words * 0.0002, words * 0.0006)).size(18.0).color(INK));
                ui.label(RichText::new("for a text this long with this team. You can stop any time.").small().color(SOFT));
            });
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::h(ui, "Ready to start?");
            let has_text = !st.draft.trim().is_empty();
            let has_team = !st.writers.is_empty();
            let priced = st.writers.iter().all(|w| w.price.is_some());
            let tested = st.writers.iter().all(|w| matches!(w.test, TestStatus::Ok(_)));
            for (ok, t, optional) in [
                (has_text, "Text pasted", false),
                (has_team, "At least one helper", false),
                (priced, "Every helper has a price", false),
                (tested, "Helpers tested (optional)", true),
            ] {
                let (i, c) = if ok { ("✓", TEAL) } else if optional { ("○", SOFT) } else { ("✗", ROSE) };
                ui.label(RichText::new(format!("{i}  {t}")).color(c));
            }
            ui.horizontal(|ui| {
                if ui.button("📡 Test my helpers").clicked() {
                    st.test_team();
                }
                let go = ui.add_enabled(st.problems().is_empty(), egui::Button::new(RichText::new("▶  Start").size(16.0).strong().color(Color32::WHITE)).fill(TEAL).min_size(vec2(200.0, 40.0)));
                if go.clicked() {
                    st.start_run();
                }
            });
        });
    }

    // ---- stage 3: watch it work ---------------------------------------------------------------------

    fn s_work(&mut self, ui: &mut egui::Ui, st: &mut State) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Watch it work").size(26.0).strong().color(INK));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if st.phase == Phase::Running {
                    if ui.button(RichText::new("■ Stop now").color(ROSE)).on_hover_text("Ends at once; you keep the best safe version.").clicked() {
                        st.stop_now();
                    }
                    let t = if st.stop_requested { "Stopping after this round…" } else { "⏸ Stop after this round" };
                    if ui.button(t).clicked() {
                        st.stop_after_round();
                    }
                }
            });
        });
        // KPI tiles
        let improvements = st.tries.iter().filter(|t| t.improved).count();
        let passing = 31 - st.failing_params();
        ui.columns(5, |c| {
            let tiles = [
                ("round", st.round.to_string(), "Round", "batches of attempts"),
                ("attempt", st.tries.len().to_string(), "Attempts", "rewrites suggested"),
                ("best", improvements.to_string(), "Improvements", "kept as new best"),
                ("check", format!("{passing}/31"), "Checks passing", "on the weakest part"),
                ("cost", fmt_cost(st.cost), "Spent", "so far, all helpers"),
            ];
            for (i, (key, v, name, cap)) in tiles.iter().enumerate() {
                let r = Self::card(&mut c[i], |ui| {
                    ui.label(RichText::new(v).size(24.0).strong().color(INK));
                    ui.label(RichText::new(*name).strong().color(SOFT));
                    ui.label(RichText::new(*cap).small().color(SOFT));
                });
                self.tip(&r.response, key);
            }
        });
        ui.add_space(8.0);
        // Pipeline diagram with live tokens
        let r = Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                Self::h(ui, "The attempt pipeline");
                ui.label(RichText::new("every rewrite travels left to right and stops at the first check it fails").small().color(SOFT));
            });
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), egui::Sense::hover());
            let p = ui.painter_at(rect);
            let names = ["✍️  Helper writes", "🛡  Safety check", "🔍  Quick check", "⚖️  Meaning check", "📊  Scored"];
            let caps = ["a new version", "numbers & code untouched", "flagged problem gone?", "same claims, both ways", "all 31 checks"];
            let reached = st.stage_counts();
            let ends = st.ending_counts();
            let get = |e: Ending| ends.iter().find(|(x, _)| *x == e).map(|(_, n)| *n).unwrap_or(0);
            let drops = [
                (get(Ending::WriterError), "helper failed"),
                (get(Ending::Gates) + get(Ending::Duplicate) + get(Ending::NoVariant), "broke a rule or no change"),
                (get(Ending::Screened), "problem still there"),
                (get(Ending::Meaning), "meaning changed"),
                (get(Ending::Scored), "fully scored"),
            ];
            let bw = rect.width() / 5.0;
            for i in 0..5 {
                let b = Rect::from_min_size(pos2(rect.left() + bw * i as f32 + 6.0, rect.top() + 6.0), vec2(bw - 28.0, 62.0));
                p.rect_filled(b, 10, Color32::from_rgb(245, 245, 255));
                p.rect_stroke(b, 10, Stroke::new(1.0, Color32::from_rgb(210, 208, 250)), egui::StrokeKind::Inside);
                p.text(b.left_top() + vec2(10.0, 8.0), egui::Align2::LEFT_TOP, names[i], FontId::proportional(13.0), INK);
                p.text(b.left_top() + vec2(10.0, 28.0), egui::Align2::LEFT_TOP, caps[i], FontId::proportional(11.0), SOFT);
                p.text(b.right_bottom() - vec2(10.0, 8.0), egui::Align2::RIGHT_BOTTOM, reached[i].to_string(), FontId::proportional(18.0), INDIGO);
                if i < 4 {
                    p.arrow(b.right_center() + vec2(2.0, 0.0), vec2(18.0, 0.0), Stroke::new(2.0, INDIGO.gamma_multiply(0.6)));
                }
                let (n, why) = drops[i];
                let col = if i == 4 { TEAL } else { ROSE };
                p.text(b.center_bottom() + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, format!("{} {n} {why}", if i == 4 { "✔" } else { "↓" }), FontId::proportional(11.0), if n > 0 { col } else { SOFT });
            }
            // live tokens: one dot per in-flight attempt, sitting in its station
            for t in st.tries.iter().filter(|t| !matches!(t.stage, Stage::Done(_))) {
                let i = t.stage.step();
                let x = rect.left() + bw * i as f32 + 16.0 + ((t.id * 23) % ((bw - 50.0) as usize).max(1)) as f32;
                let y = rect.top() + 118.0 + ((t.id % 3) as f32) * 9.0 + (st.wall() * 5.0 + t.id as f32).sin() * 2.0;
                p.circle_filled(pos2(x, y), 5.0, provider_color(st.writers.get(t.writer).map(|w| w.provider()).unwrap_or("")));
            }
            p.text(rect.left_bottom() + vec2(6.0, -2.0), egui::Align2::LEFT_BOTTOM, "● live attempts, coloured by helper", FontId::proportional(10.0), SOFT);
        });
        self.tip(&r.response, "pipeline");
        ui.add_space(8.0);
        // Per-part progress
        ui.horizontal(|ui| {
            Self::h(ui, "Parts");
            self.term(ui, "best version", "best");
            ui.checkbox(&mut self.compare_changes, "show changes");
        });
        for u in &st.units {
            let focused = self.focus_part == Some(u.index);
            let r = egui::Frame::new().fill(CARD).corner_radius(12).inner_margin(14).stroke(Stroke::new(if focused { 2.0 } else { 1.0 }, if focused { INDIGO } else { LINE })).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (txt, col) = if u.frozen { ("🔒 protected, untouched".to_string(), SOFT) } else if u.passed { ("✅ passes all 31 checks".to_string(), TEAL) } else { (format!("⏳ {} checks still below the pass line", u.failing(&st.params)), AMBER) };
                    ui.label(RichText::new(format!("Part {}", u.index + 1)).strong().color(INK));
                    ui.label(RichText::new(txt).color(col));
                    if !u.frozen {
                        let live = st.tries.iter().filter(|t| t.unit == u.index && !matches!(t.stage, Stage::Done(_))).count();
                        let n = st.tries.iter().filter(|t| t.unit == u.index).count();
                        ui.label(RichText::new(format!("· {n} attempts, {live} in progress")).small().color(SOFT));
                    }
                });
                if !u.frozen && !u.passed {
                    ui.horizontal_wrapped(|ui| {
                        for (p, s) in st.params.iter().zip(&u.scores).filter(|(p, s)| **s < p.floor) {
                            egui::Frame::new().fill(Color32::from_rgb(255, 240, 225)).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                                ui.label(RichText::new(format!("{} {:.2}/{:.2}", plain_check(&p.id).0, s, p.floor)).small().color(AMBER));
                            });
                        }
                    });
                }
                let job = if self.compare_changes { diff_job(u.original(), u.best(), FontId::proportional(15.0), INK, TEAL, ROSE) } else { plain_job(u.best(), FontId::proportional(15.0), INK) };
                ui.label(job);
            });
            if r.response.interact(egui::Sense::click()).clicked() {
                self.focus_part = Some(u.index);
            }
            ui.add_space(6.0);
        }
        ui.add_space(6.0);
        self.check_board(ui, st);
    }

    fn check_board(&mut self, ui: &mut egui::Ui, st: &State) {
        ui.horizontal(|ui| {
            Self::h(ui, "The 31 checks");
            self.term(ui, "what's a check?", "check");
            self.term(ui, "pass line", "passline");
        });
        let groups = ["structure", "format", "lexical", "rhetoric", "style", "meaning"];
        ui.columns(3, |c| {
            for (gi, g) in groups.iter().enumerate() {
                let col = gi % 3;
                Self::card(&mut c[col], |ui| {
                    ui.label(RichText::new(plain_group(g)).strong().color(INDIGO));
                    for (k, p) in st.params.iter().enumerate() {
                        if p.group != *g {
                            continue;
                        }
                        let s = if st.phase == Phase::Setup { f32::NAN } else { st.doc_score(k) };
                        let ok = s >= p.floor;
                        let (name, meaning) = plain_check(&p.id);
                        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::hover());
                        let pa = ui.painter_at(rect);
                        pa.text(rect.left_top(), egui::Align2::LEFT_TOP, name, FontId::proportional(12.0), if s.is_finite() && !ok { ROSE } else { INK });
                        let bar = Rect::from_min_max(pos2(rect.left(), rect.top() + 18.0), pos2(rect.right() - 36.0, rect.top() + 25.0));
                        pa.rect_filled(bar, 4, Color32::from_gray(232));
                        if s.is_finite() {
                            let mut f = bar;
                            f.set_width(bar.width() * s.clamp(0.0, 1.0));
                            pa.rect_filled(f, 4, if ok { TEAL } else { ROSE });
                            pa.text(pos2(rect.right(), bar.center().y), egui::Align2::RIGHT_CENTER, if ok { "pass" } else { "below" }, FontId::proportional(10.0), if ok { TEAL } else { ROSE });
                        }
                        let fx = bar.left() + bar.width() * p.floor;
                        pa.line_segment([pos2(fx, bar.top() - 3.0), pos2(fx, bar.bottom() + 3.0)], Stroke::new(2.0, INK));
                        resp.on_hover_text(format!("{meaning}\n\nScore {} · pass line {:.2}\nIf it fails, helpers are told: {}", if s.is_finite() { format!("{s:.2}") } else { "—".into() }, p.floor, p.fix));
                    }
                });
                c[col].add_space(8.0);
            }
        });
    }

    // ---- stage 4: final check ------------------------------------------------------------

    fn s_final(&mut self, ui: &mut egui::Ui, st: &mut State) {
        ui.label(RichText::new("Final check").size(26.0).strong().color(INK));
        ui.label(RichText::new("Every part passed on its own. Now the whole text is put back together and checked again from scratch.").color(SOFT));
        let t = st.wall();
        Self::card(ui, |ui| {
            let items = [
                "Putting the parts back together, with your original spacing",
                "Making sure code, quotes, numbers and links are exactly as before",
                "Reading all 31 checks again on the whole text",
                "Re-checking any score that sits close to its pass line",
                "Comparing the meaning with your original, as a whole",
            ];
            let done_upto = if st.phase == Phase::Result { 5 } else { ((t * 2.0) as usize) % 6 };
            for (i, it) in items.iter().enumerate() {
                let (icon, c) = if i < done_upto { ("✓", TEAL) } else if i == done_upto { ("◌", INDIGO) } else { ("○", SOFT) };
                ui.label(RichText::new(format!("{icon}  {it}")).size(16.0).color(c));
            }
        });
        ui.add_space(8.0);
        self.check_board(ui, st);
    }

    // ---- stage 5: result ------------------------------------------------------------------------

    fn s_result(&mut self, ui: &mut egui::Ui, st: &mut State) {
        let pass = st.outcome == Some(Outcome::Pass);
        egui::Frame::new().fill(if pass { Color32::from_rgb(225, 247, 240) } else { Color32::from_rgb(255, 241, 225) }).corner_radius(14).inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(if pass { "✅  Passed: every check, meaning kept" } else { "⏸  Stopped before the final check" }).size(24.0).strong().color(if pass { TEAL } else { AMBER }));
            ui.label(RichText::new(if pass {
                "All 31 checks passed on the whole text, nothing protected changed, and the checker confirmed the meaning matches your original in both directions."
            } else {
                "This is the best version so far. Every part of it kept your meaning, but not every check passed yet. You can run again from here."
            }).color(INK));
        });
        ui.add_space(8.0);
        ui.columns(4, |c| {
            let before = st.input_text().split_whitespace().count();
            let after = st.result_text().split_whitespace().count();
            let tiles = [
                (format!("{before} → {after}"), "words", format!("{}% shorter", 100 - after * 100 / before.max(1))),
                (st.round.to_string(), "rounds", format!("{} attempts", st.tries.len())),
                (st.tries.iter().filter(|t| t.improved).count().to_string(), "improvements kept", format!("{} thrown away", st.tries.iter().filter(|t| matches!(t.stage, Stage::Done(e) if e != Ending::Scored)).count())),
                (fmt_cost(st.cost), "total cost", "all helpers + checker".into()),
            ];
            for (i, (v, n, sub)) in tiles.iter().enumerate() {
                Self::card(&mut c[i], |ui| {
                    ui.label(RichText::new(v).size(22.0).strong().color(INK));
                    ui.label(RichText::new(*n).strong().color(SOFT));
                    ui.label(RichText::new(sub).small().color(SOFT));
                });
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            Self::h(ui, "Before and after");
            ui.checkbox(&mut self.compare_changes, "mark changes in the result");
        });
        ui.columns(2, |c| {
            Self::card(&mut c[0], |ui| {
                ui.label(RichText::new("Before (phrases removed are highlighted)").small().strong().color(SOFT));
                ui.label(tell_job(&st.input_text(), FontId::proportional(15.0), INK, MARK));
            });
            Self::card(&mut c[1], |ui| {
                ui.label(RichText::new("After").small().strong().color(TEAL));
                for u in &st.units {
                    let job = if self.compare_changes && !u.frozen { diff_job(u.original(), u.best(), FontId::proportional(15.0), INK, TEAL, ROSE) } else { unit_job(st, u, FontId::proportional(15.0), INK, TEAL, ROSE) };
                    ui.label(job);
                }
            });
        });
        ui.add_space(8.0);
        Self::card(ui, |ui| {
            Self::h(ui, "What was removed");
            let removed: Vec<_> = TELLS.iter().filter(|t| st.input_text().contains(t.0) && !st.result_text().contains(t.0)).collect();
            for (phrase, kind, _) in &removed {
                ui.label(RichText::new(format!("✂  “{phrase}”  — {kind}")).color(INK));
            }
            if removed.is_empty() {
                ui.label(RichText::new("Nothing yet.").color(SOFT));
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("📋 Copy result").size(16.0).strong().color(Color32::WHITE)).fill(INDIGO).min_size(vec2(180.0, 42.0))).clicked() {
                st.run_action(ActionId::Copy);
            }
            if ui.button(RichText::new("💾 Save as file").size(15.0)).clicked() {
                st.run_action(ActionId::Save);
            }
            if ui.button(RichText::new("✏️ Edit this and run again").size(15.0)).clicked() {
                st.back_to_setup(true);
            }
            if ui.button(RichText::new("🆕 Start fresh").size(15.0)).clicked() {
                st.back_to_setup(false);
            }
        });
        ui.add_space(8.0);
        self.check_board(ui, st);
    }

    // ---- windows and the tour ---------------------------------------------------------------------

    fn windows(&mut self, ctx: &egui::Context, st: &mut State) {
        if self.picker.open {
            let r = egui::Modal::new(egui::Id::new("g-picker")).show(ctx, |ui| {
                ui.set_width(680.0);
                ui.label(RichText::new(if self.picker.for_fallback { "Choose a backup helper" } else { "Add helpers" }).size(20.0).strong());
                ui.label(RichText::new("Tick one or more. “Context” is how much text a model can read at once; prices are per million tokens read / written.").color(SOFT));
                picker_body(ui, st, &mut self.picker);
            });
            if r.should_close() {
                self.picker.open = false;
            }
        }
        if self.palette_open {
            let mut chosen = None;
            let r = egui::Modal::new(egui::Id::new("g-palette")).show(ctx, |ui| {
                ui.set_width(440.0);
                chosen = palette_body(ui, &mut self.palette_q);
            });
            if r.should_close() {
                self.palette_open = false;
            }
            if let Some(a) = chosen {
                self.palette_open = false;
                self.act(st, a);
            }
        }
    }

    fn tour_overlay(&mut self, ctx: &egui::Context) {
        let Some(step) = self.tour else { return };
        let (title, body, region) = TOUR[step];
        let target = self.regions[region];
        let screen = ctx.content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("g-tour-dim"));
        let p = ctx.layer_painter(layer);
        // Dim everything except the target region.
        let dim = Color32::from_black_alpha(130);
        p.rect_filled(Rect::from_min_max(screen.min, pos2(screen.max.x, target.min.y)), 0, dim);
        p.rect_filled(Rect::from_min_max(pos2(screen.min.x, target.max.y), screen.max), 0, dim);
        p.rect_filled(Rect::from_min_max(pos2(screen.min.x, target.min.y), pos2(target.min.x, target.max.y)), 0, dim);
        p.rect_filled(Rect::from_min_max(pos2(target.max.x, target.min.y), pos2(screen.max.x, target.max.y)), 0, dim);
        p.rect_stroke(target.shrink(2.0), 12, Stroke::new(3.0, Color32::from_rgb(255, 200, 60)), egui::StrokeKind::Inside);
        let anchor = if target.center().x < screen.center().x { target.right_top() + vec2(20.0, 30.0) } else { target.left_top() + vec2(-380.0, 30.0) };
        let anchor = if target.height() < 120.0 { target.center_bottom() + vec2(-180.0, 20.0) } else { anchor };
        egui::Area::new(egui::Id::new("g-tour")).order(egui::Order::Tooltip).fixed_pos(anchor).show(ctx, |ui| {
            egui::Frame::new().fill(CARD).corner_radius(14).inner_margin(18).shadow(egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(60) }).show(ui, |ui| {
                ui.set_width(340.0);
                ui.label(RichText::new(format!("Tour · {} of {}", step + 1, TOUR.len())).small().color(SOFT));
                ui.label(RichText::new(title).size(19.0).strong().color(INDIGO));
                ui.label(RichText::new(body).color(INK));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if step > 0 && ui.button("← Back").clicked() {
                        self.tour = Some(step - 1);
                    }
                    let last = step + 1 == TOUR.len();
                    if ui.add(egui::Button::new(RichText::new(if last { "Start using it" } else { "Next →" }).color(Color32::WHITE)).fill(INDIGO)).clicked() {
                        self.tour = if last { None } else { Some(step + 1) };
                    }
                    if !last && ui.link("Skip tour").clicked() {
                        self.tour = None;
                    }
                });
            });
        });
    }
}
