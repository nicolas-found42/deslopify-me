//! Recover completed edits and account for usage from run records.

use super::Case;
use crate::{engine::Snapshot, math::sum_with_finite_correction, observe};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn terminal_writer_cost(end: &Value) -> Option<f64> {
    let total = end["cost_gen"].as_f64().filter(|cost| *cost >= 0.0)?;
    let models = end["writers"].as_object();
    let per_model_costs: Option<Vec<_>> = models.and_then(|models| {
        models
            .values()
            .map(|stats| stats["cost"].as_f64().filter(|cost| *cost >= 0.0))
            .collect()
    });
    Some(
        per_model_costs
            .filter(|costs| !costs.is_empty())
            .map_or(total, sum_with_finite_correction),
    )
}

pub(super) fn editing_usage(
    path: &Path,
    events: &[Value],
    health: &Value,
    partial: bool,
) -> io::Result<Value> {
    let requests = path.join("requests");
    let mut calls = 0;
    let mut questions = 0;
    let mut answered = 0;
    let mut missing_judge = 0;
    let mut recorded_judge_cost = Vec::new();
    if requests.exists() {
        for entry in fs::read_dir(&requests)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(prefix) = name
                .to_str()
                .and_then(|name| name.strip_suffix("-request.json"))
            else {
                continue;
            };
            let read = |file: PathBuf| -> io::Result<Value> {
                let result = fs::read(file).and_then(|bytes| Ok(serde_json::from_slice(&bytes)?));
                if partial {
                    Ok(result.unwrap_or(Value::Null))
                } else {
                    result
                }
            };
            let request = read(entry.path())?;
            let response = requests.join(format!("{prefix}-response.json"));
            let response = if response.exists() {
                read(response)?
            } else {
                Value::Null
            };
            calls += 1;
            if let Some(ids) = request["questions"].as_object() {
                questions += ids.len();
                answered += ids
                    .keys()
                    .filter(|id| response["answers"].get(*id).is_some())
                    .count();
            }
            if let Some(cost) = response["usage"]["cost"]
                .as_f64()
                .filter(|cost| *cost >= 0.0)
            {
                recorded_judge_cost.push(cost);
            } else {
                missing_judge += 1;
            }
        }
    }
    let terminal_cost = events
        .iter()
        .rfind(|event| event["kind"] == "run_end")
        .and_then(terminal_writer_cost);
    let tries = events.iter().filter(|event| event["kind"] == "try");
    let writer_cost = |event: &Value| event["writer_cost"].as_f64().filter(|cost| *cost >= 0.0);
    let recorded_writer_cost = terminal_cost
        .unwrap_or_else(|| sum_with_finite_correction(tries.clone().filter_map(writer_cost)));
    let known_writers = tries
        .filter(|event| {
            (terminal_cost.is_some() || writer_cost(event).is_some())
                && event["writer"]["tokens"].is_u64()
                && event["writer"]["prompt_tokens"].is_u64()
        })
        .count();
    let writer_calls = health["writer_calls"].as_u64().unwrap_or_default();
    let missing_writer_usage = writer_calls.saturating_sub(known_writers as u64);
    Ok(json!({
        "edit_writer_calls": writer_calls,
        "edit_writer_recorded_cost": recorded_writer_cost,
        "edit_judge_calls": calls, "edit_judge_questions": questions, "edit_judge_answered": answered,
        "edit_judge_recorded_cost": sum_with_finite_correction(recorded_judge_cost),
        "edit_judge_missing_usage_calls": missing_judge, "edit_writer_missing_usage_calls": missing_writer_usage,
        "edit_missing_usage_calls": missing_judge as u64 + missing_writer_usage,
    }))
}

pub(super) fn add_interrupted_usage(row: &mut Value, attempts: &[PathBuf]) -> io::Result<()> {
    row["edit_observed_seconds"] = row["seconds"].clone();
    if attempts.is_empty() {
        return Ok(());
    }
    let mut interrupted = Vec::new();
    for path in attempts {
        let events = observe::read_events(path, true)?;
        let health = observe::summarize(&events, false);
        let mut usage = editing_usage(path, &events, &health, true)?;
        usage["edit_observed_seconds"] = health["wall_s"].clone();
        usage["cost"] = json!(
            usage["edit_judge_recorded_cost"]
                .as_f64()
                .unwrap_or_default()
                + usage["edit_writer_recorded_cost"]
                    .as_f64()
                    .unwrap_or_default()
        );
        for key in [
            "edit_writer_calls",
            "edit_judge_calls",
            "edit_judge_questions",
            "edit_judge_answered",
            "edit_judge_missing_usage_calls",
            "edit_writer_missing_usage_calls",
            "edit_missing_usage_calls",
        ] {
            row[key] = json!(
                row[key].as_u64().unwrap_or_default() + usage[key].as_u64().unwrap_or_default()
            );
        }
        for key in [
            "cost",
            "edit_observed_seconds",
            "edit_judge_recorded_cost",
            "edit_writer_recorded_cost",
        ] {
            row[key] = json!(
                row[key].as_f64().unwrap_or_default() + usage[key].as_f64().unwrap_or_default()
            );
        }
        interrupted.push(usage);
    }
    row["interrupted_edit_usage"] = json!(interrupted);
    Ok(())
}

// A native run writes its terminal event and result artifacts before returning to
// the benchmark. Read those artifacts back if the benchmark checkpoint is missing.
pub(super) fn recover_native_edit(
    path: &Path,
    item: &Case,
    events: &[Value],
) -> io::Result<Option<Snapshot>> {
    let Some(end) = events.last().filter(|event| event["kind"] == "run_end") else {
        return Ok(None);
    };
    let Some(start) = events.first().filter(|event| event["kind"] == "run_start") else {
        return Ok(None);
    };
    let source_hash = crate::battery::text_hash(&item.text);
    if start["source_hash"] != source_hash {
        return Ok(None);
    }

    let read_json = |file: &str| -> io::Result<Value> {
        Ok(serde_json::from_slice(&fs::read(path.join(file))?)?)
    };
    let read = || -> io::Result<Option<Snapshot>> {
        let input = fs::read_to_string(path.join("input.txt"))?;
        let text = fs::read_to_string(path.join("best.txt"))?;
        let report = fs::read_to_string(path.join("report.md"))?;
        let evaluations = read_json("evaluation.json")?;
        let history = read_json("history.json")?;
        let text_hash = crate::battery::text_hash(&text);
        let code = end["outcome_code"].as_str().unwrap_or_default();
        let status = end["status"].as_str().unwrap_or_default();
        let outcome = end["outcome"].as_str().unwrap_or_default();
        let returned = &evaluations["returned_text"];
        let metadata = &evaluations["metadata"];
        let has_binding = returned["candidate_hash"] == text_hash
            && metadata["source_hash"] == source_hash
            && metadata["policy_hash"] == start["policy_hash"];
        if input != item.text
            || code.is_empty()
            || outcome.is_empty()
            || !matches!(status, "done" | "stopped" | "error")
            || !report.contains(&format!(
                "**Certification:** {code}. Candidate SHA-256: `{text_hash}`."
            ))
            || end["unchanged"] != json!(text == item.text)
            || !(has_binding || status == "error" && text == item.text && returned == &json!({}))
        {
            return Ok(None);
        }
        let (Some(writer_cost), Some(judge_cost)) = (
            terminal_writer_cost(end),
            end["cost_jev"].as_f64().filter(|cost| *cost >= 0.0),
        ) else {
            return Ok(None);
        };
        let success = serde_json::from_value(end["success"].clone())?;
        let iteration = serde_json::from_value(end["rounds"].clone())?;
        let elapsed = serde_json::from_value(end["elapsed"].clone())?;
        Ok(Some(Snapshot {
            text,
            status: status.into(),
            outcome: outcome.into(),
            outcome_code: code.into(),
            success,
            elapsed,
            iteration,
            cost_gen: writer_cost,
            cost_jev: judge_cost,
            scores: serde_json::from_value(history["final_scores"].clone())?,
            baseline: serde_json::from_value(history["baseline"].clone())?,
            units: serde_json::from_value(history["units"].clone())?,
            funnel: serde_json::from_value(history["funnel"].clone())?,
            evaluation: returned.clone(),
            evaluation_metadata: metadata.clone(),
            final_validation: evaluations["final_verification"].clone(),
            ..Snapshot::default()
        }))
    };
    match read() {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            ) =>
        {
            Ok(None)
        }
        result => result,
    }
}
