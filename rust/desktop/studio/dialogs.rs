use super::{ACTIONS, Action, Dialog, DraftMode, DraftReplacement, Severity, Studio};
use crate::{
    api::StopMode,
    desktop::{picker::Choice, theme, words},
};
use eframe::egui;

impl Studio {
    pub(super) fn show_dialog(&mut self, ctx: &egui::Context, dialog: Dialog, opening: bool) {
        match dialog {
            Dialog::Picker => self.picker_dialog(ctx, opening),
            Dialog::Palette => self.palette_dialog(ctx, opening),
            Dialog::Quit => self.quit_dialog(ctx, opening),
            Dialog::ReplaceDraft => self.replace_draft_dialog(ctx, opening),
            Dialog::Tour => self.tour_dialog(ctx, opening),
            Dialog::Explanation => self.explanation_dialog(ctx, opening),
            Dialog::Attempt => self.attempt_dialog(ctx, opening),
            Dialog::Dock => self.dock_dialog(ctx, opening),
        }
    }

    fn replace_draft_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let colors = theme::palette(ctx.theme());
        let Some(replacement) = &self.draft_replacement else {
            return;
        };
        let (title, detail, action) = match replacement {
            DraftReplacement::File { name, .. } => (
                "Replace the current draft?",
                format!("Opening {name} discards the unsaved edits in this draft."),
                "Discard edits and open",
            ),
            DraftReplacement::Clear => (
                "Clear the current draft?",
                "This removes all text from the editor.".into(),
                "Clear draft",
            ),
            DraftReplacement::Fresh => (
                "Discard your draft and start fresh?",
                "Starting fresh discards this unsaved draft.".into(),
                "Discard draft",
            ),
            DraftReplacement::Result(_) => (
                "Replace your draft with the result?",
                "Using the result discards the unsaved edits in this draft.".into(),
                "Discard edits and use result",
            ),
        };
        let modal = theme::dialog(ctx, "replace-draft", title, 460.0, |ui| {
            theme::caption(ui, detail);
            ui.horizontal_wrapped(|ui| {
                let keep = ui.button("Keep draft");
                if opening {
                    keep.request_focus();
                }
                let discard = ui.add(theme::primary(action, colors.error));
                (keep.clicked(), discard.clicked())
            })
            .inner
        });
        let (keep, discard) = modal.inner;
        if discard && let Some(replacement) = self.draft_replacement.take() {
            self.return_focus = None;
            self.replace_draft(replacement);
        } else if keep || modal.should_close() {
            self.draft_replacement = None;
        }
    }

    fn picker_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let title = if picker.backup {
            "Choose a backup helper"
        } else {
            "Add helpers"
        };
        let modal = theme::dialog(ctx, "picker", title, 860.0, |ui| {
            picker.ui(ui, opening, |id| self.setup.provider(id))
        });
        let clicking_away_with_selection =
            picker.has_selection() && modal.backdrop_response.clicked();
        match if !clicking_away_with_selection && modal.should_close() {
            Choice::Cancel
        } else {
            modal.inner
        } {
            Choice::Keep => {}
            Choice::Cancel => self.picker = None,
            Choice::Use(models) => {
                self.setup.add_models(&models, picker.backup);
                self.picker = None;
                self.save_team();
            }
        }
    }

    fn palette_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let colors = theme::palette(ctx.theme());
        let reachable: [bool; 5] = std::array::from_fn(|step| self.reachable(step));
        let running = self.running();
        let finished = self.finished();
        let has_run = self.run.as_ref().is_some_and(|run| run.out_dir.is_some());
        let Some(palette) = &mut self.palette else {
            return;
        };
        let search = egui::Id::unique("studio-command-search");
        let search_focused = ctx.memory(|memory| memory.has_focus(search));
        let consume = |key| {
            search_focused && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
        };
        let up = consume(egui::Key::ArrowUp);
        let down = consume(egui::Key::ArrowDown);
        let enter = consume(egui::Key::Enter);
        let modal = theme::dialog(ctx, "palette", "Find an action", 460.0, |ui| {
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut palette.query)
                        .id(search)
                        .hint_text("Type what you want to do")
                        .desired_width(f32::INFINITY),
                )
                .accessible_name("Search commands");
            if opening {
                field.request_focus();
            }
            if field.changed() {
                palette.selected = 0;
                palette.navigated = false;
            }
            let needle = palette.query.to_lowercase();
            let matching: Vec<_> = ACTIONS
                .iter()
                .filter(|(action, name, _)| {
                    let available = match action {
                        Action::Step(step) => reachable[*step],
                        Action::StopAfterRound | Action::StopNow => running,
                        Action::CopyResult | Action::SaveResult | Action::EditAndRerun => finished,
                        Action::OpenRunFolder => has_run,
                        Action::OpenFile
                        | Action::AddHelpers
                        | Action::ChooseBackup
                        | Action::StartFresh => !running,
                        _ => true,
                    };
                    available && name.to_lowercase().contains(&needle)
                })
                .collect();
            let mut chosen = None;
            if matching.is_empty() {
                theme::status(ui, "No matching commands.", colors.soft, false);
            } else {
                let had_selection = palette.navigated || !needle.trim().is_empty();
                if up || down {
                    palette.selected = if had_selection {
                        (palette.selected + matching.len() + usize::from(down) - usize::from(up))
                            % matching.len()
                    } else if up {
                        matching.len() - 1
                    } else {
                        0
                    };
                    palette.navigated = true;
                } else {
                    palette.selected = palette.selected.min(matching.len() - 1);
                }
                let has_selection = palette.navigated || !needle.trim().is_empty();
                if has_selection && enter {
                    chosen = Some(matching[palette.selected].0);
                }
                theme::caption(ui, "↑ ↓ to select · Enter to run · Esc to close");
                for (index, (action, name, keys)) in matching.into_iter().enumerate() {
                    let label = if keys.is_empty() {
                        (*name).to_owned()
                    } else {
                        format!("{name} · {}", words::keys(keys))
                    };
                    let selected = has_selection && index == palette.selected;
                    let response = ui.selectable_label(selected, label);
                    if response.clicked() {
                        chosen = Some(*action);
                    }
                    if selected && (up || down || field.changed()) {
                        response.scroll_to_me(None);
                    }
                }
            }
            (chosen, ui.button("Close").clicked())
        });
        let (chosen, close) = modal.inner;
        let shortcut = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        if modal.should_close() || close || shortcut {
            self.palette = None;
        } else if let Some(action) = chosen {
            self.palette = None;
            self.act(ctx, action);
        }
    }

    fn quit_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let colors = theme::palette(ctx.theme());
        let modal = theme::dialog(ctx, "quit", "Stop the run and quit?", 420.0, |ui| {
            theme::caption(
                ui,
                "The helpers are still working. Studio will close after the run stops and saves its result in the run folder.",
            );
            ui.horizontal_wrapped(|ui| {
                let keep = ui.button("Keep working");
                if opening {
                    keep.request_focus();
                }
                let stop = ui.add(theme::primary("Stop and quit", colors.error));
                (keep.clicked(), stop.clicked())
            })
            .inner
        });
        let (keep, stop) = modal.inner;
        if stop {
            if self.run.as_ref().is_some_and(|run| run.stop(StopMode::Now)) {
                self.confirm_quit = false;
                self.quitting = true;
            } else {
                self.notify("Could not ask the editing API to stop.", Severity::Error);
            }
        } else if keep || modal.should_close() {
            self.confirm_quit = false;
        }
    }

    fn tour_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let colors = theme::palette(ctx.theme());
        let Some(step) = self.tour else { return };
        let (title, body) = words::TOUR[step];
        let target = self.tour_regions[if step < self.tour_regions.len() {
            step
        } else {
            0
        }];
        let target = if target.is_positive() {
            target
        } else {
            self.tour_regions[0]
        };
        let modal = theme::dialog_with_spotlight(ctx, "tour", title, 400.0, Some(target), |ui| {
            theme::status(
                ui,
                format!("Tour · {} of {}", step + 1, words::TOUR.len()),
                colors.soft,
                false,
            );
            ui.label(words::keys(body));
            ui.horizontal_wrapped(|ui| {
                let last = step + 1 == words::TOUR.len();
                let next = ui.add(theme::primary(
                    if last { "Start using it" } else { "Next" },
                    colors.accent,
                ));
                if opening {
                    next.request_focus();
                }
                if next.clicked() {
                    self.tour = if last { None } else { Some(step + 1) };
                    if last && self.return_focus.is_none() {
                        self.draft.mode = DraftMode::FocusEditor;
                    }
                }
                if step > 0 && ui.button("Back").clicked() {
                    self.tour = Some(step - 1);
                }
                if ui.button("Skip the tour").clicked() {
                    self.tour = None;
                    if self.return_focus.is_none() {
                        self.draft.mode = DraftMode::FocusEditor;
                    }
                }
            });
        });
        if modal.should_close() {
            self.tour = None;
            if self.return_focus.is_none() {
                self.draft.mode = DraftMode::FocusEditor;
            }
        }
    }

    fn explanation_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(entry) = self.explanation.and_then(words::explanation) else {
            return;
        };
        let modal = theme::dialog(ctx, "definition", entry.title, 420.0, |ui| {
            ui.label(entry.what);
            theme::eyebrow(ui, "Why it matters");
            theme::caption(ui, entry.why);
            let close = ui.button("Close");
            if opening {
                close.request_focus();
            }
            close.clicked()
        });
        if modal.should_close() || modal.inner {
            self.explanation = None;
        }
    }
}
