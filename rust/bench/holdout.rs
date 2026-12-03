use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::battery::Param;
use crate::battery::evaluation::{self, AnswerOptions};
use crate::providers::{DEFAULT_JUDGE, JevClient, noul, score};

use super::{compensated_sum, row::rounded};

const CANDIDATES: &str = include_str!("candidates.json");
const FIDELITY: [&str; 2] = [
    "Does `rewrite` say the same things as `original`, with the same facts, numbers and names?",
    "Would a reader of `rewrite` come away with the same information as a reader of `original`?",
];

#[derive(Deserialize)]
struct Candidate {
    kind: String,
    phrasings: Vec<String>,
    #[serde(default)]
    levels: Vec<String>,
}

#[derive(Clone)]
struct Question {
    request: Value,
    levels: Vec<String>,
}

type Questions = indexmap::IndexMap<String, Question>;

fn style_questions(battery: &[Param]) -> Questions {
    let candidates: indexmap::IndexMap<String, Candidate> =
        serde_json::from_str(CANDIDATES).expect("benchmark candidate question data");
    let mut questions = Questions::new();
    for (id, candidate) in candidates {
        let Some(active) = battery.iter().find(|p| p.id == id && p.kind != "computed") else {
            continue;
        };
        let active_question = if active.kind == "score" {
            &active.score_q
        } else {
            &active.q
        };
        for (index, phrasing) in candidate.phrasings.into_iter().enumerate() {
            if &phrasing == active_question {
                continue;
            }
            let request = if candidate.kind == "score" {
                score(json!(phrasing), json!(candidate.levels))
            } else {
                noul(json!(phrasing), Value::Null)
            };
            questions.insert(
                format!("{id}#{index}"),
                Question {
                    request,
                    levels: candidate.levels.clone(),
                },
            );
        }
    }
    questions
}

fn fidelity_questions() -> Questions {
    FIDELITY
        .iter()
        .enumerate()
        .map(|(index, phrase)| {
            (
                format!("f{index}"),
                Question {
                    request: noul(json!(phrase), Value::Null),
                    levels: Vec::new(),
                },
            )
        })
        .collect()
}

struct Lab {
    client: JevClient,
    slots: Semaphore,
    cost: Mutex<f64>,
}

impl Lab {
    async fn ask(&self, state: &Value, questions: &Questions) -> Result<Vec<f64>, String> {
        let request: Map<String, Value> = questions
            .iter()
            .map(|(id, question)| (id.clone(), question.request.clone()))
            .collect();
        let slot = self.slots.acquire().await.map_err(|err| err.to_string())?;
        let response = self
            .client
            .ask_lab_async(state, &request)
            .await
            .map_err(|err| format!("{}: {}", err.name, err))?;
        drop(slot);
        let answers = response
            .get("answers")
            .and_then(Value::as_object)
            .filter(|answers| {
                answers.len() == questions.len()
                    && questions.keys().all(|id| answers.contains_key(id))
            })
            .ok_or("Laboratory response omitted or added question IDs")?;
        let model = response["model"].as_str().unwrap_or_default();
        if model.strip_prefix("typesafe/").unwrap_or(model)
            != DEFAULT_JUDGE
                .strip_prefix("typesafe/")
                .unwrap_or(DEFAULT_JUDGE)
        {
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
                let is_score = question.request["type"] == "score";
                let options = AnswerOptions {
                    kind: if is_score { "score" } else { "jev" },
                    levels: &question.levels,
                    acceptable_levels: if is_score { &[0] } else { &[] },
                    context: state,
                    stage: "synthetic_diagnostic",
                    model,
                    ..Default::default()
                };
                let record = evaluation::answer_record(id, &answers[id], options)?;
                if is_score {
                    Ok(record["expected_level"]
                        .as_f64()
                        .expect("validated expected level")
                        / question.levels.len().saturating_sub(1).max(1) as f64)
                } else {
                    Ok(record["score"].as_f64().expect("validated probability"))
                }
            })
            .collect::<Result<Vec<_>, String>>()
    }

    async fn style(self: &Arc<Self>, text: &str, questions: &Questions) -> Result<f64, String> {
        let state = json!({"text": text});
        let mut tasks = JoinSet::new();
        let mut idx = 0;
        for start in (0..questions.len()).step_by(40) {
            let end = usize::min(start + 40, questions.len());
            let chunk = questions.get_range(start..end).expect("question chunk");
            let payload = chunk
                .iter()
                .map(|(id, q)| (id.clone(), q.request.clone()))
                .collect();
            for batch in evaluation::question_batches(&state, &payload, 60000, 30000)? {
                let requests = batch.as_object().expect("question batch");
                let questions: Questions = requests
                    .keys()
                    .map(|key| (key.clone(), questions[key].clone()))
                    .collect();
                let lab = Arc::clone(self);
                let state = state.clone();
                let position = idx;
                tasks.spawn(async move {
                    Ok::<_, String>((position, lab.ask(&state, &questions).await?))
                });
                idx += 1;
            }
        }
        let mut parts = vec![Vec::new(); idx];
        while let Some(task) = tasks.join_next().await {
            let (idx, part) = task.map_err(|err| err.to_string())??;
            parts[idx] = part;
        }
        let count = parts.iter().map(Vec::len).sum::<usize>();
        let sum = compensated_sum(parts.iter().flatten().copied());
        Ok(rounded(sum / count as f64, 3))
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
        let faith = rounded(
            compensated_sum(fidelity.iter().copied()) / fidelity.len() as f64,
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
    Ok(rounded(*lab.cost.lock().expect("holdout cost"), 4))
}
