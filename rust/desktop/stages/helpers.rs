//! Team setup, helper cards, and pricing controls.

use crate::api::HelperTest;
use crate::desktop::setup::{Setup, TestStatus};
use crate::desktop::studio::{Action, Studio};
use crate::desktop::theme::{self, AMBER, INDIGO, INDIGO_WASH, INK, LINE, ROSE, SOFT, TEAL};
use crate::desktop::words;
use crate::providers::{self, Member, ReasoningEffort};
use eframe::egui::{self, RichText, vec2};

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

pub(in crate::desktop) struct PriceEdit {
    field: egui::Id,
    opener: egui::Id,
    text: String,
    error: Option<String>,
    focus: bool,
}

impl Studio {
    pub(in crate::desktop) fn helpers_stage(&mut self, ui: &mut egui::Ui) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_prices_show_the_rate_or_missing_price() {
        let member = Member::from_spec("groq:model");
        assert_eq!(price_line(&member).0, "Price needed before a run");
        let priced = member.with_price(Some(0.1), Some(0.5), false);
        assert!(price_line(&priced).0.contains("$0.1 to read"));
    }
}
