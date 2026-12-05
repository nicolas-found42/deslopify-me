//! Shared data and formatting for Studio stage views.

mod draft;
mod helpers;
mod review;
mod work;

pub(super) use helpers::PriceEdit;
pub(super) use work::PipelineMotion;

use super::{
    live::{self, Spotted},
    setup::STUDIO_PROFILE,
    text::{self, Comparison},
    theme, words,
};
use crate::api::RunProgress;
use eframe::egui;
use std::{
    cell::OnceCell,
    collections::HashMap,
    hash::{Hash, Hasher},
};

/// One part of the draft before a run, as the engine will split it.
pub struct DraftPart {
    pub words: usize,
    pub frozen: bool,
    pub spotted: usize,
}

/// Work that depends only on the draft or on two texts, kept between frames.
#[derive(Default)]
pub struct Cache {
    draft: String,
    pub spotted: Vec<Spotted>,
    pub parts: Vec<DraftPart>,
    result_spotted: Option<(u64, Vec<Spotted>)>,
    removed: Option<(u64, Vec<Spotted>)>,
    diffs: HashMap<u64, Option<OnceCell<Comparison>>>,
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
        self.parts = crate::units::split_units(draft, crate::units::DEFAULT_UNIT_WORDS)
            .unwrap_or_default()
            .into_iter()
            .filter(|unit| !crate::preservation::is_blank(&unit.text))
            .map(|unit| DraftPart {
                spotted: if unit.frozen {
                    0
                } else {
                    live::spotted(&unit.text, STUDIO_PROFILE).len()
                },
                words: crate::preservation::word_count(&unit.text),
                frozen: unit.frozen,
            })
            .collect();
    }

    fn result_spotted(&mut self, source: &str) -> &[Spotted] {
        if self.draft == source {
            return &self.spotted;
        }
        let key = hash_of(&[source]);
        if self
            .result_spotted
            .as_ref()
            .is_none_or(|(cached, _)| *cached != key)
        {
            self.result_spotted = Some((key, live::spotted(source, STUDIO_PROFILE)));
        }
        &self.result_spotted.as_ref().expect("just filled").1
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

    fn comparison_slot(&mut self, old: &str, new: &str) -> Option<&OnceCell<Comparison>> {
        let key = hash_of(&[old, new]);
        if self.diffs.len() > 400 {
            self.diffs.clear();
        }
        self.diffs
            .entry(key)
            .or_insert_with(|| text::diff_fits(old, new).then(OnceCell::new))
            .as_ref()
    }

    fn can_mark_changes(&mut self, old: &str, new: &str) -> bool {
        self.comparison_slot(old, new).is_some()
    }

    fn comparison(&mut self, old: &str, new: &str) -> Option<&Comparison> {
        Some(
            self.comparison_slot(old, new)?
                .get_or_init(|| Comparison::new(old, new)),
        )
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

fn phrase_list(
    ui: &mut egui::Ui,
    phrases: &[Spotted],
    more_label: &str,
    show_row: fn(&mut egui::Ui, &Spotted),
) {
    const VISIBLE_ROWS: usize = 6;
    const MAX_ROWS: usize = 200;
    for phrase in phrases.iter().take(VISIBLE_ROWS) {
        show_row(ui, phrase);
    }
    if let Some(more) = phrases.get(VISIBLE_ROWS..).filter(|more| !more.is_empty()) {
        ui.collapsing(format!("{more_label} ({})", more.len()), |ui| {
            for phrase in more.iter().take(MAX_ROWS - VISIBLE_ROWS) {
                show_row(ui, phrase);
            }
            if phrases.len() > MAX_ROWS {
                ui.label(theme::small(format!(
                    "Showing the first {MAX_ROWS} of {}",
                    phrases.len()
                )));
            }
        });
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
    fn checking_availability_leaves_the_cached_diff_uncomputed() {
        let mut cache = Cache::default();
        assert!(cache.can_mark_changes("before", "after"));
        assert!(
            cache
                .comparison_slot("before", "after")
                .unwrap()
                .get()
                .is_none()
        );
        let first = cache.comparison("before", "after").unwrap() as *const Comparison;
        let second = cache.comparison("before", "after").unwrap() as *const Comparison;
        assert_eq!(first, second);
    }

    #[test]
    fn clock_shows_hours_when_needed() {
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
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
