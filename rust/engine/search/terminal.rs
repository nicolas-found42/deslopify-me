use super::*;

fn verification_pair(
    mut evaluation: Value,
    candidate: &str,
    attempted: &str,
    details: Value,
) -> Value {
    evaluation["returned_candidate_hash"] = json!(text_hash(candidate));
    evaluation["attempted_candidate_hash"] = json!(text_hash(attempted));
    evaluation["attempted_validation"] = details;
    evaluation
}

fn minimum(audit: &Audit) -> Result<f64> {
    audit
        .checked()
        .into_iter()
        .map(|(id, value)| {
            battery::evaluation::probability(&value, &id).map_err(EngineError::evaluation)
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .min_by(f64::total_cmp)
        .ok_or_else(|| EngineError::evaluation("Semantic audit has no checks"))
}

impl<A: EngineApi> Context<'_, A> {
    pub(super) async fn finish(
        &self,
        islands: &[Island],
        status: &str,
        outcome: String,
        success: bool,
    ) -> Result<String> {
        self.publish(islands)?;
        if let Some(metadata) = self.state.lock().evaluation_metadata.as_object_mut() {
            metadata.shift_remove("native_final_score_receipt");
        }
        let snapshot = self.state.snapshot();
        let candidate = &snapshot.text;
        let candidate_hash = text_hash(candidate);
        let repeated = islands
            .iter()
            .all(|island| island.confirmed.contains(&island.archive.best().text));
        let source = Source::of(self.original, &self.config.profile);
        let problems = preservation::check(candidate, &source);
        if !problems.is_empty() {
            let result = self.evaluate(
                &snapshot.baseline,
                Evaluate {
                    candidate: self.original,
                    exact: true,
                    semantic: true,
                    extra_errors: &problems,
                    ..Evaluate::default()
                },
            );
            return Ok(self.complete(Completed {
                status: "stopped",
                code: "INCOMPLETE",
                outcome: format!(
                    "Final preservation check failed; original retained: {}",
                    problems.join("; ")
                ),
                text: self.original,
                scores: snapshot.baseline,
                evaluation: result.clone(),
                verification: result,
                certified: false,
            }));
        }
        let scope = if self.parts.len() > 1 && self.api.supports_scoped_audit() {
            "document"
        } else {
            "full"
        };
        let resources_exhausted = self.out_of_budget() || self.out_of_time();
        if !success || resources_exhausted {
            let provisional = if success {
                "INCOMPLETE: mandatory unit floors pass, but the resource limit prevented final document verification.".into()
            } else {
                outcome
            };
            let mut outcome = provisional;
            let mut preserved =
                locked(&self.proofs).contains(&(text_hash(self.original), candidate_hash.clone()));
            if !preserved
                && !resources_exhausted
                && !self.state.stop_requested()
                && !self.state.abort_requested()
            {
                match self
                    .audit(self.original, candidate, "provisional_document", "", scope)
                    .await
                {
                    Ok(audit) => preserved = audit.accepted(),
                    Err(error)
                        if error.kind == "EvaluationError"
                            || error.kind == "ContextBudgetExceeded" => {}
                    Err(error) => return Err(error),
                }
            }
            let attempted = self.evaluate(
                &snapshot.scores,
                Evaluate {
                    candidate,
                    exact: true,
                    semantic: preserved,
                    repeated,
                    ..Evaluate::default()
                },
            );
            let (returned, scores) = if preserved {
                (candidate.as_str(), snapshot.scores)
            } else {
                outcome.push_str(" Original retained because whole-document meaning preservation was not established.");
                (self.original, snapshot.baseline)
            };
            let result = self.evaluate(
                &scores,
                Evaluate {
                    candidate: returned,
                    exact: true,
                    semantic: preserved || returned == self.original,
                    repeated,
                    ..Evaluate::default()
                },
            );
            let final_report = verification_pair(result.clone(), returned, candidate, attempted);
            return Ok(self.complete(Completed {
                status: if success { "stopped" } else { status },
                code: "INCOMPLETE",
                outcome,
                text: returned,
                scores,
                evaluation: result,
                verification: final_report,
                certified: false,
            }));
        }
        self.state.lock().phase = "verifying the assembled document".into();
        self.state.log("Final document verification: all mandatory criteria, cross-unit context and bidirectional preservation", "cyan");

        let checked = self
            .verify_final(candidate, &candidate_hash, &snapshot.scores, &source, scope)
            .await;
        let combined = match checked {
            Ok(Verified::Scored(scores)) => scores,
            Ok(Verified::Rejected(problems)) => {
                let result = self.evaluate(
                    &snapshot.scores,
                    Evaluate {
                        candidate,
                        exact: true,
                        repeated,
                        final_verified: true,
                        bound_hash: Some(&candidate_hash),
                        extra_errors: &problems,
                        ..Evaluate::default()
                    },
                );
                return Ok(self.return_original(
                    "FAIL", format!("FAIL: assembled-document meaning preservation did not pass; original retained. {}",
                        problems.iter().take(3).cloned().collect::<Vec<_>>().join("; ")),
                    snapshot.baseline, candidate, result));
            }
            Err(error)
                if error.kind == "EvaluationError" || error.kind == "ContextBudgetExceeded" =>
            {
                let result = self.evaluate(
                    &snapshot.scores,
                    Evaluate {
                        candidate,
                        exact: true,
                        repeated,
                        bound_hash: Some(&candidate_hash),
                        extra_errors: std::slice::from_ref(&error.message),
                        ..Evaluate::default()
                    },
                );
                return Ok(self.return_original(
                    "INCOMPLETE", format!("INCOMPLETE: final verification could not establish acceptance; original retained. {}", error.message),
                    snapshot.baseline, candidate, result));
            }
            Err(error) => return Err(error),
        };
        let semantic = combined["faithful"] >= self.floors["faithful"];
        let result = self.evaluate(
            &combined,
            Evaluate {
                candidate,
                exact: true,
                semantic,
                repeated,
                final_verified: true,
                bound_hash: Some(&candidate_hash),
                ..Evaluate::default()
            },
        );
        if !semantic {
            return Ok(self.return_original("FAIL",
                "FAIL: final whole-document fidelity is below its mandatory floor; original retained.".into(),
                snapshot.baseline, candidate, result));
        }
        let success = result["passed"] == true;
        let outcome = if success {
            format!(
                "PASS: all {} mandatory floors and preservation checks passed final document verification.",
                self.floors.len()
            )
        } else {
            "FAIL: final document verification found mandatory criteria below their floors.".into()
        };
        let mut served = self.api.served_models();
        served.sort();
        self.state.lock().evaluation_metadata["served_models"] = json!(served);
        let finished = self.complete(Completed {
            status: if success { "done" } else { "stopped" },
            code: result["status"].as_str().unwrap_or("INCOMPLETE"),
            outcome,
            text: candidate,
            scores: combined,
            evaluation: result.clone(),
            verification: result.clone(),
            certified: success,
        });
        self.state.event("final_validation", result);
        Ok(finished)
    }

    async fn verify_final(
        &self,
        candidate: &str,
        candidate_hash: &str,
        local: &Scores,
        source: &Source,
        scope: &str,
    ) -> Result<Verified> {
        let audit = self
            .audit(self.original, candidate, "final_verification", "", scope)
            .await?;
        if !audit.accepted() {
            return Ok(Verified::Rejected(audit.problems()));
        }
        let context = json!({"scope": "document", "audience": self.config.audience});
        let allow = self.allow(source);
        let request = |stage, shuffle_seed| ScoreRequest {
            text: candidate,
            original: self.original,
            profile: &self.config.profile,
            allow: &allow,
            context: &context,
            stage,
            shuffle_seed,
        };
        let mut scored = self.score(request("final_verification", None)).await?;
        let mut rechecks: indexmap::IndexSet<_> = self
            .uncertain(candidate, &scored, scored.keys().cloned())
            .into_iter()
            .collect();
        rechecks.extend(
            scored
                .iter()
                .filter(|(id, score)| {
                    judged(self.parameter(id))
                        && **score < self.floors[id.as_str()]
                        && self.floors[id.as_str()] <= local[id.as_str()]
                })
                .map(|(id, _)| id.clone()),
        );
        let mut readings: IndexMap<_, _> = rechecks
            .iter()
            .map(|id| (id.clone(), vec![scored[id]]))
            .collect();
        let mut next = rechecks.into_iter().collect::<Vec<_>>();
        let mut seed = 101;
        while !next.is_empty() {
            let reading = self.score(request("final_recheck", Some(seed))).await?;
            seed += 1;
            next.retain(|id| {
                let values = readings.get_mut(id).unwrap();
                values.push(reading[id]);
                let (score, more) = super::super::recheck_merge(values, self.floors[id]);
                scored[id] = score;
                more
            });
        }
        if !readings.is_empty() {
            self.record_recheck("final_recheck", "document", candidate, &readings, &scored);
        }
        scored.insert(
            "faithful".into(),
            if candidate == self.original {
                1.0
            } else {
                minimum(&audit)?
            },
        );
        validate_scores(&scored, self.floors.keys().map(String::as_str))?;
        if text_hash(&self.state.lock().text) != candidate_hash {
            return Err(EngineError::evaluation(
                "Assembled text changed while final evidence was being collected",
            ));
        }
        let origin = self.api.evidence_origin();
        if origin == battery::NATIVE_SCORER_ORIGIN
            || (cfg!(feature = "parity-fixtures") && origin == crate::providers::FIXTURE_JEV_ORIGIN)
        {
            self.state.lock().evaluation_metadata["native_final_score_receipt"] = json!({
                "evidence_origin": origin,
                "source_hash": text_hash(self.original),
                "candidate_hash": candidate_hash,
                "policy_hash": self.policy,
                "audit_scope": scope,
                "allow": self.config.allow,
                "local_scores": local,
                "final_scores": scored,
                "final_recheck_readings": readings,
                "semantic_probabilities": audit.probabilities,
            });
        }
        let combined = self
            .floors
            .keys()
            .map(|id| (id.clone(), local[id].min(scored[id])))
            .collect();
        Ok(Verified::Scored(combined))
    }

    fn return_original(
        &self,
        code: &str,
        outcome: String,
        baseline: Scores,
        attempted: &str,
        details: Value,
    ) -> String {
        let result = self.evaluate(
            &baseline,
            Evaluate {
                candidate: self.original,
                exact: true,
                semantic: true,
                ..Evaluate::default()
            },
        );
        let verification = verification_pair(result.clone(), self.original, attempted, details);
        self.complete(Completed {
            status: "stopped",
            code,
            outcome,
            text: self.original,
            scores: baseline,
            evaluation: result,
            verification,
            certified: false,
        })
    }

    fn complete(&self, result: Completed<'_>) -> String {
        let mut snapshot = self.state.lock();
        snapshot.status = result.status.into();
        snapshot.phase = result.status.into();
        snapshot.outcome_code = result.code.into();
        snapshot.outcome = result.outcome;
        snapshot.success = result.certified;
        snapshot.text = result.text.into();
        snapshot.scores = result.scores;
        snapshot.evaluation = result.evaluation;
        snapshot.final_validation = result.verification;
        result.text.into()
    }
}

struct Completed<'a> {
    status: &'a str,
    code: &'a str,
    outcome: String,
    text: &'a str,
    scores: Scores,
    evaluation: Value,
    verification: Value,
    certified: bool,
}

enum Verified {
    Rejected(Vec<String>),
    Scored(Scores),
}
