//! Compare stable search records with fixtures captured from the Python engine at baf381a.
//! The cases mirror tests/runtime/test_{chains,endless,limits}.py with synthetic adapters.

use super::{
    Config, EngineApi, EngineError, Reply, RunState, ScoreRequest, ScoreResponse, StreamSink, run,
};
use crate::{
    json::dumps,
    preservation::{Audit, audit_request},
};
use async_trait::async_trait;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

const SOURCE: &str = "We leverage robust methods to study the sample.";
const WEAK: &str = "We leverage robust methods to study this sample.";
const STRONG: &str = "We use reliable methods to study the sample.";
const CHAIN_SOURCE: &str =
    "Moreover, we leverage robust methods to study the sample. The sample has 40 people.\n";
const RECOMBINE_SOURCE: &str =
    "Moreover, we leverage tools. Furthermore, we leverage data. The sample has 40 people.\n";
const FIRST_FIXED: &str =
    "We use tools. Furthermore, we leverage data. The sample has 40 people.\n";
const SECOND_FIXED: &str = "Moreover, we leverage tools. We use data. The sample has 40 people.\n";
const FLAT_COST: f64 = 0.125;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("deslop-search-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Duplicate,
    EqualScore,
    StopEndless,
    Reopen,
    Select,
    Escalate,
    Recombine,
    MultiUnit,
    MultiRecombine,
    MultiLostClause,
    Budget,
    Time,
    LostClause,
    Manifest,
}

impl Case {
    fn label(self) -> &'static str {
        match self {
            Self::Duplicate => "patience-duplicates",
            Self::EqualScore => "patience-equal-score",
            Self::StopEndless => "operator-stops-endless",
            Self::Reopen => "operator-stops-after-reopened-final",
            Self::Select => "code-selection",
            Self::Escalate => "escalation",
            Self::Recombine => "recombination",
            Self::MultiUnit => "multi-unit-code-selection",
            Self::MultiRecombine => "multi-unit-recombination",
            Self::MultiLostClause => "multi-unit-lost-clause",
            Self::Budget => "budget-blocks-verifier",
            Self::Time => "time-cut-keeps-completed",
            Self::LostClause => "lost-clause",
            Self::Manifest => "custom-manifest-academic",
        }
    }

    fn chains(self) -> bool {
        matches!(
            self,
            Self::Select
                | Self::Escalate
                | Self::Recombine
                | Self::MultiUnit
                | Self::LostClause
                | Self::MultiRecombine
                | Self::MultiLostClause
        )
    }

    fn source(self) -> String {
        match self {
            Self::Select | Self::Escalate | Self::LostClause => CHAIN_SOURCE.into(),
            Self::Recombine => RECOMBINE_SOURCE.into(),
            Self::MultiRecombine => {
                format!(
                    "{}\n{}",
                    RECOMBINE_SOURCE.replace("sample", "pilot sample"),
                    RECOMBINE_SOURCE
                        .replace("sample", "control sample")
                        .replace("40 people", "41 people")
                )
            }
            Self::MultiUnit | Self::MultiLostClause => {
                format!(
                    "{}\n{}",
                    CHAIN_SOURCE.replace("the sample", "the pilot sample"),
                    CHAIN_SOURCE
                        .replace("the sample", "the control sample")
                        .replace("40 people", "41 people")
                )
            }
            _ => SOURCE.into(),
        }
    }

    fn config(self) -> Config {
        let mut config = Config {
            k: 2,
            writers: vec!["writer".into()],
            budget: None,
            repair: false,
            contrast_share: 0.0,
            backoff: 0.0,
            max_rate_wait: 0.0,
            patience: 3,
            ..Config::default()
        };
        match self {
            Self::StopEndless | Self::Reopen => {
                config.endless = true;
                config.patience = 2;
            }
            Self::Select
            | Self::Escalate
            | Self::MultiUnit
            | Self::LostClause
            | Self::MultiLostClause => {
                config.k = 3;
                config.max_iters = Some(2);
                if self == Self::Escalate {
                    config.max_iters = Some(4);
                    config.patience = 9;
                    config.writers = vec!["team".into()];
                    config.escalate = Some("strong".into());
                } else {
                    if matches!(self, Self::MultiUnit | Self::MultiLostClause) {
                        config.unit_words = 20;
                    }
                    if matches!(self, Self::LostClause | Self::MultiLostClause) {
                        config.max_iters = Some(1);
                    }
                }
            }
            Self::Recombine | Self::MultiRecombine => {
                config.k = 4;
                config.max_iters = Some(3);
                config.seed_rounds = 1;
                config.writers = vec!["a".into(), "b".into()];
                if self == Self::MultiRecombine {
                    config.unit_words = 20;
                }
            }
            Self::Budget => config.budget = Some(FLAT_COST),
            Self::Time => {
                config.time_limit = Some(0.75);
                config.polish = 50;
            }
            Self::Manifest => {
                config.k = 1;
                config.max_iters = Some(1);
                config.profile = "academic".into();
                config.allow.insert("robust".into());
                config
                    .battery
                    .iter_mut()
                    .find(|parameter| parameter.id == "stock")
                    .unwrap()
                    .threshold = serde_json::Number::from_f64(0.93).unwrap();
            }
            Self::Duplicate | Self::EqualScore => {}
        }
        config
    }
}

struct ReferenceAdapters {
    case: Case,
    source: String,
    state: RunState,
    calls: AtomicUsize,
    audits: AtomicUsize,
    missing: AtomicUsize,
    deadline: Arc<AtomicBool>,
    contexts: Mutex<Vec<Value>>,
    prompts: Mutex<Vec<(String, String, f64)>>,
}

impl ReferenceAdapters {
    fn new(case: Case, source: &str, config: &Config, path: PathBuf) -> Self {
        let deadline = Arc::new(AtomicBool::new(false));
        let clock = deadline.clone();
        let state = RunState::with_clock(config.state_metadata(), Some(path), source, move || {
            if clock.load(Ordering::Relaxed) {
                101.0
            } else {
                100.0
            }
        });
        Self {
            case,
            source: source.into(),
            state,
            calls: AtomicUsize::new(0),
            audits: AtomicUsize::new(0),
            missing: AtomicUsize::new(0),
            deadline,
            contexts: Mutex::new(Vec::new()),
            prompts: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl EngineApi for ReferenceAdapters {
    fn supports_chains(&self) -> bool {
        self.case.chains()
    }

    fn supports_diagnosis(&self) -> bool {
        self.case.chains()
    }

    fn supports_scoped_audit(&self) -> bool {
        false
    }

    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
        if self.case == Case::Manifest {
            self.contexts.lock().unwrap().push(json!([
                request.profile,
                request.allow,
                request.stage
            ]));
        }
        let bad = request.text.contains("leverage")
            || self.case.chains() && request.text.contains("robust");
        let scores = crate::battery::installed()
            .iter()
            .filter(|parameter| matches!(parameter.kind.as_str(), "jev" | "score" | "hybrid"))
            .map(|parameter| {
                let value = if self.case == Case::Manifest && parameter.id == "stock" {
                    0.9
                } else if !matches!(self.case, Case::Manifest | Case::Budget)
                    && bad
                    && (!self.case.chains() || parameter.id == "stock")
                {
                    0.2
                } else {
                    0.99
                };
                (parameter.id.clone(), value)
            })
            .collect();
        Ok(ScoreResponse {
            scores,
            cost: if self.case == Case::Budget {
                FLAT_COST
            } else {
                0.0
            },
            records: None,
        })
    }

    async fn audit(
        &self,
        original: &str,
        rewrite: &str,
        scope: &str,
    ) -> Result<(Audit, f64), EngineError> {
        let visit = self.audits.fetch_add(1, Ordering::Relaxed);
        let (_, questions) = audit_request(original, rewrite, scope).unwrap();
        let probabilities = questions
            .keys()
            .map(|key| {
                let value = match self.case {
                    Case::Reopen if visit == 0 => 0.99,
                    Case::Reopen => 0.4,
                    Case::LostClause | Case::MultiLostClause
                        if key == "preserved_1" && !rewrite.contains("sample has ") =>
                    {
                        0.1
                    }
                    _ => 0.95,
                };
                (key.clone(), json!(value))
            })
            .collect();
        Ok((
            Audit {
                probabilities,
                expected: questions.keys().cloned().collect(),
            },
            0.0,
        ))
    }

    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        temperature: f64,
        _: StreamSink,
    ) -> Result<Reply, EngineError> {
        self.prompts
            .lock()
            .unwrap()
            .push((model.into(), prompt.into(), temperature));
        let call = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        if self.case == Case::StopEndless && call >= 7 || self.case == Case::Reopen && call >= 8 {
            self.state.request_stop();
        }
        if self.case == Case::Time && call > 1 {
            self.deadline.store(true, Ordering::Relaxed);
            std::future::pending::<()>().await;
        }
        let rewritten;
        let text = match self.case {
            Case::MultiRecombine | Case::MultiLostClause => {
                let local = prompt
                    .split_once("THE SENTENCE TO REWRITE:\n")
                    .and_then(|(_, rest)| rest.split_once("\n\nWHAT IS WRONG WITH IT:"))
                    .map(|(text, _)| text);
                let full = || {
                    prompt
                        .split_once("CURRENT TEXT:\n")
                        .unwrap()
                        .1
                        .split_once("\nCURRENT LENGTH:")
                        .unwrap()
                        .0
                };
                if self.case == Case::MultiLostClause {
                    let number = if local.unwrap_or_else(full).contains("41 people") {
                        41
                    } else {
                        40
                    };
                    rewritten = format!("We use reliable methods to study {number} people.\n");
                    &rewritten
                } else if let Some(local) = local {
                    local
                } else {
                    rewritten = if model == "a" {
                        full().replace("Moreover, we leverage tools.", "We use tools.")
                    } else {
                        full().replace("Furthermore, we leverage data.", "We use data.")
                    };
                    &rewritten
                }
            }
            Case::EqualScore => WEAK,
            Case::Reopen | Case::Budget | Case::Time => STRONG,
            Case::Escalate if model == "strong" => STRONG,
            Case::Recombine if model == "a" => FIRST_FIXED,
            Case::Recombine => SECOND_FIXED,
            Case::LostClause => "We use reliable methods to study 40 people.\n",
            _ => &self.source,
        };
        Ok(Reply {
            text: text.into(),
            change: "Simplified wording.".into(),
            cost: 0.0,
            timing: None,
        })
    }

    async fn diagnose(
        &self,
        request: ScoreRequest<'_>,
        failing: &[String],
    ) -> Result<Option<(Vec<Value>, f64)>, EngineError> {
        let first = format!("{}.", request.text.split(". ").next().unwrap_or_default());
        let findings = if failing.iter().any(|key| key == "stock") && first.contains("leverage") {
            vec![json!({
                "parameter_id": "stock", "start": 0, "end": first.chars().count(),
                "text": first, "reason": "stock words", "violation_probability": 0.9
            })]
        } else {
            Vec::new()
        };
        Ok(Some((findings, 0.0)))
    }

    async fn chain(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<(Map<String, Value>, f64), EngineError> {
        let answers = questions.iter().map(|(key, question)| {
            let answer = if question["type"] == "choice" {
                assert_eq!(key, "plainest");
                let variants = state["variants"].as_object().unwrap();
                let scores: Map<_, _> = variants.keys().map(|name| {
                    let probability = if name == "all_padding_removed" { 0.9 }
                        else { 0.1 / variants.len().saturating_sub(1).max(1) as f64 };
                    (name.clone(), json!(probability))
                }).collect();
                let choice = variants.keys().find(|name| name.as_str() == "all_padding_removed").unwrap_or(variants.keys().next().unwrap());
                json!({"type": "choice", "choice": choice, "confidence": 0.9, "probabilities": scores})
            } else {
                let probability = if key.starts_with("keeps__") {
                    if key == "keeps__deleted" || matches!(self.case, Case::Escalate | Case::Recombine | Case::MultiRecombine) { 0.1 } else { 0.9 }
                } else if let Some((name, _)) = key.split_once("__")
                    && matches!(self.case, Case::Recombine | Case::MultiRecombine) && state.get("sentences").is_some()
                {
                    if state["sentences"][name].as_str().unwrap_or_default().contains("leverage") { 0.9 } else { 0.1 }
                } else {
                    match key.as_str() {
                        "defect_remains" => 0.05,
                        "claims_kept" => 0.95,
                        "any_missing" if self.case == Case::MultiLostClause => 0.9,
                        "any_missing" if self.case == Case::LostClause && self.missing.fetch_add(1, Ordering::Relaxed) == 0 => 0.9,
                        _ => 0.1,
                    }
                };
                json!({"type": "noul", "noul": probability})
            };
            (key.clone(), answer)
        }).collect();
        Ok((answers, 0.0))
    }
}

fn projection(result: &str, state: &RunState, path: &Path, adapters: &ReferenceAdapters) -> Value {
    let events = fs::read_to_string(path.join("events.jsonl")).unwrap();
    let events: Vec<Value> = events
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut tries: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "try")
        .collect();
    tries.sort_by_key(|event| (event["iteration"].as_u64(), event["k"].as_u64()));
    let tries: Vec<_> = tries
        .iter()
        .map(|event| {
            [
                "iteration",
                "k",
                "unit",
                "model",
                "focus",
                "outcome",
                "lost_clauses",
            ]
            .into_iter()
            .map(|key| event[key].clone())
            .collect::<Vec<_>>()
        })
        .collect();
    let mut judge_counts: BTreeMap<_, usize> = BTreeMap::new();
    for event in events.iter().filter(|event| event["kind"] == "jev_call") {
        let op = event["op"].as_str().unwrap();
        let stage = event["stage"].as_str().unwrap();
        *judge_counts.entry(format!("{op}/{stage}")).or_default() += 1;
    }
    let snapshot = state.snapshot();
    let mut output = json!({
        "text": result,
        "outcome": snapshot.outcome,
        "status": snapshot.status,
        "code": snapshot.outcome_code,
        "success": snapshot.success,
        "rounds": snapshot.iteration,
        "call_counts": [snapshot.calls_gen, snapshot.calls_jev],
        "funnel": snapshot.funnel,
        "tries": tries,
        "jevs": judge_counts,
        "verification": [snapshot.evaluation["repeatability_checked"], snapshot.evaluation["final_verifier_checked"]],
    });
    let contexts = adapters.contexts.lock().unwrap();
    if !contexts.is_empty() {
        output["contexts"] = json!(*contexts);
    }
    let prompts = adapters.prompts.lock().unwrap();
    let mut prompts = prompts
        .iter()
        .map(|(model, prompt, temperature)| (model, crate::battery::text_hash(prompt), temperature))
        .collect::<Vec<_>>();
    // Across independently judged units, requests may complete concurrently.
    // Compare the complete set of model/body/temperature records in those cases.
    if matches!(
        adapters.case,
        Case::MultiUnit | Case::MultiRecombine | Case::MultiLostClause
    ) {
        prompts.sort_by(|(a, hash_a, temp_a), (b, hash_b, temp_b)| {
            a.cmp(b)
                .then_with(|| hash_a.cmp(hash_b))
                .then_with(|| temp_a.total_cmp(temp_b))
        });
    }
    output["prompts"] = json!(prompts);
    output
}

#[tokio::test]
async fn search_matches_python_across_rounds_chains_and_limits() {
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/python-search.json")).unwrap();
    let mut differences = Vec::new();
    for case in [
        Case::Duplicate,
        Case::EqualScore,
        Case::StopEndless,
        Case::Reopen,
        Case::Select,
        Case::Escalate,
        Case::Recombine,
        Case::MultiUnit,
        Case::MultiRecombine,
        Case::MultiLostClause,
        Case::Budget,
        Case::Time,
        Case::LostClause,
        Case::Manifest,
    ] {
        let path = Scratch::new();
        let source = case.source();
        let config = case.config();
        let adapters = ReferenceAdapters::new(case, &source, &config, path.0.clone());
        let state = &adapters.state;
        let result = tokio::time::timeout(
            Duration::from_secs(6),
            run(&config, state, &adapters, &source),
        )
        .await
        .expect(case.label())
        .expect(case.label());
        let actual = projection(&result, state, &path.0, &adapters);
        let previous = &expected[case.label()];
        for (key, value) in actual.as_object().unwrap() {
            if previous[key] != *value {
                differences.push(format!(
                    "{} / {key}\n  Python {}\n  Rust   {}",
                    case.label(),
                    dumps(&previous[key], None, false),
                    dumps(value, None, false)
                ));
            }
        }
        for key in previous.as_object().unwrap().keys() {
            if actual.get(key).is_none() {
                differences.push(format!("{} / missing {key}", case.label()));
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[tokio::test]
async fn report_write_failure_has_the_legacy_errno_subclass_and_path() {
    let scratch = Scratch::new();
    let config = Case::Budget.config();
    let report = scratch.0.join("report.md");
    fs::create_dir(&report).unwrap();
    let adapters = ReferenceAdapters::new(Case::Budget, SOURCE, &config, scratch.0.clone());
    let failure = run(&config, &adapters.state, &adapters, SOURCE)
        .await
        .unwrap_err();
    assert_eq!(failure.kind, "IsADirectoryError");
    assert_eq!(
        failure.message,
        format!(
            "[Errno 21] Is a directory: {}",
            crate::cli::repr(report.to_str().unwrap())
        )
    );
    assert_eq!(
        fs::read(scratch.0.join("best.txt")).unwrap(),
        SOURCE.as_bytes()
    );
    assert!(!scratch.0.join("evaluation.json").exists());
}

#[tokio::test]
async fn unavailable_event_file_has_the_legacy_error_before_a_provider_call() {
    let scratch = Scratch::new();
    let config = Case::Budget.config();
    let events = scratch.0.join("events.jsonl");
    fs::create_dir(&events).unwrap();
    let adapters = ReferenceAdapters::new(Case::Budget, SOURCE, &config, scratch.0.clone());
    let failure = run(&config, &adapters.state, &adapters, SOURCE)
        .await
        .unwrap_err();
    assert_eq!(failure.kind, "IsADirectoryError");
    assert_eq!(
        failure.message,
        format!(
            "[Errno 21] Is a directory: {}",
            crate::cli::repr(events.to_str().unwrap())
        )
    );
    assert_eq!(adapters.state.snapshot().calls_jev, 0);
    assert!(adapters.prompts.lock().unwrap().is_empty());
}
