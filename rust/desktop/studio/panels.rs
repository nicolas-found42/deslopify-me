use super::{ACTIONS, Action, Dock, Palette, StoryFilter, Studio};
use crate::desktop::{live, theme, words};
use eframe::egui::{self, Rect, RichText, Stroke, vec2};

impl Studio {
    pub(super) fn journey(&mut self, ui: &mut egui::Ui, wide: bool) -> egui::Id {
        let short = theme::is_short_workspace(ui);
        let margin = if short {
            vec2(12.0, 6.0)
        } else {
            vec2(20.0, 10.0)
        };
        let panel = egui::Panel::top("journey")
            .frame(
                egui::Frame::new()
                    .fill(theme::CHROME)
                    .inner_margin(egui::Margin::from(margin)),
            )
            .show(ui, |ui| {
                let background = ui.painter().add(egui::Shape::Noop);
                let origin = ui.min_rect().min;
                let commands = ui
                    .horizontal_wrapped(|ui| {
                        if !short {
                            theme::studio_mark(ui);
                            ui.label(
                                RichText::new("deslop studio")
                                    .font(theme::manuscript(27.0))
                                    .color(theme::ON_CHROME),
                            );
                        }
                        let commands = ui
                            .push_id("actions", |ui| {
                                theme::chrome_button(
                                    ui,
                                    &format!("Actions  {}", words::keys("⌘K")),
                                    self.palette.is_some(),
                                )
                            })
                            .inner;
                        if commands.clicked() {
                            self.palette = Some(Palette::default());
                        }
                        if short {
                            let width = ui.available_size_before_wrap().x.min(275.0);
                            self.journey_menu(ui, width);
                        } else {
                            self.journey_tools(ui, wide);
                        }
                        commands.id
                    })
                    .inner;
                if !short {
                    ui.add_space(2.0);
                    let width = ui.available_width();
                    if width < 900.0 {
                        self.journey_menu(ui, width.min(275.0));
                    } else {
                        self.journey_tabs(ui);
                    }
                }
                let rect = Rect::from_min_max(origin, ui.min_rect().max).expand2(margin);
                ui.painter().set(
                    background,
                    theme::gradient(
                        rect,
                        [
                            theme::CHROME,
                            theme::CHROME,
                            theme::CHROME_EDGE,
                            theme::CHROME,
                        ],
                    ),
                );
                commands
            });
        self.tour_regions[0] = panel.response.rect;
        panel.inner
    }

    fn journey_tools(&mut self, ui: &mut egui::Ui, wide: bool) {
        if theme::chrome_button(ui, "Tour", false)
            .on_hover_text("Take the tour · F1")
            .clicked()
        {
            self.act(ui.ctx(), Action::Tour);
        }
        if theme::chrome_button(ui, "Explain", wide && self.show_explain).clicked() {
            self.act(ui.ctx(), Action::ToggleExplain);
        }
        if theme::chrome_button(
            ui,
            "Live story",
            wide && self.show_story.unwrap_or(self.snapshot.is_some()),
        )
        .clicked()
        {
            self.act(ui.ctx(), Action::ToggleStory);
        }
    }

    fn journey_menu(&mut self, ui: &mut egui::Ui, width: f32) {
        let subtitles = self.subtitles();
        let mut chosen = false;
        let id = ui.make_persistent_id(egui::IdSalt::new("compact-journey"));
        let escape = egui::ComboBox::is_open(ui.ctx(), id)
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        let menu_height = (ui.ctx().content_rect().height() - 58.0)
            .max(44.0)
            .min(ui.spacing().combo_height);
        let journey = egui::ComboBox::from_id_salt("compact-journey")
            .selected_text(format!(
                "{}. {}",
                self.stage + 1,
                words::STAGE_NAMES[self.stage]
            ))
            .width(width)
            .height(menu_height)
            .truncate()
            .show_ui(ui, |ui| {
                for (step, subtitle) in subtitles.iter().enumerate() {
                    if ui
                        .add_enabled(
                            self.reachable(step),
                            egui::Button::selectable(
                                self.stage == step,
                                self.step_label(step, subtitle),
                            ),
                        )
                        .clicked()
                    {
                        self.stage = step;
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .accessible_name(format!(
                "Journey. Step {} of 5. {}",
                self.stage + 1,
                words::STAGE_NAMES[self.stage]
            ));
        if chosen || escape {
            journey.request_focus();
        }
    }

    fn journey_tabs(&mut self, ui: &mut egui::Ui) {
        let subtitles = self.subtitles();
        ui.horizontal(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::Role::TabList);
                node.set_label("Journey");
            });
            let width = (ui.available_width() - 4.0 * ui.spacing().item_spacing.x) / 5.0;
            for (step, subtitle) in subtitles.iter().enumerate() {
                let current = step == self.stage;
                let done = self.step_done(step);
                let warn = step == 1
                    && !self.setup.problems(&self.draft.text).is_empty()
                    && self.run.is_none();
                let marker = format!("{:02}", step + 1);
                let response = theme::chapter(
                    ui,
                    width,
                    words::STAGE_NAMES[step],
                    subtitle,
                    theme::Chapter {
                        marker: &marker,
                        complete: done,
                        current,
                        warning: warn,
                        reachable: self.reachable(step),
                    },
                );
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_selected(current);
                    node.clear_toggled();
                });
                self.tip(&response, words::STAGE_KEYS[step]);
                if response.clicked() {
                    self.stage = step;
                }
            }
        });
    }

    fn step_label(&self, step: usize, subtitle: &str) -> String {
        let state = if step == self.stage {
            "Current · "
        } else if self.step_done(step) {
            "Done · "
        } else {
            ""
        };
        format!(
            "{}. {}\n{state}{subtitle}",
            step + 1,
            words::STAGE_NAMES[step]
        )
    }

    pub(super) fn dock_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(dock) = self.dock else { return };
        let title = match dock {
            Dock::Explain => "Explain",
            Dock::Story => "Live story",
        };
        if !opening && let Some(id) = self.focus_in_dock.take() {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        let modal = theme::dialog(ctx, "studio-dock", title, 350.0, |ui| {
            let close = ui.button("Close");
            if opening {
                close.request_focus();
            }
            match dock {
                Dock::Explain => self.explainer_content(ui),
                Dock::Story => self.story_content(ui),
            }
            close.clicked()
        });
        if modal.inner || modal.should_close() {
            self.dock = None;
            self.focus_in_dock = None;
        }
    }

    fn step_done(&self, step: usize) -> bool {
        let finished = self.finished();
        match step {
            0 => {
                !crate::preservation::is_blank(&self.draft.text)
                    && (self.stage > 0 || self.run.is_some())
            }
            1 => self.run.is_some(),
            2 => self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| live::run_stage(snapshot) > step),
            3 => self.snapshot.as_ref().is_some_and(|snapshot| {
                live::run_stage(snapshot) > step && self.tracker.final_check_ran(snapshot)
            }),
            _ => finished,
        }
    }

    fn subtitles(&self) -> [String; 5] {
        let words_in_draft = crate::preservation::word_count(&self.draft.text);
        let problems = self.setup.problems(&self.draft.text).len();
        let helpers = self.setup.team.len();
        let snapshot = self.snapshot.as_ref();
        [
            words::count(words_in_draft, "word"),
            if self.run.is_some() || problems == 0 {
                format!(
                    "{helpers} {}",
                    if helpers == 1 { "helper" } else { "helpers" }
                )
            } else {
                format!("{problems} to fix")
            },
            snapshot.map_or_else(
                || "not started".into(),
                |s| format!("round {}", s.iteration.max(1)),
            ),
            match snapshot {
                Some(s) if live::run_stage(s) == 3 => "checking…".into(),
                Some(s) if live::run_stage(s) == 4 && self.tracker.final_check_ran(s) => {
                    "done".into()
                }
                Some(s) if live::run_stage(s) == 4 => "skipped".into(),
                _ => "waiting".into(),
            },
            match snapshot {
                Some(s) if s.is_finished() => match (s.outcome_code.as_str(), s.status.as_str()) {
                    (_, "error") => "problem".into(),
                    ("PASS", _) => "passed".into(),
                    (_, "stopped") => "stopped".into(),
                    _ => "best so far".into(),
                },
                _ => "—".into(),
            },
        ]
    }

    // ---- left: Explain this -----------------------------------------------------------

    pub(super) fn reserve_explainer(&mut self, ui: &mut egui::Ui) -> egui::Ui {
        let colors = theme::colors(ui);
        let panel = egui::Panel::left("explain")
            .exact_size(238.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(colors.dock)
                    .inner_margin(14)
                    .stroke(Stroke::new(1.0, colors.line)),
            )
            .show(ui, |ui| {
                ui.new_child(egui::UiBuilder::new().id_salt("explain-content"))
            });
        self.tour_regions[1] = panel.response.rect;
        panel.inner
    }

    pub(super) fn explainer(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .animated(false)
            .id_salt("explain-sidebar")
            .show(ui, |ui| {
                self.explainer_content(ui);
                theme::follow_focus(ui);
            });
    }

    fn explainer_content(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        theme::eyebrow(ui, "EXPLAIN THIS");
        if let Some(entry) = words::explanation(self.shown) {
            egui::Frame::new()
                .fill(colors.accent_wash)
                .corner_radius(12)
                .inner_margin(14)
                .show(ui, |ui| Self::explanation_card(ui, entry));
        }
        ui.add_space(10.0);
        self.guide(ui);
    }

    fn guide(&mut self, ui: &mut egui::Ui) {
        theme::eyebrow(ui, "GLOSSARY");
        for entry in words::EXPLAIN.iter().skip(5) {
            let response = ui.button(entry.title);
            self.tip(&response, entry.key);
            if response.clicked() {
                self.pinned_term = Some(entry.key);
                self.explanation = Some(entry.key);
                if self.dock.is_some() {
                    self.focus_in_dock = Some(response.id);
                }
            }
        }
        ui.add_space(10.0);
        theme::eyebrow(ui, "KEYBOARD SHORTCUTS");
        for (action, name, keys) in ACTIONS.iter().filter(|(_, _, keys)| !keys.is_empty()) {
            if matches!(action, Action::Step(step) if *step > 0) {
                continue;
            }
            let name = name.replace("Go to step 1 · Your text", "Go to a step (1–5)");
            ui.label(format!("{} · {name}", words::keys(keys)));
        }
        ui.label(words::keys("⌘+ / ⌘− / ⌘0 · Zoom in, out, or reset"));
    }

    fn explanation_card(ui: &mut egui::Ui, entry: &words::Explanation) {
        let colors = theme::colors(ui);
        let width = ui.available_width();
        ui.set_width(width);
        let layout = |entry: &words::Explanation| {
            [
                RichText::new(entry.title)
                    .size(17.0)
                    .strong()
                    .color(colors.accent),
                RichText::new(entry.what).color(colors.ink),
                theme::small("Why it matters").strong(),
                RichText::new(entry.why).color(colors.soft),
            ]
            .map(|text| {
                egui::WidgetText::from(text).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Wrap),
                    width,
                    egui::FontSelection::Default,
                )
            })
        };
        let rows = layout(entry);
        // Reserve room for the tallest explanation so hover cannot move its
        // own glossary row. Use the current fonts and wrap width.
        let tallest = words::EXPLAIN
            .iter()
            .map(|entry| layout(entry).iter().map(|row| row.size().y).sum())
            .fold(0.0_f32, f32::max);
        let section_gap = 4.0;
        ui.set_min_height(tallest + 3.0 * ui.spacing().item_spacing.y + section_gap);
        let [title, what, why_title, why] = rows;
        ui.label(title);
        ui.label(what);
        ui.add_space(section_gap);
        ui.label(why_title);
        ui.label(why);
    }

    // ---- right: the live story ---------------------------------------------------------

    pub(super) fn reserve_story(&mut self, ui: &mut egui::Ui) -> egui::Ui {
        let colors = theme::colors(ui);
        let panel = egui::Panel::right("story")
            .exact_size(300.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(colors.card)
                    .inner_margin(12)
                    .stroke(Stroke::new(1.0, colors.line)),
            )
            .show(ui, |ui| {
                ui.new_child(egui::UiBuilder::new().id_salt("story-content"))
            });
        self.tour_regions[3] = panel.response.rect;
        panel.inner
    }

    pub(super) fn story(&mut self, ui: &mut egui::Ui) {
        theme::heading(ui, "Live story");
        self.story_content(ui);
    }

    fn story_content(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (filter, name) in [
                (StoryFilter::All, "All"),
                (StoryFilter::Improvements, "Improvements"),
                (StoryFilter::Problems, "Problems"),
            ] {
                if ui.selectable_label(self.filter == filter, name).clicked() {
                    self.filter = filter;
                }
            }
        });
        ui.separator();
        self.story_entries(ui);
    }

    fn story_entries(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        let Some(snapshot) = self.snapshot.as_ref() else {
            ui.add(
                egui::Label::new(RichText::new(
                    "Nothing yet. When the helpers start, each attempt appears here as a short story.",
                ).color(colors.soft))
                .wrap(),
            );
            return;
        };
        let checks = live::checks(Some(snapshot));
        let entries: Vec<_> = self
            .tracker
            .attempts()
            .filter(|attempt| {
                let ending = live::ending(&attempt.candidate);
                match self.filter {
                    StoryFilter::All => true,
                    StoryFilter::Improvements => {
                        ending == Some(live::Ending::Scored) && attempt.became_best
                    }
                    StoryFilter::Problems => matches!(
                        ending,
                        Some(
                            live::Ending::WriterFailed
                                | live::Ending::BrokeRule
                                | live::Ending::MeaningChanged
                        )
                    ),
                }
            })
            .collect();
        const SHOWN: usize = 300;
        let hidden = entries.len().saturating_sub(SHOWN);
        let mut select = None;
        egui::ScrollArea::vertical()
            .animated(false)
            .id_salt("story-list")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let missing_improvements = if self.filter == StoryFilter::Improvements {
                    self.tracker.improvements().saturating_sub(entries.len())
                } else {
                    0
                };
                if missing_improvements > 0 {
                    ui.label(theme::small(format!(
                        "Details for {} from earlier rounds are unavailable.",
                        words::count(missing_improvements, "improvement")
                    )));
                }
                if entries.is_empty() && missing_improvements == 0 {
                    ui.label(
                        RichText::new("No attempts match this filter yet.").color(colors.soft),
                    );
                }
                if hidden > 0 {
                    ui.label(theme::small(format!(
                        "{hidden} earlier attempts are in the run folder."
                    )));
                }
                let mut last_round = 0;
                for attempt in entries.iter().skip(hidden) {
                    let candidate = &attempt.candidate;
                    let round = attempt.round;
                    if round != last_round {
                        last_round = round;
                        ui.add_space(4.0);
                        theme::eyebrow(ui, &format!("ROUND {round}"));
                    }
                    let became_best = attempt.became_best;
                    let fails_after = candidate
                        .scores
                        .as_ref()
                        .map(|scores| live::failing(scores, &checks).len())
                        .or(candidate.n_fail);
                    let body = live::story(candidate, became_best, fails_after);
                    let number = attempt.id + 1;
                    ui.push_id(attempt.id, |ui| {
                        theme::heading(ui, &format!("Attempt {number}"));
                        ui.add(egui::Label::new(body).wrap());
                        let label = if candidate.text.is_empty() {
                            "View attempt"
                        } else {
                            "View changes"
                        };
                        let response = ui
                            .button(label)
                            .accessible_name(format!("{label} for attempt {number}"));
                        if response.clicked() {
                            if self.dock.is_some() {
                                self.focus_in_dock = Some(response.id);
                            }
                            select = Some((attempt.id, candidate.unit.clone()));
                        }
                    });
                    ui.add_space(8.0);
                }
                theme::follow_focus(ui);
            });
        if let Some((id, unit)) = select {
            self.selected = Some(id);
            self.focus_part = Some(unit);
        }
    }
}
