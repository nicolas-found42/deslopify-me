//! Bridge a search session to the provider transports.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::battery::Param;
use crate::preservation::Audit;
use crate::providers::{
    ChatGenerator, JevScorer, NATIVE_EVALUATOR_ADAPTER, NATIVE_EVALUATOR_VERSION, ProviderError,
    ScoreRequest as ProviderRequest,
};

use super::{
    EngineApi, EngineError, Reply, ScoreRequest, ScoreResponse, Scores, StreamSink, Timing,
};

pub struct LiveEngineApi {
    scorer: Arc<JevScorer>,
    writers: Arc<IndexMap<String, ChatGenerator>>,
    battery: Arc<[Param]>,
}

impl LiveEngineApi {
    pub fn new(
        scorer: JevScorer,
        writers: IndexMap<String, ChatGenerator>,
        battery: Vec<Param>,
    ) -> Self {
        Self {
            scorer: Arc::new(scorer),
            writers: Arc::new(writers),
            battery: battery.into(),
        }
    }

    pub fn with_request_dir(&self, request_dir: Option<PathBuf>) -> Self {
        Self {
            scorer: Arc::new(self.scorer.with_request_dir(request_dir)),
            writers: Arc::clone(&self.writers),
            battery: Arc::clone(&self.battery),
        }
    }
}

fn provider_request(request: ScoreRequest<'_>) -> ProviderRequest<'_> {
    ProviderRequest {
        text: request.text,
        original: request.original,
        profile: request.profile,
        allow: request.allow,
        context: request.context,
        stage: request.stage,
        shuffle_seed: request.shuffle_seed,
    }
}

fn provider_error(error: ProviderError) -> EngineError {
    let mut output = EngineError::new(error.name, error.message);
    const RATE_FIELDS: [&str; 9] = [
        "retry-after",
        "retry-after-ms",
        "x-ratelimit-limit-requests",
        "x-ratelimit-remaining-requests",
        "x-ratelimit-reset-requests",
        "x-ratelimit-limit-tokens",
        "x-ratelimit-remaining-tokens",
        "x-ratelimit-reset-tokens",
        "x-ratelimit-reset",
    ];
    // The legacy SDK's TypeSafe exceptions lack the status_code and response
    // attributes consumed by the app's evidence formatter.
    if !output.kind.starts_with("TypeSafe") {
        output.status = error.status_code;
        *output.rate_headers = RATE_FIELDS
            .iter()
            .filter_map(|name| {
                error
                    .rate_headers
                    .get(*name)
                    .map(|value| (name.to_string(), Value::String(value.clone())))
            })
            .collect();
    }
    for (name, value) in [
        ("raw_chars", json!(error.raw_chars)),
        ("finish_reason", json!(error.finish_reason)),
        ("tokens", json!(error.tokens)),
        ("latency", json!(error.latency)),
        ("head", json!(error.head)),
        ("tail", json!(error.tail)),
    ] {
        if !value.is_null() {
            output.details.insert(name.into(), value);
        }
    }
    output
}

fn scores(
    values: &Map<String, Value>,
    record: impl Fn(&Value) -> &Value,
) -> Result<Scores, EngineError> {
    values
        .iter()
        .map(|(name, value)| {
            let value = record(value).as_f64().ok_or_else(|| {
                EngineError::evaluation(format!("{name}: expected a numeric probability"))
            })?;
            super::probability(value, name).map(|value| (name.clone(), value))
        })
        .collect()
}

#[async_trait]
impl EngineApi for LiveEngineApi {
    fn models(&self) -> Option<Vec<String>> {
        Some(self.writers.keys().cloned().collect())
    }

    fn billing(&self, model: &str) -> Option<&str> {
        self.writers.get(model).map(ChatGenerator::billing)
    }

    fn served_models(&self) -> Vec<String> {
        self.scorer.served_models()
    }

    fn sdk_version(&self) -> &str {
        NATIVE_EVALUATOR_VERSION
    }

    fn evidence_origin(&self) -> &str {
        self.scorer.evidence_origin()
    }

    fn evaluator_adapter(&self) -> &str {
        NATIVE_EVALUATOR_ADAPTER
    }

    fn evaluator_endpoint(&self) -> Option<&str> {
        Some(self.scorer.evaluator_endpoint())
    }

    fn supports_chains(&self) -> bool {
        true
    }

    fn supports_diagnosis(&self) -> bool {
        true
    }

    fn supports_fixability(&self) -> bool {
        true
    }

    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
        let (records, cost) = self
            .scorer
            .score_detailed_with_battery(provider_request(request), &self.battery)
            .await
            .map_err(provider_error)?;
        Ok(ScoreResponse {
            scores: scores(&records, |record| &record["score"])?,
            cost,
            records: Some(records),
        })
    }

    async fn audit(
        &self,
        original: &str,
        rewrite: &str,
        scope: &str,
    ) -> Result<(Audit, f64), EngineError> {
        self.scorer
            .audit(original, rewrite, scope)
            .await
            .map_err(provider_error)
    }

    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        temperature: f64,
        sink: StreamSink,
    ) -> Result<Reply, EngineError> {
        let writer = self
            .writers
            .get(model)
            .ok_or_else(|| EngineError::new("KeyError", crate::cli::repr(model)))?;
        let reply = writer
            .rewrite_async(prompt, temperature, |fragment| sink(fragment))
            .await
            .map_err(provider_error)?;
        Ok(Reply {
            text: reply.text,
            change: reply.change,
            cost: reply.cost,
            timing: Some(Timing {
                ttft: reply.timing.ttft,
                latency: reply.timing.latency,
                tokens: reply.timing.tokens.and_then(|n| usize::try_from(n).ok()),
                prompt_tokens: reply
                    .timing
                    .prompt_tokens
                    .and_then(|n| usize::try_from(n).ok()),
                finish_reason: reply.timing.finish_reason,
            }),
        })
    }

    async fn chain(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<(Map<String, Value>, f64), EngineError> {
        self.scorer
            .chain(state, questions)
            .await
            .map_err(provider_error)
    }

    async fn diagnose(
        &self,
        request: ScoreRequest<'_>,
        failing: &[String],
    ) -> Result<Option<(Vec<Value>, f64)>, EngineError> {
        self.scorer
            .diagnose_with_battery(provider_request(request), failing, &self.battery)
            .await
            .map(Some)
            .map_err(provider_error)
    }

    async fn fixability(
        &self,
        request: ScoreRequest<'_>,
        failing: &[String],
    ) -> Result<Option<(Scores, f64)>, EngineError> {
        let (values, cost) = self
            .scorer
            .fixability_with_battery(request.text, failing, &self.battery)
            .await
            .map_err(provider_error)?;
        Ok(Some((scores(&values, |value| value)?, cost)))
    }
}
