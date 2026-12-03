mod archive;
#[cfg(test)]
mod artifact_parity;
mod live;
mod recheck;

mod report;
pub(crate) use report::write_report;
mod search;
#[cfg(test)]
mod search_parity;

mod state;
#[cfg(test)]
mod tests;

use crate::{
    battery::{self, Param},
    preservation,
};
use async_trait::async_trait;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{borrow::Cow, collections::BTreeSet, fmt, io, sync::Arc};

pub use live::LiveEngineApi;
pub use state::{Candidate, RunState, Snapshot, WriterStats};

pub use archive::closeness_lex;
pub(crate) use archive::{Mt19937, opcodes};
pub use archive::{Objective, RootDiff, objective, root_diff};
pub use recheck::recheck_merge;
pub(crate) use recheck::{AuditRechecks, StyleRechecks, StyleScore, StyleStage};
pub use search::run;

pub type Scores = IndexMap<String, f64>;
pub const RECHECK_BAND: f64 = 0.05;
pub const LOW_CONFIDENCE: f64 = 0.5;
pub const DEFAULT_WRITERS: [&str; 2] = ["deepseek/deepseek-v4-flash", "mistralai/mistral-nemo"];

#[derive(Debug, Clone)]
pub struct Config {
    pub profile: String,
    pub audience: String,
    pub k: usize,
    pub threshold: Option<f64>,
    pub budget: Option<f64>,
    pub max_iters: Option<usize>,
    pub time_limit: Option<f64>,
    pub target_grade: Option<f64>,
    pub tolerance: usize,
    pub patience: usize,
    pub polish: usize,
    pub writers: Vec<String>,
    pub jev_model: String,
    pub jev_concurrency: usize,
    pub writer_concurrency: usize,
    pub breaker_limit: usize,
    pub dead_rounds: usize,
    pub backoff: f64,
    pub margin_rounds: usize,
    pub max_rate_wait: f64,
    pub model_concurrency: IndexMap<String, usize>,
    pub copies: IndexMap<String, usize>,
    pub archive_size: usize,
    pub seed: u64,
    pub unit_words: usize,
    pub seed_rounds: usize,
    pub temp_range: Vec<f64>,
    pub contrast_share: f64,
    pub repair: bool,
    pub faithful_min: Option<f64>,
    pub recall_min: f64,
    pub allow: BTreeSet<String>,
    pub chain_share: f64,
    pub select_tries: usize,
    pub recombine_tries: usize,
    pub escalate: Option<String>,
    pub escalate_after: usize,
    pub lost_clause_checks: usize,
    pub endless: bool,
    pub battery: Vec<Param>,
    /// CLI and preference counts too large to fit the search's machine counters.
    pub requested_counts: IndexMap<&'static str, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profile: "general".into(),
            audience: "source".into(),
            k: 12,
            threshold: None,
            budget: Some(1.0),
            max_iters: None,
            time_limit: None,
            target_grade: None,
            tolerance: 0,
            patience: 6,
            polish: 0,
            writers: DEFAULT_WRITERS.map(str::to_owned).to_vec(),
            jev_model: "typesafe/jev-1.14-20261014".into(),
            jev_concurrency: 10,
            writer_concurrency: 12,
            breaker_limit: 3,
            dead_rounds: 3,
            backoff: 2.0,
            margin_rounds: 2,
            max_rate_wait: 120.0,
            model_concurrency: IndexMap::new(),
            copies: IndexMap::new(),
            archive_size: 5,
            seed: 7,
            unit_words: 220,
            seed_rounds: 2,
            temp_range: vec![0.2, 0.5],
            contrast_share: 0.5,
            repair: true,
            faithful_min: None,
            recall_min: 0.15,
            allow: BTreeSet::new(),
            chain_share: 0.34,
            select_tries: 1,
            recombine_tries: 1,
            escalate: None,
            escalate_after: 2,
            lost_clause_checks: 2,
            endless: false,
            battery: battery::installed().to_vec(),
            requested_counts: IndexMap::new(),
        }
    }
}

impl Config {
    pub(crate) fn count_text(&self, key: &str, count: usize) -> Cow<'_, str> {
        self.requested_counts.get(key).map_or_else(
            || count.to_string().into(),
            |value| Cow::Borrowed(value.as_str()),
        )
    }

    pub(crate) fn count_value(&self, key: &str, count: usize) -> Value {
        self.requested_counts
            .get(key)
            .map_or_else(|| json!(count), |value| json!(value))
    }

    pub fn state_metadata(&self) -> Value {
        json!({
            "profile": self.profile, "audience": self.audience, "writers": self.writers,
            "copies": self.copies, "jev_model": self.jev_model, "k": self.count_value("k", self.k),
            "budget": self.budget, "patience": self.count_value("patience", self.patience), "threshold": self.threshold,
            "polish": self.count_value("polish", self.polish), "max_iters": self.max_iters.map(|n| self.count_value("max_iters", n)), "time_limit": self.time_limit,
            "target_grade": self.target_grade, "tolerance": self.tolerance
        })
    }

    pub fn floors(&self) -> Scores {
        self.battery
            .iter()
            .map(|parameter| (parameter.id.clone(), parameter.floor()))
            .collect()
    }

    pub(crate) fn validate(&self) -> Result<(), EngineError> {
        let invalid = |message| Err(EngineError::new("ValueError", message));
        if self.tolerance != 0 {
            return invalid("Every parameter is mandatory; tolerance must be zero");
        }
        if self.threshold.is_some() {
            return invalid(
                "Global threshold overrides are disabled; use a versioned per-parameter policy",
            );
        }
        if let Some(target) = self.target_grade {
            probability(target, "polishing target")?;
        }
        if self.patience == 0 || self.k == 0 || self.archive_size == 0 {
            return invalid("Invalid search limits");
        }
        if self
            .faithful_min
            .is_some_and(|value| Some(value) != self.floors().get("faithful").copied())
        {
            return invalid("faithful_min cannot override the versioned faithful parameter floor");
        }
        if self.audience.trim().is_empty() {
            return invalid("Audience must describe the intended reader or be \"source\"");
        }
        if !matches!(self.profile.as_str(), "general" | "academic") {
            return invalid("Unknown editing profile");
        }
        if self.writer_concurrency == 0
            || self.jev_concurrency == 0
            || self.model_concurrency.values().any(|slots| *slots == 0)
        {
            return invalid("Concurrency limits must be positive");
        }
        battery::validate(&self.battery, true)
            .map_err(|error| EngineError::new("ValueError", error))?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct EngineError {
    pub kind: String,
    pub message: String,
    pub status: Option<u16>,
    pub rate_headers: Box<Map<String, Value>>,
    pub details: Box<Map<String, Value>>,
}

impl EngineError {
    pub fn new(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            message: message.into(),
            status: None,
            rate_headers: Box::default(),
            details: Box::default(),
        }
    }

    pub fn evaluation(message: impl Into<String>) -> Self {
        Self::new("EvaluationError", message)
    }

    pub fn reason(&self, limit: usize) -> String {
        let text = self
            .message
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        format!("{}: {}", self.kind, prefix(&text, limit))
    }

    pub fn classification(&self) -> &'static str {
        let message = self.message.to_lowercase();
        const FATAL_WORDS: [&str; 12] = [
            "insufficient balance",
            "insufficient_quota",
            "no resource package",
            "recharge",
            "billing issue",
            "billing_not_configured",
            "subscription plan",
            "invalid api key",
            "incorrect api key",
            "unauthorized",
            "model_not_found",
            "does not exist",
        ];
        if matches!(self.status, Some(401..=404))
            || FATAL_WORDS.iter().any(|word| message.contains(word))
        {
            "fatal"
        } else if matches!(
            self.kind.as_str(),
            "RateLimitError"
                | "APIConnectionError"
                | "APITimeoutError"
                | "InternalServerError"
                | "ServiceUnavailableError"
                | "ConnectError"
                | "ReadTimeout"
                | "TimeoutError"
        ) {
            "transient"
        } else {
            "other"
        }
    }

    pub fn event_data(&self) -> Value {
        let mut value = json!({
            "error": self.kind, "kind": self.classification(),
            "message": self.reason(300).split_once(": ").map_or(self.kind.as_str(), |(_, text)| text)
        });
        let object = value.as_object_mut().unwrap();
        if let Some(status) = self.status {
            object.insert("status".into(), json!(status));
        }
        if !self.rate_headers.is_empty() {
            object.insert("rate_headers".into(), json!(self.rate_headers));
        }
        object.extend(
            self.details
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        value
    }

    pub fn retry_after(&self) -> Option<f64> {
        let seconds = self.rate_headers.get("retry-after");
        let milliseconds = self.rate_headers.get("retry-after-ms");
        let parse = |value: &Value| {
            value
                .as_str()
                .and_then(|value| value.parse::<f64>().ok())
                .or_else(|| value.as_f64())
        };
        let delay = if let Some(value) = milliseconds {
            parse(value).map(|ms| ms / 1000.0)
        } else {
            seconds.and_then(parse).or_else(|| {
                chrono::DateTime::parse_from_rfc2822(seconds?.as_str()?)
                    .ok()
                    .map(|date| date.timestamp_millis() as f64 / 1000.0 - state::wall_time())
            })
        };
        delay
            .filter(|value| value.is_finite())
            .map(|value| value.max(0.0))
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind, self.message)
    }
}

impl std::error::Error for EngineError {}

impl From<io::Error> for EngineError {
    fn from(error: io::Error) -> Self {
        Self::new("OSError", error.to_string())
    }
}

pub struct ScoreRequest<'a> {
    pub text: &'a str,
    pub original: &'a str,
    pub profile: &'a str,
    pub allow: &'a [String],
    pub context: &'a Value,
    pub stage: &'a str,
    pub shuffle_seed: Option<u64>,
}

pub struct ScoreResponse {
    pub scores: Scores,
    pub cost: f64,
    pub records: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Timing {
    pub ttft: f64,
    pub latency: f64,
    pub tokens: Option<usize>,
    pub prompt_tokens: Option<usize>,
    pub finish_reason: Option<String>,
}

pub struct Reply {
    pub text: String,
    pub change: String,
    pub cost: f64,
    pub timing: Option<Timing>,
}

pub type StreamSink = Arc<dyn Fn(&str) + Send + Sync>;

#[async_trait]
pub trait EngineApi: Send + Sync {
    async fn score(&self, request: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError>;
    async fn audit(
        &self,
        original: &str,
        rewrite: &str,
        scope: &str,
    ) -> Result<(preservation::Audit, f64), EngineError>;
    async fn rewrite(
        &self,
        model: &str,
        prompt: &str,
        temperature: f64,
        sink: StreamSink,
    ) -> Result<Reply, EngineError>;

    fn models(&self) -> Option<Vec<String>> {
        None
    }
    fn billing(&self, _model: &str) -> Option<&str> {
        None
    }
    fn served_models(&self) -> Vec<String> {
        Vec::new()
    }
    fn sdk_version(&self) -> &str {
        "offline-injected-scorer"
    }
    fn evidence_origin(&self) -> &str {
        "injected"
    }
    fn evaluator_adapter(&self) -> &str {
        self.evidence_origin()
    }
    fn evaluator_endpoint(&self) -> Option<&str> {
        None
    }
    fn supports_scoped_audit(&self) -> bool {
        true
    }
    fn supports_chains(&self) -> bool {
        false
    }
    fn supports_diagnosis(&self) -> bool {
        false
    }
    fn supports_fixability(&self) -> bool {
        false
    }

    async fn chain(
        &self,
        _state: &Value,
        _questions: &Map<String, Value>,
    ) -> Result<(Map<String, Value>, f64), EngineError> {
        Err(EngineError::evaluation(
            "Scorer does not support chained evaluation",
        ))
    }
    async fn diagnose(
        &self,
        _request: ScoreRequest<'_>,
        _failing: &[String],
    ) -> Result<Option<(Vec<Value>, f64)>, EngineError> {
        Ok(None)
    }
    async fn fixability(
        &self,
        _request: ScoreRequest<'_>,
        _failing: &[String],
    ) -> Result<Option<(Scores, f64)>, EngineError> {
        Ok(None)
    }
}

pub(crate) fn probability(value: f64, name: &str) -> Result<f64, EngineError> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(EngineError::evaluation(format!(
            "{name}: expected a finite probability in [0, 1]"
        )))
    }
}

pub(crate) fn round(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

pub(crate) fn prefix(value: &str, len: usize) -> &str {
    value
        .char_indices()
        .nth(len)
        .map_or(value, |(end, _)| &value[..end])
}

pub(crate) use crate::providers::short;

pub(crate) fn duration_text(seconds: f64) -> String {
    let seconds = seconds.round_ties_even() as u64;
    if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
