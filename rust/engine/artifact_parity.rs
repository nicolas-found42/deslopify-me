//! Compare persisted run bytes with fixed reference artifacts.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use async_compression::tokio::bufread::GzipDecoder;
use async_trait::async_trait;
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;

use super::{
    Config, EngineApi, EngineError, Reply, RunState, ScoreRequest, ScoreResponse, StreamSink,
    Timing, run,
};
use crate::{
    battery::{
        self,
        evaluation::{AnswerOptions, answer_record},
    },
    json::dumps,
    observe,
    preservation::{Audit, audit_request},
};

const CLEAN: &str = "The team measured 24 samples at 4 °C.\n";
const NEEDS_EDIT: &str = "The team measured 24 samples at 4 °C in total.\n";
const MODEL: &str = "fixture/editor";
const START: f64 = 1_770_000_000.25;
const JUDGE_COST: f64 = 0.015625;
const WRITER_COST: f64 = 0.03125;

#[derive(Default)]
struct Adapters {
    ticks: Arc<AtomicU64>,
    calls: Mutex<Vec<Value>>,
}

impl Adapters {
    fn record(&self, call: Value, ticks: u64) -> usize {
        let mut calls = self.calls.lock().unwrap();
        calls.push(call);
        self.ticks.fetch_add(ticks, Ordering::Relaxed);
        calls.len()
    }

    fn save(&self, path: &Path) {
        let mut lines = String::new();
        for call in self.calls.lock().unwrap().iter() {
            lines.push_str(&dumps(call, None, false));
            lines.push('\n');
        }
        fs::write(path.join("adapter-calls.jsonl"), lines).unwrap();
    }
}

#[async_trait]
impl EngineApi for Adapters {
    fn supports_scoped_audit(&self) -> bool {
        false
    }

    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
        let ordinal = self.record(
            json!({
                "op": "score", "text": request.text, "original": request.original,
                "profile": request.profile, "allow": request.allow, "context": request.context,
                "stage": request.stage, "shuffle_seed": request.shuffle_seed,
            }),
            1,
        );
        let request_id = format!("fixture-{ordinal}");
        let mut records = Map::new();
        for p in battery::bundled().iter().filter(|p| p.kind != "gate") {
            let raw = if p.kind == "score" {
                let last = p.levels.len() - 1;
                let legend: Map<String, Value> = p
                    .levels
                    .iter()
                    .enumerate()
                    .map(|(i, level)| (i.to_string(), json!(level)))
                    .collect();
                let probabilities: Map<String, Value> = p
                    .levels
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (i.to_string(), json!(if i == last { 1.0 } else { 0.0 })))
                    .collect();
                json!({
                    "type": "score", "score": last as f64, "confidence": 0.95,
                    "legend": legend, "probabilities": probabilities,
                })
            } else {
                let weak = p.id == "voice" && request.text.contains("in total");
                json!({"type": "noul", "noul": if weak { 0.2 } else { 0.99 }})
            };
            let record = answer_record(
                &p.id,
                &raw,
                AnswerOptions {
                    kind: &p.kind,
                    levels: &p.levels,
                    acceptable_levels: &p.acceptable_levels,
                    candidate: request.text,
                    original: request.original,
                    context: request.context,
                    stage: request.stage,
                    model: "synthetic",
                    request_id: &request_id,
                    rubric_version: &p.rubric_version,
                    calibration_status: &p.calibration_status,
                    ..Default::default()
                },
            )
            .map_err(EngineError::evaluation)?;
            records.insert(p.id.clone(), record);
        }
        let scores = records
            .iter()
            .map(|(id, row)| {
                (
                    id.clone(),
                    row["score"].as_f64().expect("fixture probability"),
                )
            })
            .collect();
        Ok(ScoreResponse {
            scores,
            cost: JUDGE_COST,
            records: Some(records),
        })
    }

    async fn audit(
        &self,
        original: &str,
        rewrite: &str,
        scope: &str,
    ) -> Result<(Audit, f64), EngineError> {
        self.record(
            json!({"op": "audit", "original": original, "rewrite": rewrite, "scope": scope}),
            1,
        );
        let (_, questions) = audit_request(original, rewrite, scope).unwrap();
        let expected = questions.keys().cloned().collect();
        let probabilities = questions
            .into_iter()
            .map(|(key, _)| (key, json!(0.95)))
            .collect();
        Ok((
            Audit {
                probabilities,
                expected,
            },
            JUDGE_COST,
        ))
    }

    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        temperature: f64,
        _: StreamSink,
    ) -> Result<Reply, EngineError> {
        self.record(
            json!({"op": "rewrite", "model": model, "prompt": prompt, "temperature": temperature}),
            2,
        );
        Ok(Reply {
            text: CLEAN.trim().into(),
            change: "Removed redundant wording.".into(),
            cost: WRITER_COST,
            timing: Some(Timing {
                ttft: 0.125,
                latency: 0.25,
                tokens: Some(20),
                prompt_tokens: Some(120),
                finish_reason: Some("stop".into()),
            }),
        })
    }
}

fn contents(path: &Path) -> BTreeSet<String> {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn preview(bytes: &[u8], offset: usize) -> String {
    let lower = offset.saturating_sub(24);
    let upper = (offset + 60).min(bytes.len());
    format!("{:?}", String::from_utf8_lossy(&bytes[lower..upper]))
}

#[tokio::test]
async fn saved_runs_match_reference_artifacts() {
    // Exact UTF-8 contents, grouped by run and filename. The two runs share most records.
    let mut reference = Vec::new();
    GzipDecoder::new(&include_bytes!("fixtures/run-artifacts.json.gz")[..])
        .read_to_end(&mut reference)
        .await
        .unwrap();
    let golden: BTreeMap<String, BTreeMap<String, String>> =
        serde_json::from_slice(&reference).unwrap();
    let scratch = std::env::temp_dir().join(format!("deslop-artifacts-{}", uuid::Uuid::new_v4()));
    let mut differences = Vec::new();

    for (name, input) in [("clean", CLEAN), ("winning-edit", NEEDS_EDIT)] {
        let out = scratch.join(name);
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("input.txt"), input).unwrap();
        let config = Config {
            k: 1,
            max_iters: Some(1),
            writers: vec![MODEL.into()],
            budget: None,
            chain_share: 0.0,
            contrast_share: 0.0,
            repair: false,
            writer_concurrency: 1,
            jev_concurrency: 1,
            battery: battery::bundled().to_vec(),
            ..Config::default()
        };
        let adapters = Adapters::default();
        let ticks = adapters.ticks.clone();
        let state = RunState::with_clock(
            config.state_metadata(),
            Some(out.clone()),
            input,
            move || START + ticks.load(Ordering::Relaxed) as f64 / 8.0,
        );
        let result = run(&config, &state, &adapters, input).await.unwrap();
        assert_eq!(result, CLEAN, "{name}");
        let snapshot = state.snapshot();
        assert!(snapshot.success, "{name}: {}", snapshot.outcome);
        assert_eq!(snapshot.evaluation_metadata["evidence_origin"], "injected");
        assert_eq!(
            snapshot.evaluation_metadata["sdk_version"],
            "offline-injected-scorer"
        );
        assert!(!out.join("requests").exists());

        adapters.save(&out);
        let (single, summaries) = observe::build(&out).unwrap();
        fs::write(
            out.join("observer.txt"),
            observe::render_built(single, &summaries, 100),
        )
        .unwrap();
        let expected = &golden[name];
        assert_eq!(
            expected.keys().cloned().collect::<BTreeSet<_>>(),
            contents(&out),
            "{name} artifact paths"
        );
        for (file, expected_text) in expected {
            let expected_bytes = expected_text.as_bytes();
            let native = fs::read(out.join(file)).unwrap();
            if expected_bytes != native {
                let first = expected_bytes
                    .iter()
                    .zip(&native)
                    .position(|(a, b)| a != b)
                    .unwrap_or(expected_bytes.len().min(native.len()));
                differences.push(format!(
                    "{name}/{file} differed at byte {first}\n  expected {}\n  actual   {}",
                    preview(expected_bytes, first),
                    preview(&native, first),
                ));
            }
        }
    }
    assert!(
        differences.is_empty(),
        "actual files in {}\n{}",
        scratch.display(),
        differences.join("\n"),
    );
    fs::remove_dir_all(scratch).unwrap();
}
