use super::*;
use crate::preservation::{Audit, audit_request};
use std::{fs, io, sync::Mutex};

const SOURCE: &str = "It is important to note that the valve keeps the tank cool.";
const REWRITE: &str = "The valve keeps the tank cool.";
const CODE_SOURCE: &str = "The logger records [the `fixed` field](/path) here today.";
const CODE_REWRITE: &str = "The logger records [the `broken` field](/path) here.";
const CROSS_UNIT_SOURCE: &str = "The log includes a literal ` marker. It closes on a Friday.";
const CROSS_UNIT_REWRITE: &str = "It closes on a Friday `.";

#[derive(Clone, Copy)]
enum Scenario {
    AcceptSource,
    AcceptEdit,
    Repair,
    BrokenNumbers,
    BrokenProtectedLink,
    NewCodeAcrossUnits,
    ChangedMeaning,
    UncertainMeaning,
    FailedDocument,
    ContradictsUnit,
    MixedFinalRechecks,
    WrongScoreBinding,
    Unpriced,
    UnavailableWriter,
    LowercaseStart,
}

struct Fixture {
    scenario: Scenario,
    calls: Mutex<Vec<String>>,
}

impl Fixture {
    fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn called(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, message: String) {
        self.calls.lock().unwrap().push(message);
    }
}

#[async_trait]
impl EngineApi for Fixture {
    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
        self.record(format!("score:{}:{}", request.stage, request.text));
        let mut scores: Scores = battery::installed()
            .iter()
            .filter(|param| matches!(param.kind.as_str(), "jev" | "score" | "hybrid"))
            .map(|param| (param.id.clone(), 0.999))
            .collect();
        if !matches!(self.scenario, Scenario::AcceptSource) && request.text == SOURCE
            || matches!(self.scenario, Scenario::BrokenProtectedLink) && request.text == CODE_SOURCE
            || matches!(self.scenario, Scenario::NewCodeAcrossUnits)
                && request.text == "It closes on a Friday."
            || matches!(self.scenario, Scenario::ContradictsUnit)
                && matches!(request.stage, "final_verification" | "final_recheck")
        {
            scores.insert("voice".into(), 0.2);
        }
        let mixed_final = matches!(self.scenario, Scenario::MixedFinalRechecks)
            && matches!(request.stage, "final_verification" | "final_recheck");
        let mut plain_confidence = 0.99;
        if mixed_final {
            let (voice, plain, pep) = match (request.stage, request.shuffle_seed) {
                ("final_verification", None) => {
                    plain_confidence = 0.1;
                    (0.1, 1.0, 0.999)
                }
                ("final_recheck", Some(101)) => (0.2, 0.0, 0.1),
                ("final_recheck", Some(102)) => (0.01, 0.9, 0.1),
                _ => panic!("unexpected final style recheck: {:?}", request.shuffle_seed),
            };
            for (id, score) in [("voice", voice), ("plain", plain), ("pep", pep)] {
                scores.insert(id.into(), score);
            }
        }
        let wrong_binding = matches!(self.scenario, Scenario::WrongScoreBinding);
        let records = (wrong_binding || mixed_final).then(|| {
            let candidate_hash = if wrong_binding {
                "other candidate".into()
            } else {
                battery::text_hash(request.text)
            };
            scores
                .iter()
                .map(|(id, score)| {
                    (
                        id.clone(),
                        json!({
                            "parameter": id, "score": score, "candidate_hash": candidate_hash,
                            "original_hash": battery::text_hash(request.original),
                            "confidence": if id == "plain" { plain_confidence } else { 0.99 },
                        }),
                    )
                })
                .collect()
        });
        Ok(ScoreResponse {
            scores,
            cost: 0.001,
            records,
        })
    }

    async fn audit(
        &self,
        original: &str,
        rewrite: &str,
        scope: &str,
    ) -> Result<(Audit, f64), EngineError> {
        self.record(format!("audit:{scope}:{rewrite}"));
        let (_, questions) = audit_request(original, rewrite, scope).unwrap();
        let mut probabilities: Map<_, _> = questions
            .keys()
            .map(|id| (id.clone(), json!(0.95)))
            .collect();
        let is_first = self
            .called()
            .iter()
            .filter(|item| item.starts_with("audit:"))
            .count()
            == 1;
        let low = match self.scenario {
            Scenario::ChangedMeaning => Some(0.1),
            Scenario::UncertainMeaning if is_first => Some(0.54),
            Scenario::FailedDocument if !is_first => Some(0.1),
            _ => None,
        };
        if let Some(low) = low {
            let keys: Vec<_> = probabilities.keys().cloned().collect();
            let key = keys.iter().find(|id| !id.contains('_')).unwrap_or(&keys[0]);
            probabilities.insert(key.clone(), json!(low));
        }
        for (key, value) in &mut probabilities {
            if key.starts_with("content_free_") || key.starts_with("deletable_") {
                *value = json!(0.03);
            }
        }
        Ok((
            Audit {
                probabilities,
                expected: questions.keys().cloned().collect(),
            },
            0.001,
        ))
    }

    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        _temperature: f64,
        sink: StreamSink,
    ) -> Result<Reply, EngineError> {
        let repair = prompt.contains("YOUR LAST ATTEMPT:");
        self.record(format!(
            "write:{model}:{}",
            if repair { "repair" } else { "first" }
        ));
        if matches!(self.scenario, Scenario::UnavailableWriter) {
            let mut error = EngineError::new("RateLimitError", "fixture writer unavailable");
            error.status = Some(429);
            return Err(error);
        }
        let rewritten = match self.scenario {
            Scenario::BrokenNumbers => "The valve keeps 6 tanks cool.",
            Scenario::BrokenProtectedLink => CODE_REWRITE,
            Scenario::NewCodeAcrossUnits => CROSS_UNIT_REWRITE,
            Scenario::Repair if !repair => "The valve keeps 6 tanks cool.",
            Scenario::LowercaseStart => "the valve keeps the tank cool.",
            _ => REWRITE,
        };
        sink(rewritten);
        Ok(Reply {
            text: rewritten.into(),
            change: "Removed filler.".into(),
            cost: if matches!(self.scenario, Scenario::Unpriced) {
                f64::NAN
            } else {
                0.001
            },
            timing: None,
        })
    }

    fn evidence_origin(&self) -> &str {
        if matches!(self.scenario, Scenario::MixedFinalRechecks) {
            crate::providers::FIXTURE_JEV_ORIGIN
        } else {
            "injected"
        }
    }
}

fn setup(source: &str) -> (Config, RunState) {
    let config = Config {
        writers: vec!["fixture:solo".into()],
        k: 1,
        patience: 1,
        max_iters: Some(3),
        budget: None,
        contrast_share: 0.0,
        backoff: 0.0,
        ..Config::default()
    };
    let state = RunState::with_clock(config.state_metadata(), None, source, || 100.0);
    (config, state)
}

#[test]
fn seeded_temperature_and_parent_sequences_remain_stable() {
    let mut rng = Mt19937::new(7);
    let mut parents = [0, 1, 0, 2, 0, 1, 3, 0, 2, 4];
    rng.shuffle(&mut parents);
    assert_eq!(parents, [2, 2, 1, 0, 0, 0, 4, 3, 0, 1]);
    let readings = [
        0.4729112189429307,
        0.2644094542506985,
        0.2257841701067515,
        0.32545164541122784,
    ];
    assert_eq!(readings, readings.map(|_| rng.uniform(0.2, 0.5)));
}

#[tokio::test]
async fn acceptable_source_is_retained_and_needs_fresh_document_evidence() {
    let (config, state) = setup(SOURCE);
    let fixture = Fixture::new(Scenario::AcceptSource);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        SOURCE
    );
    let final_state = state.snapshot();
    assert_eq!(final_state.outcome_code, "PASS");
    assert!(final_state.success);
    assert_eq!(final_state.iteration, 0);
    assert_eq!(
        fixture.called(),
        [
            format!("score:search:{SOURCE}"),
            format!("audit:full:{SOURCE}"),
            format!("score:final_verification:{SOURCE}"),
        ]
    );
}

#[tokio::test]
async fn accepted_edit_records_each_gate_and_persists_result() -> io::Result<()> {
    let path = &crate::test_support::Scratch::new("engine").0;
    let (mut config, _) = setup(SOURCE);
    config
        .writer_reasoning_effort
        .insert("fixture:solo".into(), ReasoningEffort::High);
    let state = RunState::with_clock(config.state_metadata(), Some(path.clone()), SOURCE, || {
        100.0
    });
    let fixture = Fixture::new(Scenario::AcceptEdit);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        REWRITE
    );
    assert_eq!(fs::read(path.join("best.txt"))?, REWRITE.as_bytes());
    let log = fs::read_to_string(path.join("events.jsonl"))?;
    let events: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events[0]["kind"], "run_start");
    assert_eq!(
        events[0]["writer_reasoning_effort"],
        json!({"fixture:solo": "high"})
    );
    let kinds: Vec<_> = events
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .filter(|kind| *kind != "log")
        .collect();
    assert_eq!(
        kinds,
        [
            "run_start",
            "jev_call",
            "round",
            "jev_call",
            "semantic_audit",
            "jev_call",
            "candidate",
            "try",
            "round",
            "jev_call",
            "semantic_audit",
            "jev_call",
            "final_validation",
            "run_end"
        ]
    );
    let validation = events
        .iter()
        .find(|event| event["kind"] == "final_validation")
        .unwrap();
    assert_eq!(validation["candidate_hash"], battery::text_hash(REWRITE));
    assert_eq!(validation["passed"], true);
    assert_eq!(
        fixture.called(),
        [
            format!("score:search:{SOURCE}"),
            "write:fixture:solo:first".into(),
            format!("audit:full:{REWRITE}"),
            format!("score:search:{REWRITE}"),
            format!("audit:full:{REWRITE}"),
            format!("score:final_verification:{REWRITE}"),
        ]
    );
    assert!(fs::read_to_string(path.join("report.md"))?.contains("The valve keeps the tank cool."));
    assert!(path.join("history.json").is_file() && path.join("evaluation.json").is_file());
    Ok(())
}

#[tokio::test]
async fn deleting_an_opener_keeps_the_next_word_capitalized() {
    let (config, state) = setup(SOURCE);
    let fixture = Fixture::new(Scenario::LowercaseStart);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        REWRITE
    );
    assert!(fixture.called().contains(&format!("audit:full:{REWRITE}")));
}

#[tokio::test]
async fn editing_checks_protected_links_before_semantic_review() {
    for profile in ["general", "academic"] {
        let (mut config, state) = setup(CODE_SOURCE);
        config.profile = profile.into();
        let fixture = Fixture::new(Scenario::BrokenProtectedLink);
        assert_eq!(
            run(&config, &state, &fixture, CODE_SOURCE).await.unwrap(),
            CODE_SOURCE
        );
        assert!(state.snapshot().funnel["gates"] > 0);
        assert!(
            !fixture
                .called()
                .iter()
                .any(|call| call.starts_with("audit:") && call.ends_with(CODE_REWRITE))
        );
    }
}

#[tokio::test]
async fn assembled_document_catches_code_created_across_unit_boundaries() {
    for profile in ["general", "academic"] {
        let (mut config, state) = setup(CROSS_UNIT_SOURCE);
        config.unit_words = 7;
        config.profile = profile.into();
        let fixture = Fixture::new(Scenario::NewCodeAcrossUnits);
        assert_eq!(
            run(&config, &state, &fixture, CROSS_UNIT_SOURCE)
                .await
                .unwrap(),
            CROSS_UNIT_SOURCE
        );
        assert!(
            fixture
                .called()
                .iter()
                .any(|call| call.starts_with("audit:") && call.ends_with(CROSS_UNIT_REWRITE))
        );
        let outcome = state.snapshot().outcome;
        assert!(
            outcome.contains("Final preservation check failed"),
            "{outcome}"
        );
        assert!(outcome.contains("(code)"), "{outcome}");
    }
}

#[tokio::test]
async fn content_gates_try_one_repair_and_deny_a_broken_result() {
    for (scenario, wanted, status) in [
        (Scenario::Repair, REWRITE, "PASS"),
        (Scenario::BrokenNumbers, SOURCE, "INCOMPLETE"),
    ] {
        let (config, state) = setup(SOURCE);
        let fixture = Fixture::new(scenario);
        assert_eq!(
            run(&config, &state, &fixture, SOURCE).await.unwrap(),
            wanted
        );
        assert_eq!(state.snapshot().outcome_code, status);
        let calls = fixture.called();
        assert_eq!(
            &calls[1..3],
            ["write:fixture:solo:first", "write:fixture:solo:repair"]
        );
        if wanted == SOURCE {
            assert_eq!(calls.len(), 3);
            assert_eq!(state.snapshot().funnel["content_passed"], 0);
        }
    }
}

#[test]
fn incomplete_audit_recheck_leaves_even_settled_answers_untouched() {
    let probabilities = Map::from_iter([
        ("first".into(), json!(0.54)),
        ("second".into(), json!(0.54)),
    ]);
    let mut audit = Audit {
        expected: probabilities.keys().cloned().collect(),
        probabilities: probabilities.clone(),
    };
    let rechecks = AuditRechecks::start(&audit)
        .unwrap()
        .with_reply(|id| Ok(if id == "first" { 0.51 } else { 0.99 }))
        .unwrap();

    assert!(rechecks.finish(&mut audit).is_none());
    assert_eq!(audit.probabilities, probabilities);
}

#[tokio::test]
async fn semantic_rejection_protects_original_and_uncertainty_uses_three_readings() {
    let (config, state) = setup(SOURCE);
    let rejected = Fixture::new(Scenario::ChangedMeaning);
    assert_eq!(
        run(&config, &state, &rejected, SOURCE).await.unwrap(),
        SOURCE
    );
    assert_eq!(state.snapshot().outcome_code, "INCOMPLETE");
    assert_eq!(rejected.called().len(), 3);
    assert_eq!(state.snapshot().funnel["semantic"], 1);

    let (config, state) = setup(SOURCE);
    let uncertain = Fixture::new(Scenario::UncertainMeaning);
    assert_eq!(
        run(&config, &state, &uncertain, SOURCE).await.unwrap(),
        REWRITE
    );
    assert_eq!(state.snapshot().outcome_code, "PASS");
    assert_eq!(
        uncertain
            .called()
            .iter()
            .filter(|call| call.starts_with("audit:"))
            .count(),
        4
    );
}

#[tokio::test]
async fn failed_global_verification_cannot_inherit_unit_acceptance() {
    let (config, state) = setup(SOURCE);
    let fixture = Fixture::new(Scenario::FailedDocument);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        SOURCE
    );
    assert_eq!(state.snapshot().outcome_code, "FAIL");
    assert!(state.snapshot().outcome.contains("meaning preservation"));
    assert_eq!(fixture.called().len(), 5);

    let (config, state) = setup(SOURCE);
    let fixture = Fixture::new(Scenario::ContradictsUnit);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        REWRITE
    );
    assert_eq!(state.snapshot().outcome_code, "FAIL");
    assert_eq!(
        fixture.called().last().unwrap(),
        &format!("score:final_recheck:{REWRITE}")
    );
}

#[tokio::test]
async fn final_style_rechecks_record_only_the_rounds_each_score_needs() {
    let (config, state) = setup(SOURCE);
    let fixture = Fixture::new(Scenario::MixedFinalRechecks);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        REWRITE
    );
    let final_state = state.snapshot();
    assert_eq!(final_state.outcome_code, "FAIL");
    assert_eq!(final_state.scores["voice"], 0.1);
    assert_eq!(final_state.scores["plain"], 0.9);
    assert_eq!(final_state.scores["pep"], 0.999);
    #[cfg(feature = "parity-fixtures")]
    {
        let receipt = &final_state.evaluation_metadata["native_final_score_receipt"];
        assert_eq!(
            receipt["evidence_origin"],
            crate::providers::FIXTURE_JEV_ORIGIN
        );
        assert_eq!(receipt["local_scores"]["voice"], 0.999);
        let readings = &receipt["final_recheck_readings"];
        assert_eq!(
            readings.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["plain", "voice"]
        );
        assert_eq!(
            *readings,
            json!({"plain": [1.0, 0.0, 0.9], "voice": [0.1, 0.2]})
        );
    }
}

#[tokio::test]
async fn invalid_bound_evidence_or_missing_cost_fails_closed() {
    for (scenario, kind) in [
        (Scenario::WrongScoreBinding, "EvaluationError"),
        (Scenario::Unpriced, "CostUnavailable"),
    ] {
        let (config, state) = setup(SOURCE);
        let fixture = Fixture::new(scenario);
        assert_eq!(
            run(&config, &state, &fixture, SOURCE)
                .await
                .unwrap_err()
                .kind,
            kind
        );
        let snapshot = state.snapshot();
        assert_eq!(snapshot.status, "error");
        assert_eq!(snapshot.text, SOURCE);
        assert_eq!(snapshot.outcome_code, "INCOMPLETE");
        assert!(!snapshot.success);
    }
}

#[tokio::test]
async fn fully_protected_input_never_calls_an_adapter() {
    use std::sync::atomic::{AtomicU32, Ordering};

    let text = "# Results\n\n```text\nRelease 24\n```\n";
    let (config, _) = setup(text);
    let scratch = crate::test_support::Scratch::new("protected-run");
    let clock = AtomicU32::new(100);
    let state = RunState::with_clock(
        config.state_metadata(),
        Some(scratch.0.clone()),
        text,
        move || f64::from(clock.fetch_add(1, Ordering::Relaxed)),
    );
    state.request_stop();
    state.log("Stop requested during startup", "yellow");
    state.event("diagnostic_error", json!({"why": "startup diagnostic"}));
    assert!(!scratch.0.join("events.jsonl").exists());
    let fixture = Fixture::new(Scenario::AcceptSource);
    assert_eq!(run(&config, &state, &fixture, text).await.unwrap(), text);
    assert!(fixture.called().is_empty());
    assert_eq!(state.snapshot().outcome_code, "NO_EDITABLE_CONTENT");
    assert!(!state.snapshot().success);
    let events = crate::observe::load(&scratch.0).unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0]["kind"], "run_start");
    assert_eq!(
        events[0]["schema_version"],
        crate::json::RUN_EVENT_SCHEMA_VERSION
    );
    assert!(events[0]["ts"].as_f64().unwrap() > 103.0);
    assert_eq!(events[1]["kind"], "log");
    assert_eq!(events[1]["msg"], "Stop requested during startup");
    assert_eq!(events[1]["ts"].as_f64(), Some(102.0));
    assert_eq!(events[1]["t"].as_f64(), Some(2.0));
    assert_eq!(events[2]["kind"], "diagnostic_error");
    assert_eq!(events[2]["ts"].as_f64(), Some(103.0));
    assert_eq!(events[3]["kind"], "run_end");
    assert_eq!(events[3]["outcome_code"], "NO_EDITABLE_CONTENT");
}

#[tokio::test]
async fn terminal_writer_outage_is_recorded_without_a_completed_round() {
    let (mut config, _) = setup(SOURCE);
    config.dead_rounds = 2;
    let scratch = crate::test_support::Scratch::new("writer-outage");
    let state = RunState::with_clock(
        config.state_metadata(),
        Some(scratch.0.clone()),
        SOURCE,
        || 100.0,
    );
    let fixture = Fixture::new(Scenario::UnavailableWriter);
    assert_eq!(
        run(&config, &state, &fixture, SOURCE).await.unwrap(),
        SOURCE
    );
    let events = crate::observe::load(&scratch.0).unwrap();
    let failures: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "writers_unreachable")
        .collect();
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0]["iteration"], 1);
    assert_eq!(failures[0]["terminal"], false);
    assert_eq!(failures[1]["iteration"], 2);
    assert_eq!(failures[1]["terminal"], true);
    assert!(
        !events
            .iter()
            .any(|event| event["kind"] == "round" && event["iteration"] == 2)
    );
    let summary = crate::observe::summarize(&events, true);
    assert_eq!(summary["verdict"], "invalid");
    assert_eq!(summary["rounds"], 2);
    assert_eq!(summary["round_table"][2]["iteration"], 2);
}

struct PausedCandidate {
    fixture: Fixture,
    audit_started: tokio::sync::Notify,
}

#[async_trait]
impl EngineApi for PausedCandidate {
    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
        self.fixture.score(request).await
    }

    async fn audit(&self, _: &str, _: &str, _: &str) -> Result<(Audit, f64), EngineError> {
        self.audit_started.notify_one();
        std::future::pending().await
    }

    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        temperature: f64,
        sink: StreamSink,
    ) -> Result<Reply, EngineError> {
        self.fixture.rewrite(model, prompt, temperature, sink).await
    }
}

#[tokio::test]
async fn abort_cancels_active_audit_and_retains_source() -> io::Result<()> {
    let path = &crate::test_support::Scratch::new("engine-abort").0;
    let (config, _) = setup(SOURCE);
    let state = RunState::new(config.state_metadata(), Some(path.clone()), SOURCE);
    let adapter = PausedCandidate {
        fixture: Fixture::new(Scenario::AcceptEdit),
        audit_started: tokio::sync::Notify::new(),
    };
    let editing = async {
        let (result, ()) = tokio::join!(run(&config, &state, &adapter, SOURCE), async {
            adapter.audit_started.notified().await;
            state.request_abort();
        });
        result
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), editing)
        .await
        .expect("active audit should be cancelled promptly")
        .unwrap();
    assert_eq!(result, SOURCE);
    assert_eq!(
        state.snapshot().outcome,
        "Stopped by you (in-flight tries dropped)."
    );
    let events: Vec<Value> = fs::read_to_string(path.join("events.jsonl"))?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(events.iter().any(|event| event["kind"] == "jev_call"
        && event["op"] == "audit"
        && event["failed"]["error"] == "CancelledError"));
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "try" && event["outcome"] == "cancelled")
    );
    Ok(())
}
