//! The five stage views and the checks board.

use super::{
    live::{self, Spotted},
    setup::{STUDIO_PROFILE, Setup, TestStatus},
    studio::{Action, Studio},
    text::{self, Comparison},
    theme::{
        self, AMBER, AMBER_WASH, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, ROSE_WASH, SOFT, TEAL,
        TEAL_WASH,
    },
    words,
};
use crate::{
    api::{CheckProgress, HelperTest, RunProgress},
    engine::Scores,
    providers::{self, Member, ReasoningEffort},
};
use eframe::egui::{self, FontId, Rect, RichText, Stroke, pos2, vec2};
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
    diffs: HashMap<(u64, u32), Comparison>,
}

/// Tracks on-screen travel in station units, so resizing does not retarget an attempt.
#[derive(Default)]
pub(super) struct PipelineMotion {
    dots: HashMap<usize, springs::Spring<f64>>,
    last_frame: Option<f64>,
    round: usize,
}

impl PipelineMotion {
    fn draw(&mut self, ui: &mut egui::Ui, track: Rect, snapshot: &RunProgress) {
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

    fn comparison(&mut self, old: &str, new: &str, size: f32) -> &Comparison {
        let key = (hash_of(&[old, new]), size.to_bits());
        if self.diffs.len() > 400 {
            self.diffs.clear();
        }
        self.diffs
            .entry(key)
            .or_insert_with(|| Comparison::new(old, new, theme::manuscript(size)))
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

pub(super) struct PriceEdit {
    field: egui::Id,
    opener: egui::Id,
    text: String,
    error: Option<String>,
    focus: bool,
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
                self.focus_editor = true;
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
                self.focus_editor = true;
            }
            let ready = !crate::preservation::is_blank(&self.setup.draft);
            if ui
                .add_enabled(ready, theme::primary("Next: choose your helpers →", INDIGO))
                .clicked()
            {
                self.editing = false;
                self.stage = 1;
            }
        });
        ui.add_space(8.0);
        if ui.available_width() >= 690.0 {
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
        } else {
            self.draft_sheet(ui, running);
            ui.add_space(8.0);
            self.spotted_phrases(ui);
        }
        ui.add_space(12.0);
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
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
                let response = ui.add_enabled(!running, edit).accessible_name("Draft text");
                if std::mem::take(&mut self.focus_editor) {
                    response.request_focus();
                }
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
                let job = text::marked_job(&self.setup.draft, &spans, font);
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
        ui.horizontal_wrapped(|ui| {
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
        theme::columns(ui, "helper-team", count + 1, 2, 315.0, |ui, index| {
            if let Some(member) = self.setup.team.get(index).cloned() {
                theme::card(ui, |ui| {
                    if self.member_card(ui, &member, locked, Some(index)) {
                        remove = Some(index);
                    }
                });
            } else {
                theme::card_with(ui, INDIGO_WASH, LINE, |ui| {
                    if ui
                        .add_enabled(!locked, egui::Button::new("Add a helper"))
                        .clicked()
                    {
                        self.act(ui.ctx(), Action::AddHelpers);
                    }
                    theme::caption(
                        ui,
                        "Tip: two or three helpers from different providers work well together.",
                    );
                });
            }
        });
        if let Some(index) = remove {
            self.setup.remove(index);
            self.save_team();
        }
        ui.add_space(8.0);
        theme::columns(ui, "helper-settings", 2, 2, 265.0, |ui, index| {
            theme::card(ui, |ui| match index {
                0 => {
                    let heading = ui.add(
                        egui::Label::new(
                            RichText::new("Backup helper ⓘ")
                                .size(15.0)
                                .strong()
                                .color(INK),
                        )
                        .sense(egui::Sense::hover()),
                    );
                    self.tip(&heading, "backup");
                    match self.setup.fallback.clone() {
                        Some(member) => {
                            self.member_card(ui, &member, locked, None);
                        }
                        None => {
                            ui.label(RichText::new("None. Optional.").color(SOFT));
                            theme::caption(
                                ui,
                                "Steps in after two rounds without progress, one sentence at a time.",
                            );
                            if ui
                                .add_enabled(!locked, egui::Button::new("Choose a backup helper"))
                                .clicked()
                            {
                                self.act(ui.ctx(), Action::ChooseBackup);
                            }
                        }
                    }
                }
                _ => {
                    self.term(ui, "Checker", "checker");
                    ui.label(RichText::new("TypeSafe Jev via OpenRouter").color(INDIGO));
                    match self.setup.provider(providers::OPENROUTER) {
                        Some(status) => {
                            if let Some(problem) = &status.problem {
                                theme::status(ui, problem, AMBER, false);
                            } else {
                                ui.label(
                                    RichText::new(
                                        "OpenRouter key configured in the editing service",
                                    )
                                    .color(TEAL),
                                );
                            }
                        }
                        None => theme::caption(
                            ui,
                            self.setup.readiness_error.as_deref().unwrap_or(
                                "The editing service checks credentials when you start.",
                            ),
                        ),
                    }
                    self.term(ui, "Checker cost", "cost");
                }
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
                        Some(TestStatus::Finished(HelperTest::Passed { .. }))
                    )
                });
            for (ok, text, optional) in [
                (has_text, "Text to improve", false),
                (has_team, "At least one helper", false),
                (priced, "Every helper has a price", false),
                (tested, "Helpers tested (optional)", true),
            ] {
                let (mark, ink) = if ok {
                    ("Ready", TEAL)
                } else if optional {
                    ("Optional", SOFT)
                } else {
                    ("Needed", ROSE)
                };
                ui.label(RichText::new(format!("{mark}: {text}")).color(ink));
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
            ui.horizontal_wrapped(|ui| {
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
        ui.horizontal_wrapped(|ui| {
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
                let label = provider.map_or(member.provider.as_str(), |p| p.label);
                let caption = self.setup.provider(&member.provider).map_or_else(
                    || label.to_owned(),
                    |p| format!("{label} · {}", p.connection),
                );
                ui.add(egui::Label::new(theme::small(caption)).wrap());
            });
        });
        // Buttons get their own row, so a long model name never covers them.
        ui.horizontal_wrapped(|ui| {
            if index.is_none()
                && ui
                    .add_enabled(!locked, egui::Button::new("Change"))
                    .accessible_name(format!("Change backup helper {}", providers::short(&spec)))
                    .clicked()
            {
                self.act(ui.ctx(), Action::ChooseBackup);
            }
            let label = if index.is_some() { "Remove" } else { "Clear" };
            if ui
                .add_enabled(!locked, egui::Button::new(label))
                .accessible_name(format!("{label} {}", providers::short(&spec)))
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
        self.term(ui, "Thinking", "effort");
        self.effort_control(ui, member, locked);
        self.term(ui, "Price", "cost");
        self.price_control(ui, member, locked, index.is_none());
        theme::eyebrow(ui, "Connection");
        let (text, ink) = match self.setup.status.get(&spec) {
            Some(TestStatus::Testing) => ("Testing…".to_owned(), INDIGO),
            Some(TestStatus::Finished(HelperTest::Passed { seconds, words })) => (
                format!(
                    "Test passed. Answered in {seconds:.1} seconds with {}.",
                    words::count(*words, "word")
                ),
                TEAL,
            ),
            Some(TestStatus::Finished(HelperTest::Failed { headline, detail })) => {
                (format!("Test failed. {headline} {detail}"), ROSE)
            }
            Some(TestStatus::Finished(HelperTest::Skipped { reason })) => {
                (format!("Not tested: {reason}"), AMBER)
            }
            None => match self
                .setup
                .provider(&member.provider)
                .and_then(|p| p.problem.clone())
            {
                Some(problem) => (problem, AMBER),
                None => ("Not tested yet".into(), SOFT),
            },
        };
        if self.setup.status.contains_key(&spec) {
            theme::status(
                ui,
                format!("{}: {text}", providers::short(&spec)),
                ink,
                false,
            );
        } else {
            ui.label(RichText::new(text).color(ink));
        }
        remove
    }

    fn effort_control(&mut self, ui: &mut egui::Ui, member: &Member, locked: bool) {
        let spec = member.spec();
        let options = member.reasoning_effort_options();
        ui.vertical(|ui| {
            if options.is_empty() && member.reasoning_effort.is_none() {
                if self.setup.looking_up(&spec) {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(theme::small("Asking the provider…"));
                    });
                } else if Setup::effort_unknown(member) {
                    if ui
                        .add_enabled(!locked, egui::Button::new("Check thinking levels"))
                        .accessible_name(format!(
                            "Check thinking levels for {}",
                            providers::short(&spec)
                        ))
                        .clicked()
                    {
                        self.check_effort(member);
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
                        })
                        .response
                        .accessible_name(format!(
                            "Thinking level for {}: {}",
                            providers::short(&spec),
                            effort_name(chosen)
                        ));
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

    fn price_control(&mut self, ui: &mut egui::Ui, member: &Member, locked: bool, backup: bool) {
        let spec = member.spec();
        let editable = matches!(member.billing(), "tokens" | "unpriced" | "unmetered");
        let scope = egui::Id::unique(("helper-price", backup, &spec));
        ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
            let editor_id = scope.with("editor");
            if self
                .price_edit
                .as_ref()
                .is_some_and(|edit| edit.field == editor_id)
            {
                self.price_editor(ui, member, locked);
                return;
            }
            let (text, ink) = price_line(member);
            ui.label(RichText::new(text).color(ink));
            if editable && !locked {
                ui.horizontal_wrapped(|ui| {
                    let label = if member.billing() == "unpriced" {
                        "Enter price"
                    } else {
                        "Change price"
                    };
                    let opener = ui
                        .button(label)
                        .accessible_name(format!("{label} for {}", providers::short(&spec)));
                    if opener.clicked() {
                        let text = match (member.price_in, member.price_out) {
                            (Some(input), Some(output)) => format!("{input}, {output}"),
                            _ => String::new(),
                        };
                        self.price_edit = Some(PriceEdit {
                            field: editor_id,
                            opener: opener.id,
                            text,
                            error: None,
                            focus: true,
                        });
                    }
                    if member.billing() == "unpriced" {
                        if ui
                            .button("It's free")
                            .accessible_name(format!("Mark {} as free", providers::short(&spec)))
                            .clicked()
                        {
                            self.setup.set_price(&spec, (Some(0.0), Some(0.0), false));
                            self.save_team();
                        }
                        if ui
                            .button("Leave cost out")
                            .accessible_name(format!(
                                "Leave cost out for {}",
                                providers::short(&spec)
                            ))
                            .clicked()
                        {
                            self.setup.set_price(&spec, (None, None, true));
                            self.save_team();
                        }
                        theme::caption(
                            ui,
                            "The provider may still charge you if you leave the cost out.",
                        );
                    }
                });
            }
        });
    }

    fn price_editor(&mut self, ui: &mut egui::Ui, member: &Member, locked: bool) {
        let Some(edit) = &mut self.price_edit else {
            return;
        };
        let spec = member.spec();
        let field = ui
            .add_enabled(
                !locked,
                egui::TextEdit::singleline(&mut edit.text)
                    .id(edit.field)
                    .return_key(None)
                    .event_filter(egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                        ..Default::default()
                    })
                    .hint_text("Read, write e.g. 0.10, 0.50")
                    .desired_width(210.0),
            )
            .accessible_name(format!(
                "Read and write prices for {}",
                providers::short(&spec)
            ));
        if std::mem::take(&mut edit.focus) {
            field.request_focus();
        }
        let enter = field.has_focus()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let escape = field.has_focus()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let (save, cancel) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled(!locked, egui::Button::new("Save price"))
                        .clicked(),
                    ui.button("Cancel price edit").clicked(),
                )
            })
            .inner;
        if cancel || escape {
            ui.memory_mut(|mem| mem.request_focus(edit.opener));
            self.price_edit = None;
        } else if !locked && (save || enter) {
            match self.setup.set_price_text(&spec, &edit.text) {
                Ok(()) => {
                    ui.memory_mut(|mem| mem.request_focus(edit.opener));
                    self.price_edit = None;
                    self.save_team();
                }
                Err(error) => {
                    edit.error = Some(error);
                    field.request_focus();
                }
            }
        }
        if let Some(error) = self
            .price_edit
            .as_ref()
            .and_then(|edit| edit.error.as_ref())
        {
            theme::status(ui, error, ROSE, true);
        }
        theme::caption(
            ui,
            "Dollars per million tokens. Type free, or cancel to leave the previous price as it was.",
        );
    }

    // ---- step 3: watch it work --------------------------------------------------------------

    pub(super) fn work_stage(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Watch it work");
            return;
        };
        let running = self.running();
        theme::title(ui, "Watch it work");
        if running {
            ui.horizontal_wrapped(|ui| {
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
                if ui.button(RichText::new("Stop now").color(ROSE)).clicked() {
                    self.act(ui.ctx(), Action::StopNow);
                }
            });
        }
        self.tiles(ui, &snapshot);
        ui.add_space(8.0);
        self.pipeline_card(ui, &snapshot);
        ui.add_space(8.0);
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

    fn tiles(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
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
        theme::card_with(ui, theme::DOCK, LINE, |ui| {
            theme::columns(ui, "live-metrics", tiles.len(), 6, 126.0, |ui, index| {
                let (key, value, name, caption) = &tiles[index];
                let cell = ui.vertical(|ui| {
                    ui.label(RichText::new(value).monospace().size(22.0).color(INK));
                    ui.label(RichText::new(*name).strong().color(SOFT));
                    ui.label(theme::small(caption));
                });
                self.tip(&cell.response, key);
            });
        });
    }

    fn pipeline_card(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let counts = live::pipeline(self.tracker.candidates());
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
            theme::columns(
                ui,
                "pipeline-stations",
                names.len(),
                5,
                110.0,
                |ui, station| {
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
                            theme::small(format!("{dropped} · {reason}")).color(if dropped > 0 {
                                ROSE
                            } else {
                                SOFT
                            }),
                        );
                        for candidate in snapshot.cands.iter().filter(|candidate| {
                            live::ending(candidate).is_none()
                                && candidate.status != "queued"
                                && live::station(candidate).min(3) == station
                        }) {
                            ui.label(providers::short(&candidate.model));
                        }
                    } else {
                        ui.label(theme::small("Ready for comparison"));
                    }
                },
            );
        });
        self.tip(&response.response, "pipeline");
    }

    pub(super) fn attempt_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some((attempt, snapshot)) = self
            .selected
            .and_then(|id| self.tracker.attempt(id))
            .cloned()
            .zip(self.snapshot.clone())
        else {
            self.selected = None;
            return;
        };
        let title = format!(
            "Attempt {} · {}",
            attempt.id + 1,
            live::part_label(&attempt.candidate.unit)
        );
        let modal = theme::dialog(ctx, "attempt-details", &title, 700.0, |ui| {
            let close = ui.button("Close attempt details");
            if opening {
                close.request_focus();
            }
            self.attempt_content(ui, &snapshot, &attempt);
            close.clicked()
        });
        if modal.inner || modal.should_close() {
            self.selected = None;
        }
    }

    fn attempt_content(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &RunProgress,
        attempt: &live::Attempt,
    ) {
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
            let comparison = self.cache.comparison(&base, &candidate.text, 14.5);
            let (added, removed) = comparison.counts();
            ui.label(theme::small(format!(
                "{} added · {} removed",
                words::count(added, "word"),
                words::count(removed, "word")
            )));
            theme::card(ui, |ui| comparison.show(ui));
        }
    }

    fn parts_list(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let checks = live::checks(Some(snapshot));
        let parts = live::parts(snapshot);
        ui.horizontal_wrapped(|ui| {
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
        for part in parts.iter() {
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
            egui::Frame::new()
                .fill(CARD)
                .corner_radius(12)
                .inner_margin(14)
                .stroke(Stroke::new(
                    if focused { 2.0 } else { 1.0 },
                    if focused { INDIGO } else { LINE },
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let name = if part.name.is_empty() {
                            "Your text".to_owned()
                        } else {
                            capitalized(&part.name)
                        };
                        if ui.selectable_label(focused, name).clicked() {
                            self.focus_part = Some(part.name.clone());
                        }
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
                            "· {}, {live_now} in progress",
                            words::count(attempts, "attempt")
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
                    if self.show_changes {
                        self.cache
                            .comparison(&part.source, &part.text, 15.0)
                            .show(ui);
                    } else {
                        let job = text::plain_job(&part.text, FontId::proportional(15.0), INK);
                        ui.add(egui::Label::new(job).wrap());
                    }
                });
            ui.add_space(6.0);
        }
    }

    /// Every check with its score on the whole text, its pass line and the starting score.
    pub(super) fn board(&mut self, ui: &mut egui::Ui, snapshot: Option<&RunProgress>) {
        let checks = live::checks(snapshot);
        let empty = Scores::new();
        let scores = snapshot.map_or(&empty, |s| &s.scores);
        let baseline = snapshot.map_or(&empty, |s| &s.baseline);
        ui.horizontal_wrapped(|ui| {
            theme::heading(ui, &format!("The {} checks", checks.len()));
            self.term(ui, "what is a check?", "check");
            self.term(ui, "pass line", "passline");
        });
        let mut groups: Vec<&str> = Vec::new();
        for check in checks.iter() {
            if !groups.contains(&check.group.as_str()) {
                groups.push(&check.group);
            }
        }
        theme::columns(ui, "checks", groups.len(), 3, 255.0, |ui, index| {
            let group = groups[index];
            theme::card(ui, |ui| {
                theme::heading(ui, words::plain_group(group));
                for check in checks.iter().filter(|check| check.group == group) {
                    board_row(
                        ui,
                        check,
                        scores.get(&check.id).copied(),
                        baseline.get(&check.id).copied(),
                    );
                }
            });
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
                let (status, ink) = match state {
                    Mark::Working => ("Checking", INDIGO),
                    Mark::Done => ("Complete", TEAL),
                    Mark::Failed => ("Failed", ROSE),
                    Mark::Waiting if skipped => ("Skipped", SOFT),
                    Mark::Waiting => ("Waiting", SOFT),
                };
                ui.label(
                    RichText::new(format!("{status}: {item}"))
                        .size(15.5)
                        .color(ink),
                );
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
        theme::title(ui, "Your result");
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
                let outcome = ui.label(
                    RichText::new(headline)
                        .font(theme::manuscript(32.0))
                        .color(ink),
                );
                theme::live_status(&outcome, headline, snapshot.status == "error");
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
        let source = &snapshot.source_text;
        let before = crate::preservation::word_count(source);
        let after = crate::preservation::word_count(&result);
        let rejected = self
            .tracker
            .candidates()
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
                if snapshot.iteration.max(1) == 1 {
                    "round"
                } else {
                    "rounds"
                },
                format!(
                    "{} in {}",
                    words::count(attempts, "attempt"),
                    clock(snapshot.elapsed)
                ),
            ),
            (
                self.tracker.improvements().to_string(),
                if self.tracker.improvements() == 1 {
                    "improvement kept"
                } else {
                    "improvements kept"
                },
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
        theme::columns(ui, "result-metrics", tiles.len(), 4, 155.0, |ui, index| {
            let (value, name, caption) = &tiles[index];
            theme::card(ui, |ui| {
                ui.label(RichText::new(value.as_str()).size(22.0).strong().color(INK));
                ui.label(RichText::new(*name).strong().color(SOFT));
                ui.label(theme::small(caption));
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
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
            ui.horizontal_wrapped(|ui| {
                self.term(ui, "Run folder", "folder");
                if ui.link(&folder).clicked() {
                    self.act(ui.ctx(), Action::OpenRunFolder);
                }
            });
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            theme::heading(ui, "Before and after");
            ui.checkbox(&mut self.show_changes, "mark changes in the result");
        });
        let spans: Vec<_> = live::spotted(source, STUDIO_PROFILE)
            .into_iter()
            .map(|phrase| (phrase.start, phrase.end))
            .collect();
        theme::columns(ui, "before-after", 2, 2, 330.0, |ui, index| {
            theme::sheet(ui, |ui| {
                if index == 0 {
                    theme::eyebrow(ui, "BEFORE · spotted phrases highlighted");
                    ui.add(
                        egui::Label::new(text::marked_job(source, &spans, theme::manuscript(19.0)))
                            .wrap(),
                    );
                } else {
                    theme::eyebrow(ui, "AFTER");
                    if self.show_changes {
                        self.cache.comparison(source, &result, 19.0).show(ui);
                    } else {
                        let job = text::plain_job(&result, theme::manuscript(19.0), INK);
                        ui.add(egui::Label::new(job).wrap());
                    }
                }
            });
        });
        ui.add_space(8.0);
        let removed = self.cache.removed(source, &result).to_vec();
        theme::card(ui, |ui| {
            theme::heading(ui, "Spotted phrases that are gone");
            if removed.is_empty() {
                ui.label(RichText::new("None of the spotted phrases were removed.").color(SOFT));
            }
            for phrase in removed.iter().take(40) {
                ui.horizontal_wrapped(|ui| {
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

fn board_row(ui: &mut egui::Ui, check: &CheckProgress, score: Option<f64>, baseline: Option<f64>) {
    let score = score.filter(|s| live::valid_score(*s));
    let (label, ink) = match score {
        Some(score) if score >= check.floor => (format!("Pass · score {score:.2}"), TEAL),
        Some(score) => (format!("Below pass line · score {score:.2}"), ROSE),
        None => ("Not scored yet".to_owned(), SOFT),
    };
    ui.push_id(&check.id, |ui| {
        let line = format!("{label} · pass line {:.2}", check.floor);
        egui::CollapsingHeader::new(check.name()).show(ui, |ui| {
            ui.label(check.meaning());
            if !check.fix.is_empty() {
                theme::caption(
                    ui,
                    format!("When it fails, helpers are told: {}", check.fix),
                );
            }
        });
        ui.label(
            RichText::new(match baseline.filter(|s| live::valid_score(*s)) {
                Some(start) => format!("{line} · original {start:.2}"),
                None => line,
            })
            .color(ink),
        );
        ui.add_space(4.0);
    });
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
pub(super) fn phase_words(snapshot: &RunProgress) -> String {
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
        use crate::api::AttemptProgress;

        let ctx = egui::Context::default();
        let mut attempt = AttemptProgress {
            k: 7,
            status: "generating".into(),
            model: "fixture:writer".into(),
            ..AttemptProgress::default()
        };
        let mut motion = PipelineMotion::default();
        let mut frame = |time, candidate: &AttemptProgress, reduced| {
            let snapshot = RunProgress {
                cands: vec![candidate.clone()],
                ..RunProgress::default()
            };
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
