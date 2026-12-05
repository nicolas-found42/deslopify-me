//! The five stage views and the checks board.

use super::{
    live::{self, Check, Spotted},
    setup::{STUDIO_PROFILE, Setup, TestStatus},
    studio::{Action, Studio},
    theme::{
        self, AMBER, AMBER_WASH, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, ROSE_WASH, SOFT, TEAL,
        TEAL_WASH,
    },
    words,
};
use crate::{
    engine::{Scores, Snapshot},
    providers::{self, Member, ReasoningEffort},
};
use eframe::egui::{self, FontId, Rect, RichText, Stroke, pos2, text::LayoutJob, vec2};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

const UNIT_WORDS: usize = 220;

/// One part of the draft before a run, as the engine will split it.
pub struct DraftPart {
    pub text: String,
    pub frozen: bool,
    pub spotted: usize,
}

/// Work that depends only on the draft or on two texts, kept between frames.
#[derive(Default)]
pub struct Cache {
    draft: String,
    pub spotted: Vec<Spotted>,
    pub parts: Vec<DraftPart>,
    removed: Option<(u64, Vec<Spotted>)>,
    diffs: HashMap<u64, LayoutJob>,
}

/// Tracks on-screen travel in station units, so resizing does not retarget an attempt.
#[derive(Default)]
pub(super) struct PipelineMotion {
    dots: HashMap<usize, springs::Spring<f64>>,
    last_frame: Option<f64>,
    round: usize,
}

impl PipelineMotion {
    fn draw(&mut self, ui: &mut egui::Ui, track: Rect, snapshot: &Snapshot) {
        if self.round != snapshot.iteration {
            self.dots.clear();
            self.round = snapshot.iteration;
        }
        let time = ui.input(|input| input.time);
        let dt = self
            .last_frame
            .replace(time)
            .map_or(0.0, |last| (time - last).max(0.0));
        let reduced = theme::reduced_motion(ui.ctx());
        let mut previous = std::mem::take(&mut self.dots);
        let painter = ui.painter_at(track);
        let active = snapshot
            .cands
            .iter()
            .filter(|candidate| live::ending(candidate).is_none() && candidate.status != "queued");
        for candidate in active.take(40) {
            // Stable lanes and offsets let multiple attempts share a station.
            let offset = ((candidate.k as u64).wrapping_mul(37) % 21) as f64 / 100.0;
            let target = live::station(candidate).min(3) as f64 + 0.4 + offset;
            let mut spring = previous.remove(&candidate.k).unwrap_or_else(|| {
                springs::Spring::new(target)
                    .with_config(springs::SpringConfig::from_duration_bounce(0.36, 0.0))
                    .with_epsilon(0.001)
            });
            if reduced {
                spring.snap_to(target);
            } else {
                spring.advance(dt);
                spring.set_target(target);
                if !spring.is_settled() {
                    ui.ctx().request_repaint();
                }
            }
            let x = track.left() + track.width() * (spring.value() as f32 / 5.0).clamp(0.02, 0.98);
            let y = track.center().y + (candidate.k % 3) as f32 * 7.0 - 7.0;
            painter.circle_filled(pos2(x, y), 5.0, theme::PAPER);
            painter.circle_filled(pos2(x, y), 3.6, theme::writer_color(&candidate.model));
            self.dots.insert(candidate.k, spring);
        }
    }
}

fn hash_of(parts: &[&str]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

impl Cache {
    fn refresh(&mut self, draft: &str) {
        if self.draft == draft {
            return;
        }
        draft.clone_into(&mut self.draft);
        self.spotted = live::spotted(draft, STUDIO_PROFILE);
        self.parts = crate::units::split_units(draft, UNIT_WORDS)
            .unwrap_or_default()
            .into_iter()
            .filter(|unit| !crate::preservation::is_blank(&unit.text))
            .map(|unit| DraftPart {
                spotted: if unit.frozen {
                    0
                } else {
                    live::spotted(&unit.text, STUDIO_PROFILE).len()
                },
                text: unit.text,
                frozen: unit.frozen,
            })
            .collect();
    }

    fn removed(&mut self, before: &str, after: &str) -> &[Spotted] {
        let key = hash_of(&[before, after]);
        if self
            .removed
            .as_ref()
            .is_none_or(|(cached, _)| *cached != key)
        {
            self.removed = Some((key, live::removed_phrases(before, after, STUDIO_PROFILE)));
        }
        &self.removed.as_ref().expect("just filled").1
    }

    fn diff(&mut self, old: &str, new: &str, size: f32) -> LayoutJob {
        let key = hash_of(&[old, new, &size.to_string()]);
        if self.diffs.len() > 400 {
            self.diffs.clear();
        }
        self.diffs
            .entry(key)
            .or_insert_with(|| theme::diff_job(old, new, theme::manuscript(size)))
            .clone()
    }
}

fn effort_name(effort: Option<ReasoningEffort>) -> &'static str {
    effort.map_or("Default", ReasoningEffort::label)
}

fn price_line(member: &Member) -> (String, egui::Color32) {
    match member.billing() {
        "tokens" => (
            format!(
                "${} to read · ${} to write, per million tokens",
                member.price_in.unwrap_or_default(),
                member.price_out.unwrap_or_default()
            ),
            INK,
        ),
        "unpriced" => ("Price needed before a run".into(), AMBER),
        billing => (words::billing_words(billing).into(), INK),
    }
}

impl Studio {
    // ---- step 1: your text -------------------------------------------------------------

    pub(super) fn text_stage(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        self.cache.refresh(&self.setup.draft);
        theme::title(ui, "Your text");
        theme::caption(
            ui,
            "Paste it, type it, open a file, or drop a file on this window. Highlighted phrases are what the checks will most likely flag.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.editing, "Show spotted phrases")
                .clicked()
            {
                self.editing = false;
            }
            if ui
                .add_enabled(
                    !running,
                    egui::Button::selectable(self.editing, "Edit text"),
                )
                .clicked()
            {
                self.editing = true;
                ui.memory_mut(|memory| memory.request_focus(egui::Id::unique("studio-draft")));
            }
            if ui
                .add_enabled(!running, egui::Button::new("Open a file…"))
                .clicked()
            {
                self.act(ui.ctx(), Action::OpenFile);
            }
            if ui
                .add_enabled(
                    !running && !self.setup.draft.is_empty(),
                    egui::Button::new("Clear"),
                )
                .clicked()
            {
                self.setup.draft.clear();
                self.editing = true;
            }
            let ready = !crate::preservation::is_blank(&self.setup.draft);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(ready, theme::primary("Next: choose your helpers →", INDIGO))
                    .clicked()
                {
                    self.editing = false;
                    self.stage = 1;
                }
            });
        });
        ui.add_space(8.0);
        let paper_width = (ui.available_width() * 0.65).min(710.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(paper_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(paper_width);
                    self.draft_sheet(ui, running);
                },
            );
            ui.vertical(|ui| self.spotted_phrases(ui));
        });
        ui.add_space(12.0);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::heading(ui, "How your text will be split");
                self.term(ui, "parts", "part");
                self.term(ui, "protected text", "protected");
            });
            if self.cache.parts.is_empty() {
                ui.label(RichText::new("Parts appear here once there is text.").color(SOFT));
            }
            ui.horizontal_wrapped(|ui| {
                for (index, part) in self.cache.parts.iter().enumerate() {
                    let fill = if part.frozen {
                        egui::Color32::from_gray(236)
                    } else {
                        INDIGO_WASH
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("Part {}", index + 1))
                                        .strong()
                                        .color(if part.frozen { SOFT } else { INDIGO }),
                                );
                                let words = crate::preservation::word_count(&part.text);
                                ui.label(theme::small(if part.frozen {
                                    format!(
                                        "protected · {} · kept exactly",
                                        words::count(words, "word")
                                    )
                                } else {
                                    format!(
                                        "{} · {} spotted",
                                        words::count(words, "word"),
                                        part.spotted
                                    )
                                }));
                            });
                        });
                }
            });
        });
    }

    // ---- step 2: your helpers -----------------------------------------------------------

    fn draft_sheet(&mut self, ui: &mut egui::Ui, running: bool) {
        theme::sheet(ui, |ui| {
            theme::eyebrow(
                ui,
                if self.editing {
                    "DRAFT · EDITING"
                } else {
                    "DRAFT"
                },
            );
            ui.separator();
            ui.add_space(8.0);
            let font = theme::manuscript(21.0);
            let editor = egui::Id::unique("studio-draft");
            if self.editing || self.setup.draft.is_empty() {
                let edit = egui::TextEdit::multiline(&mut self.setup.draft)
                    .id(editor)
                    .font(font)
                    .hint_text("Paste or type the text you want to improve…")
                    .desired_rows(12)
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE);
                let response = ui.add_enabled(!running, edit);
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        response.rect.expand(5.0),
                        6,
                        Stroke::new(1.5, theme::FOCUS),
                        egui::StrokeKind::Outside,
                    );
                }
            } else {
                ui.set_min_height(230.0);
                let spans: Vec<_> = self
                    .cache
                    .spotted
                    .iter()
                    .map(|phrase| (phrase.start, phrase.end))
                    .collect();
                let job = theme::marked_job(&self.setup.draft, &spans, font);
                let response = ui.add(egui::Label::new(job).wrap().sense(egui::Sense::click()));
                if response.double_clicked() && !running {
                    self.editing = true;
                    ui.memory_mut(|memory| memory.request_focus(editor));
                }
                response.on_hover_text("Double-click to edit");
            }
        });
    }

    fn spotted_phrases(&self, ui: &mut egui::Ui) {
        let count = self.cache.spotted.len();
        theme::card_with(ui, theme::DOCK, LINE, |ui| {
            let heading = if count == 0 {
                "No phrases spotted yet".into()
            } else {
                format!("{} spotted", words::count(count, "phrase"))
            };
            theme::heading(ui, &heading);
            theme::caption(
                ui,
                "Quick checks flag these phrases. The checker reads them in context during a run.",
            );
            egui::ScrollArea::vertical()
                .id_salt("spotted-phrases")
                .max_height(300.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for phrase in self.cache.spotted.iter().take(200) {
                        let name = words::check_name(&phrase.check, &phrase.check);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("●").small().color(AMBER));
                            ui.label(RichText::new(&phrase.text).strong().color(INK));
                            ui.label(theme::small(format!("· {name}")));
                        });
                    }
                    if count > 200 {
                        ui.label(theme::small(format!("and {} more", count - 200)));
                    }
                });
        });
    }

    pub(super) fn helpers_stage(&mut self, ui: &mut egui::Ui) {
        let locked = self.running();
        ui.horizontal(|ui| {
            theme::title(ui, "Your helpers");
            self.term(ui, "what is a helper?", "helper");
        });
        theme::caption(
            ui,
            "Each helper suggests rewrites. A separate checker judges them, so helpers never approve their own work. Your team is remembered for next time.",
        );
        ui.add_space(4.0);
        let mut remove = None;
        let count = self.setup.team.len();
        ui.columns(2, |columns| {
            for index in 0..count {
                let column = index % 2;
                let member = self.setup.team[index].clone();
                theme::card(&mut columns[column], |ui| {
                    if self.member_card(ui, &member, locked, Some(index)) {
                        remove = Some(index);
                    }
                });
                columns[column].add_space(8.0);
            }
            let column = count % 2;
            theme::card_with(&mut columns[column], INDIGO_WASH, LINE, |ui| {
                ui.vertical_centered(|ui| {
                    let add = egui::Button::new(
                        RichText::new("＋ Add a helper").size(16.0).color(INDIGO),
                    );
                    if ui.add_enabled(!locked, add).clicked() {
                        self.act(ui.ctx(), Action::AddHelpers);
                    }
                    ui.label(theme::small(
                        "Tip: two or three helpers from different providers work well together.",
                    ));
                });
            });
        });
        if let Some(index) = remove {
            self.setup.remove(index);
            self.save_team();
        }
        ui.add_space(8.0);
        ui.columns(2, |columns| {
            theme::card(&mut columns[0], |ui| {
                let heading = ui.add(
                    egui::Label::new(RichText::new("Backup helper ⓘ").size(15.0).strong().color(INK))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&heading, "backup");
                match self.setup.fallback.clone() {
                    Some(member) => {
                        self.member_card(ui, &member, locked, None);
                    }
                    None => {
                        ui.label(RichText::new("None. Optional.").color(SOFT));
                        theme::caption(ui, "Steps in after two rounds without progress, one sentence at a time.");
                        if ui
                            .add_enabled(!locked, egui::Button::new("Choose a backup helper"))
                            .clicked()
                        {
                            self.act(ui.ctx(), Action::ChooseBackup);
                        }
                    }
                }
            });
            theme::card(&mut columns[1], |ui| {
                let heading = ui.add(
                    egui::Label::new(RichText::new("Checker ⓘ").size(15.0).strong().color(INK))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&heading, "checker");
                ui.label(RichText::new("TypeSafe Jev via OpenRouter").color(INDIGO));
                if Setup::checker_ready() {
                    ui.label(RichText::new("✓ OpenRouter key found").color(TEAL));
                } else {
                    ui.label(RichText::new("OpenRouter key needed").color(AMBER));
                    theme::caption(
                        ui,
                        "Set OPENROUTER_API_KEY in your terminal, then reopen the app from that terminal.",
                    );
                }
                let cost = ui.add(
                    egui::Label::new(theme::small("Each check costs a fraction of a cent. ⓘ"))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&cost, "cost");
            });
        });
        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::heading(ui, "Ready to start?");
            let problems = self.setup.problems();
            let has_text = !crate::preservation::is_blank(&self.setup.draft);
            let has_team = !self.setup.team.is_empty();
            let priced = self
                .setup
                .team
                .iter()
                .chain(self.setup.fallback.iter())
                .all(|member| member.billing() != "unpriced");
            let members = self.setup.unique_members();
            let tested = !members.is_empty()
                && members.iter().all(|member| {
                    matches!(
                        self.setup.status.get(&member.spec()),
                        Some(TestStatus::Passed(_))
                    )
                });
            for (ok, text, optional) in [
                (has_text, "Text to improve", false),
                (has_team, "At least one helper", false),
                (priced, "Every helper has a price", false),
                (Setup::checker_ready(), "Checker connected", false),
                (tested, "Helpers tested (optional)", true),
            ] {
                let (mark, ink) = if ok {
                    ("✓", TEAL)
                } else if optional {
                    ("○", SOFT)
                } else {
                    ("×", ROSE)
                };
                ui.label(RichText::new(format!("{mark}  {text}")).color(ink));
            }
            if !problems.is_empty() && self.run.is_none() {
                ui.add_space(4.0);
                for problem in &problems {
                    ui.add(egui::Label::new(RichText::new(problem).color(ROSE)).wrap());
                }
            }
            if let Some(problem) = &self.start_problem {
                ui.add(egui::Label::new(RichText::new(problem).color(ROSE)).wrap());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let testing = self.setup.testing();
                let test = egui::Button::new(if testing {
                    "Testing…"
                } else {
                    "Test my helpers"
                });
                if ui
                    .add_enabled(!testing && !members.is_empty(), test)
                    .on_hover_text(
                        "Each helper edits one short sentence so you can see it answers.",
                    )
                    .clicked()
                {
                    self.act(ui.ctx(), Action::TestHelpers);
                }
                let start = ui.add_enabled(
                    problems.is_empty() && !locked,
                    theme::primary("Start  ▶", TEAL),
                );
                if start.clicked() {
                    self.act(ui.ctx(), Action::Start);
                }
                if locked {
                    ui.label(theme::small("A run is in progress."));
                }
            });
        });
    }

    /// One helper's card. Returns true when the person asks to remove it.
    fn member_card(
        &mut self,
        ui: &mut egui::Ui,
        member: &Member,
        locked: bool,
        index: Option<usize>,
    ) -> bool {
        let spec = member.spec();
        let mut remove = false;
        let provider = providers::provider(&member.provider);
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 14.0, theme::writer_color(&spec));
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(providers::short(&spec))
                            .size(15.5)
                            .strong()
                            .color(INK),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(theme::small(format!(
                        "{} · {}",
                        provider.map_or(member.provider.as_str(), |p| p.label),
                        provider.map_or("unknown provider", |p| p.connection_label())
                    )))
                    .wrap(),
                );
            });
        });
        // Buttons get their own row, so a long model name never covers them.
        ui.horizontal(|ui| {
            if index.is_none()
                && ui
                    .add_enabled(!locked, egui::Button::new("Change").small())
                    .clicked()
            {
                self.act(ui.ctx(), Action::ChooseBackup);
            }
            let label = if index.is_some() { "Remove" } else { "Clear" };
            if ui
                .add_enabled(!locked, egui::Button::new(label).small())
                .clicked()
            {
                if index.is_some() {
                    remove = true;
                } else {
                    self.setup.set_fallback(None);
                    self.save_team();
                }
            }
        });
        ui.separator();
        egui::Grid::new(("member", &spec, index))
            .num_columns(2)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                let label = ui.add(
                    egui::Label::new(RichText::new("Thinking ⓘ").color(SOFT))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&label, "effort");
                self.effort_control(ui, member, locked);
                ui.end_row();
                let label = ui.add(
                    egui::Label::new(RichText::new("Price ⓘ").color(SOFT))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&label, "cost");
                self.price_control(ui, member, locked);
                ui.end_row();
                ui.label(RichText::new("Connection").color(SOFT));
                ui.vertical(|ui| match self.setup.status.get(&spec) {
                    Some(TestStatus::Testing) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Testing…").color(INDIGO));
                        });
                    }
                    Some(TestStatus::Passed(detail)) => {
                        ui.label(RichText::new(format!("✓ {detail}")).color(TEAL));
                    }
                    Some(TestStatus::Failed { headline, detail }) => {
                        ui.add(
                            egui::Label::new(RichText::new(format!("× {headline}")).color(ROSE))
                                .wrap(),
                        );
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(theme::small(detail.as_str())).wrap());
                        }
                    }
                    Some(TestStatus::Skipped(reason)) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Not tested: {reason}")).color(AMBER),
                            )
                            .wrap(),
                        );
                    }
                    None => {
                        let text = match provider.and_then(|p| p.setup_problem()) {
                            Some(problem) => RichText::new(problem).color(AMBER),
                            None => RichText::new("Not tested yet").color(SOFT),
                        };
                        ui.add(egui::Label::new(text).wrap());
                    }
                });
                ui.end_row();
            });
        remove
    }

    fn effort_control(&mut self, ui: &mut egui::Ui, member: &Member, locked: bool) {
        let spec = member.spec();
        let options = member.reasoning_effort_options();
        ui.vertical(|ui| {
            if options.is_empty() && member.reasoning_effort.is_none() {
                if self.setup.looking_up(&spec) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(theme::small("Asking the provider…"));
                    });
                } else if Setup::effort_unknown(member) {
                    if ui
                        .add_enabled(!locked, egui::Button::new("Check thinking levels").small())
                        .clicked()
                    {
                        self.setup.check_effort(member, false);
                    }
                } else {
                    ui.label(RichText::new("Default (no levels to choose)").color(INK));
                }
            } else {
                let mut chosen = member.reasoning_effort;
                ui.add_enabled_ui(!locked, |ui| {
                    egui::ComboBox::from_id_salt(("effort", &spec))
                        .selected_text(effort_name(chosen))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut chosen, None, "Default");
                            for option in &options {
                                ui.selectable_value(&mut chosen, Some(*option), option.label());
                            }
                        });
                });
                if chosen != member.reasoning_effort {
                    self.setup.set_effort(&spec, chosen);
                    self.save_team();
                }
                if let Some(problem) = member.reasoning_effort_problem() {
                    ui.add(egui::Label::new(RichText::new(problem).small().color(AMBER)).wrap());
                }
            }
            if let Some(note) = self.setup.effort_notes.get(&spec) {
                ui.add(egui::Label::new(theme::small(note.as_str())).wrap());
            }
        });
    }

    fn price_control(&mut self, ui: &mut egui::Ui, member: &Member, locked: bool) {
        let spec = member.spec();
        let editable = matches!(member.billing(), "tokens" | "unpriced" | "unmetered");
        ui.vertical(|ui| {
            if self
                .price_edit
                .as_ref()
                .is_some_and(|(editing, _, _)| *editing == spec)
            {
                let mut save = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if let Some((_, text, _)) = &mut self.price_edit {
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text("read, write  e.g. 0.10, 0.50")
                                .desired_width(150.0),
                        );
                    }
                    save = ui.button("Save").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Enter));
                    cancel = ui.button("Cancel").clicked();
                });
                if save {
                    let text = self
                        .price_edit
                        .as_ref()
                        .map(|(_, text, _)| text.clone())
                        .unwrap_or_default();
                    match self.setup.set_price_text(&spec, &text) {
                        Ok(()) => {
                            self.price_edit = None;
                            self.save_team();
                        }
                        Err(message) => {
                            if let Some(edit) = &mut self.price_edit {
                                edit.2 = Some(message);
                            }
                        }
                    }
                } else if cancel {
                    self.price_edit = None;
                }
                if let Some((_, _, Some(error))) = &self.price_edit {
                    ui.add(egui::Label::new(RichText::new(error).small().color(ROSE)).wrap());
                }
                ui.label(theme::small(
                    "Dollars per million tokens. Type free, or skip to leave the cost out.",
                ));
                return;
            }
            let (text, ink) = price_line(member);
            ui.add(egui::Label::new(RichText::new(text).color(ink)).wrap());
            if editable && !locked {
                ui.horizontal(|ui| {
                    let label = if member.billing() == "unpriced" {
                        "Enter price"
                    } else {
                        "Change"
                    };
                    if ui.small_button(label).clicked() {
                        let current = match (member.price_in, member.price_out) {
                            (Some(input), Some(output)) => format!("{input}, {output}"),
                            _ => String::new(),
                        };
                        self.price_edit = Some((spec.clone(), current, None));
                    }
                    if member.billing() == "unpriced" {
                        if ui.small_button("It's free").clicked() {
                            self.setup.set_price(&spec, (Some(0.0), Some(0.0), false));
                            self.save_team();
                        }
                        if ui
                            .small_button("Leave cost out")
                            .on_hover_text(
                                "The provider may still charge you; the app will not count it.",
                            )
                            .clicked()
                        {
                            self.setup.set_price(&spec, (None, None, true));
                            self.save_team();
                        }
                    }
                });
            }
        });
    }

    // ---- step 3: watch it work --------------------------------------------------------------

    pub(super) fn work_stage(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Watch it work");
            return;
        };
        let running = self.running();
        ui.horizontal(|ui| {
            theme::title(ui, "Watch it work");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if ui
                        .button(RichText::new("■ Stop now").color(ROSE))
                        .on_hover_text("Ends at once and keeps the best version so far.")
                        .clicked()
                    {
                        self.act(ui.ctx(), Action::StopNow);
                    }
                    let label = if snapshot.stop_requested {
                        "Stopping after this round…"
                    } else {
                        "Stop after this round"
                    };
                    if ui
                        .add_enabled(!snapshot.stop_requested, egui::Button::new(label))
                        .clicked()
                    {
                        self.act(ui.ctx(), Action::StopAfterRound);
                    }
                }
            });
        });
        ui.label(RichText::new(phase_words(&snapshot)).color(SOFT));
        self.tiles(ui, &snapshot);
        ui.add_space(8.0);
        self.pipeline_card(ui, &snapshot);
        ui.add_space(8.0);
        if let Some(id) = self.selected {
            self.attempt_card(ui, &snapshot, id);
            ui.add_space(8.0);
        }
        self.parts_list(ui, &snapshot);
        ui.add_space(8.0);
        self.board(ui, Some(&snapshot));
    }

    fn empty_run(&mut self, ui: &mut egui::Ui, title: &str) {
        theme::title(ui, title);
        theme::card(ui, |ui| {
            ui.label(
                RichText::new(
                    "Nothing is running yet. Add your text and helpers, then press Start.",
                )
                .color(SOFT),
            );
            if ui.button("Go to your helpers").clicked() {
                self.stage = 1;
            }
        });
    }

    fn tiles(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        let checks = live::checks(Some(snapshot));
        let scored = checks
            .iter()
            .filter(|check| {
                snapshot
                    .scores
                    .get(&check.id)
                    .is_some_and(|s| live::valid_score(*s))
            })
            .count();
        let passing = checks
            .iter()
            .filter(|check| {
                snapshot
                    .scores
                    .get(&check.id)
                    .is_some_and(|s| live::valid_score(*s) && *s >= check.floor)
            })
            .count();
        let attempts = self.tracker.attempts().count();
        let tiles: [(&'static str, String, &str, String); 6] = [
            (
                "round",
                snapshot.iteration.max(1).to_string(),
                "Round",
                "batches of attempts".into(),
            ),
            (
                "attempt",
                attempts.to_string(),
                "Attempts",
                "rewrites suggested".into(),
            ),
            (
                "best",
                self.tracker.improvements().to_string(),
                "Improvements",
                "kept as a new best".into(),
            ),
            (
                "check",
                if scored == 0 {
                    "—".into()
                } else {
                    format!("{passing}/{}", checks.len())
                },
                "Checks passing",
                "on the whole text".into(),
            ),
            (
                "cost",
                theme::money(snapshot.cost_jev + snapshot.cost_gen),
                "Spent",
                "helpers and checker".into(),
            ),
            (
                "round",
                clock(snapshot.elapsed),
                "Time",
                "since the start".into(),
            ),
        ];
        let columns = if ui.available_width() < 880.0 { 3 } else { 6 };
        theme::card_with(ui, theme::DOCK, LINE, |ui| {
            ui.columns(columns, |cells| {
                for (index, (key, value, name, caption)) in tiles.into_iter().enumerate() {
                    let column = &mut cells[index % columns];
                    let cell = column.vertical(|ui| {
                        ui.label(RichText::new(value).monospace().size(22.0).color(INK));
                        if columns == 6 {
                            ui.label(RichText::new(name).strong().color(SOFT));
                            ui.label(theme::small(caption));
                        } else {
                            ui.label(RichText::new(name).color(SOFT))
                                .on_hover_text(caption);
                        }
                    });
                    self.tip(&cell.response, key);
                    if columns == 3 && index < 3 {
                        column.separator();
                    }
                }
            });
        });
    }

    fn pipeline_card(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        let counts = live::pipeline(&self.tracker.candidates());
        let response = theme::card(ui, |ui| {
            theme::heading(ui, "The attempt pipeline");
            theme::caption(
                ui,
                "Each attempt moves through these checks in order. Dots identify active attempts by helper color.",
            );
            ui.add_space(4.0);

            let names = [
                "Helper writes",
                "Safety check",
                "Meaning check",
                "Scoring",
                "Scored",
            ];
            let drops = [
                "Could not answer",
                "Broke a rule",
                "Meaning changed",
                "Could not be scored",
            ];
            let (track, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 31.0), egui::Sense::hover());
            let painter = ui.painter_at(track);
            let center = track.center().y;
            painter.rect_filled(track, 7, theme::DOCK);
            painter.add(theme::gradient(
                track.shrink2(vec2(8.0, 10.0)),
                [INDIGO_WASH, TEAL_WASH, TEAL_WASH, INDIGO_WASH],
            ));
            for station in 1..5 {
                let x = painter
                    .round_to_pixel_center(track.left() + track.width() * station as f32 / 5.0);
                painter.line_segment(
                    [pos2(x, center - 9.0), pos2(x, center + 9.0)],
                    Stroke::new(1.0, LINE),
                );
            }
            self.pipeline_motion.draw(ui, track, snapshot);
            ui.columns(5, |columns| {
                for (station, column) in columns.iter_mut().enumerate() {
                    column.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        let is_scored = station == 4;
                        let number = if is_scored {
                            counts.scored
                        } else {
                            counts.active[station]
                        };
                        ui.label(
                            RichText::new(number.to_string())
                                .monospace()
                                .size(22.0)
                                .color(if is_scored { TEAL } else { INDIGO }),
                        );
                        ui.label(RichText::new(names[station]).strong().color(INK));
                        if let Some(reason) = drops.get(station) {
                            let dropped = counts.dropped[station];
                            ui.label(
                                theme::small(format!("{dropped} · {reason}"))
                                    .color(if dropped > 0 { ROSE } else { SOFT }),
                            );
                        } else {
                            ui.label(theme::small("Ready for comparison"));
                        }
                    });
                }
            });
        });
        self.tip(&response.response, "pipeline");
    }

    fn attempt_card(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, id: usize) {
        let Some(attempt) = self.tracker.attempt(id).cloned() else {
            self.selected = None;
            return;
        };
        let candidate = &attempt.candidate;
        let checks = live::checks(Some(snapshot));
        let parts = live::parts(snapshot);
        let base = if candidate.base.is_empty() {
            parts
                .iter()
                .find(|part| part.name == candidate.unit)
                .map_or(snapshot.text.as_str(), |part| part.text.as_str())
                .to_owned()
        } else {
            candidate.base.clone()
        };
        let mut close = false;
        theme::card_with(ui, INDIGO_WASH, INDIGO, |ui| {
            ui.horizontal(|ui| {
                theme::heading(
                    ui,
                    &format!(
                        "Attempt {} · {}",
                        attempt.id + 1,
                        live::part_label(&candidate.unit)
                    ),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            let became_best = attempt.became_best;
            let fails_after = candidate
                .scores
                .as_ref()
                .map(|scores| live::failing(scores, &checks).len());
            ui.add(
                egui::Label::new(
                    RichText::new(live::story(candidate, became_best, fails_after)).color(INK),
                )
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                theme::chip(
                    ui,
                    providers::short(&candidate.model),
                    egui::Color32::WHITE,
                    INK,
                );
                theme::chip(
                    ui,
                    format!("asked to {}", words::plain_focus(&candidate.label)),
                    egui::Color32::WHITE,
                    INK,
                );
                theme::chip(
                    ui,
                    format!("round {}", attempt.round),
                    egui::Color32::WHITE,
                    SOFT,
                );
                if let (Some(start), Some(end)) = (candidate.started, candidate.ended) {
                    theme::chip(
                        ui,
                        format!("{:.1} s", end - start),
                        egui::Color32::WHITE,
                        SOFT,
                    );
                }
            });
            if let Some(scores) = &candidate.scores {
                let failing = live::failing(scores, &checks);
                if !failing.is_empty() {
                    ui.label(theme::small(
                        "Checks still below the pass line in this attempt:",
                    ));
                    ui.horizontal_wrapped(|ui| {
                        for (name, score, floor) in failing {
                            theme::chip(
                                ui,
                                format!("{name} {score:.2}/{floor:.2}"),
                                AMBER_WASH,
                                AMBER,
                            );
                        }
                    });
                }
            }
            if !candidate.text.is_empty() {
                let (added, removed) = theme::change_counts(&base, &candidate.text);
                ui.label(theme::small(format!(
                    "{} added · {} removed",
                    words::count(added, "word"),
                    words::count(removed, "word")
                )));
                let job = self.cache.diff(&base, &candidate.text, 14.5);
                theme::card(ui, |ui| {
                    ui.add(egui::Label::new(job).wrap());
                });
            }
        });
        if close {
            self.selected = None;
        }
    }

    fn parts_list(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        let checks = live::checks(Some(snapshot));
        let parts = live::parts(snapshot);
        ui.horizontal(|ui| {
            theme::heading(ui, "Parts");
            self.term(ui, "best version", "best");
            ui.checkbox(&mut self.show_changes, "show changes");
            if snapshot.n_frozen > 0 {
                ui.label(theme::small(format!(
                    "{} protected {} kept exactly",
                    snapshot.n_frozen,
                    if snapshot.n_frozen == 1 {
                        "part is"
                    } else {
                        "parts are"
                    }
                )));
            }
        });
        for part in &parts {
            let focused = self.focus_part.as_deref() == Some(part.name.as_str());
            let failing = live::failing(&part.scores, &checks);
            let attempts = self
                .tracker
                .attempts()
                .filter(|attempt| attempt.candidate.unit == part.name)
                .count();
            let live_now = snapshot
                .cands
                .iter()
                .filter(|c| {
                    c.unit == part.name && live::ending(c).is_none() && c.status != "queued"
                })
                .count();
            let job = if self.show_changes {
                self.cache.diff(&part.source, &part.text, 15.0)
            } else {
                theme::plain_job(&part.text, FontId::proportional(15.0), INK)
            };
            let response = egui::Frame::new()
                .fill(CARD)
                .corner_radius(12)
                .inner_margin(14)
                .stroke(Stroke::new(
                    if focused { 2.0 } else { 1.0 },
                    if focused { INDIGO } else { LINE },
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let name = if part.name.is_empty() {
                            "Your text".to_owned()
                        } else {
                            capitalized(&part.name)
                        };
                        ui.label(RichText::new(name).strong().color(INK));
                        let (text, ink) = if part.passed {
                            ("✓ passes every check".to_owned(), TEAL)
                        } else if part.scores.is_empty() {
                            ("waiting for its first scores".to_owned(), SOFT)
                        } else {
                            let n = part.n_fail.unwrap_or(failing.len());
                            (
                                format!(
                                    "{n} {} below the pass line",
                                    if n == 1 { "check" } else { "checks" }
                                ),
                                AMBER,
                            )
                        };
                        ui.label(RichText::new(text).color(ink));
                        ui.label(theme::small(format!(
                            "· {attempts} attempts, {live_now} in progress"
                        )));
                        if part.done && !part.passed && !part.why.is_empty() {
                            ui.label(theme::small(format!("· resting: {}", part.why)));
                        }
                    });
                    if !part.passed && !failing.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (name, score, floor) in &failing {
                                theme::chip(
                                    ui,
                                    format!("{name} {score:.2}/{floor:.2}"),
                                    AMBER_WASH,
                                    AMBER,
                                );
                            }
                        });
                    }
                    ui.add(egui::Label::new(job).wrap());
                })
                .response
                .interact(egui::Sense::click());
            if response.clicked() {
                self.focus_part = Some(part.name.clone());
            }
            ui.add_space(6.0);
        }
    }

    /// Every check with its score on the whole text, its pass line and the starting score.
    pub(super) fn board(&mut self, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
        let checks = live::checks(snapshot);
        let empty = Scores::new();
        let scores = snapshot.map_or(&empty, |s| &s.scores);
        let baseline = snapshot.map_or(&empty, |s| &s.baseline);
        ui.horizontal(|ui| {
            theme::heading(ui, &format!("The {} checks", checks.len()));
            self.term(ui, "what is a check?", "check");
            self.term(ui, "pass line", "passline");
            ui.label(theme::small("Grey tick: where your original text started."));
        });
        let mut groups: Vec<&str> = Vec::new();
        for check in &checks {
            if !groups.contains(&check.group.as_str()) {
                groups.push(&check.group);
            }
        }
        ui.columns(3, |columns| {
            for (index, group) in groups.iter().enumerate() {
                let column = &mut columns[index % 3];
                theme::card(column, |ui| {
                    ui.label(
                        RichText::new(words::plain_group(group))
                            .strong()
                            .color(INDIGO),
                    );
                    for check in checks.iter().filter(|check| check.group == *group) {
                        board_row(
                            ui,
                            check,
                            scores.get(&check.id).copied(),
                            baseline.get(&check.id).copied(),
                        );
                    }
                });
                column.add_space(8.0);
            }
        });
    }

    // ---- step 4: final check -----------------------------------------------------------

    pub(super) fn final_stage(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Final check");
            return;
        };
        theme::title(ui, "Final check");
        let finished = snapshot.is_finished();
        let verifying = snapshot.phase.starts_with("verifying");
        let skipped = finished && !verifying && !self.tracker.final_check_ran(&snapshot);
        theme::caption(
            ui,
            if skipped {
                "The run ended before every part passed, so the final check did not run. Your result is the best version so far."
            } else {
                "Every part passed on its own. Now the whole text is put back together and checked again from scratch."
            },
        );
        let passed = snapshot.outcome_code == "PASS";
        let meaning_failed =
            snapshot.outcome.contains("fidelity") || snapshot.outcome.contains("meaning");
        theme::card(ui, |ui| {
            let items = [
                "Putting the parts back together, with your original spacing",
                "Making sure code, quotes, numbers and links are exactly as before",
                "Reading every check again on the whole text",
                "Checking again any score that sits close to its pass line",
                "Comparing the meaning with your original, in both directions",
            ];
            for (index, item) in items.iter().enumerate() {
                let state = if skipped {
                    Mark::Waiting
                } else if index < 2 && (verifying || finished) {
                    Mark::Done
                } else if verifying {
                    Mark::Working
                } else if finished && passed {
                    Mark::Done
                } else if finished && snapshot.outcome_code == "FAIL" {
                    if (index == 4) == meaning_failed {
                        Mark::Failed
                    } else {
                        Mark::Done
                    }
                } else {
                    Mark::Waiting
                };
                ui.horizontal(|ui| {
                    match state {
                        Mark::Working => {
                            ui.spinner();
                        }
                        Mark::Done => {
                            ui.label(RichText::new("✓").size(16.0).color(TEAL));
                        }
                        Mark::Failed => {
                            ui.label(RichText::new("×").size(16.0).color(ROSE));
                        }
                        Mark::Waiting => {
                            ui.label(RichText::new("○").size(16.0).color(SOFT));
                        }
                    }
                    let ink = match state {
                        Mark::Working => INDIGO,
                        Mark::Done => TEAL,
                        Mark::Failed => ROSE,
                        Mark::Waiting => SOFT,
                    };
                    ui.label(RichText::new(*item).size(15.5).color(ink));
                });
            }
            if !verifying && !finished {
                ui.add_space(4.0);
                ui.label(theme::small(
                    "This starts once every part passes all its checks.",
                ));
            }
        });
        ui.add_space(8.0);
        self.board(ui, Some(&snapshot));
    }

    // ---- step 5: your result -----------------------------------------------------------

    pub(super) fn result_stage(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Your result");
            return;
        };
        let Some(result) = self.result_text() else {
            theme::title(ui, "Your result");
            theme::caption(ui, "Waiting for the editing API to return the result.");
            return;
        };
        let (headline, explanation) =
            words::outcome_words(&snapshot.outcome_code, &snapshot.status);
        let passed = snapshot.outcome_code == "PASS";
        let (fill, ink) = match (passed, snapshot.status.as_str()) {
            (true, _) => (TEAL_WASH, TEAL),
            (_, "error") => (ROSE_WASH, ROSE),
            _ => (AMBER_WASH, AMBER),
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(14)
            .inner_margin(18)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(headline)
                        .font(theme::manuscript(32.0))
                        .color(ink),
                );
                ui.add(egui::Label::new(RichText::new(explanation).color(INK)).wrap());
                if !snapshot.outcome.is_empty() {
                    ui.collapsing("Technical detail", |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&snapshot.outcome).monospace().color(SOFT),
                            )
                            .wrap(),
                        );
                    });
                }
            });
        if let Some(error) = self
            .run
            .as_ref()
            .and_then(|run| run.result.as_ref())
            .and_then(|result| result.error.as_ref())
        {
            ui.add(egui::Label::new(RichText::new(error).color(ROSE)).wrap());
        }
        ui.add_space(8.0);
        let source = snapshot.source_text.clone();
        let before = crate::preservation::word_count(&source);
        let after = crate::preservation::word_count(&result);
        let rejected = self
            .tracker
            .candidates()
            .iter()
            .filter(|c| {
                matches!(
                    live::ending(c),
                    Some(
                        live::Ending::WriterFailed
                            | live::Ending::BrokeRule
                            | live::Ending::MeaningChanged
                    )
                )
            })
            .count();
        let attempts = self.tracker.attempts().count();
        let shorter = if before > 0 && after < before {
            format!("{}% shorter", (before - after) * 100 / before)
        } else if after > before {
            format!("{} longer", words::count(after - before, "word"))
        } else {
            "same length".into()
        };
        let tiles = [
            (format!("{before} → {after}"), "words", shorter),
            (
                snapshot.iteration.max(1).to_string(),
                "rounds",
                format!("{attempts} attempts in {}", clock(snapshot.elapsed)),
            ),
            (
                self.tracker.improvements().to_string(),
                "improvements kept",
                format!("{rejected} thrown away"),
            ),
            (
                theme::money(snapshot.cost_jev + snapshot.cost_gen),
                "total cost",
                format!(
                    "checker {} · helpers {}",
                    theme::money(snapshot.cost_jev),
                    theme::money(snapshot.cost_gen)
                ),
            ),
        ];
        ui.columns(4, |columns| {
            for (column, (value, name, caption)) in columns.iter_mut().zip(tiles) {
                theme::card(column, |ui| {
                    ui.label(RichText::new(value).size(22.0).strong().color(INK));
                    ui.label(RichText::new(name).strong().color(SOFT));
                    ui.label(theme::small(caption));
                });
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let copy = ui.add(theme::primary("Copy result", INDIGO));
            if copy.clicked() {
                self.act(ui.ctx(), Action::CopyResult);
            }
            if ui
                .button(RichText::new("Save as a file…").size(15.0))
                .clicked()
            {
                self.act(ui.ctx(), Action::SaveResult);
            }
            if ui
                .button(RichText::new("Edit this and run again").size(15.0))
                .clicked()
            {
                self.act(ui.ctx(), Action::EditAndRerun);
            }
            if ui.button(RichText::new("Start fresh").size(15.0)).clicked() {
                self.act(ui.ctx(), Action::StartFresh);
            }
        });
        if let Some(folder) = self.run.as_ref().and_then(|run| run.out_dir.as_ref()) {
            let folder = folder.display().to_string();
            ui.horizontal(|ui| {
                let label = ui.add(
                    egui::Label::new(theme::small("Run folder ⓘ")).sense(egui::Sense::hover()),
                );
                self.tip(&label, "folder");
                if ui.link(&folder).clicked() {
                    self.act(ui.ctx(), Action::OpenRunFolder);
                }
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            theme::heading(ui, "Before and after");
            ui.checkbox(&mut self.show_changes, "mark changes in the result");
        });
        let spans: Vec<_> = live::spotted(&source, STUDIO_PROFILE)
            .into_iter()
            .map(|phrase| (phrase.start, phrase.end))
            .collect();
        let after_job = if self.show_changes {
            self.cache.diff(&source, &result, 19.0)
        } else {
            theme::plain_job(&result, theme::manuscript(19.0), INK)
        };
        ui.columns(2, |columns| {
            theme::sheet(&mut columns[0], |ui| {
                theme::eyebrow(ui, "BEFORE · spotted phrases highlighted");
                ui.add(
                    egui::Label::new(theme::marked_job(&source, &spans, theme::manuscript(19.0)))
                        .wrap(),
                );
            });
            theme::sheet(&mut columns[1], |ui| {
                ui.label(RichText::new("AFTER").small().strong().color(TEAL));
                ui.add(egui::Label::new(after_job).wrap());
            });
        });
        ui.add_space(8.0);
        let removed = self.cache.removed(&source, &result).to_vec();
        theme::card(ui, |ui| {
            theme::heading(ui, "Spotted phrases that are gone");
            if removed.is_empty() {
                ui.label(RichText::new("None of the spotted phrases were removed.").color(SOFT));
            }
            for phrase in removed.iter().take(40) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("✂  “{}”", phrase.text)).color(INK));
                    ui.label(theme::small(words::check_name(
                        &phrase.check,
                        &phrase.check,
                    )));
                });
            }
        });
        ui.add_space(8.0);
        self.board(ui, Some(&snapshot));
    }
}

enum Mark {
    Done,
    Working,
    Failed,
    Waiting,
}

fn board_row(ui: &mut egui::Ui, check: &Check, score: Option<f64>, baseline: Option<f64>) {
    let score = score.filter(|s| live::valid_score(*s));
    let passes = score.is_some_and(|s| s >= check.floor);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 31.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let name_ink = match score {
        Some(_) if !passes => ROSE,
        _ => INK,
    };
    painter.text(
        rect.left_top(),
        egui::Align2::LEFT_TOP,
        check.name(),
        FontId::proportional(12.5),
        name_ink,
    );
    let bar = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 19.0),
        pos2(rect.right() - 40.0, rect.top() + 26.0),
    );
    painter.rect_filled(bar, 4, egui::Color32::from_gray(232));
    if let Some(score) = score {
        let mut filled = bar;
        filled.set_width(bar.width() * score.clamp(0.0, 1.0) as f32);
        painter.rect_filled(filled, 4, if passes { TEAL } else { ROSE });
        painter.text(
            pos2(rect.right(), bar.center().y),
            egui::Align2::RIGHT_CENTER,
            if passes { "pass" } else { "below" },
            FontId::proportional(10.5),
            if passes { TEAL } else { ROSE },
        );
    }
    if let Some(start) = baseline.filter(|s| live::valid_score(*s)) {
        let x = bar.left() + bar.width() * start as f32;
        painter.line_segment(
            [pos2(x, bar.top() - 2.0), pos2(x, bar.bottom() + 2.0)],
            Stroke::new(2.0, egui::Color32::from_gray(150)),
        );
    }
    let x = bar.left() + bar.width() * check.floor as f32;
    painter.line_segment(
        [pos2(x, bar.top() - 3.0), pos2(x, bar.bottom() + 3.0)],
        Stroke::new(2.0, INK),
    );
    let score_text = score.map_or_else(|| "not scored yet".to_owned(), |s| format!("{s:.2}"));
    let start_text = baseline.map_or_else(String::new, |s| format!(" · started at {s:.2}"));
    let fix = if check.fix.is_empty() {
        String::new()
    } else {
        format!("\n\nWhen it fails, helpers are told: {}", check.fix)
    };
    response.on_hover_text(format!(
        "{}\n\nScore {score_text} · pass line {:.2}{start_text}{fix}",
        check.meaning(),
        check.floor
    ));
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// What the engine is doing, in plain words.
fn phase_words(snapshot: &Snapshot) -> String {
    let phase = snapshot.phase.as_str();
    if snapshot.is_finished() {
        words::outcome_words(&snapshot.outcome_code, &snapshot.status)
            .0
            .into()
    } else if snapshot.abort_requested {
        "Stopping now…".into()
    } else if snapshot.stop_requested {
        "Finishing this round, then stopping…".into()
    } else if phase == "starting" || phase == "scoring the input" {
        "Reading your original text and scoring every check…".into()
    } else if phase.starts_with("waiting to retry") {
        "The helpers are busy or limited. Waiting a moment before trying again…".into()
    } else if phase.starts_with("verifying") {
        "Checking the whole text again…".into()
    } else if phase.starts_with("searching on after final") {
        "The final check found something to fix. The helpers are back at work…".into()
    } else {
        format!("Round {} in progress.", snapshot.iteration.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_retargets_between_frames_and_reduced_motion_snaps() {
        use crate::engine::{Candidate, RunState};
        use serde_json::json;

        let ctx = egui::Context::default();
        let run = RunState::new(json!({}), None, "Text.");
        let mut attempt = Candidate::new(7, "", "fixture:writer", "draft", 0, "part 1");
        attempt.status = "generating".into();
        let mut motion = PipelineMotion::default();
        let mut frame = |time, candidate: &Candidate, reduced| {
            let mut snapshot = run.snapshot();
            snapshot.cands = vec![candidate.clone()];
            theme::set_reduced_motion(&ctx, reduced);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    motion.draw(
                        ui,
                        Rect::from_min_size(pos2(0.0, 0.0), vec2(680.0, 31.0)),
                        &snapshot,
                    );
                },
            );
            output.textures_delta.clear();
            (
                motion.dots[&candidate.k].value(),
                motion.dots[&candidate.k].target(),
            )
        };
        let (starting_position, _) = frame(0.0, &attempt, false);
        attempt.status = "faithful?".into();
        attempt.reached = "faithful?".into();
        let (on_retarget, endpoint) = frame(0.1, &attempt, false);
        assert_eq!(on_retarget, starting_position);
        assert!(endpoint > on_retarget);
        let (traveling, _) = frame(0.15, &attempt, false);
        assert!(traveling > starting_position && traveling < endpoint);
        let (snapped, _) = frame(0.16, &attempt, true);
        assert_eq!(snapped, endpoint);
    }

    #[test]
    fn clock_and_names_read_plainly() {
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(capitalized("part 2"), "Part 2");
        let member = Member::from_spec("groq:model");
        assert_eq!(price_line(&member).0, "Price needed before a run");
        let priced = member.with_price(Some(0.1), Some(0.5), false);
        assert!(price_line(&priced).0.contains("$0.1 to read"));
    }

    #[test]
    fn the_draft_cache_splits_and_spots_once_per_change() {
        let mut cache = Cache::default();
        cache.refresh("It's important to note that this is robust.\n\n```\ncode\n```");
        assert!(!cache.spotted.is_empty());
        assert!(cache.parts.iter().any(|part| part.frozen));
        let first = cache.spotted.len();
        cache.refresh("It's important to note that this is robust.\n\n```\ncode\n```");
        assert_eq!(cache.spotted.len(), first);
        cache.refresh("");
        assert!(cache.parts.is_empty());
    }
}
