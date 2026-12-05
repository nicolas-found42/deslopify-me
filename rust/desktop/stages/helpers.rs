//! Team setup, helper cards, and pricing controls.

use crate::api::HelperTest;
use crate::desktop::setup::{Setup, TestStatus};
use crate::desktop::studio::{Action, Studio};
use crate::desktop::theme;
use crate::desktop::words;
use crate::providers::{self, Member, ReasoningEffort};
use eframe::egui::{self, RichText, vec2};

fn effort_name(effort: Option<ReasoningEffort>) -> &'static str {
    effort.map_or("Default", ReasoningEffort::label)
}

fn price_line(member: &Member, colors: &theme::Colors) -> (String, egui::Color32) {
    match member.billing() {
        "tokens" => (
            format!(
                "${} to read · ${} to write, per million tokens",
                member.price_in.unwrap_or_default(),
                member.price_out.unwrap_or_default()
            ),
            colors.ink,
        ),
        "unpriced" => ("Price needed before a run".into(), colors.warning),
        billing => (words::billing_words(billing).into(), colors.ink),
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
        const INTRO: &str = "Choose one or more models to suggest rewrites. A separate checker evaluates their edits.";
        let colors = theme::colors(ui);
        let locked = self.running();
        let short = theme::is_short_workspace(ui);
        let add = ui
            .horizontal_wrapped(|ui| {
                if ui.available_width() < 330.0 {
                    theme::compact_title(ui, "Your helpers");
                } else {
                    theme::title(ui, "Your helpers");
                }
                let add = ui
                    .scope_builder(
                        egui::UiBuilder::new().scope_id(egui::Id::unique("studio-add-helper")),
                        |ui| ui.add_enabled(!locked, theme::primary("Add helpers", colors.accent)),
                    )
                    .inner;
                if add.clicked() {
                    self.act(ui.ctx(), Action::AddHelpers);
                }
                if !short {
                    self.term(ui, "what is a helper?", "helper");
                }
                add
            })
            .inner;
        if !short {
            theme::caption(ui, INTRO);
        }
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            let retry = self.has_unconfirmed_start() && !locked;
            let problems = self.setup.problems(&self.draft.text);
            theme::heading(ui, "Ready to start?");
            let test = ui
                .horizontal_wrapped(|ui| {
                    let start = ui.add_enabled(
                        (problems.is_empty() || retry) && !locked && self.price_edit.is_none(),
                        theme::primary(if retry { "Retry start" } else { "Start" }, colors.success),
                    );
                    if start.clicked() {
                        self.act(ui.ctx(), Action::Start);
                    }

                    let testing = self.setup.testing();
                    let test = egui::Button::new(if testing {
                        "Testing…"
                    } else {
                        "Test my helpers"
                    });
                    let test = ui.add_enabled(
                        !locked && !testing && !self.setup.unique_members().is_empty(),
                        test,
                    );
                    if test.clicked() {
                        self.act(ui.ctx(), Action::TestHelpers);
                    }
                    if locked {
                        theme::status(
                            ui,
                            if self.snapshot.is_some() {
                                "An editing run is in progress."
                            } else {
                                "Starting the editing run…"
                            },
                            colors.soft,
                            false,
                        );
                    }
                    test
                })
                .inner;
            let disclosure =
                "Providers may charge for tests. Each distinct helper gets a sample sentence.";
            let disclosure =
                ui.add(egui::Label::new(RichText::new(disclosure).color(colors.soft)).wrap());
            ui.ctx().accesskit_node_builder(test.id, |node| {
                node.set_described_by([disclosure.id.accesskit_id()]);
            });
            if retry && self.start_problem.is_none() {
                theme::caption(ui, "Retry start uses the previous draft and helpers.");
            }
            if self.price_edit.is_some() {
                theme::caption(ui, "Save or cancel the price change before starting.");
            }
            if !retry && !problems.is_empty() && self.run.is_none() {
                ui.add_space(4.0);
                for problem in &problems {
                    ui.add(egui::Label::new(RichText::new(problem).color(colors.error)).wrap());
                }
            }
            if let Some(problem) = &self.start_problem {
                theme::status(ui, problem, colors.error, true);
            }
        });
        ui.add_space(8.0);
        if short {
            self.term(ui, "what is a helper?", "helper");
            theme::caption(ui, INTRO);
            ui.add_space(8.0);
        }
        let mut remove = None;
        let count = self.setup.team.len();
        if count < 2 {
            theme::caption(ui, "You can choose models from more than one provider.");
        }
        theme::columns(ui, "helper-team", count, 2, 315.0, |ui, index| {
            if let Some(member) = self.setup.team.get(index).cloned() {
                theme::card(ui, |ui| {
                    if self.member_card(ui, &member, locked, Some(index)) {
                        remove = Some(index);
                    }
                });
            }
        });
        if let Some(index) = remove {
            self.setup.remove(index);
            self.save_team();
            if !ui.input(|input| input.pointer.any_released()) {
                add.request_focus();
            }
        }
        ui.add_space(8.0);
        theme::columns(ui, "helper-settings", 2, 2, 265.0, |ui, index| {
            theme::card(ui, |ui| match index {
                0 => {
                    self.term(ui, "Backup helper", "backup");
                    match self.setup.fallback.clone() {
                        Some(member) => {
                            self.member_card(ui, &member, locked, None);
                        }
                        None => {
                            ui.label(RichText::new("None. Optional.").color(colors.soft));
                            theme::caption(
                                ui,
                                "Steps in after two rounds without progress, one sentence at a time.",
                            );
                            let chooser = ui
                                .scope_builder(
                                    egui::UiBuilder::new()
                                        .scope_id(egui::Id::unique("studio-backup-chooser")),
                                    |ui| {
                                        ui.add_enabled(
                                            !locked,
                                            egui::Button::new("Choose a backup helper"),
                                        )
                                    },
                                )
                                .inner;
                            if std::mem::take(&mut self.focus_backup_chooser) {
                                chooser.request_focus();
                            }
                            if chooser.clicked() {
                                self.act(ui.ctx(), Action::ChooseBackup);
                            }
                        }
                    }
                }
                _ => {
                    self.term(ui, "Checker", "checker");
                    ui.label(RichText::new("TypeSafe Jev via OpenRouter").color(colors.accent));
                    let checking = self.setup.checking_readiness();
                    if checking {
                        theme::status(ui, "Checking provider setup…", colors.soft, false);
                    } else if let Some(error) = &self.setup.readiness_error {
                        theme::status(ui, error, colors.error, false);
                    } else if let Some(status) = self.setup.provider(providers::OPENROUTER) {
                        let (message, ink) = status.problem.as_deref().map_or(
                            (
                                "OpenRouter key configured in the editing service",
                                colors.success,
                            ),
                            |problem| (problem, colors.warning),
                        );
                        theme::status(ui, message, ink, false);
                    } else {
                        theme::caption(
                            ui,
                            "The checker needs an OpenRouter key in the editing service.",
                        );
                    }
                    if ui
                        .add_enabled(!checking, egui::Button::new("Check provider setup"))
                        .clicked()
                    {
                        self.check_connections();
                    }
                    self.term(ui, "Checker cost", "cost");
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
        let colors = theme::colors(ui);
        let spec = member.spec();
        let short = providers::short(&spec);
        let name = if let Some(index) = index {
            format!("{short} · helper {}", index + 1)
        } else {
            format!("{short} · backup helper")
        };
        let mut remove = false;
        let provider = providers::provider(&member.provider);
        let can_change_team = !locked && self.price_edit.is_none();
        ui.horizontal_wrapped(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
            ui.painter()
                .circle_filled(dot.center(), 14.0, theme::writer_color(&spec));
            ui.vertical(|ui| {
                let title = ui.add(
                    egui::Label::new(RichText::new(&short).size(15.5).strong().color(colors.ink))
                        .wrap(),
                );
                ui.ctx().accesskit_node_builder(title.id, |node| {
                    node.set_role(egui::Role::Heading);
                    node.set_level(2);
                    node.set_label(&name);
                });
                if member.model.contains('/') {
                    ui.add(egui::Label::new(theme::small(&member.model)).wrap());
                }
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
                    .add_enabled(can_change_team, egui::Button::new("Change"))
                    .accessible_name(format!("Change backup helper {short}"))
                    .clicked()
            {
                self.act(ui.ctx(), Action::ChooseBackup);
            }
            let label = if index.is_some() { "Remove" } else { "Clear" };
            let action = ui
                .add_enabled(can_change_team, egui::Button::new(label))
                .accessible_name(format!("{label} {name}"));
            if action.clicked() {
                if index.is_some() {
                    remove = true;
                } else {
                    self.focus_backup_chooser = action.has_focus();
                    self.setup.set_fallback(None);
                    self.save_team();
                }
            }
        });
        ui.separator();
        self.term(ui, "Thinking", "effort");
        self.effort_control(ui, member, &name, locked);
        self.term(ui, "Price", "cost");
        self.price_control(ui, member, &name, locked, index);
        theme::eyebrow(ui, "Connection");
        let (text, ink) = match self.setup.status.get(&spec) {
            Some(TestStatus::Testing) => ("Testing…".to_owned(), colors.accent),
            Some(TestStatus::Finished(HelperTest::Passed { seconds, words })) => (
                format!(
                    "Test passed. Answered in {seconds:.1} seconds with {}.",
                    words::count(*words, "word")
                ),
                colors.success,
            ),
            Some(TestStatus::Finished(HelperTest::Failed { headline, detail })) => {
                (format!("Test failed. {headline} {detail}"), colors.error)
            }
            Some(TestStatus::Finished(HelperTest::Skipped { reason })) => {
                (format!("Not tested: {reason}"), colors.warning)
            }
            None => match self
                .setup
                .provider(&member.provider)
                .and_then(|p| p.problem.clone())
            {
                Some(problem) => (problem, colors.warning),
                None => ("Not tested yet".into(), colors.soft),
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

    fn effort_control(&mut self, ui: &mut egui::Ui, member: &Member, name: &str, locked: bool) {
        let colors = theme::colors(ui);
        let spec = member.spec();
        let options = member.reasoning_effort_options();
        ui.vertical(|ui| {
            if options.is_empty() && member.reasoning_effort.is_none() {
                if self.setup.looking_up(&spec) {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        theme::status(
                            ui,
                            format!("Checking thinking levels for {name}…"),
                            colors.soft,
                            false,
                        );
                    });
                } else if Setup::effort_unknown(member) {
                    if ui
                        .add_enabled(!locked, egui::Button::new("Check thinking levels"))
                        .accessible_name(format!("Check thinking levels for {name}"))
                        .clicked()
                    {
                        self.check_effort(member);
                    }
                } else {
                    ui.label(RichText::new("Default (no levels to choose)").color(colors.ink));
                }
            } else {
                let mut chosen = member.reasoning_effort;
                ui.add_enabled_ui(!locked, |ui| {
                    let salt = ("effort", &spec);
                    let id = ui.make_persistent_id(egui::IdSalt::new(salt));
                    let escape = egui::ComboBox::is_open(ui.ctx(), id)
                        && ui.input(|input| input.key_pressed(egui::Key::Escape));
                    let mut accepted = false;
                    let chooser = egui::ComboBox::from_id_salt(salt)
                        .selected_text(effort_name(chosen))
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show_ui(ui, |ui| {
                            for level in
                                std::iter::once(None).chain(options.iter().copied().map(Some))
                            {
                                let selected = chosen == level;
                                let option = ui.selectable_label(selected, effort_name(level));
                                ui.ctx().accesskit_node_builder(option.id, |node| {
                                    node.set_role(egui::Role::ListBoxOption);
                                    node.set_selected(selected);
                                    node.clear_toggled();
                                });
                                if option.clicked() {
                                    chosen = level;
                                    accepted = true;
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .accessible_name(format!("Thinking level for {name}"));
                    let expanded = egui::ComboBox::is_open(ui.ctx(), chooser.id);
                    ui.ctx().accesskit_node_builder(chooser.id, |node| {
                        node.set_expanded(expanded);
                        node.set_has_popup(egui::accesskit::HasPopup::Listbox);
                    });
                    if accepted || escape {
                        chooser.request_focus();
                    }
                });
                if chosen != member.reasoning_effort {
                    self.setup.set_effort(&spec, chosen);
                    self.save_team();
                }
                if let Some(problem) = member.reasoning_effort_problem() {
                    ui.add(
                        egui::Label::new(RichText::new(problem).small().color(colors.warning))
                            .wrap(),
                    );
                }
            }
            if let Some(note) = self.setup.effort_notes.get(&spec) {
                ui.add(egui::Label::new(theme::small(note.as_str())).wrap());
            }
        });
    }

    fn price_control(
        &mut self,
        ui: &mut egui::Ui,
        member: &Member,
        name: &str,
        locked: bool,
        index: Option<usize>,
    ) {
        let spec = member.spec();
        let editable = matches!(member.billing(), "tokens" | "unpriced" | "unmetered");
        let scope = egui::Id::unique(("helper-price", index, &spec));
        ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
            let editor_id = scope.with("editor");
            if self
                .price_edit
                .as_ref()
                .is_some_and(|edit| edit.field == editor_id)
            {
                self.price_editor(ui, member, name, locked);
                return;
            }
            let (text, ink) = price_line(member, theme::colors(ui));
            ui.label(RichText::new(text).color(ink));
            if editable && !locked {
                let can_edit = self.price_edit.is_none();
                ui.horizontal_wrapped(|ui| {
                    let label = if member.billing() == "unpriced" {
                        "Enter price"
                    } else {
                        "Change price"
                    };
                    let opener = ui
                        .add_enabled(can_edit, egui::Button::new(label))
                        .accessible_name(format!("{label} for {name}"));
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
                            .add_enabled(can_edit, egui::Button::new("It's free"))
                            .accessible_name(format!("It's free for {name}"))
                            .clicked()
                        {
                            self.setup.set_price(&spec, (Some(0.0), Some(0.0), false));
                            self.save_team();
                        }
                        if ui
                            .add_enabled(can_edit, egui::Button::new("Leave cost out"))
                            .accessible_name(format!("Leave cost out for {name}"))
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

    fn price_editor(&mut self, ui: &mut egui::Ui, member: &Member, name: &str, locked: bool) {
        let colors = theme::colors(ui);
        let Some(edit) = &mut self.price_edit else {
            return;
        };
        let spec = member.spec();
        ui.label("Read and write prices");
        let instructions = ui.add(egui::Label::new(theme::small(
            "Enter read and write prices in that order, in dollars per million tokens. Enter “free” to record zero cost, or “skip” to leave this helper out of the estimate. Your provider may still charge.",
        )).wrap());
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
                    .hint_text("0.10, 0.50")
                    .desired_width(ui.available_width().min(210.0)),
            )
            .accessible_name(format!("Read and write prices for {name}"));
        if field.changed() {
            edit.error = None;
        }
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
            let response =
                ui.add(egui::Label::new(RichText::new(error).color(colors.error)).wrap());
            theme::live_status(&response, error, true);
            ui.ctx().accesskit_node_builder(field.id, |node| {
                node.set_invalid(egui::accesskit::Invalid::True);
                node.set_described_by([instructions.id.accesskit_id(), response.id.accesskit_id()]);
            });
        } else {
            ui.ctx().accesskit_node_builder(field.id, |node| {
                node.set_described_by([instructions.id.accesskit_id()]);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_prices_show_the_rate_or_missing_price() {
        let member = Member::from_spec("groq:model");
        assert_eq!(
            price_line(&member, theme::palette(egui::Theme::Light)).0,
            "Price needed before a run"
        );
        let priced = member.with_price(Some(0.1), Some(0.5), false);
        assert!(
            price_line(&priced, theme::palette(egui::Theme::Light))
                .0
                .contains("$0.1 to read")
        );
    }
}
