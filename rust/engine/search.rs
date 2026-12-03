use super::{
    Candidate, Config, EngineApi, EngineError, LOW_CONFIDENCE, RECHECK_BAND, Reply, RunState,
    ScoreRequest, Scores, StreamSink, WriterStats,
    archive::{Archive, Entry, PythonRandom, failing, mean, n_failing},
    duration_text, prefix,
    report::write_report,
    round,
};
use crate::{
    battery::{
        self, Param, canonical_digest,
        evaluation::{Evaluate, SCHEMA_VERSION},
        text_hash,
    },
    preservation::{self, Audit, Source},
    spec,
    units::{self, Unit},
};
use futures_util::{StreamExt, future::try_join_all, stream::FuturesUnordered};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::sync::{OnceCell, Semaphore};

mod attempts;
mod prompts;
use attempts::{Attempt, AttemptResult, Round};
use prompts::{Slot, plan_slots};

type Result<T> = std::result::Result<T, EngineError>;
type RequestCache<K, V> = Mutex<HashMap<K, Arc<OnceCell<Result<V>>>>>;

struct Island {
    index: usize,
    key: String,
    name: String,
    source: Source,
    archive: Archive,
    seed_entry: Option<Entry>,
    confirmed: HashSet<String>,
    failed: Mutex<VecDeque<String>>,
    stagnant: usize,
    done: bool,
    passed: bool,
    passing: bool,
    why: String,
    wins: usize,
    history: Vec<Value>,
    change: String,
    prev_text: String,
    changed_at: Option<f64>,
}

impl Island {
    fn new(index: usize, name: String, source: Source, size: usize) -> Self {
        Self {
            index,
            key: format!("u{index}"),
            name,
            archive: Archive::new(&source.text, size),
            source,
            seed_entry: None,
            confirmed: HashSet::new(),
            failed: Mutex::new(VecDeque::new()),
            stagnant: 0,
            done: false,
            passed: false,
            passing: false,
            why: String::new(),
            wins: 0,
            history: Vec::new(),
            change: String::new(),
            prev_text: String::new(),
            changed_at: None,
        }
    }

    fn label(&self) -> String {
        if self.name.is_empty() {
            String::new()
        } else {
            format!("{}: ", self.name)
        }
    }

    fn note(&self, message: String, once: bool) {
        let mut failed = locked(&self.failed);
        if once && failed.contains(&message) {
            return;
        }
        if failed.len() == 5 {
            failed.pop_front();
        }
        failed.push_back(message);
    }

    fn record_best(&mut self, floors: &Scores) {
        let best = self.archive.best();
        self.history.push(json!([
            n_failing(&best.scores, floors),
            round(mean(&best.scores), 4)
        ]));
    }
}

#[derive(Default)]
struct Breaker {
    streak: HashMap<String, usize>,
    tripped: HashSet<String>,
    skipped: IndexMap<String, String>,
}

impl Breaker {
    fn limit(config: &Config, model: &str) -> usize {
        config.breaker_limit * config.copies.get(model).copied().unwrap_or(1).max(1)
    }

    fn failed(&mut self, config: &Config, model: &str) -> bool {
        let streak = self.streak.entry(model.into()).or_default();
        *streak += 1;
        *streak >= Self::limit(config, model) && self.tripped.insert(model.into())
    }
}

struct Context<'a, A: EngineApi> {
    config: &'a Config,
    api: &'a A,
    state: &'a RunState,
    original: &'a str,
    parts: Vec<Unit>,
    floors: Scores,
    policy: String,
    calibration: Map<String, Value>,
    jev_sem: Semaphore,
    writer_sem: Semaphore,
    model_sems: HashMap<String, Semaphore>,
    low_confidence: Mutex<HashMap<String, HashSet<String>>>,
    proofs: Mutex<HashSet<(String, String)>>,
    seen: Mutex<HashSet<String>>,
    breaker: Mutex<Breaker>,
    diagnosis: RequestCache<(String, String, String), Vec<Value>>,
    fixes: RequestCache<(String, String), Vec<String>>,
}

fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

fn judged(parameter: &Param) -> bool {
    matches!(parameter.kind.as_str(), "jev" | "score" | "hybrid")
}

fn validate_scores<'a>(
    scores: &Scores,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<Scores> {
    let validated = battery::evaluation::validate_scores(&json!(scores), expected)
        .map_err(EngineError::evaluation)?;
    Ok(validated
        .into_iter()
        .map(|(id, value)| (id, value.as_f64().unwrap()))
        .collect())
}

struct JevEvent<'a> {
    state: &'a RunState,
    op: &'a str,
    stage: &'a str,
    wait: f64,
    began: f64,
    details: Option<Value>,
}

impl JevEvent<'_> {
    fn write(&mut self, cost: f64, failed: Option<Value>) {
        let mut event = json!({
            "op": self.op, "stage": self.stage, "wait": round(self.wait, 2),
            "seconds": round(self.state.now() - self.began, 2), "cost": round(cost, 6),
        });
        let record = event.as_object_mut().unwrap();
        if let Some(Value::Object(details)) = self.details.take() {
            record.extend(details);
        }
        if let Some(failed) = failed {
            record.insert("failed".into(), failed);
        }
        self.state.event("jev_call", event);
    }
}

impl Drop for JevEvent<'_> {
    fn drop(&mut self) {
        if self.details.is_some() {
            self.write(0.0, Some(json!({"error": "CancelledError"})));
        }
    }
}

fn check_cost(value: f64, writer: bool) -> Result<f64> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        let message = if writer {
            "Writer cost is missing or invalid; stopping"
        } else {
            "Provider cost is missing or invalid; stopping rather than assuming a free request"
        };
        Err(EngineError::new("CostUnavailable", message))
    }
}

impl<'a, A: EngineApi> Context<'a, A> {
    fn new(config: &'a Config, api: &'a A, state: &'a RunState, original: &'a str) -> Result<Self> {
        config.validate()?;
        let parts = units::split_units(original, config.unit_words)
            .map_err(|reason| EngineError::new("ValueError", reason))?;
        let floors = config.floors();
        let scoring_context = json!({
            "model": config.jev_model, "sdk_version": api.sdk_version(), "prompt_version": "3.0",
            "rubric_hash": battery::rubric_hash(&config.battery), "normalizer_version": spec::NORMALIZER_VERSION,
            "segmenter_version": spec::SEGMENTER_VERSION, "profile": config.profile, "audience": config.audience,
            "allow_hash": canonical_digest(&json!(config.allow)), "unit_words": config.count_text("unit_words", config.unit_words),
            "semantic_audit_version": "2.0", "semantic_floor": preservation::AUTO_ACCEPT.to_string(),
            "evidence_origin": api.evidence_origin(), "evaluator_adapter": api.evaluator_adapter()
        });
        let calibration: Map<String, Value> = config
            .battery
            .iter()
            .map(|parameter| {
                let (matches, reason) =
                    parameter.calibration_matches(scoring_context.as_object().unwrap());
                (
                    parameter.id.clone(),
                    json!({"matches": matches, "reason": reason}),
                )
            })
            .collect();
        let policy = canonical_digest(&json!({
            "schema_version": SCHEMA_VERSION, "parameters": config.battery, "profile": config.profile,
            "audience": config.audience, "allow": config.allow, "model": config.jev_model,
            "semantic_floor": preservation::AUTO_ACCEPT, "floors": floors, "scoring_context": scoring_context
        }));
        {
            let mut snapshot = state.lock();
            snapshot.n_units = parts.len();
            snapshot.n_frozen = parts.iter().filter(|part| part.frozen).count();
            snapshot.evaluation_metadata = json!({
                "schema_version": SCHEMA_VERSION, "policy_hash": policy,
                "requested_model": config.jev_model, "sdk_version": api.sdk_version(), "profile": config.profile,
                "scoring_context": scoring_context, "calibration": calibration,
                "evidence_origin": api.evidence_origin(), "evaluator_adapter": api.evaluator_adapter(),
                "served_models": [], "parameters": config.battery, "source_hash": text_hash(original),
                "repeatability_method": "same_evaluator_repeated_request",
                "search_scope": "unit_contribution_in_stable_source_context",
                "final_verifier_method": "fresh_document_counterexample_prompt_and_bidirectional_audit",
                "statistically_independent_judge": false
            });
            if let Some(endpoint) = api.evaluator_endpoint() {
                snapshot.evaluation_metadata["evaluator_endpoint"] = json!(endpoint);
            }
            snapshot.cfg["profile"] = json!(config.profile);
        }
        let original_hash = text_hash(original);
        Ok(Self {
            config,
            api,
            state,
            original,
            parts,
            floors,
            policy,
            calibration,
            jev_sem: Semaphore::new(config.jev_concurrency),
            writer_sem: Semaphore::new(config.writer_concurrency),
            model_sems: config
                .model_concurrency
                .iter()
                .map(|(model, n)| (model.clone(), Semaphore::new(*n)))
                .collect(),
            low_confidence: Mutex::new(HashMap::new()),
            proofs: Mutex::new(HashSet::from([(original_hash.clone(), original_hash)])),
            seen: Mutex::new(HashSet::new()),
            breaker: Mutex::default(),
            diagnosis: Mutex::default(),
            fixes: Mutex::default(),
        })
    }

    fn parameter(&self, id: &str) -> &Param {
        self.config
            .battery
            .iter()
            .find(|parameter| parameter.id == id)
            .expect("validated manifest parameter")
    }

    fn allow(&self, source: &Source) -> Vec<String> {
        self.config.allow.union(&source.allow()).cloned().collect()
    }

    fn context_for(&self, island: &Island, candidate: Option<&str>) -> Result<Value> {
        let index = island.index;
        let mut context = json!({
            "unit_index": index, "unit_count": self.parts.len(),
            "first_editable": self.parts[..index].iter().all(|part| part.frozen),
            "last_editable": self.parts[index + 1..].iter().all(|part| part.frozen),
            "previous": index.checked_sub(1).map(|n| self.parts[n].text.as_str()).unwrap_or_default(),
            "next": self.parts.get(index + 1).map(|part| part.text.as_str()).unwrap_or_default(),
            "source_start": self.parts[index].start, "source_end": self.parts[index].end,
            "section": self.parts[index].section, "audience": self.config.audience,
            "scope_instruction": "Evaluate this unit in its document role; an internal unit is not an artificial opening or ending."
        });
        if let Some(candidate) = candidate.filter(|_| self.parts.len() > 1) {
            let bodies = self
                .parts
                .iter()
                .enumerate()
                .map(|(n, unit)| {
                    if n == index {
                        candidate.to_owned()
                    } else {
                        unit.text.clone()
                    }
                })
                .collect::<Vec<_>>();
            context["document"] =
                json!(units::join_units(&bodies, &self.parts).map_err(EngineError::evaluation)?);
        }
        Ok(context)
    }

    async fn jev_call<T>(
        &self,
        op: &str,
        stage: &str,
        details: Value,
        call: impl Future<Output = Result<(T, f64)>>,
    ) -> Result<T> {
        self.state.check_events()?;
        let asked = self.state.now();
        let slot = self
            .jev_sem
            .acquire()
            .await
            .expect("judge semaphore not closed");
        let began = self.state.now();
        let mut event = JevEvent {
            state: self.state,
            op,
            stage,
            wait: began - asked,
            began,
            details: Some(details),
        };
        let result = call
            .await
            .and_then(|(value, cost)| Ok((value, check_cost(cost, false)?)));
        event.write(
            result.as_ref().map(|(_, cost)| *cost).unwrap_or(0.0),
            result.as_ref().err().map(EngineError::event_data),
        );
        drop(slot);
        let (value, cost) = result?;
        self.state.add_cost(cost, None);
        self.state.check_events()?;
        Ok(value)
    }

    async fn score(&self, request: ScoreRequest<'_>) -> Result<Scores> {
        let candidate = request.text;
        let stage = request.stage;
        let candidate_hash = text_hash(candidate);
        let original_hash = text_hash(request.original);
        let requested = self
            .config
            .battery
            .iter()
            .filter(|parameter| judged(parameter));
        let ids: Vec<_> = requested.map(|parameter| parameter.id.as_str()).collect();
        let call = async {
            let response = self.api.score(request).await?;
            let mut confidence = HashSet::new();
            if let Some(mut records) = response.records {
                if records.len() != ids.len()
                    || records.keys().any(|id| !ids.contains(&id.as_str()))
                {
                    return Err(EngineError::evaluation(
                        "Scoring evidence does not match the mandatory manifest",
                    ));
                }
                for (id, record) in &mut records {
                    if record["parameter"] != *id
                        || record["candidate_hash"] != candidate_hash
                        || record["original_hash"] != original_hash
                        || record["score"].as_f64() != response.scores.get(id).copied()
                    {
                        return Err(EngineError::evaluation(format!(
                            "{id}: scoring evidence is not bound to this source and candidate"
                        )));
                    }
                    let parameter = self.parameter(id);
                    let status = if self.calibration[id]["matches"] == true {
                        "validated"
                    } else if parameter.calibration_status == "validated" {
                        "pending_context_mismatch"
                    } else {
                        &parameter.calibration_status
                    };
                    record["calibration_status"] = json!(status);
                    if record["confidence"]
                        .as_f64()
                        .is_some_and(|value| value < LOW_CONFIDENCE)
                    {
                        confidence.insert(id.clone());
                    }
                }
                self.state.event("score_evidence", json!({
                    "stage": stage, "candidate_hash": candidate_hash, "policy_hash": self.policy, "records": records
                }));
            }
            locked(&self.low_confidence).insert(candidate_hash.clone(), confidence);
            Ok((response.scores, response.cost))
        };
        let response = self
            .jev_call(
                "score",
                stage,
                json!({"candidate_hash": candidate_hash}),
                call,
            )
            .await?;
        let mut scores = validate_scores(&response, ids)?;
        for parameter in self
            .config
            .battery
            .iter()
            .filter(|parameter| parameter.kind == "computed")
        {
            let computed = spec::computed_scores(candidate, &[], &self.config.profile);
            let score = computed
                .get(&parameter.id)
                .and_then(Value::as_f64)
                .ok_or_else(|| {
                    EngineError::evaluation(format!("{}: no computed scorer exists", parameter.id))
                })?;
            scores.insert(parameter.id.clone(), score);
        }
        Ok(scores)
    }

    async fn full_score(
        &self,
        island: &Island,
        candidate: &str,
        faith: f64,
        stage: &str,
        shuffle_seed: Option<u64>,
    ) -> Result<Scores> {
        let context = self.context_for(island, Some(candidate))?;
        let allow = self.allow(&island.source);
        let mut scores = self
            .score(ScoreRequest {
                text: candidate,
                original: &island.source.text,
                profile: &self.config.profile,
                allow: &allow,
                context: &context,
                stage,
                shuffle_seed,
            })
            .await?;
        scores.insert(
            "faithful".into(),
            if candidate == island.source.text {
                1.0
            } else {
                faith
            },
        );
        validate_scores(&scores, self.floors.keys().map(String::as_str))
    }

    fn uncertain(
        &self,
        candidate: &str,
        scores: &Scores,
        ids: impl IntoIterator<Item = String>,
    ) -> Vec<String> {
        let confidence = locked(&self.low_confidence);
        let low = confidence.get(&text_hash(candidate));
        ids.into_iter()
            .filter(|id| {
                id != "faithful"
                    && judged(self.parameter(id))
                    && ((scores[id] - self.floors[id]).abs() < RECHECK_BAND
                        || low.is_some_and(|set| set.contains(id)))
            })
            .collect()
    }

    async fn recheck(
        &self,
        island: &Island,
        candidate: &str,
        mut scores: Scores,
        ids: Vec<String>,
        stage: &str,
        iteration: usize,
    ) -> Result<Scores> {
        let mut readings: IndexMap<String, Vec<f64>> = ids
            .iter()
            .map(|id| (id.clone(), vec![scores[id]]))
            .collect();
        let mut open = ids;
        let mut seed = iteration as u64 * 7 + 1;
        while !open.is_empty() {
            let again = self
                .full_score(island, candidate, scores["faithful"], stage, Some(seed))
                .await?;
            seed += 1;
            self.state.count("rechecks", 1);
            open.retain(|id| {
                let row = readings.get_mut(id).unwrap();
                row.push(again[id]);
                let (value, more) = super::recheck_merge(row, self.floors[id]);
                scores[id] = value;
                more
            });
        }
        self.record_recheck(stage, &island.key, candidate, &readings, &scores);
        Ok(scores)
    }

    fn record_recheck(
        &self,
        stage: &str,
        unit: &str,
        candidate: &str,
        readings: &IndexMap<String, Vec<f64>>,
        scores: &Scores,
    ) {
        let serialized: Map<String, Value> = readings
            .iter()
            .map(|(id, values)| {
                (
                    id.clone(),
                    json!(
                        values
                            .iter()
                            .map(|value| round(*value, 4))
                            .collect::<Vec<_>>()
                    ),
                )
            })
            .collect();
        let merged: Map<String, Value> = readings
            .keys()
            .map(|id| (id.clone(), json!(round(scores[id], 4))))
            .collect();
        self.state.event(
            "recheck",
            json!({
                "stage": stage, "candidate_hash": text_hash(candidate), "unit": unit,
                "readings": serialized, "merged": merged
            }),
        );
    }

    async fn one_audit(
        &self,
        original: &str,
        candidate: &str,
        stage: &str,
        unit: &str,
        scope: &str,
        expected: &[String],
    ) -> Result<Audit> {
        let audit = self
            .jev_call(
                "audit",
                stage,
                json!({"unit": unit, "candidate_hash": text_hash(candidate), "scope": scope}),
                self.api.audit(original, candidate, scope),
            )
            .await?;
        if audit.expected != expected
            || audit.probabilities.len() != expected.len()
            || expected
                .iter()
                .any(|id| !audit.probabilities.contains_key(id))
        {
            return Err(EngineError::evaluation(
                "Semantic audit did not evaluate the complete expected passage/relationship manifest",
            ));
        }
        Ok(audit)
    }

    async fn audit(
        &self,
        original: &str,
        candidate: &str,
        stage: &str,
        unit: &str,
        scope: &str,
    ) -> Result<Audit> {
        let (audit_state, questions) = preservation::audit_request(original, candidate, scope)
            .map_err(EngineError::evaluation)?;
        let expected: Vec<_> = questions.keys().cloned().collect();
        let mut audit = self
            .one_audit(original, candidate, stage, unit, scope, &expected)
            .await?;
        let floor = preservation::AUTO_ACCEPT;
        let failing: Vec<_> = audit
            .checked()
            .iter()
            .filter(|(_, value)| value.as_f64().is_some_and(|score| score < floor))
            .map(|(id, _)| id.clone())
            .collect();
        if !failing.is_empty()
            && failing.iter().all(|id| {
                audit.probabilities[id]
                    .as_f64()
                    .is_some_and(|score| score >= floor - RECHECK_BAND)
            })
        {
            let mut readings: IndexMap<String, Vec<f64>> = failing
                .iter()
                .map(|id| (id.clone(), vec![audit.probabilities[id].as_f64().unwrap()]))
                .collect();
            let mut merged = Scores::new();
            let mut open = failing;
            while !open.is_empty() {
                let again = self
                    .one_audit(
                        original,
                        candidate,
                        &format!("{stage}_recheck"),
                        unit,
                        scope,
                        &expected,
                    )
                    .await?;
                for id in &open {
                    let score = battery::evaluation::probability(&again.probabilities[id], id)
                        .map_err(EngineError::evaluation)?;
                    readings.get_mut(id).unwrap().push(score);
                }
                open.retain(|id| {
                    let (value, more) = super::recheck_merge(&readings[id], floor);
                    merged.insert(id.clone(), value);
                    more
                });
            }
            self.record_recheck(
                &format!("{stage}_audit"),
                unit,
                candidate,
                &readings,
                &merged,
            );
            for (id, value) in merged {
                audit.probabilities.insert(id, json!(value));
            }
        }
        let accepted = audit.accepted();
        self.state.event("semantic_audit", json!({
            "stage": stage, "unit": unit, "scope": scope,
            "candidate_hash": text_hash(candidate), "source_hash": text_hash(original), "policy_hash": self.policy,
            "probabilities": audit.probabilities, "expected": audit.expected,
            "source_ledger": audit_state.get("original_passage_records").cloned().unwrap_or(json!([])),
            "candidate_ledger": audit_state.get("rewritten_passage_records").cloned().unwrap_or(json!([])),
            "accepted": accepted, "problems": audit.problems()
        }));
        let binding = (text_hash(original), text_hash(candidate));
        let mut proofs = locked(&self.proofs);
        if accepted {
            proofs.insert(binding);
        } else {
            proofs.remove(&binding);
        }
        Ok(audit)
    }
}

mod terminal;

impl<A: EngineApi> Context<'_, A> {
    fn assemble(&self, islands: &[Island]) -> Result<String> {
        let mut bodies: Vec<_> = self.parts.iter().map(|unit| unit.text.clone()).collect();
        for island in islands {
            if let Some(entry) = island.archive.entries.first() {
                bodies[island.index].clone_from(&entry.text);
            }
        }
        units::join_units(&bodies, &self.parts).map_err(EngineError::evaluation)
    }

    fn publish(&self, islands: &[Island]) -> Result<()> {
        let Some((lead, leading)) = islands
            .iter()
            .enumerate()
            .min_by_key(|(_, island)| island.archive.best().obj)
        else {
            return Ok(());
        };
        let text = self.assemble(islands)?;
        let scores: Scores = self
            .floors
            .keys()
            .map(|id| {
                let score = islands
                    .iter()
                    .map(|island| island.archive.best().scores[id])
                    .min_by(f64::total_cmp)
                    .unwrap();
                (id.clone(), score)
            })
            .collect();
        let exact =
            preservation::check(&text, &Source::of(self.original, &self.config.profile)).is_empty();
        let repeated = islands
            .iter()
            .all(|island| island.confirmed.contains(&island.archive.best().text));
        let evaluation = self.evaluate(
            &scores,
            Evaluate {
                candidate: &text,
                exact,
                semantic: true,
                repeated,
                ..Evaluate::default()
            },
        );
        let archive = |island: &Island| {
            island
                .archive
                .entries
                .iter()
                .map(|entry| {
                    json!({
                        "text": entry.text, "n_fail": n_failing(&entry.scores, &self.floors),
                        "mean": round(mean(&entry.scores), 4), "origin": entry.origin
                    })
                })
                .collect::<Vec<_>>()
        };
        let units = islands.iter().map(|island| {
            let best = island.archive.best();
            json!({
                "key": island.key, "name": island.name, "text": best.text, "source": island.source.text,
                "scores": best.scores, "n_fail": n_failing(&best.scores, &self.floors),
                "mean": round(mean(&best.scores), 4), "done": island.done, "passed": island.passed,
                "why": island.why, "stagnant": island.stagnant, "wins": island.wins,
                "words": spec::word_count(&best.text), "history": island.history,
                "confirmed": island.confirmed.contains(&best.text), "prev_text": island.prev_text,
                "changed_at": island.changed_at, "change": island.change, "archive": archive(island)
            })
        }).collect();
        let mut served = self.api.served_models();
        served.sort();
        let mut snapshot = self.state.lock();
        snapshot.lead = lead;
        snapshot.units = units;
        snapshot.archive = archive(leading);
        snapshot.text = text;
        snapshot.scores = scores;
        snapshot.outcome_code = evaluation["status"].as_str().unwrap_or("INCOMPLETE").into();
        snapshot.evaluation = evaluation;
        snapshot.evaluation_metadata["served_models"] = json!(served);
        Ok(())
    }

    fn evaluate(&self, scores: &Scores, flags: Evaluate<'_>) -> Value {
        battery::evaluation::evaluate(
            &json!(scores),
            &json!(self.floors),
            Evaluate {
                policy: &self.policy,
                ..flags
            },
        )
    }

    fn round_record(
        &self,
        iteration: usize,
        islands: &[Island],
        accepted: bool,
        valid: usize,
        detail: Value,
    ) {
        let units: IndexMap<_, _> = islands
            .iter()
            .map(|island| {
                (
                    &island.key,
                    n_failing(&island.archive.best().scores, &self.floors),
                )
            })
            .collect();
        let avg = super::archive::accurate_sum(
            islands
                .iter()
                .map(|island| mean(&island.archive.best().scores)),
        ) / islands.len() as f64;
        let record = json!({
            "iteration": iteration, "n_fail": units.values().sum::<usize>(),
            "mean": round(avg, 4), "accepted": accepted, "valid": valid, "units": units,
        });
        self.state.lock().rounds.push(record.clone());
        let mut event = record.as_object().unwrap().clone();
        if let Value::Object(detail) = detail {
            event.extend(detail);
        }
        let best_failing: IndexMap<_, _> = islands
            .iter()
            .map(|island| {
                let mut failed = failing(&island.archive.best().scores, &self.floors);
                failed.sort();
                (&island.key, failed)
            })
            .collect();
        event.insert("best_failing".into(), json!(best_failing));
        self.state.event("round", Value::Object(event));
    }

    async fn settle(&self, island: &mut Island, reopened: bool, iteration: usize) -> Result<()> {
        let label = island.label();
        loop {
            let entry = island.archive.best();
            if n_failing(&entry.scores, &self.floors) != 0 || island.confirmed.contains(&entry.text)
            {
                break;
            }
            let text = entry.text.clone();
            let uncertain = self.uncertain(&text, &entry.scores, entry.scores.keys().cloned());
            island.confirmed.insert(text.clone());
            if uncertain.is_empty() {
                self.state.log(format!("{label}all mandatory floors pass with margin; document verification remains"), "green");
                continue;
            }
            self.state.lock().phase = format!(
                "{label}re-checking {} near-floor parameters",
                uncertain.len()
            );
            self.state.log(format!("{label}all mandatory floors pass; re-checking {} within {RECHECK_BAND:.2} of their floor", uncertain.len()), "cyan");
            let merged = self
                .recheck(
                    island,
                    &text,
                    entry.scores.clone(),
                    uncertain,
                    "repeatability",
                    iteration,
                )
                .await?;
            let mut failed = failing(&merged, &self.floors);
            failed.sort_by(|left, right| merged[left].total_cmp(&merged[right]));
            island.archive.rescore(&text, merged, &self.floors);
            if failed.is_empty() {
                self.state.log(
                    format!(
                        "{label}all floors hold after the re-check; document verification remains"
                    ),
                    "green",
                );
            } else {
                let labels = failed
                    .iter()
                    .take(3)
                    .map(|id| self.parameter(id).label.as_str())
                    .collect::<Vec<_>>();
                self.state.log(
                    format!(
                        "{label}re-check failed on {}: {}",
                        failed.len(),
                        labels.join(", ")
                    ),
                    "yellow",
                );
            }
        }
        let best = island.archive.best();
        if n_failing(&best.scores, &self.floors) != 0 || !island.confirmed.contains(&best.text) {
            island.passing = false;
            return Ok(());
        }
        if !island.passing {
            island.passing = true;
            island.stagnant = 0;
        }
        let untouched = best.text == island.source.text;
        let target = self
            .config
            .target_grade
            .is_some_and(|grade| mean(&best.scores) >= grade);
        let near: Vec<_> = best
            .scores
            .iter()
            .filter(|(id, score)| {
                *id != "faithful"
                    && self.floors[id.as_str()] <= **score
                    && **score < self.floors[id.as_str()] + RECHECK_BAND
            })
            .map(|(id, _)| self.parameter(id).label.as_str())
            .collect();
        let margin_done = near.is_empty() || island.stagnant >= self.config.margin_rounds;
        let hold = self.config.endless && reopened && !untouched;
        if !hold && (untouched || target || (island.stagnant >= self.config.polish && margin_done))
        {
            island.done = true;
            island.passed = true;
            island.why = format!(
                "all {} mandatory floors hold after the near-floor re-check{}",
                self.floors.len(),
                if untouched {
                    " (the text was already acceptable)"
                } else {
                    ""
                }
            );
        } else if !margin_done && island.stagnant == 0 {
            self.state.log(format!("{label}passing, but {} near the line: looking for margin (up to {} rounds without a new best)",
                near.iter().take(3).copied().collect::<Vec<_>>().join(", "), self.config.margin_rounds), "cyan");
        }
        Ok(())
    }

    fn out_of_time(&self) -> bool {
        self.config
            .time_limit
            .is_some_and(|seconds| self.state.elapsed() >= seconds)
    }

    fn out_of_budget(&self) -> bool {
        let snapshot = self.state.lock();
        self.config
            .budget
            .is_some_and(|budget| snapshot.cost_jev + snapshot.cost_gen >= budget)
    }

    async fn pause(&self, seconds: f64) {
        let end = std::time::Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        while !self.state.stop_requested() && !self.state.abort_requested() {
            let remaining = end.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::time::sleep(remaining.min(Duration::from_millis(500))).await;
        }
    }

    fn reopen(&self, islands: &mut [Island], hashes: &mut HashSet<String>) -> Result<()> {
        hashes.insert(text_hash(&self.assemble(islands)?));
        for island in islands {
            if island.archive.best().text != island.source.text {
                island.done = false;
                island.passed = false;
            }
            island.stagnant = 0;
        }
        let code = {
            let mut snapshot = self.state.lock();
            snapshot.status = "running".into();
            snapshot.phase = "searching on after final validation".into();
            snapshot.outcome.clear();
            snapshot.success = false;
            snapshot.outcome_code.clone()
        };
        self.state.log(format!("final validation did not pass ({code}); searching on until it passes or you stop the run"), "yellow");
        Ok(())
    }

    fn models(&self) -> Vec<String> {
        let mut all = self.api.models().unwrap_or_else(|| {
            self.config
                .writers
                .iter()
                .chain(&self.config.escalate)
                .cloned()
                .collect::<indexmap::IndexSet<_>>()
                .into_iter()
                .collect()
        });
        {
            let mut snapshot = self.state.lock();
            for name in &all {
                snapshot
                    .model_stats
                    .entry(name.clone())
                    .or_insert_with(|| WriterStats {
                        billing: Some(self.api.billing(name).unwrap_or("reported").into()),
                        ..WriterStats::default()
                    });
            }
        }
        all.retain(|name| {
            self.config.escalate.as_ref() != Some(name) || self.config.writers.contains(name)
        });
        all
    }

    async fn search(&self) -> Result<String> {
        let models = self.models();
        let live = self.parts.iter().filter(|unit| !unit.frozen).count();
        let mut islands = Vec::with_capacity(live);
        for (index, unit) in self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, unit)| !unit.frozen)
        {
            let mut source = Source::of(&unit.text, &self.config.profile);
            let elsewhere: String = self
                .parts
                .iter()
                .enumerate()
                .filter(|(n, _)| *n != index)
                .map(|(_, part)| part.text.as_str())
                .collect();
            source.elsewhere = source
                .names
                .iter()
                .filter(|name| {
                    let pattern = format!(r"\b{}\b", regex::escape(name));
                    regex::Regex::new(&pattern).is_ok_and(|pattern| pattern.is_match(&elsewhere))
                })
                .cloned()
                .collect();
            let name = if live > 1 {
                format!("part {}", islands.len() + 1)
            } else {
                String::new()
            };
            islands.push(Island::new(index, name, source, self.config.archive_size));
        }
        if islands.is_empty() {
            let mut snapshot = self.state.lock();
            snapshot.status = "done".into();
            snapshot.phase = "done".into();
            snapshot.outcome_code = "NO_EDITABLE_CONTENT".into();
            snapshot.outcome = "NO EDITABLE CONTENT: protected content was preserved; no mandatory-parameter pass is claimed.".into();
            snapshot.text = self.original.into();
            snapshot.evaluation = json!({
                "status": "NO_EDITABLE_CONTENT", "passed": false,
                "candidate_hash": text_hash(self.original), "policy_hash": self.policy, "parameters": {}
            });
            return Ok(self.original.into());
        }
        self.state.event("run_start", json!({
            "writers": models, "k": self.config.count_value("k", self.config.k),
            "patience": self.config.count_value("patience", self.config.patience),
            "polish": self.config.count_value("polish", self.config.polish), "budget": self.config.budget, "time_limit": self.config.time_limit,
            "profile": self.config.profile, "judge": self.config.jev_model, "parameters": self.floors.len(),
            "floors": self.floors, "semantic_floor": preservation::AUTO_ACCEPT,
            "breaker_limit": self.config.breaker_limit, "dead_rounds": self.config.dead_rounds,
            "backoff": self.config.backoff, "words": spec::word_count(self.original),
            "units": islands.iter().map(|island| json!({
                "key": island.key, "name": island.name, "words": spec::word_count(&island.source.text)
            })).collect::<Vec<_>>(),
            "frozen": self.parts.len() - live, "writer_concurrency": self.config.writer_concurrency,
            "jev_concurrency": self.config.jev_concurrency, "model_concurrency": self.config.model_concurrency,
            "policy_hash": self.policy, "source_hash": text_hash(self.original)
        }));
        {
            let mut snapshot = self.state.lock();
            snapshot.status = "running".into();
            snapshot.phase = "scoring the input".into();
            snapshot.n_params = self.floors.len();
        }
        self.state.log(
            format!(
                "scoring {live} unit{} on {} parameters (jev-sdk); writers: {}",
                if live > 1 { "s" } else { "" },
                self.floors.len(),
                model_names(&models)
            ),
            "",
        );
        let baselines = try_join_all(
            islands
                .iter()
                .map(|island| self.full_score(island, &island.source.text, 1.0, "search", None)),
        )
        .await?;
        for (island, scores) in islands.iter_mut().zip(baselines) {
            if !island
                .archive
                .offer(&island.source.text, &scores, &self.floors, "start")
            {
                return Err(EngineError::evaluation(
                    "The preserved source did not enter the archive",
                ));
            }
            locked(&self.seen).insert(spec::edit_key(&island.source.text));
            island.seed_entry = Some(island.archive.best().clone());
            island.record_best(&self.floors);
        }
        self.publish(&islands)?;
        {
            let mut snapshot = self.state.lock();
            snapshot.baseline = snapshot.scores.clone();
            snapshot.best_seen = snapshot.scores.clone();
        }
        self.round_record(
            0,
            &islands,
            true,
            live,
            json!({"seconds": round(self.state.elapsed(), 2)}),
        );
        for island in &islands {
            let scores = &island.archive.best().scores;
            self.state.log(
                format!(
                    "{}baseline: {}/{} required parameters pass, mean {:.3}",
                    island.label(),
                    self.floors.len() - n_failing(scores, &self.floors),
                    self.floors.len(),
                    mean(scores)
                ),
                "cyan",
            );
        }
        self.rounds(islands, models).await
    }
}

fn model_names(models: &[String]) -> String {
    models
        .iter()
        .map(|model| super::short(model))
        .collect::<Vec<_>>()
        .join(", ")
}

pub async fn run(
    config: &Config,
    state: &RunState,
    api: &impl EngineApi,
    text: &str,
) -> Result<String> {
    for stage in ["planned", "written", "content_passed", "meaning_passed"] {
        state.count(stage, 0);
    }
    let result = match Context::new(config, api, state, text) {
        Ok(context) => context.search().await,
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        {
            let mut snapshot = state.lock();
            snapshot.status = "error".into();
            snapshot.phase = "error".into();
            snapshot.outcome_code = "INCOMPLETE".into();
            snapshot.outcome = format!("ERROR: {}: {}", error.kind, prefix(&error.message, 200));
            snapshot.finished_at = Some(state.now());
            snapshot.text = text.into();
            snapshot.success = false;
            snapshot.scores = snapshot.baseline.clone();
            snapshot.evaluation = json!({});
            snapshot.final_validation = json!({});
        }
        state.log(
            format!(
                "engine error: {}: {}",
                error.kind,
                prefix(&error.message, 300)
            ),
            "red",
        );
    }
    {
        let mut snapshot = state.lock();
        snapshot.finished_at.get_or_insert_with(|| state.now());
    }
    let snapshot = state.snapshot();
    state.event("run_end", json!({
        "status": snapshot.status, "outcome_code": snapshot.outcome_code, "success": snapshot.success,
        "outcome": snapshot.outcome, "elapsed": round(snapshot.elapsed, 2), "rounds": snapshot.iteration,
        "cost_jev": round(snapshot.cost_jev, 6), "cost_gen": round(snapshot.cost_gen, 6),
        "calls_jev": snapshot.calls_jev, "calls_gen": snapshot.calls_gen, "funnel": snapshot.funnel,
        "writers": snapshot.model_stats, "unchanged": snapshot.text == text
    }));
    state.check_events()?;
    write_report(config, state)?;
    result
}

impl<A: EngineApi> Context<'_, A> {
    async fn rounds(&self, mut islands: Vec<Island>, models: Vec<String>) -> Result<String> {
        let mut rng = PythonRandom::new(self.config.seed);
        let mut failed_finals = HashSet::new();
        let mut iteration = 0;
        let mut dead = 0;
        loop {
            if self.state.stop_requested() || self.state.abort_requested() {
                let outcome = if self.state.abort_requested() {
                    "Stopped by you (in-flight tries dropped)."
                } else {
                    "Stopped by you."
                };
                return self
                    .finish(&islands, "stopped", outcome.into(), false)
                    .await;
            }
            let reopened = !failed_finals.is_empty();
            for island in islands.iter_mut().filter(|island| !island.done) {
                self.settle(island, reopened, iteration).await?;
            }
            self.publish(&islands)?;
            if self.config.endless
                && reopened
                && islands.iter().all(|island| island.passing || island.passed)
                && !failed_finals.contains(&text_hash(&self.assemble(&islands)?))
            {
                let text = self
                    .finish(
                        &islands,
                        "done",
                        "All mandatory unit floors pass again; verifying the final document."
                            .into(),
                        true,
                    )
                    .await?;
                if self.state.lock().success
                    || self.state.stop_requested()
                    || self.state.abort_requested()
                {
                    return Ok(text);
                }
                self.reopen(&mut islands, &mut failed_finals)?;
                continue;
            }
            if islands.iter().all(|island| island.done) {
                if islands.iter().all(|island| island.passed) {
                    let text = self
                        .finish(
                            &islands,
                            "done",
                            "All mandatory unit floors pass; verifying final document.".into(),
                            true,
                        )
                        .await?;
                    if !self.config.endless
                        || self.state.lock().success
                        || self.state.stop_requested()
                        || self.state.abort_requested()
                    {
                        return Ok(text);
                    }
                    self.reopen(&mut islands, &mut failed_finals)?;
                    continue;
                }
                let reasons = islands
                    .iter()
                    .map(|island| format!("{}{}", island.label(), island.why))
                    .collect::<Vec<_>>();
                return self
                    .finish(
                        &islands,
                        "stopped",
                        format!("STOPPED: {}.", reasons.join("; ")),
                        false,
                    )
                    .await;
            }
            let limit = if self.out_of_time() {
                Some(format!(
                    "STOPPED: reached the {} time limit.",
                    duration_text(self.config.time_limit.unwrap_or(0.0))
                ))
            } else if self.out_of_budget() {
                let state = self.state.lock();
                Some(format!(
                    "STOPPED: reached the ${:.2} budget (spent ${:.4}).",
                    self.config.budget.unwrap_or(0.0),
                    state.cost_jev + state.cost_gen
                ))
            } else {
                self.config
                    .max_iters
                    .filter(|limit| iteration >= *limit)
                    .map(|limit| {
                        let limit = self.config.count_text("max_iters", limit);
                        format!("STOPPED: reached the {limit}-round limit.")
                    })
            };
            if let Some(outcome) = limit {
                if self.config.polish == 0
                    && islands.iter().all(|island| {
                        if island.done {
                            island.passed
                        } else {
                            island.passing
                        }
                    })
                {
                    return self.finish(&islands, "done",
                        "All mandatory unit floors pass (a limit ended the search for margin); verifying final document.".into(), true).await;
                }
                return self.finish(&islands, "stopped", outcome, false).await;
            }
            for island in islands.iter_mut().filter(|island| {
                !self.config.endless
                    && !island.done
                    && !island.passing
                    && island.stagnant >= self.config.patience
            }) {
                island.done = true;
                island.why = format!(
                    "no new best in {} rounds",
                    self.config.count_text("patience", self.config.patience)
                );
                self.state.log(
                    format!("{}stopping: {}", island.label(), island.why),
                    "yellow",
                );
            }
            let active: Vec<_> = islands
                .iter()
                .enumerate()
                .filter(|(_, island)| !island.done)
                .map(|(n, _)| n)
                .collect();
            if active.is_empty() {
                continue;
            }
            let writers: Vec<_> = {
                let breaker = locked(&self.breaker);
                models
                    .iter()
                    .filter(|model| !breaker.tripped.contains(*model))
                    .cloned()
                    .collect()
            };
            if writers.is_empty() {
                if self.config.endless {
                    self.state.log(format!("all writers were skipped after errors; trying them again in {:.0}s (stop the run to end it)",
                        self.config.max_rate_wait), "yellow");
                    self.state.lock().phase = "waiting to retry the writers".into();
                    self.pause(self.config.max_rate_wait).await;
                    *locked(&self.breaker) = Breaker::default();
                    for name in &models {
                        if let Some(stats) = self.state.lock().model_stats.get_mut(name) {
                            stats.tripped = false;
                        }
                    }
                    continue;
                }
                let issues = {
                    let breaker = locked(&self.breaker);
                    breaker
                        .skipped
                        .iter()
                        .map(|(name, issue)| format!(" {}: {issue}.", super::short(name)))
                        .collect::<String>()
                };
                return self
                    .finish(
                        &islands,
                        "stopped",
                        format!("STOPPED: all writers were skipped after repeated errors.{issues}"),
                        false,
                    )
                    .await;
            }
            iteration += 1;
            let shares: Vec<_> = writers
                .iter()
                .flat_map(|name| {
                    std::iter::repeat_n(
                        name.clone(),
                        self.config.copies.get(name).copied().unwrap_or(1).max(1),
                    )
                })
                .collect();
            let mut plans = Vec::new();
            let count = self
                .config
                .k
                .checked_mul(active.len())
                .ok_or_else(|| EngineError::new("MemoryError", ""))?;
            plans
                .try_reserve_exact(count)
                .map_err(|_| EngineError::new("MemoryError", ""))?;
            for (offset, index) in active.iter().copied().enumerate() {
                let island = &islands[index];
                let entries = if iteration <= self.config.seed_rounds {
                    vec![
                        island
                            .seed_entry
                            .as_ref()
                            .expect("baseline initialized")
                            .clone(),
                    ]
                } else {
                    island.archive.entries.clone()
                };
                let mut slots = plan_slots(
                    &shares,
                    self.config.k,
                    iteration + offset,
                    entries.len(),
                    &mut rng,
                    self.config.contrast_share,
                    &self.config.temp_range,
                )?;
                self.assign_chains(&mut slots, island, entries.len());
                for slot in slots {
                    let key = plans.len();
                    plans.push(Attempt {
                        island: index,
                        entries: entries.clone(),
                        slot,
                        key,
                    });
                }
            }
            let candidates = plans
                .iter()
                .map(|plan| {
                    let slot = &plan.slot;
                    Candidate::new(
                        plan.key,
                        slot.focus,
                        &slot.model,
                        slot.label,
                        slot.parent,
                        &islands[plan.island].name,
                    )
                })
                .collect();
            self.state.count("planned", plans.len());
            {
                let mut snapshot = self.state.lock();
                snapshot.iteration = iteration;
                snapshot.phase = format!(
                    "round {iteration}: {} tries across {} writers{}",
                    plans.len(),
                    writers.len(),
                    if islands.len() > 1 {
                        format!(" and {} units", active.len())
                    } else {
                        String::new()
                    }
                );
                snapshot.cands = candidates;
                snapshot.spotlight = None;
            }
            let before = active
                .iter()
                .map(|index| {
                    let island = &islands[*index];
                    format!(
                        "{}best has {} failing",
                        island.label(),
                        n_failing(&island.archive.best().scores, &self.floors)
                    )
                })
                .collect::<Vec<_>>();
            self.state.log(
                format!(
                    "round {iteration}: {}; {} tries over {}",
                    before.join("; "),
                    plans.len(),
                    model_names(&writers)
                ),
                "cyan",
            );
            let began = self.state.now();
            let playing = Round::new(iteration, &active, self.config.lost_clause_checks);
            let (results, cut) = self.play_round(&plans, &islands, &playing).await?;
            let mut outcomes: IndexMap<_, usize> = IndexMap::new();
            let mut reached = 0;
            let mut retry = None;
            for result in &results {
                reached += usize::from(!matches!(
                    result.candidate.status.as_str(),
                    "error" | "skipped" | "generating" | "queued"
                ));
                *outcomes.entry(result.outcome.clone()).or_default() += 1;
                if let Some(wait) = result.retry {
                    retry = Some(retry.map_or(wait, |previous: f64| previous.max(wait)));
                }
            }
            if cut {
                *outcomes.entry("cancelled".into()).or_default() += plans.len() - results.len();
            }
            let throttled = outcomes.get("writer_transient").copied().unwrap_or(0);
            let mostly_throttled = !cut && throttled * 2 > plans.len();
            if !cut {
                dead = if reached == 0 { dead + 1 } else { 0 };
            }
            if mostly_throttled || (reached == 0 && !cut) {
                let mut wait = (self.config.backoff * dead.max(1) as f64)
                    .max(retry.unwrap_or(0.0))
                    .min(self.config.max_rate_wait);
                if let Some(limit) = self.config.time_limit {
                    wait = wait.min(limit - self.state.elapsed()).max(0.0);
                }
                self.state.event(if reached == 0 { "writers_unreachable" } else { "writers_throttled" },
                    json!({"iteration": iteration, "streak": dead, "limit": self.config.dead_rounds,
                        "throttled": throttled, "tries": plans.len(), "retry_after": retry, "wait": round(wait, 2)}));
                if reached == 0 {
                    self.state.log(
                        format!(
                            "no writer call got through in round {iteration} ({dead}/{})",
                            self.config.dead_rounds
                        ),
                        "yellow",
                    );
                    if dead >= self.config.dead_rounds && !self.config.endless {
                        return self.finish(&islands, "stopped", format!(
                            "STOPPED: the writers could not be reached in {} rounds in a row.", self.config.dead_rounds), false).await;
                    }
                } else {
                    self.state.log(format!("round {iteration}: {throttled} of {} writer calls throttled; not counted toward patience", plans.len()), "yellow");
                }
                if wait > 0.0 {
                    self.state.lock().phase =
                        format!("waiting {wait:.0}s for the writers' rate limit");
                    let provider = retry.map_or_else(String::new, |delay| {
                        format!(" (the provider asked for {delay:.0}s)")
                    });
                    self.state.log(
                        format!("waiting {wait:.0}s before the next round{provider}"),
                        "yellow",
                    );
                    self.pause(wait).await;
                }
            }
            let document_before = self.state.lock().text.clone();
            let (accepted, valid, win) =
                self.select_elite(&mut islands, &active, &plans, results, mostly_throttled);
            self.publish(&islands)?;
            if accepted {
                let mut snapshot = self.state.lock();
                snapshot.prev_text = document_before;
                snapshot.changed_at = Some(self.state.now());
                snapshot.win = win;
            }
            self.round_record(iteration, &islands, accepted, valid, json!({
                "seconds": round(self.state.now() - began, 2), "tries": plans.len(), "outcomes": outcomes,
                "writers": writers, "dead_streak": dead, "cut": cut,
            }));
            self.state.lock().phase = format!("round {iteration} done");
            self.state.check_events()?;
        }
    }

    fn assign_chains(&self, slots: &mut [Slot], island: &Island, entries: usize) {
        if !self.api.supports_chains() || slots.len() < 2 {
            return;
        }
        let reserve = slots.len() - 1;
        let local = if self.config.chain_share > 0.0 {
            (slots.len() as f64 * self.config.chain_share)
                .round_ties_even()
                .max(1.0) as usize
        } else {
            0
        };
        let labels = std::iter::repeat_n(crate::chains::LOCAL, local)
            .chain(std::iter::repeat_n(
                crate::chains::SELECT,
                self.config.select_tries,
            ))
            .chain(std::iter::repeat_n(
                crate::chains::RECOMBINE,
                if entries > 1 {
                    self.config.recombine_tries
                } else {
                    0
                },
            ));
        let escalation = self.config.escalate.as_deref().filter(|escalation| {
            self.state.lock().model_stats.contains_key(*escalation)
                && island.stagnant >= self.config.escalate_after
                && !locked(&self.breaker).tripped.contains(*escalation)
        });
        for (slot, label) in slots
            .iter_mut()
            .rev()
            .filter(|slot| slot.label != prompts::CONTRAST)
            .zip(labels.take(reserve))
        {
            slot.label = label;
            slot.focus = prompts::ALL_SMALL;
            slot.other = None;
            if let Some(model) = escalation.filter(|_| label == crate::chains::LOCAL) {
                slot.model = model.into();
            }
        }
    }

    async fn play_round(
        &self,
        plans: &[Attempt],
        islands: &[Island],
        round: &Round,
    ) -> Result<(Vec<AttemptResult>, bool)> {
        let mut work: FuturesUnordered<_> = plans
            .iter()
            .map(|plan| self.attempt(plan, &islands[plan.island], round))
            .collect();
        let mut results = Vec::with_capacity(plans.len());
        let mut cut = false;
        while !work.is_empty() {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(200);
            let mut failure = None;
            while !work.is_empty() {
                match tokio::time::timeout_at(deadline, work.next()).await {
                    Ok(Some(Ok(outcome))) => results.push(outcome),
                    Ok(Some(Err(error))) => {
                        failure.get_or_insert(error);
                    }
                    _ => break,
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
            if !work.is_empty() && (self.state.abort_requested() || self.out_of_time()) {
                let remaining = work.len();
                drop(work);
                self.state.log(
                    format!(
                        "  {remaining} tries dropped: {}",
                        if self.state.abort_requested() {
                            "stopped by you"
                        } else {
                            "out of time"
                        }
                    ),
                    "yellow",
                );
                cut = true;
                break;
            }
        }
        Ok((results, cut))
    }

    fn select_elite(
        &self,
        islands: &mut [Island],
        active: &[usize],
        plans: &[Attempt],
        results: Vec<AttemptResult>,
        throttled: bool,
    ) -> (bool, usize, Value) {
        let mut accepted = false;
        let mut total_valid = 0;
        let mut win = json!({});
        for index in active {
            let island = &mut islands[*index];
            let mine: Vec<_> = results
                .iter()
                .filter(|result| plans[result.candidate.k].island == *index)
                .collect();
            let mut valid: Vec<_> = mine
                .into_iter()
                .map(|result| &result.candidate)
                .filter(|candidate| candidate.status == "scored" && candidate.scores.is_some())
                .collect();
            valid.sort_by_key(|candidate| {
                (
                    super::objective(candidate.scores.as_ref().unwrap(), &self.floors, 0.0),
                    candidate.k,
                )
            });
            total_valid += valid.len();
            let previous = island.archive.best().clone();
            for candidate in &valid {
                if island.archive.offer(
                    &candidate.text,
                    candidate.scores.as_ref().unwrap(),
                    &self.floors,
                    &candidate.model,
                ) {
                    if let Some(writer) = self.state.lock().model_stats.get_mut(&candidate.model) {
                        writer.elite += 1;
                    }
                    self.state.count("elite", 1);
                }
            }
            if island.archive.best().obj < previous.obj {
                let best = island.archive.best();
                let winner = valid
                    .iter()
                    .find(|candidate| candidate.text == best.text)
                    .expect("new best matches scored candidate");
                island.wins += 1;
                island.stagnant = 0;
                accepted = true;
                island.prev_text.clone_from(&previous.text);
                island.changed_at = Some(self.state.now());
                island.change.clone_from(&winner.change);
                let before = n_failing(&previous.scores, &self.floors);
                let after = winner.n_fail.unwrap();
                win = json!({"model": winner.model, "label": winner.label, "unit": island.name, "before": before, "after": after});
                {
                    let mut snapshot = self.state.lock();
                    if let Some(stats) = snapshot.model_stats.get_mut(&winner.model) {
                        stats.wins += 1;
                    }
                    snapshot.prev_scores = previous.scores;
                    snapshot.change.clone_from(&winner.change);
                }
                self.state.log(
                    format!(
                        "  {}new best from {} [{}]: {before} -> {after} failing, mean {:.3}",
                        island.label(),
                        super::short(&winner.model),
                        winner.label,
                        mean(&best.scores)
                    ),
                    "green",
                );
            } else if throttled {
                self.state.log(
                    format!(
                        "  {}nothing beat the best; round throttled, patience unchanged ({}/{})",
                        island.label(),
                        island.stagnant,
                        self.config.count_text("patience", self.config.patience)
                    ),
                    "yellow",
                );
            } else {
                island.stagnant += 1;
                for candidate in valid {
                    let broke: Vec<_> = candidate
                        .scores
                        .as_ref()
                        .unwrap()
                        .iter()
                        .filter(|(id, score)| {
                            **score < self.floors[id.as_str()]
                                && self.floors[id.as_str()] <= previous.scores[id.as_str()]
                        })
                        .take(3)
                        .map(|(id, _)| self.parameter(id).label.as_str())
                        .collect();
                    let note = if broke.is_empty() {
                        String::new()
                    } else {
                        format!("; broke: {}", broke.join(", "))
                    };
                    island.note(
                        format!(
                            "\"{}...\" gave {} failing{note}",
                            prefix(&candidate.text, 140),
                            candidate.n_fail.unwrap()
                        ),
                        false,
                    );
                }
                let limit = if island.passing {
                    self.config.count_text("polish", self.config.polish)
                } else {
                    self.config.count_text("patience", self.config.patience)
                };
                self.state.log(
                    format!(
                        "  {}nothing beat the best ({}/{limit})",
                        island.label(),
                        island.stagnant
                    ),
                    "yellow",
                );
            }
            island.record_best(&self.floors);
        }
        (accepted, total_valid, win)
    }
}
