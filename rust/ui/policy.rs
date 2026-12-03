//! Borrow the validated policy recorded by the run for both terminal renderers.

use crate::{battery, engine::Snapshot};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub struct Parameter<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub question: &'a str,
    pub floor: f64,
}

pub fn valid_score(score: &f64) -> bool {
    (0.0..=1.0).contains(score)
}

#[derive(Clone, Copy)]
pub struct ParameterScore<'a> {
    pub parameter: Parameter<'a>,
    pub value: Option<f64>,
}

impl ParameterScore<'_> {
    pub fn passes(&self) -> bool {
        self.value
            .is_some_and(|value| value >= self.parameter.floor)
    }

    pub fn by_margin(&self, other: &Self) -> std::cmp::Ordering {
        let margin = |row: &Self| {
            row.value
                .map_or(f64::NEG_INFINITY, |value| value - row.parameter.floor)
        };
        margin(self).total_cmp(&margin(other))
    }
}

pub struct Scorecard<'a> {
    pub rows: Vec<ParameterScore<'a>>,
}

impl<'a> Scorecard<'a> {
    pub fn document(st: &'a Snapshot) -> Self {
        Self::new(st, |id| st.scores.get(id).copied())
    }

    pub fn from_values(st: &'a Snapshot, values: &HashMap<&str, f64>) -> Self {
        Self::new(st, |id| values.get(id).copied())
    }

    fn new(st: &'a Snapshot, lookup: impl Fn(&str) -> Option<f64>) -> Self {
        let rows = parameters(st)
            .into_iter()
            .map(|parameter| ParameterScore {
                value: lookup(parameter.id).filter(valid_score),
                parameter,
            })
            .collect();
        Self { rows }
    }

    pub fn pass_count(&self) -> (usize, usize) {
        (
            self.rows.iter().filter(|row| row.passes()).count(),
            self.rows.len(),
        )
    }

    pub fn diagnostic_mean(&self) -> Option<f64> {
        if self.rows.is_empty() {
            return None;
        }
        let sum: f64 = self.rows.iter().map(|row| row.value).sum::<Option<_>>()?;
        Some(sum / self.rows.len() as f64)
    }
}

pub fn parameters(st: &Snapshot) -> Vec<Parameter<'_>> {
    if let Some(rows) = st.evaluation_metadata["parameters"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    {
        let parsed = rows.iter().map(parameter).collect::<Option<Vec<_>>>();
        if let Some(parsed) = parsed {
            return parsed;
        }
    }
    battery::installed()
        .iter()
        .map(|param| Parameter {
            id: &param.id,
            label: &param.label,
            question: &param.q,
            floor: param.floor(),
        })
        .collect()
}

fn parameter(row: &Value) -> Option<Parameter<'_>> {
    Some(Parameter {
        id: row["id"].as_str()?,
        label: row["label"].as_str()?,
        question: row["q"].as_str()?,
        floor: row["threshold"].as_f64()?,
    })
}

#[cfg(test)]
pub fn custom_snapshot() -> Snapshot {
    use crate::engine::RunState;
    use serde_json::json;

    let mut params = battery::installed().to_vec();
    let target = params
        .iter_mut()
        .find(|param| param.id == "opener_repetition")
        .expect("bundled parameter with a configurable label");
    target.threshold = serde_json::Number::from_f64(0.96).expect("finite custom floor");
    target.label = "synthetic custom opener label".into();
    target.q = "Synthetic custom question about the opener.".into();
    let mut snapshot = RunState::new(json!({}), None, "Synthetic draft.").snapshot();
    snapshot
        .scores
        .extend(params.iter().map(|param| (param.id.clone(), 0.94)));
    snapshot.evaluation_metadata["parameters"] = json!(params);
    snapshot
}
