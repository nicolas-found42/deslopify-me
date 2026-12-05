//! Run progress, active attempts, and the attempt inspector.

use super::clock;
use crate::api::RunProgress;
use crate::desktop::live;
use crate::desktop::studio::{Action, Studio};
use crate::desktop::text;
use crate::desktop::theme::{
    self, AMBER, AMBER_WASH, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, SOFT, TEAL, TEAL_WASH,
};
use crate::desktop::words;
use crate::providers;
use eframe::egui::{self, FontId, Rect, RichText, Stroke, pos2, vec2};
use std::collections::HashMap;

/// Tracks on-screen travel in station units, so resizing does not retarget an attempt.
#[derive(Default)]
pub(in crate::desktop) struct PipelineMotion {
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
            painter.circle_filled(pos2(x, y), 3.6, INDIGO);
            self.dots.insert(candidate.k, spring);
        }
    }
}

impl Studio {
    pub(in crate::desktop) fn work_stage(&mut self, ui: &mut egui::Ui) {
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

    pub(super) fn empty_run(&mut self, ui: &mut egui::Ui, title: &str) {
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
        let response =
            theme::card(ui, |ui| {
                theme::heading(ui, "The attempt pipeline");
                theme::caption(
                    ui,
                    "Dots show active attempts. Each check lists the helpers working there.",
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
                                theme::small(format!("{dropped} · {reason}"))
                                    .color(if dropped > 0 { ROSE } else { SOFT }),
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

    pub(in crate::desktop) fn attempt_dialog(&mut self, ctx: &egui::Context, opening: bool) {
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
            let font = theme::manuscript(14.5);
            if let Some(comparison) = self.cache.comparison(&base, &candidate.text) {
                let (added, removed) = comparison.counts();
                ui.label(theme::small(format!(
                    "{} added · {} removed",
                    words::count(added, "word"),
                    words::count(removed, "word")
                )));
                theme::card(ui, |ui| comparison.show(ui, font));
            } else {
                theme::caption(ui, text::DIFF_UNAVAILABLE);
                theme::card(ui, |ui| {
                    ui.add(egui::Label::new(text::plain_job(&candidate.text, font, INK)).wrap());
                });
            }
        }
    }

    fn parts_list(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let checks = live::checks(Some(snapshot));
        let parts = live::parts(snapshot);
        ui.horizontal_wrapped(|ui| {
            theme::heading(ui, "Parts");
            self.term(ui, "best version", "best");
            theme::checkbox(ui, &mut self.show_changes, "Show changes");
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
                            crate::preservation::capitalize(&part.name)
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
                    let comparison = self
                        .show_changes
                        .then(|| self.cache.comparison(&part.source, &part.text))
                        .flatten();
                    if let Some(comparison) = comparison {
                        comparison.show(ui, theme::manuscript(15.0));
                    } else {
                        if self.show_changes {
                            theme::caption(ui, text::DIFF_UNAVAILABLE);
                        }
                        let job = text::plain_job(&part.text, FontId::proportional(15.0), INK);
                        ui.add(egui::Label::new(job).wrap());
                    }
                });
            ui.add_space(6.0);
        }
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
}
