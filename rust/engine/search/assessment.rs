//! Candidate scoring, meaning audits, and their evidence.

use super::*;
use crate::engine::{AuditRechecks, LOW_CONFIDENCE};
use std::future::Future;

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

impl<A: EngineApi> Context<'_, A> {
    pub(super) async fn jev_call<T>(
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

    pub(super) async fn score(&self, request: ScoreRequest<'_>) -> Result<Scores> {
        let candidate = request.text;
        let stage = request.stage;
        let candidate_hash = text_hash(candidate);
        let original_hash = text_hash(request.original);
        let requested = self
            .config
            .battery
            .iter()
            .filter(|parameter| parameter.is_judged());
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
        validate_scores(&response, ids)
    }

    pub(super) async fn full_score(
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

    pub(super) fn style_scores<'s>(
        &self,
        candidate: &str,
        scores: &'s Scores,
    ) -> Vec<StyleScore<'s>> {
        let confidence = locked(&self.low_confidence);
        let low = confidence.get(&text_hash(candidate));
        scores
            .iter()
            .map(|(id, &value)| StyleScore {
                id,
                value,
                floor: self.floors[id],
                judged: id != "faithful" && self.parameter(id).is_judged(),
                low_confidence: low.is_some_and(|set| set.contains(id)),
            })
            .collect()
    }

    pub(super) async fn recheck(
        &self,
        island: &Island,
        candidate: &str,
        mut scores: Scores,
        mut rechecks: Rechecks,
        stage: &str,
        iteration: usize,
    ) -> Result<Scores> {
        let mut seed = iteration as u64 * 7 + 1;
        while rechecks.needs_reply() {
            let again = self
                .full_score(island, candidate, scores["faithful"], stage, Some(seed))
                .await?;
            seed += 1;
            self.state.count("rechecks", 1);
            rechecks.record(|id| again[id]);
        }
        let readings = rechecks
            .finish(|id, value| scores[id] = value)
            .expect("all requested style scores collected");
        self.record_recheck(stage, &island.key, candidate, &readings, &scores);
        Ok(scores)
    }

    pub(super) fn record_recheck(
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

    pub(super) async fn audit(
        &self,
        original: &str,
        candidate: &str,
        stage: &str,
        unit: &str,
        scope: &str,
    ) -> Result<Audit> {
        let allow = self.allow(&preservation::Source::of(original, &self.config.profile));
        let (audit_state, questions) = preservation::audit_request_for_payload(
            original,
            candidate,
            scope,
            &allow,
            crate::payload::Version::Current,
        )
        .map_err(EngineError::evaluation)?;
        let candidate_hash = text_hash(candidate);
        let one_audit = async |stage: &str| {
            let audit = self
                .jev_call(
                    "audit",
                    stage,
                    json!({"unit": unit, "candidate_hash": candidate_hash, "scope": scope}),
                    self.api
                        .audit_with_allow(original, candidate, scope, &allow),
                )
                .await?;
            if !audit.expected.iter().eq(questions.keys())
                || audit.probabilities.len() != questions.len()
                || questions
                    .keys()
                    .any(|id| !audit.probabilities.contains_key(id))
            {
                return Err(EngineError::evaluation(
                    "Semantic audit did not evaluate the complete expected passage/relationship manifest",
                ));
            }
            Ok(audit)
        };
        let mut audit = one_audit(stage).await?;
        if let Some(mut rechecks) = AuditRechecks::start(&audit)
            && rechecks.needs_reply()
        {
            while rechecks.needs_reply() {
                let again = one_audit(&format!("{stage}_recheck")).await?;
                rechecks = rechecks
                    .with_reply(|id| battery::evaluation::probability(&again.probabilities[id], id))
                    .map_err(EngineError::evaluation)?;
            }
            let (readings, merged) = rechecks
                .finish(&mut audit)
                .expect("all requested replies collected");
            self.record_recheck(
                &format!("{stage}_audit"),
                unit,
                candidate,
                &readings,
                &merged,
            );
        }
        let (accepted, problems) = audit.verdict();
        let binding = (text_hash(original), candidate_hash);
        self.state.event("semantic_audit", json!({
            "stage": stage, "unit": unit, "scope": scope,
            "candidate_hash": binding.1, "source_hash": binding.0, "policy_hash": self.policy,
            "probabilities": audit.probabilities, "expected": audit.expected,
            "source_ledger": audit_state.get("original_passage_records").cloned().unwrap_or(json!([])),
            "candidate_ledger": audit_state.get("rewritten_passage_records").cloned().unwrap_or(json!([])),
            "accepted": accepted, "problems": problems
        }));
        let mut proofs = locked(&self.proofs);
        if accepted {
            proofs.insert(binding);
        } else {
            proofs.remove(&binding);
        }
        Ok(audit)
    }
}
