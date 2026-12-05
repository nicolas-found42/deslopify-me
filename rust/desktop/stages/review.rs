//! Final verification, check scores, and the edited result.

use super::clock;
use crate::api::{CheckProgress, RunProgress};
use crate::desktop::live;
use crate::desktop::setup::STUDIO_PROFILE;
use crate::desktop::studio::{Action, Studio};
use crate::desktop::text;
use crate::desktop::theme::{
    self, AMBER, AMBER_WASH, INDIGO, INK, ROSE, ROSE_WASH, SOFT, TEAL, TEAL_WASH,
};
use crate::desktop::words;
use crate::engine::Scores;
use eframe::egui::{self, RichText};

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

impl Studio {
    /// Every check with its score on the whole text, its pass line and the starting score.
    pub(in crate::desktop) fn board(&mut self, ui: &mut egui::Ui, snapshot: Option<&RunProgress>) {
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

    pub(in crate::desktop) fn final_stage(&mut self, ui: &mut egui::Ui) {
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

    pub(in crate::desktop) fn result_stage(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Your result");
            return;
        };
        let Some(result) = self.result_text() else {
            theme::title(ui, "Your result");
            theme::status(
                ui,
                "Waiting for the editing service to return the result…",
                SOFT,
                false,
            );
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
        let source = &snapshot.source_text;
        let change_marks = self.cache.can_mark_changes(source, &result);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            theme::heading(ui, "Before and after");
            if change_marks {
                theme::checkbox(ui, &mut self.show_changes, "Mark changes");
            }
        });
        if !change_marks {
            theme::caption(ui, text::DIFF_UNAVAILABLE);
        }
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
                    if let Some(comparison) = self
                        .show_changes
                        .then(|| self.cache.comparison(source, &result))
                        .flatten()
                    {
                        comparison.show(ui, theme::manuscript(19.0));
                    } else {
                        let job = text::plain_job(&result, theme::manuscript(19.0), INK);
                        ui.add(egui::Label::new(job).wrap());
                    }
                }
            });
        });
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
