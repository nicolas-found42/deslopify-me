use serde_json::{Map, Value, json};

use crate::battery::Param;
use crate::engine::{Scores, Snapshot};
use crate::{preservation, spec};

use super::{Case, compensated_sum};

pub(super) use crate::engine::round as rounded;

fn average(scores: &Scores) -> Option<f64> {
    (!scores.is_empty()).then(|| {
        rounded(
            compensated_sum(scores.values().copied()) / scores.len() as f64,
            3,
        )
    })
}

fn at_floor(value: Option<&f64>, floor: f64) -> bool {
    value.is_some_and(|value| (floor..=1.0).contains(value))
}

fn signals(text: &str, profile: &str) -> Map<String, Value> {
    spec::computed_scores(text, &[], profile)
        .into_iter()
        .filter_map(|(id, score)| {
            score
                .as_f64()
                .filter(|score| *score < 0.8)
                .map(|score| (id, Value::from(rounded(score, 2))))
        })
        .collect()
}

pub(super) fn make(
    item: &Case,
    text: &str,
    state: &Snapshot,
    health: &Value,
    battery: &[Param],
    seconds: f64,
    profile: &str,
) -> Value {
    let failing = battery
        .iter()
        .filter(|p| !at_floor(state.scores.get(&p.id), p.floor()))
        .map(|p| &p.id)
        .collect::<Vec<_>>();
    let req_in = battery
        .iter()
        .filter(|p| at_floor(state.baseline.get(&p.id), p.floor()))
        .count();

    json!({
        "verdict":health["verdict"],
        "verdict_reasons":health["reasons"],
        "writer_calls":health["writer_calls"],
        "writer_ok":health["writer_ok"],
        "try_outcomes":health["outcomes"],
        "stage_seconds":health["stage_seconds"],
        "id":item.id,
        "genre":item.genre,
        "expect":item.expect,
        "success":state.success,
        "outcome":state.outcome.chars().take(120).collect::<String>(),
        "rounds":state.iteration,
        "seconds":rounded(seconds, 1),
        "cost":rounded(state.cost_jev + state.cost_gen, 4),
        "words_in":preservation::word_count(&item.text),
        "words_out":preservation::word_count(text),
        "text_in":item.text,
        "text_out":text,
        "unchanged":preservation::trim(text) == preservation::trim(&item.text),
        "kept":rounded(crate::engine::closeness_lex(&item.text, text), 3),
        "req_in":req_in,
        "req_out":battery.len() - failing.len(),
        "n_req":battery.len(),
        "mean_in":average(&state.baseline),
        "mean_out":average(&state.scores),
        "failing":failing,
        "computed_in":signals(&item.text, profile),
        "computed_out":signals(text, profile),
        "gates_ok":spec::check(text, &spec::Source::of(&item.text, profile)).is_empty(),
        "funnel":state.funnel,
        "units":state.units.len(),
        "outcome_code":state.outcome_code,
        "evaluation":state.evaluation,
        "final_validation":state.final_validation,
        "evaluation_metadata":state.evaluation_metadata,
    })
}
