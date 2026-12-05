//! The live portion of a run exposed by the v1 editing API.

use crate::engine::{Candidate, RunState, Scores};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunProgress {
    pub status: String,
    pub phase: String,
    pub outcome: String,
    pub outcome_code: String,
    pub success: bool,
    pub elapsed: f64,
    pub iteration: usize,
    pub source_text: String,
    pub text: String,
    pub scores: Scores,
    pub baseline: Scores,
    pub checks: Vec<CheckProgress>,
    pub units: Vec<PartProgress>,
    pub n_frozen: usize,
    pub cands: Vec<AttemptProgress>,
    pub prev_cands: Vec<AttemptProgress>,
    /// Absent on services that predate explicit acceptance records.
    #[serde(default)]
    pub accepted_attempts: Option<crate::engine::AcceptedAttempts>,
    pub calls_gen: usize,
    pub calls_jev: usize,
    pub cost_gen: f64,
    pub cost_jev: f64,
    pub stop_requested: bool,
    pub abort_requested: bool,
}

impl RunProgress {
    pub(crate) fn read(state: &RunState) -> Self {
        let s = state.lock();
        Self {
            status: s.status.clone(),
            phase: s.phase.clone(),
            outcome: s.outcome.clone(),
            outcome_code: s.outcome_code.clone(),
            success: s.success,
            elapsed: s.finished_at.unwrap_or_else(|| state.now()) - s.started,
            iteration: s.iteration,
            source_text: s.source_text.clone(),
            text: s.text.clone(),
            scores: s.scores.clone(),
            baseline: s.baseline.clone(),
            checks: s.evaluation_metadata["parameters"]
                .as_array()
                .and_then(|rows| rows.iter().map(CheckProgress::from_record).collect())
                .unwrap_or_default(),
            units: s.units.iter().map(PartProgress::from_record).collect(),
            n_frozen: s.n_frozen,
            cands: s.cands.iter().map(AttemptProgress::from).collect(),
            prev_cands: s.prev_cands.iter().map(AttemptProgress::from).collect(),
            accepted_attempts: Some(s.accepted_attempts.clone()),
            calls_gen: s.calls_gen,
            calls_jev: s.calls_jev,
            cost_gen: s.cost_gen,
            cost_jev: s.cost_jev,
            stop_requested: state.stop_requested(),
            abort_requested: state.abort_requested(),
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        matches!(self.status.as_str(), "done" | "stopped" | "error")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckProgress {
    pub id: String,
    pub label: String,
    pub group: String,
    #[serde(rename = "threshold")]
    pub floor: f64,
    pub fix: String,
}

impl CheckProgress {
    fn from_record(row: &Value) -> Option<Self> {
        Some(Self {
            id: row["id"].as_str()?.into(),
            label: row["label"].as_str()?.into(),
            group: string(row, "group"),
            floor: row["threshold"].as_f64()?,
            fix: string(row, "fix"),
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartProgress {
    pub name: String,
    pub source: String,
    pub text: String,
    pub scores: Scores,
    pub n_fail: Option<usize>,
    pub passed: bool,
    pub done: bool,
    pub why: String,
}

impl PartProgress {
    fn from_record(row: &Value) -> Self {
        let scores = row["scores"].as_object();
        Self {
            name: string(row, "name"),
            source: string(row, "source"),
            text: string(row, "text"),
            scores: scores
                .and_then(|scores| {
                    scores
                        .iter()
                        .map(|(id, score)| Some((id.clone(), score.as_f64()?)))
                        .collect()
                })
                .unwrap_or_default(),
            n_fail: row["n_fail"].as_u64().and_then(|n| usize::try_from(n).ok()),
            passed: row["passed"] == true,
            done: row["done"] == true,
            why: string(row, "why"),
        }
    }
}

fn string(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or_default().into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttemptProgress {
    pub k: usize,
    pub status: String,
    pub model: String,
    pub label: String,
    pub text: String,
    pub reason: String,
    pub n_fail: Option<usize>,
    pub unit: String,
    pub scores: Option<Scores>,
    pub base: String,
    pub started: Option<f64>,
    pub ended: Option<f64>,
    pub reached: String,
}

impl From<&Candidate> for AttemptProgress {
    fn from(candidate: &Candidate) -> Self {
        Self {
            k: candidate.k,
            status: candidate.status.clone(),
            model: candidate.model.clone(),
            label: candidate.label.clone(),
            text: candidate.text.clone(),
            reason: candidate.reason.clone(),
            n_fail: candidate.n_fail,
            unit: candidate.unit.clone(),
            scores: candidate.scores.clone(),
            base: candidate.base.clone(),
            started: candidate.started,
            ended: candidate.ended,
            reached: candidate.reached.clone(),
        }
    }
}

impl AttemptProgress {
    pub(crate) fn in_progress(&self) -> bool {
        Candidate::status_in_progress(&self.status)
    }
}
