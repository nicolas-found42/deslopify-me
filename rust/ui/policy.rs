//! Borrow the validated policy recorded by the run for both terminal renderers.

use crate::{battery, engine::Snapshot};
use serde_json::Value;

#[derive(Clone, Copy)]
pub struct Parameter<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub question: &'a str,
    pub floor: f64,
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
