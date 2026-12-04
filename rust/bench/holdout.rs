use std::path::Path;
use std::time::Instant;

use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::battery::evaluation::{self, AnswerOptions};
use crate::battery::{self, Param};
use crate::providers::{DEFAULT_JUDGE, JevClient, noul, score};

use super::progress::Progress;
use super::{round, sum_with_finite_correction};

const FIDELITY: [&str; 2] = [
    "Does `rewrite` say the same things as `original`, with the same facts, numbers and names?",
    "Would a reader of `rewrite` come away with the same information as a reader of `original`?",
];

pub(super) const METRICS: [&str; 3] = ["holdout_slop_in", "holdout_slop_out", "holdout_faith"];

const ALTERNATES: [(&str, &str); 5] = [
    (
        "rule_of_three",
        "Does a three-part list add a redundant item just to create a rhythmic pattern?",
    ),
    (
        "paragraph_uniformity",
        "Do different paragraphs use the same rhetorical sequence even when their points call for different structures?",
    ),
    (
        "stock",
        "Are any conventional flourishes used where a more concrete word would convey the intended point?",
    ),
    (
        "throat",
        "Does the opening delay the first substantive point with generic preamble?",
    ),
    (
        "closer",
        "Does the final passage add an uplifting generalization that carries no concrete consequence of the preceding text?",
    ),
];

type Questions = Map<String, Value>;

pub(super) fn plan(battery: &[Param], alternate_style: bool) -> Value {
    let mut style = style_questions(battery);
    if alternate_style {
        for (id, wording) in ALTERNATES {
            if battery
                .iter()
                .any(|active| active.id == id && active.question() != wording)
            {
                style.insert(format!("{id}#v1"), noul(json!(wording), Value::Null));
            }
        }
    }
    json!({METRICS[0]: style, METRICS[1]: style, METRICS[2]: fidelity_questions()})
}

fn style_questions(battery: &[Param]) -> Questions {
    // The bundled rubric supplies the reference phrasing even when the installed
    // policy uses a different question or different Score levels.
    let mut questions = Questions::new();
    for reference in crate::battery::bundled() {
        let Some(active) = battery.iter().find(|p| p.id == reference.id) else {
            continue;
        };
        let phrasing = reference.question();
        if active.question() != phrasing {
            let request = if reference.kind == "score" {
                score(json!(phrasing), json!(reference.levels))
            } else {
                noul(json!(phrasing), Value::Null)
            };
            questions.insert(format!("{}#0", reference.id), request);
        }
    }
    questions
}

fn fidelity_questions() -> Questions {
    FIDELITY
        .iter()
        .enumerate()
        .map(|(index, phrase)| (format!("f{index}"), noul(json!(phrase), Value::Null)))
        .collect()
}

fn probability(id: &str, question: &Value, answer: &Value) -> Result<f64, String> {
    if question["type"] != "score" {
        return evaluation::noul_probability(id, answer);
    }
    let levels = evaluation::question_levels(question).expect("bundled score levels");
    let options = AnswerOptions {
        kind: "score",
        levels: &levels,
        acceptable_levels: &[0],
        ..Default::default()
    };
    let record = evaluation::normalize(id, answer, &options)?;
    Ok(record
        .expected_level
        .as_f64()
        .expect("validated expected level")
        / levels.len().saturating_sub(1).max(1) as f64)
}

async fn ask(client: &JevClient, state: &Value, questions: &Questions) -> Value {
    let start = Instant::now();
    let response = client.ask_lab_async(state, questions).await;
    let seconds = start.elapsed().as_secs_f64();
    let mut result = json!({
        "question_count": questions.len(),
        "call_count": 1,
        "seconds": seconds,
        "cost": null,
        "answered": 0,
        "values": [],
    });
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            result["error"] = json!(format!("{}: {error}", error.name));
            return result;
        }
    };
    result["cost"] = json!(
        response["usage"]["cost"]
            .as_f64()
            .filter(|cost| *cost >= 0.0)
    );
    let answers = response["answers"].as_object();
    result["answered"] = json!(
        questions
            .keys()
            .filter(|id| answers.is_some_and(|answers| answers.contains_key(*id)))
            .count()
    );
    let model = response["model"].as_str().unwrap_or_default();
    if battery::judge_name(model) != battery::judge_name(DEFAULT_JUDGE) {
        result["error"] = json!("Laboratory response model differs from the pinned request");
    } else if let Some(answers) =
        answers.filter(|answers| crate::json::matches_keys(answers, questions.keys()))
    {
        let values = questions
            .iter()
            .map(|(id, question)| probability(id, question, &answers[id]))
            .collect::<Result<Vec<_>, _>>();
        match values {
            Ok(values) => result["values"] = json!(values),
            Err(error) => result["error"] = json!(error),
        }
    } else {
        result["error"] = json!("Laboratory response omitted or added question IDs");
    }
    result
}

pub(super) async fn run(
    client: &JevClient,
    path: &Path,
    plan: &Value,
    slots: &Semaphore,
) -> Result<(), String> {
    let mut progress = Progress::load(path).map_err(super::file_error)?;
    let Some(row) = progress.edit().result().cloned() else {
        return Ok(());
    };
    let mut batches = Vec::new();
    for metric in METRICS {
        let questions = plan[metric].as_object().expect("holdout question plan");
        let state = match metric {
            "holdout_slop_in" => json!({"text": row["text_in"]}),
            "holdout_slop_out" => json!({"text": row["text_out"]}),
            _ => json!({"original": row["text_in"], "rewrite": row["text_out"]}),
        };
        let mut offset = 0;
        for chunk in questions.iter().collect::<Vec<_>>().chunks(40) {
            let chunk = chunk
                .iter()
                .map(|(id, q)| ((*id).clone(), (*q).clone()))
                .collect();
            for batch in evaluation::question_batches(&state, &chunk, 60000, 30000)? {
                batches.push((format!("{metric}/{offset}"), state.clone(), batch));
                offset += 1;
            }
        }
    }
    for (id, state, batch) in batches {
        if progress
            .holdout
            .get(&id)
            .and_then(super::progress::Stage::result)
            .is_some()
        {
            continue;
        }
        let _slot = slots.acquire().await.map_err(|error| error.to_string())?;
        progress.holdout.entry(id.clone()).or_default().begin();
        progress.save(path).map_err(super::file_error)?;
        let result = ask(
            client,
            &state,
            batch.as_object().expect("holdout question batch"),
        )
        .await;
        progress
            .holdout
            .get_mut(&id)
            .expect("active holdout batch")
            .finish(result);
        progress.save(path).map_err(super::file_error)?;
    }
    Ok(())
}

pub(super) fn apply(row: &mut Value, progress: &Progress, plan: &Value) {
    let mut costs = Vec::new();
    let mut seconds = 0.0;
    let mut calls = 0;
    let mut unknown_usage_calls = 0;
    let mut uncertain = 0;
    let mut reasons = Vec::new();
    for metric in METRICS {
        let mut values = Vec::new();
        let mut answered = 0;
        let count = plan[metric].as_object().map_or(0, Map::len);
        let mut metric_errors = Vec::new();
        for (id, stage) in &progress.holdout {
            if id.split_once('/').map(|(prefix, _)| prefix) != Some(metric) {
                continue;
            }
            uncertain += stage.uncertain_attempts();
            if let Some(batch) = stage.result() {
                let recorded_calls = batch["call_count"].as_u64().unwrap_or_default();
                calls += recorded_calls;
                seconds += batch["seconds"].as_f64().unwrap_or_default();
                if let Some(cost) = batch["cost"].as_f64() {
                    costs.push(cost);
                } else {
                    unknown_usage_calls += recorded_calls;
                }
                answered += batch["answered"].as_u64().unwrap_or_default() as usize;
                if let Some(scores) = batch["values"].as_array() {
                    values.extend(scores.iter().filter_map(Value::as_f64));
                }
                if let Some(error) = batch["error"].as_str() {
                    metric_errors.push(error);
                }
            }
        }
        let (value, reason) = match (count, values.len()) {
            (0, _) => (None, Some("no_alternate_questions")),
            (count, recorded) if count == recorded => (
                Some(round(
                    sum_with_finite_correction(values.iter().copied()) / count as f64,
                    3,
                )),
                None,
            ),
            _ if !metric_errors.is_empty() => (None, Some("holdout_call_failed")),
            _ if row["edit_status"] != "recorded" => (None, Some("waiting_for_edit")),
            _ => (None, Some("holdout_pending")),
        };
        row[metric] = json!(value);
        row["measurements"][metric] = json!({
            "value": value, "reason": reason, "question_count": count,
            "answered_questions": answered, "valid_questions": values.len(),
        });
        reasons.extend(metric_errors);
    }
    let holdout_cost = sum_with_finite_correction(costs);
    let completed = METRICS.iter().all(|metric| {
        row["measurements"][metric]["value"].is_number()
            || row["measurements"][metric]["reason"] == "no_alternate_questions"
    });
    row["holdout_status"] = json!(if completed {
        "recorded"
    } else if !reasons.is_empty() {
        "failed"
    } else if uncertain > 0 {
        "uncertain"
    } else {
        "pending"
    });
    row["holdout_errors"] = json!(reasons);
    row["holdout_cost"] = json!(holdout_cost);
    row["recorded_cost"] = json!(holdout_cost + row["cost"].as_f64().unwrap_or_default());
    row["holdout_calls"] = json!(calls);
    row["holdout_seconds"] = json!(seconds);
    row["holdout_missing_usage_calls"] = json!(unknown_usage_calls);
    row["uncertain_holdout_attempts"] = json!(uncertain);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_alternate_style_plan_uses_distinct_wording() {
        let bundled = crate::battery::bundled();
        assert_eq!(plan(bundled, false)[METRICS[0]], json!({}));
        let plan = plan(bundled, true);
        let questions = plan[METRICS[0]].as_object().unwrap();
        assert_eq!(questions.len(), 5);
        assert_eq!(
            questions["throat#v1"]["instructions"],
            "Does the opening delay the first substantive point with generic preamble?"
        );
        for (id, question) in questions {
            let parameter = bundled
                .iter()
                .find(|parameter| id == &format!("{}#v1", parameter.id))
                .unwrap();
            assert_ne!(question["instructions"], parameter.question());
        }
        assert_eq!(plan[METRICS[0]], plan[METRICS[1]]);
    }

    #[test]
    fn holdout_uses_the_reference_questions_in_order_for_modified_policies() {
        let mut active = crate::battery::bundled().to_vec();
        assert!(style_questions(&active).is_empty());
        active.reverse();
        for param in &mut active {
            param.q = "Different question".into();
            param.score_q = "Different score question".into();
        }
        let questions = style_questions(&active);
        let payloads: Vec<_> = questions
            .iter()
            .map(|(id, question)| {
                (
                    id,
                    question,
                    evaluation::question_levels(question).unwrap_or_default(),
                )
            })
            .collect();
        // Fingerprint of the ordered benchmark requests, including the Score levels.
        assert_eq!(
            crate::battery::canonical_digest(&json!(payloads)),
            "32764cfbdf7cebe71753b28c32cfb04d4ddd926d4082812b90f72208f3cbf9fd"
        );
    }
}
