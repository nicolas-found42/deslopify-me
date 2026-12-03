use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::battery::evaluation::{self, AnswerOptions};
use crate::battery::{self, Param};
use crate::providers::{DEFAULT_JUDGE, JevClient, noul, score};

use super::{round, sum_with_finite_correction};

const FIDELITY: [&str; 2] = [
    "Does `rewrite` say the same things as `original`, with the same facts, numbers and names?",
    "Would a reader of `rewrite` come away with the same information as a reader of `original`?",
];

type Questions = Map<String, Value>;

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

struct Lab {
    client: JevClient,
    slots: Semaphore,
    cost: Mutex<f64>,
}

impl Lab {
    async fn ask(&self, state: &Value, questions: &Questions) -> Result<Vec<f64>, String> {
        let slot = self.slots.acquire().await.map_err(|err| err.to_string())?;
        let response = self
            .client
            .ask_lab_async(state, questions)
            .await
            .map_err(|err| format!("{}: {}", err.name, err))?;
        drop(slot);
        let answers = response
            .get("answers")
            .and_then(Value::as_object)
            .filter(|answers| crate::json::matches_keys(answers, questions.keys()))
            .ok_or("Laboratory response omitted or added question IDs")?;
        let model = response["model"].as_str().unwrap_or_default();
        if battery::judge_name(model) != battery::judge_name(DEFAULT_JUDGE) {
            return Err("Laboratory response model differs from the pinned request".into());
        }
        let cost = response["usage"]["cost"]
            .as_f64()
            .filter(|cost| cost.is_finite() && *cost >= 0.0)
            .ok_or("Laboratory response has no valid reported cost")?;
        *self.cost.lock().expect("holdout cost") += cost;
        questions
            .iter()
            .map(|(id, question)| {
                if question["type"] != "score" {
                    return evaluation::noul_probability(id, &answers[id]);
                }
                let levels = evaluation::question_levels(question).expect("bundled score levels");
                let options = AnswerOptions {
                    kind: "score",
                    levels: &levels,
                    acceptable_levels: &[0],
                    ..Default::default()
                };
                let record = evaluation::normalize(id, &answers[id], &options)?;
                Ok(record
                    .expected_level
                    .as_f64()
                    .expect("validated expected level")
                    / levels.len().saturating_sub(1).max(1) as f64)
            })
            .collect::<Result<Vec<_>, String>>()
    }

    async fn style(self: &Arc<Self>, text: &str, questions: &Questions) -> Result<f64, String> {
        let state = json!({"text": text});
        let mut tasks = JoinSet::new();
        let mut remaining = questions.iter().peekable();
        while remaining.peek().is_some() {
            let chunk = remaining
                .by_ref()
                .take(40)
                .map(|(id, q)| (id.clone(), q.clone()))
                .collect();
            for batch in evaluation::question_batches(&state, &chunk, 60000, 30000)? {
                let lab = Arc::clone(self);
                let state = state.clone();
                let position = tasks.len();
                tasks.spawn(async move {
                    Ok::<_, String>((
                        position,
                        lab.ask(&state, batch.as_object().expect("question batch"))
                            .await?,
                    ))
                });
            }
        }
        let parts = super::ordered_results(tasks).await?;
        let count = parts.iter().map(Vec::len).sum::<usize>();
        let sum = sum_with_finite_correction(parts.iter().flatten().copied());
        Ok(round(sum / count as f64, 3))
    }

    async fn holdout(
        self: &Arc<Self>,
        row: &Value,
        style_questions: &Questions,
    ) -> Result<Value, String> {
        let original = row["text_in"].as_str().unwrap_or_default();
        let rewrite = row["text_out"].as_str().unwrap_or_default();
        let (before, after) = if style_questions.is_empty() {
            (f64::NAN, f64::NAN)
        } else {
            tokio::try_join!(
                self.style(original, style_questions),
                self.style(rewrite, style_questions)
            )?
        };
        let state = json!({"original": original, "rewrite": rewrite});
        let fidelity = self.ask(&state, &fidelity_questions()).await?;
        let faith = round(
            sum_with_finite_correction(fidelity.iter().copied()) / fidelity.len() as f64,
            3,
        );
        Ok(json!({"holdout_slop_in":before, "holdout_slop_out":after, "holdout_faith":faith}))
    }
}

pub(super) async fn extend(
    client: JevClient,
    rows: &mut [Value],
    battery: &[Param],
) -> Result<f64, String> {
    let lab = Arc::new(Lab {
        client,
        slots: Semaphore::new(12),
        cost: Mutex::default(),
    });
    let questions = Arc::new(style_questions(battery));
    let mut tasks = JoinSet::new();
    for (idx, row) in rows.iter().enumerate() {
        let lab = Arc::clone(&lab);
        let questions = Arc::clone(&questions);
        let row = row.clone();
        tasks.spawn(async move { Ok::<_, String>((idx, lab.holdout(&row, &questions).await?)) });
    }
    while let Some(task) = tasks.join_next().await {
        let (idx, extra) = task.map_err(|err| err.to_string())??;
        rows[idx]
            .as_object_mut()
            .expect("benchmark result row")
            .extend(extra.as_object().expect("holdout result").clone());
    }
    Ok(round(*lab.cost.lock().expect("holdout cost"), 4))
}

#[cfg(test)]
mod tests {
    use super::*;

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
