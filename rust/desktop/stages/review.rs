//! Final verification, check scores, and the edited result.

use super::{clock, phrase_list};
use crate::api::{CheckProgress, RunProgress};
use crate::desktop::live::{self, Spotted};
use crate::desktop::studio::{Action, Studio};
use crate::desktop::text;
use crate::desktop::theme;
use crate::desktop::words;
use crate::engine::Scores;
use eframe::egui::{self, RichText};

#[derive(Debug, PartialEq, Eq)]
enum Verification {
    Waiting,
    Skipped,
    Running,
    Passed,
    Failed,
    Incomplete,
}

fn verification(snapshot: &RunProgress, started: bool) -> Verification {
    if snapshot.is_finished() {
        match snapshot.outcome_code.as_str() {
            "PASS" => Verification::Passed,
            "FAIL" => Verification::Failed,
            _ if started => Verification::Incomplete,
            _ => Verification::Skipped,
        }
    } else if snapshot.phase.starts_with("verifying") {
        Verification::Running
    } else {
        Verification::Waiting
    }
}

impl Verification {
    fn items(&self) -> impl Iterator<Item = String> {
        [
            "Putting the parts back together, with your original spacing",
            "Making sure code, quotes, numbers and links are exactly as before",
            "Comparing the meaning with your original, in both directions",
            "Reading every check again on the whole text",
            "Rechecking scores near their pass line when needed",
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| match self {
            Self::Running if index < 2 => Some(format!("Complete: {item}")),
            Self::Waiting | Self::Running | Self::Passed => Some(item.to_owned()),
            Self::Skipped | Self::Failed | Self::Incomplete => None,
        })
    }
}

fn board_row(ui: &mut egui::Ui, check: &CheckProgress, score: Option<f64>, baseline: Option<f64>) {
    let colors = theme::colors(ui);
    let score = score.filter(|s| live::valid_score(*s));
    let (label, ink) = match score {
        Some(score) if score >= check.floor => (format!("Pass · score {score:.2}"), colors.success),
        Some(score) => (format!("Below pass line · score {score:.2}"), colors.error),
        None => ("Not scored yet".to_owned(), colors.soft),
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
        let colors = theme::colors(ui);
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Final check");
            return;
        };
        theme::title(ui, "Final check");
        let verification = verification(&snapshot, self.tracker.final_check_ran(&snapshot));
        let (status, ink) = match verification {
            Verification::Waiting => ("Waiting for the parts to pass their checks.", colors.soft),
            Verification::Skipped => ("Final verification did not run.", colors.soft),
            Verification::Running => ("Verifying the assembled text.", colors.accent),
            Verification::Passed => (
                "The assembled text passed final verification.",
                colors.success,
            ),
            Verification::Failed => (
                "The assembled text failed final verification. See Your result for details.",
                colors.error,
            ),
            Verification::Incomplete => (
                "The run ended before final verification could finish. See Your result for details.",
                colors.warning,
            ),
        };
        theme::card(ui, |ui| {
            theme::status(ui, status, ink, false);
            for label in verification.items() {
                ui.label(RichText::new(label).size(15.5).color(colors.ink));
            }
        });
        ui.add_space(8.0);
        self.board(ui, Some(&snapshot));
    }

    // ---- step 5: your result -----------------------------------------------------------

    pub(in crate::desktop) fn result_stage(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Your result");
            return;
        };
        let Some(result) = self.result_text() else {
            theme::title(ui, "Your result");
            theme::status(
                ui,
                "Waiting for the editing service to return the result…",
                colors.soft,
                false,
            );
            return;
        };
        theme::title(ui, "Your result");
        let short = theme::is_short_workspace(ui);
        let (headline, mut explanation) =
            words::outcome_words(&snapshot.outcome_code, &snapshot.status);
        let passed = snapshot.outcome_code == "PASS";
        let source = &snapshot.source_text;
        if !passed
            && snapshot.status != "error"
            && snapshot.outcome_code != "NO_EDITABLE_CONTENT"
            && *source == result
        {
            explanation = if snapshot.outcome.is_empty() {
                "The run returned your original text."
            } else {
                "The run returned your original text. Open Technical detail for the recorded outcome."
            };
        }
        let (fill, ink) = match (passed, snapshot.status.as_str()) {
            (true, _) => (colors.success_wash, colors.success),
            (_, "error") => (colors.error_wash, colors.error),
            _ => (colors.warning_wash, colors.warning),
        };
        if short {
            theme::status(ui, headline, ink, snapshot.status == "error");
            self.result_actions(ui);
        }
        egui::Frame::new()
            .fill(fill)
            .corner_radius(14)
            .inner_margin(18)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !short {
                    let outcome = ui.label(
                        RichText::new(headline)
                            .font(theme::manuscript(32.0))
                            .color(ink),
                    );
                    theme::live_status(&outcome, headline, snapshot.status == "error");
                }
                ui.add(egui::Label::new(RichText::new(explanation).color(colors.ink)).wrap());
                if !snapshot.outcome.is_empty() {
                    ui.collapsing("Technical detail", |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&snapshot.outcome)
                                    .monospace()
                                    .color(colors.soft),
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
            theme::status(ui, error, colors.error, true);
        }
        if !short {
            ui.add_space(8.0);
            self.result_actions(ui);
        }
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
        let spans: Vec<_> = self
            .cache
            .result_spotted(source)
            .iter()
            .map(|phrase| (phrase.start, phrase.end))
            .collect();
        theme::columns(ui, "before-after", 2, 2, 330.0, |ui, index| {
            theme::sheet(ui, |ui| {
                if index == 0 {
                    theme::eyebrow(ui, "BEFORE · spotted phrases highlighted");
                    ui.add(
                        egui::Label::new(text::marked_job(
                            source,
                            &spans,
                            theme::manuscript(19.0),
                            colors,
                        ))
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
                        let job = text::plain_job(&result, theme::manuscript(19.0), colors.ink);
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
                ui.label(
                    RichText::new(value.as_str())
                        .size(22.0)
                        .strong()
                        .color(colors.ink),
                );
                ui.label(RichText::new(*name).strong().color(colors.soft));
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
        let removed = self.cache.removed(source, &result);
        theme::card(ui, |ui| {
            theme::heading(ui, "Spotted phrases that are gone");
            if removed.is_empty() {
                ui.label(
                    RichText::new("None of the spotted phrases were removed.").color(colors.soft),
                );
                return;
            }
            phrase_list(ui, removed, "More removed phrases", removed_row);
        });
        ui.add_space(8.0);
        self.board(ui, Some(&snapshot));
    }

    fn result_actions(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        ui.horizontal_wrapped(|ui| {
            let copy = ui.add(theme::primary("Copy result", colors.accent));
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
    }
}

fn removed_row(ui: &mut egui::Ui, phrase: &Spotted) {
    let colors = theme::colors(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("“{}”", phrase.text)).color(colors.ink));
        ui.label(theme::small(words::check_name(
            &phrase.check,
            &phrase.check,
        )));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_verification_waits_without_claiming_completed_work() {
        let mut snapshot = RunProgress {
            status: "running".into(),
            phase: "round 1".into(),
            ..Default::default()
        };
        let progress = verification(&snapshot, false);
        assert_eq!(progress, Verification::Waiting);
        assert!(progress.items().all(|item| !item.starts_with("Complete:")));

        snapshot.phase = "verifying the assembled document".into();
        let progress = verification(&snapshot, true);
        assert_eq!(progress, Verification::Running);
        let items: Vec<_> = progress.items().collect();
        assert!(items[1].starts_with("Complete:"));
        assert!(items[2].starts_with("Comparing the meaning"));
        assert!(items[3].starts_with("Reading every check"));
    }

    #[test]
    fn finished_verification_distinguishes_rejection_from_skipped_or_incomplete_work() {
        let mut snapshot = RunProgress {
            status: "stopped".into(),
            outcome_code: "INCOMPLETE".into(),
            ..Default::default()
        };
        assert_eq!(verification(&snapshot, false), Verification::Skipped);
        assert_eq!(verification(&snapshot, true), Verification::Incomplete);

        snapshot.outcome_code = "FAIL".into();
        let progress = verification(&snapshot, true);
        assert_eq!(progress, Verification::Failed);
        assert_eq!(progress.items().count(), 0);

        snapshot.status = "done".into();
        snapshot.outcome_code = "PASS".into();
        let progress = verification(&snapshot, true);
        assert_eq!(progress, Verification::Passed);
        assert_eq!(progress.items().count(), 5);
    }
}
