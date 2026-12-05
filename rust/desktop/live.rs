//! Read a running or finished run's snapshot as parts, attempts, a story and check scores.

use super::words;
use crate::{
    api::{AttemptProgress, CheckProgress, PartProgress, RunProgress},
    battery,
    engine::Scores,
    spec,
};
use serde_json::Value;
use std::borrow::Cow;

/// Which of the five stages a run is in.
pub fn run_stage(snapshot: &RunProgress) -> usize {
    if snapshot.is_finished() {
        4
    } else if snapshot.phase.starts_with("verifying") {
        3
    } else {
        2
    }
}

impl CheckProgress {
    pub fn name(&self) -> String {
        words::check_name(&self.id, &self.label)
    }

    pub fn meaning(&self) -> String {
        words::plain_check(&self.id).map_or_else(|| self.label.clone(), |(_, what)| what.into())
    }
}

/// The run's recorded policy, or the installed one before a run.
pub fn checks(snapshot: Option<&RunProgress>) -> Cow<'_, [CheckProgress]> {
    if let Some(snapshot) = snapshot.filter(|s| !s.checks.is_empty()) {
        return Cow::Borrowed(&snapshot.checks);
    }
    Cow::Owned(
        battery::installed()
            .iter()
            .map(|param| CheckProgress {
                id: param.id.clone(),
                label: param.label.clone(),
                group: param.group.clone(),
                floor: param.floor(),
                fix: param.fix.clone(),
            })
            .collect(),
    )
}

pub fn valid_score(score: f64) -> bool {
    (0.0..=1.0).contains(&score)
}

pub fn failing(scores: &Scores, checks: &[CheckProgress]) -> Vec<(String, f64, f64)> {
    checks
        .iter()
        .filter_map(|check| {
            let score = scores.get(&check.id).copied().filter(|s| valid_score(*s))?;
            (score < check.floor).then(|| (check.name(), score, check.floor))
        })
        .collect()
}

pub fn parts(snapshot: &RunProgress) -> Cow<'_, [PartProgress]> {
    if !snapshot.units.is_empty() {
        return Cow::Borrowed(&snapshot.units);
    }
    let text = if snapshot.text.is_empty() {
        &snapshot.source_text
    } else {
        &snapshot.text
    };
    Cow::Owned(vec![PartProgress {
        source: snapshot.source_text.clone(),
        text: text.clone(),
        scores: snapshot.scores.clone(),
        ..PartProgress::default()
    }])
}

/// Where an attempt stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    WriterFailed,
    BrokeRule,
    MeaningChanged,
    Scored,
    Interrupted,
}

pub fn ending(candidate: &AttemptProgress) -> Option<Ending> {
    if candidate.status == "scored" {
        return Some(Ending::Scored);
    }
    if candidate.in_progress() {
        return candidate.ended.map(|_| Ending::Interrupted);
    }
    Some(
        match (candidate.status.as_str(), candidate.reached.as_str()) {
            (_, "generating" | "queued") => Ending::WriterFailed,
            (_, "faithful?") => Ending::MeaningChanged,
            ("error", "scoring") => Ending::WriterFailed,
            _ => Ending::BrokeRule,
        },
    )
}

/// The pipeline station an attempt is at or stopped in: write, safety, meaning, scoring, scored.
pub fn station(candidate: &AttemptProgress) -> usize {
    if candidate.status == "scored" {
        return 4;
    }
    match candidate.reached.as_str() {
        "checking" | "repairing" => 1,
        "faithful?" => 2,
        "scoring" => 3,
        _ => 0,
    }
}

/// One attempt of the run, numbered across rounds.
#[derive(Clone, Debug)]
pub struct Attempt {
    /// Counted from zero across the whole run.
    pub id: usize,
    pub round: usize,
    pub candidate: AttemptProgress,
    pub became_best: bool,
}

/// The engine replaces its candidates every round and numbers them within the round,
/// so the tracker keeps each finished round to tell the whole run's story.
#[derive(Default)]
pub struct Tracker {
    done: Vec<Attempt>,
    current: Vec<Attempt>,
    round: usize,
    next_id: usize,
    accepted_total: Option<usize>,
    verifying_seen: bool,
}

impl Tracker {
    pub fn observe(&mut self, snapshot: &RunProgress) {
        let round = snapshot.iteration.max(1);
        if round < self.round {
            return;
        }
        self.verifying_seen |= snapshot.phase.starts_with("verifying");
        let accepted = snapshot.accepted_attempts.as_ref();
        self.accepted_total = accepted.map(|attempts| attempts.total);

        // A snapshot only carries full candidates for its own round and the one before it.
        if round > self.round {
            let previous_round = round - 1;
            if self.round < previous_round {
                self.finish_round();
            }
            if !snapshot.prev_cands.is_empty() {
                self.observe_round(
                    previous_round,
                    &snapshot.prev_cands,
                    &snapshot.units,
                    accepted,
                );
            }
            self.finish_round();
        }
        self.observe_round(round, &snapshot.cands, &snapshot.units, accepted);
    }

    fn observe_round(
        &mut self,
        round: usize,
        candidates: &[AttemptProgress],
        parts: &[crate::api::PartProgress],
        accepted: Option<&crate::engine::AcceptedAttempts>,
    ) {
        let mut previous: std::collections::HashMap<_, _> = self
            .current
            .drain(..)
            .filter(|attempt| attempt.round == round)
            .map(|attempt| (attempt.candidate.k, attempt))
            .collect();
        self.round = round;
        for candidate in candidates {
            let previous = previous.remove(&candidate.k);
            let id = match &previous {
                Some(attempt) => attempt.id,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    id
                }
            };
            let became_best = match accepted {
                Some(accepted) => accepted.keys.contains(&crate::engine::AttemptKey {
                    round,
                    candidate: candidate.k,
                }),
                None => {
                    previous.is_some_and(|attempt| attempt.became_best)
                        || (candidate.status == "scored"
                            && !candidate.text.is_empty()
                            && parts.iter().any(|part| {
                                part.name == candidate.unit && part.text == candidate.text
                            }))
                }
            };
            self.current.push(Attempt {
                id,
                round,
                candidate: candidate.clone(),
                became_best,
            });
        }
    }

    fn finish_round(&mut self) {
        self.done
            .extend(self.current.drain(..).filter_map(|mut attempt| {
                if attempt.candidate.status == "queued" {
                    return None;
                }
                if attempt.candidate.in_progress() && attempt.candidate.ended.is_none() {
                    attempt.candidate.ended = attempt.candidate.started.or(Some(0.0));
                }
                Some(attempt)
            }));
    }

    /// Every attempt so far, oldest first, without the ones still queued.
    pub fn attempts(&self) -> impl Iterator<Item = &Attempt> {
        self.done
            .iter()
            .chain(&self.current)
            .filter(|attempt| attempt.candidate.status != "queued")
    }

    pub fn attempt(&self, id: usize) -> Option<&Attempt> {
        self.attempts().find(|attempt| attempt.id == id)
    }

    pub fn candidates(&self) -> impl Iterator<Item = &AttemptProgress> {
        self.attempts().map(|attempt| &attempt.candidate)
    }

    pub fn improvements(&self) -> usize {
        self.accepted_total.unwrap_or_else(|| {
            self.attempts()
                .filter(|attempt| attempt.became_best)
                .count()
        })
    }

    /// Whether the final check read the whole text. A stopped run records a lighter
    /// evaluation of its best version, so the verifying phase is what tells them apart.
    pub fn final_check_ran(&self, snapshot: &RunProgress) -> bool {
        self.verifying_seen || matches!(snapshot.outcome_code.as_str(), "PASS" | "FAIL")
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Part number shown to people, counted from one.
pub fn part_label(name: &str) -> String {
    if name.is_empty() {
        "your text".into()
    } else {
        name.into()
    }
}

/// One attempt, told in plain words.
pub fn story(candidate: &AttemptProgress, became_best: bool, fails_after: Option<usize>) -> String {
    let who = crate::providers::short(&candidate.model);
    let part = part_label(&candidate.unit);
    let goal = words::plain_focus(&candidate.label);
    match ending(candidate) {
        None => format!(
            "{who} is working on {part} (asked to {goal}): {}…",
            words::plain_status(&candidate.status)
        ),
        Some(Ending::Scored) if became_best => match fails_after {
            Some(0) => format!(
                "{who} rewrote {part} (asked to {goal}). It kept the meaning and now passes every check."
            ),
            Some(n) => format!(
                "{who} rewrote {part} (asked to {goal}). It kept the meaning and is the new best version, with {n} {} left to pass.",
                if n == 1 { "check" } else { "checks" }
            ),
            None => format!(
                "{who} rewrote {part} (asked to {goal}). It kept the meaning and is the new best version."
            ),
        },
        Some(Ending::Scored) => format!(
            "{who} rewrote {part} (asked to {goal}). The meaning was kept, but it was not better than the current best."
        ),
        Some(Ending::Interrupted) => {
            format!("{who} was working on {part} when the run stopped.")
        }
        Some(kind) => {
            let why = match kind {
                Ending::WriterFailed => "the helper could not answer",
                Ending::MeaningChanged => "it changed what your text means",
                _ => "it broke a rule the text must keep",
            };
            let reason = plain_reason(&candidate.reason);
            if reason.is_empty() {
                format!("{who} tried {part} (asked to {goal}). Thrown away: {why}.")
            } else {
                format!("{who} tried {part} (asked to {goal}). Thrown away: {why}. {reason}")
            }
        }
    }
}

/// The engine's reason with its first letter capitalized and a closing stop.
fn plain_reason(reason: &str) -> String {
    let reason = reason.trim();
    // Provider error classes read as plain advice; the run records keep the raw message.
    for (class, advice) in [
        (
            "RateLimitError",
            "The provider's rate limit was reached; the app waits and tries again.",
        ),
        (
            "AuthenticationError",
            "The provider did not accept the API key.",
        ),
        (
            "PermissionDeniedError",
            "The provider account cannot use this model.",
        ),
        ("Timeout", "The provider did not answer in time."),
    ] {
        if reason.contains(class) {
            return advice.into();
        }
    }
    let mut chars = reason.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut text: String = first.to_uppercase().chain(chars).collect();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

/// Pipeline counts: in flight at each station, stopped at each station, and scored.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pipeline {
    pub active: [usize; 4],
    pub dropped: [usize; 4],
    pub scored: usize,
    pub interrupted: usize,
}

pub fn pipeline<'a>(candidates: impl IntoIterator<Item = &'a AttemptProgress>) -> Pipeline {
    let mut counts = Pipeline::default();
    for candidate in candidates {
        match ending(candidate) {
            None if candidate.status != "queued" => {
                counts.active[station(candidate).min(3)] += 1;
            }
            None => {}
            Some(Ending::Scored) => counts.scored += 1,
            Some(Ending::Interrupted) => counts.interrupted += 1,
            Some(_) => counts.dropped[station(candidate).min(3)] += 1,
        }
    }
    counts
}

/// A phrase the offline locators flag, with its byte range in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Spotted {
    pub check: String,
    pub text: String,
    pub reason: String,
    pub start: usize,
    pub end: usize,
}

/// Phrases worth a look, from the same offline locators the checks use.
pub fn spotted(text: &str, profile: &str) -> Vec<Spotted> {
    let offsets: Vec<usize> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let byte = |value: &Value| {
        value
            .as_u64()
            .and_then(|index| offsets.get(index as usize).copied())
    };
    spec::findings(text, &[], profile)
        .iter()
        .filter(|finding| finding["scope"] == "occurrence")
        .filter_map(|finding| {
            Some(Spotted {
                check: finding["parameter_id"].as_str()?.into(),
                text: finding["text"].as_str()?.into(),
                reason: finding["reason"].as_str().unwrap_or_default().into(),
                start: byte(&finding["start"])?,
                end: byte(&finding["end"])?,
            })
        })
        .collect()
}

/// Phrases spotted in the original that are gone from the result.
pub fn removed_phrases(before: &str, after: &str, profile: &str) -> Vec<Spotted> {
    let after = after.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    spotted(before, profile)
        .into_iter()
        .filter(|phrase| !after.contains(&phrase.text.to_lowercase()))
        .filter(|phrase| seen.insert(phrase.text.to_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate(k: usize, status: &str, reached: &str) -> AttemptProgress {
        AttemptProgress {
            k,
            status: status.into(),
            reached: reached.into(),
            model: "groq:writer".into(),
            label: "cut filler".into(),
            unit: "part 1".into(),
            ..AttemptProgress::default()
        }
    }

    #[test]
    fn endings_follow_the_last_station_reached() {
        let mut interrupted = candidate(1, "generating", "generating");
        assert_eq!(ending(&interrupted), None);
        interrupted.ended = Some(2.0);
        assert_eq!(ending(&interrupted), Some(Ending::Interrupted));
        assert_eq!(
            ending(&candidate(2, "error", "generating")),
            Some(Ending::WriterFailed)
        );
        assert_eq!(
            ending(&candidate(3, "rejected", "checking")),
            Some(Ending::BrokeRule)
        );
        assert_eq!(
            ending(&candidate(4, "rejected", "faithful?")),
            Some(Ending::MeaningChanged)
        );
        assert_eq!(
            ending(&candidate(5, "scored", "scoring")),
            Some(Ending::Scored)
        );
    }

    #[test]
    fn pipeline_counts_active_dropped_and_scored_attempts() {
        let candidates = [
            candidate(1, "generating", "generating"),
            candidate(2, "faithful?", "faithful?"),
            candidate(3, "rejected", "checking"),
            candidate(4, "rejected", "faithful?"),
            candidate(5, "scored", "scoring"),
            candidate(6, "queued", "queued"),
        ];
        let counts = pipeline(&candidates);
        assert_eq!(counts.active, [1, 0, 1, 0]);
        assert_eq!(counts.dropped, [0, 1, 1, 0]);
        assert_eq!(counts.scored, 1);
    }

    #[test]
    fn stories_explain_each_ending() {
        let mut rejected = candidate(1, "rejected", "faithful?");
        rejected.reason = "dropped the 2021 date".into();
        let text = story(&rejected, false, None);
        assert!(text.contains("changed what your text means"));
        assert!(text.ends_with("Dropped the 2021 date."));
        let best = story(&candidate(2, "scored", "scoring"), true, Some(2));
        assert!(best.contains("new best version, with 2 checks left"));
        let working = story(&candidate(3, "generating", "generating"), false, None);
        assert!(working.contains("writing a new version"));
    }

    #[test]
    fn tracker_remembers_rounds_and_best_versions() {
        let mut won = candidate(0, "scored", "scoring");
        won.text = "Better.".into();
        let mut lost = candidate(1, "scored", "scoring");
        lost.text = "Worse.".into();
        let mut snapshot = RunProgress {
            iteration: 2,
            units: vec![PartProgress {
                name: "part 1".into(),
                text: "Better.".into(),
                source: "One.".into(),
                ..PartProgress::default()
            }],
            cands: vec![won, lost],
            ..RunProgress::default()
        };
        let mut tracker = Tracker::default();
        let mut in_progress = snapshot.clone();
        in_progress.cands[0].status = "generating".into();
        in_progress.units[0].text = "One.".into();
        tracker.observe(&in_progress);
        assert_eq!(tracker.improvements(), 0);
        tracker.observe(&snapshot);
        assert_eq!(tracker.improvements(), 1);
        // The next round reuses the same candidate numbers.
        snapshot.iteration = 3;
        snapshot.cands = vec![candidate(0, "generating", "generating")];
        tracker.observe(&snapshot);
        let attempts: Vec<_> = tracker.attempts().collect();
        assert_eq!(attempts.len(), 3);
        assert_eq!(
            attempts.iter().map(|a| (a.id, a.round)).collect::<Vec<_>>(),
            [(0, 2), (1, 2), (2, 3)]
        );
        assert!(attempts[0].became_best);
        assert!(!attempts[1].became_best);
        assert_eq!(tracker.improvements(), 1);
        // Round 3's attempt finished between two looks: the engine's record wins.
        snapshot.iteration = 4;
        snapshot.prev_cands = vec![candidate(0, "rejected", "faithful?")];
        snapshot.cands = vec![candidate(0, "generating", "generating")];
        tracker.observe(&snapshot);
        let finished = tracker.attempt(2).expect("archived attempt");
        assert_eq!(ending(&finished.candidate), Some(Ending::MeaningChanged));
        // Without a record, an attempt last seen working counts as interrupted.
        snapshot.iteration = 5;
        snapshot.prev_cands.clear();
        snapshot.cands.clear();
        tracker.observe(&snapshot);
        let stale = tracker.attempt(3).expect("archived attempt");
        assert_eq!(ending(&stale.candidate), Some(Ending::Interrupted));
    }

    #[test]
    fn skipped_rounds_keep_candidate_identity_and_authoritative_improvements() {
        use crate::engine::{AcceptedAttempts, AttemptKey};

        let mut tracker = Tracker::default();
        let mut first = candidate(0, "generating", "generating");
        first.model = "writer:first".into();
        tracker.observe(&RunProgress {
            iteration: 1,
            cands: vec![first],
            accepted_attempts: Some(AcceptedAttempts::default()),
            ..RunProgress::default()
        });

        let mut second = candidate(0, "scored", "scoring");
        second.model = "writer:second".into();
        second.text = "Round two text.".into();
        let mut third = candidate(0, "scored", "scoring");
        third.model = "writer:third".into();
        third.text = second.text.clone();
        tracker.observe(&RunProgress {
            iteration: 3,
            prev_cands: vec![second],
            cands: vec![third],
            units: vec![PartProgress {
                name: "part 1".into(),
                text: "Round two text.".into(),
                ..PartProgress::default()
            }],
            accepted_attempts: Some(AcceptedAttempts {
                total: 2,
                keys: vec![AttemptKey {
                    round: 2,
                    candidate: 0,
                }],
            }),
            ..RunProgress::default()
        });

        let attempts: Vec<_> = tracker
            .attempts()
            .map(|a| (a.round, a.candidate.model.as_str(), a.became_best))
            .collect();
        assert_eq!(
            attempts,
            [
                (1, "writer:first", false),
                (2, "writer:second", true),
                (3, "writer:third", false)
            ]
        );
        assert_eq!(tracker.improvements(), 2);
    }

    #[test]
    fn a_single_unit_run_reads_as_one_part() {
        let snapshot = RunProgress {
            source_text: "Source text.".into(),
            ..RunProgress::default()
        };
        let only = parts(&snapshot);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].text, "Source text.");
        assert_eq!(run_stage(&snapshot), 2);
    }

    #[test]
    fn spotted_phrases_map_to_byte_ranges() {
        let text = "Café notes. It's important to note that the tool is robust.";
        let found = spotted(text, "general");
        assert!(!found.is_empty());
        for phrase in &found {
            assert_eq!(&text[phrase.start..phrase.end], phrase.text);
        }
        let removed = removed_phrases(text, "Café notes. The tool works.", "general");
        assert!(!removed.is_empty());
    }

    #[test]
    fn installed_checks_have_groups_and_floors() {
        let list = checks(None);
        assert_eq!(list.len(), battery::installed().len());
        assert!(list.iter().all(|check| !check.group.is_empty()));
        let mut scores = Scores::new();
        scores.insert(list[0].id.clone(), 0.0);
        assert_eq!(failing(&scores, &list).len(), 1);
    }

    #[test]
    fn provider_errors_read_as_advice() {
        assert_eq!(
            plain_reason(
                "RateLimitError: Rate limit reached for model `x` in organization `org_1`"
            ),
            "The provider's rate limit was reached; the app waits and tries again."
        );
        assert_eq!(plain_reason("too long"), "Too long.");
    }

    #[test]
    fn a_stopped_run_skips_the_final_check_unless_it_was_seen() {
        let mut snapshot = RunProgress {
            outcome_code: "INCOMPLETE".into(),
            ..RunProgress::default()
        };
        let mut tracker = Tracker::default();
        tracker.observe(&snapshot);
        assert!(!tracker.final_check_ran(&snapshot));
        snapshot.phase = "verifying the assembled document".into();
        tracker.observe(&snapshot);
        snapshot.phase = "stopped".into();
        tracker.observe(&snapshot);
        assert!(tracker.final_check_ran(&snapshot));
        let mut fresh = Tracker::default();
        snapshot.outcome_code = "PASS".into();
        fresh.observe(&snapshot);
        assert!(fresh.final_check_ran(&snapshot));
    }
}
