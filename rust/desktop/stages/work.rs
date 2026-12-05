//! Run progress, active attempts, and the attempt inspector.

use super::{Cache, clock};
use crate::api::RunProgress;
use crate::desktop::live;
use crate::desktop::studio::{Action, Studio};
use crate::desktop::text;
use crate::desktop::theme;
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
        let colors = theme::colors(ui);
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
            painter.circle_filled(pos2(x, y), 5.0, colors.paper);
            painter.circle_filled(pos2(x, y), 3.6, colors.accent);
            self.dots.insert(candidate.k, spring);
        }
    }
}

impl Studio {
    pub(in crate::desktop) fn work_stage(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        let Some(snapshot) = self.snapshot.clone() else {
            self.empty_run(ui, "Watch it work");
            return;
        };
        let running = self.running();
        theme::title(ui, "Watch it work");
        if running {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !snapshot.stop_requested && !snapshot.abort_requested,
                        egui::Button::new("Stop after this round"),
                    )
                    .clicked()
                {
                    self.act(ui.ctx(), Action::StopAfterRound);
                }
                if ui
                    .add_enabled(
                        !snapshot.abort_requested,
                        egui::Button::new(RichText::new("Stop now").color(colors.error)),
                    )
                    .clicked()
                {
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
        let colors = theme::colors(ui);
        theme::title(ui, title);
        theme::card(ui, |ui| {
            ui.label(
                RichText::new(
                    "Nothing is running yet. Add your text and helpers, then press Start.",
                )
                .color(colors.soft),
            );
            if ui.button("Go to your helpers").clicked() {
                self.stage = 1;
            }
        });
    }

    fn tiles(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let colors = theme::colors(ui);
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
        let tiles: [(Option<&str>, String, &str, &str); 6] = [
            (
                Some("round"),
                snapshot.iteration.max(1).to_string(),
                "Round",
                "batches of attempts",
            ),
            (
                Some("attempt"),
                attempts.to_string(),
                "Attempts",
                "rewrites suggested",
            ),
            (
                Some("best"),
                self.tracker.improvements().to_string(),
                "Improvements",
                "kept as a new best",
            ),
            (
                Some("check"),
                if scored == 0 {
                    "—".into()
                } else {
                    format!("{passing}/{}", checks.len())
                },
                "Checks passing",
                "on the whole text",
            ),
            (
                Some("cost"),
                theme::money(snapshot.cost_jev + snapshot.cost_gen),
                "Spent",
                "helpers and checker",
            ),
            (None, clock(snapshot.elapsed), "Time", "since the start"),
        ];
        theme::card_with(ui, colors.dock, colors.line, |ui| {
            theme::columns(ui, "live-metrics", tiles.len(), 6, 126.0, |ui, index| {
                let (key, value, name, caption) = &tiles[index];
                let cell = ui.vertical(|ui| {
                    ui.label(
                        RichText::new(value)
                            .monospace()
                            .size(22.0)
                            .color(colors.ink),
                    );
                    ui.label(RichText::new(*name).strong().color(colors.soft));
                    ui.label(theme::small(*caption));
                });
                if let Some(key) = key {
                    self.tip(&cell.response, key);
                }
            });
        });
    }

    fn pipeline_card(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let colors = theme::colors(ui);
        let counts = live::pipeline(self.tracker.candidates());
        let response = theme::card(ui, |ui| {
            theme::heading(ui, "The attempt pipeline");
            const STATION_WIDTH: f32 = 110.0;
            let gap = ui.spacing().item_spacing.x;
            let width = ui.available_width();
            let show_track = width >= STATION_WIDTH * 5.0 + gap * 4.0;
            let caption = if show_track {
                "Dots show active attempts. Each check lists the helpers working there."
            } else {
                "Each stage lists the helpers working there."
            };
            theme::caption(ui, caption);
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
            if show_track {
                let (track, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 31.0), egui::Sense::hover());
                let painter = ui.painter_at(track);
                let center = track.center().y;
                painter.rect_filled(track, 7, colors.dock);
                painter.add(theme::gradient(
                    track.shrink2(vec2(8.0, 10.0)),
                    [
                        colors.accent_wash,
                        colors.success_wash,
                        colors.success_wash,
                        colors.accent_wash,
                    ],
                ));
                for station in 1..5 {
                    let x = painter
                        .round_to_pixel_center(track.left() + track.width() * station as f32 / 5.0);
                    painter.line_segment(
                        [pos2(x, center - 9.0), pos2(x, center + 9.0)],
                        Stroke::new(1.0, colors.line),
                    );
                }
                self.pipeline_motion.draw(ui, track, snapshot);
            }
            theme::columns(
                ui,
                "pipeline-stations",
                names.len(),
                5,
                STATION_WIDTH,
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
                            .color(if is_scored {
                                colors.success
                            } else {
                                colors.accent
                            }),
                    );
                    ui.label(RichText::new(names[station]).strong().color(colors.ink));
                    if let Some(reason) = drops.get(station) {
                        let dropped = counts.dropped[station];
                        ui.label(theme::small(format!("{dropped} · {reason}")).color(
                            if dropped > 0 {
                                colors.error
                            } else {
                                colors.soft
                            },
                        ));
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
            if counts.interrupted > 0 {
                theme::caption(
                    ui,
                    format!(
                        "{} interrupted",
                        words::count(counts.interrupted, "attempt")
                    ),
                );
            }
        });
        self.tip(&response.response, "pipeline");
    }

    pub(in crate::desktop) fn attempt_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some((attempt, snapshot)) = self
            .selected
            .and_then(|id| self.tracker.attempt(id))
            .zip(self.snapshot.as_deref())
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
            Self::attempt_content(ui, &mut self.cache, snapshot, attempt);
            close.clicked()
        });
        if modal.inner || modal.should_close() {
            self.selected = None;
        }
    }

    fn attempt_content(
        ui: &mut egui::Ui,
        cache: &mut Cache,
        snapshot: &RunProgress,
        attempt: &live::Attempt,
    ) {
        let colors = theme::colors(ui);
        let candidate = &attempt.candidate;
        let checks = live::checks(Some(snapshot));
        let parts = live::parts(snapshot);
        let base = if candidate.base.is_empty() {
            parts
                .iter()
                .find(|part| part.name == candidate.unit)
                .map_or(snapshot.text.as_str(), |part| part.text.as_str())
        } else {
            candidate.base.as_str()
        };
        let became_best = attempt.became_best;
        let fails_after = candidate
            .scores
            .as_ref()
            .map(|scores| live::failing(scores, &checks).len());
        ui.add(
            egui::Label::new(
                RichText::new(live::story(candidate, became_best, fails_after)).color(colors.ink),
            )
            .wrap(),
        );
        ui.horizontal_wrapped(|ui| {
            theme::chip(
                ui,
                providers::short(&candidate.model),
                colors.card,
                colors.ink,
            );
            theme::chip(
                ui,
                format!("asked to {}", words::plain_focus(&candidate.label)),
                colors.card,
                colors.ink,
            );
            theme::chip(
                ui,
                format!("round {}", attempt.round),
                colors.card,
                colors.soft,
            );
            if let (Some(start), Some(end)) = (candidate.started, candidate.ended) {
                theme::chip(
                    ui,
                    format!("{:.1} s", end - start),
                    colors.card,
                    colors.soft,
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
                            colors.warning_wash,
                            colors.warning,
                        );
                    }
                });
            }
        }
        if !candidate.text.is_empty() {
            let font = theme::manuscript(14.5);
            if let Some(comparison) = cache.comparison(base, &candidate.text) {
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
                    ui.add(
                        egui::Label::new(text::plain_job(&candidate.text, font, colors.ink)).wrap(),
                    );
                });
            }
        }
    }

    fn parts_list(&mut self, ui: &mut egui::Ui, snapshot: &RunProgress) {
        let colors = theme::colors(ui);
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
        let mut progress_by_part = HashMap::<&str, (usize, usize)>::new();
        for attempt in self.tracker.attempts() {
            progress_by_part
                .entry(&attempt.candidate.unit)
                .or_default()
                .0 += 1;
        }
        for candidate in &snapshot.cands {
            if live::ending(candidate).is_none() && candidate.status != "queued" {
                progress_by_part.entry(&candidate.unit).or_default().1 += 1;
            }
        }
        for part in parts.iter() {
            let focused = self.focus_part.as_deref() == Some(part.name.as_str());
            let failing = live::failing(&part.scores, &checks);
            let (attempts, live_now) = progress_by_part
                .get(part.name.as_str())
                .copied()
                .unwrap_or_default();
            egui::Frame::new()
                .fill(colors.card)
                .corner_radius(12)
                .inner_margin(14)
                .stroke(Stroke::new(
                    if focused { 2.0 } else { 1.0 },
                    if focused { colors.accent } else { colors.line },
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
                            ("passes every check".to_owned(), colors.success)
                        } else if part.scores.is_empty() {
                            ("waiting for its first scores".to_owned(), colors.soft)
                        } else {
                            let n = part.n_fail.unwrap_or(failing.len());
                            (
                                format!(
                                    "{n} {} below the pass line",
                                    if n == 1 { "check" } else { "checks" }
                                ),
                                colors.warning,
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
                                    colors.warning_wash,
                                    colors.warning,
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
                        let job =
                            text::plain_job(&part.text, FontId::proportional(15.0), colors.ink);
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
