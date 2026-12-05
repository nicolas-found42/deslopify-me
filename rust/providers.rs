use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::sync::LazyLock;

mod catalog;
mod chat;
mod http;
mod jev;
mod ollama_reasoning;
mod reasoning;
mod scorer;
mod subprocess;

#[cfg(test)]
pub(crate) mod tests;

pub use crate::battery::{
    DEFAULT_JUDGE, NATIVE_SCORER_ORIGIN as TRUSTED_JEV_ORIGIN,
    NATIVE_SCORER_VERSION as NATIVE_EVALUATOR_VERSION,
};
pub(crate) use crate::cli::repr as quoted_text;
pub(crate) use crate::json::{display as value_text, truthy};
pub(crate) use catalog::lookup_model_reasoning;
pub use catalog::{ModelInfo, list_models, list_models_at, parse_models};
pub use chat::{ChatGenerator, Reply, Timing, WriterSpec, writer_spec};
pub use jev::{
    DIAGNOSTIC_JEV_ORIGIN, FIXTURE_JEV_ORIGIN, JevClient, JevResponse, NATIVE_EVALUATOR_ADAPTER,
    PRODUCTION_JEV_ENDPOINT, choice, noul, score,
};
pub use reasoning::ReasoningCapabilities;
pub use scorer::{JevScorer, ScoreRequest};
pub(crate) use scorer::{
    StyleAnswers, StyleQuestions, TypedAudit, production_answer_options, production_questions,
    score_passages,
};

/// Synchronous setup and calibration commands own no ambient async runtime.
fn blocking<T>(operation: impl std::future::Future<Output = T>) -> T {
    static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("provider runtime")
    });
    RUNTIME.block_on(operation)
}

const NATIVE_CLIENT: &str = concat!("deslopify-me-rust/", env!("CARGO_PKG_VERSION"));

pub const OPENROUTER: &str = "openrouter";
pub const DEFAULT_WRITERS: &[&str] = &crate::engine::DEFAULT_WRITERS;

#[derive(Clone, Debug, Default)]
pub struct ProviderError {
    pub name: &'static str,
    pub message: String,
    pub(super) http_message: Option<String>,
    pub status_code: Option<u16>,
    pub rate_headers: HashMap<String, String>,
    pub raw_chars: Option<usize>,
    pub finish_reason: Option<String>,
    pub tokens: Option<i64>,
    pub latency: Option<f64>,
    pub head: Option<String>,
    pub tail: Option<String>,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {}

pub(crate) const RATE_HEADERS: &[&str] = &[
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

pub(crate) fn classify_error(kind: &str, status: Option<u16>, message: &str) -> &'static str {
    let message = message.to_lowercase();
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
    if kind == "AuthenticationError"
        || matches!(status, Some(401..=404))
        || FATAL_WORDS.iter().any(|word| message.contains(word))
    {
        "fatal"
    } else if matches!(
        kind,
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

fn retry_after_date(value: &str) -> Option<f64> {
    let date = httpdate::parse_http_date(value).ok()?;
    Some(
        date.duration_since(std::time::SystemTime::now())
            .unwrap_or_default()
            .as_secs_f64(),
    )
}

impl ProviderError {
    pub(crate) fn new(name: &'static str, message: impl Into<String>) -> Self {
        Self {
            name,
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn breaker_kind(&self) -> &'static str {
        classify_error(
            self.name,
            self.status_code,
            self.http_message.as_deref().unwrap_or(&self.message),
        )
    }

    pub fn retry_after_seconds(&self) -> Option<f64> {
        if let Some(value) = self.rate_headers.get("retry-after-ms") {
            return value
                .parse::<f64>()
                .ok()
                .map(|delay| (delay / 1000.0).max(0.0));
        }
        let value = self.rate_headers.get("retry-after")?;
        value
            .parse::<f64>()
            .ok()
            .map(|delay| delay.max(0.0))
            .or_else(|| retry_after_date(value))
    }

    pub(super) fn transport(
        err: reqwest::Error,
        connect_name: &'static str,
        timeout_name: &'static str,
    ) -> Self {
        if err.is_timeout() {
            Self::new(timeout_name, "Request timed out.")
        } else {
            Self::new(connect_name, "Connection error.")
        }
    }

    pub(super) fn from_http(
        status: u16,
        headers: &reqwest::header::HeaderMap,
        name: &'static str,
        message: impl Into<String>,
    ) -> Self {
        let rate_headers = RATE_HEADERS
            .iter()
            .filter_map(|&header| {
                Some((
                    header.to_owned(),
                    headers.get(header)?.to_str().ok()?.to_owned(),
                ))
            })
            .collect();
        Self {
            status_code: Some(status),
            rate_headers,
            ..Self::new(name, message)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub env: &'static [&'static str],
    pub base_url: &'static str,
    pub models_url: &'static str,
    pub billing: &'static str,
    pub concurrency: Option<usize>,
    pub note: &'static str,
    pub session_header: Option<&'static str>,
    cli: Option<subprocess::Cli>,
    default_model: Option<&'static str>,
}

pub(crate) fn openrouter_key() -> Result<String, String> {
    std::env::var("OPENROUTER_API_KEY").map_err(|_| "KeyError: 'OPENROUTER_API_KEY'".to_owned())
}

impl Provider {
    pub fn key(&self) -> Option<String> {
        self.env.iter().find_map(|name| {
            let value = std::env::var(name).ok()?;
            let stripped = value.trim();
            (!stripped.is_empty()).then(|| stripped.to_owned())
        })
    }

    pub fn env_hint(&self) -> &'static str {
        self.env[0]
    }

    pub fn setup_problem(&self) -> Option<String> {
        if let Some(cli) = self.cli {
            return cli.executable().is_none().then(|| cli.install_hint());
        }
        (!self.env.is_empty() && self.key().is_none()).then(|| {
            format!(
                "{} is not set in the process that makes provider calls.",
                self.env_hint()
            )
        })
    }

    pub fn ready(&self) -> bool {
        self.setup_problem().is_none()
    }

    pub fn connection_label(&self) -> &'static str {
        self.connection_label_for(self.ready())
    }

    pub(crate) fn connection_label_for(&self, configured: bool) -> &'static str {
        match (self.cli.is_some(), configured) {
            (true, true) => "CLI installed",
            (true, false) => "CLI missing",
            _ if self.env.is_empty() => "Local server",
            (_, true) => "API key found",
            _ => "API key missing",
        }
    }

    pub fn show_connection_help(&self) -> bool {
        self.cli.is_some() || !self.ready()
    }

    pub fn connection_help(&self) -> String {
        self.setup_problem()
            .or_else(|| self.sign_in_help())
            .unwrap_or_else(|| self.connection_label().into())
    }

    pub(crate) fn sign_in_help(&self) -> Option<String> {
        self.cli
            .map(|cli| format!("CLI installed. If asked to sign in, {}", cli.signin))
    }

    const fn api(
        id: &'static str,
        label: &'static str,
        env: &'static [&'static str],
        base_url: &'static str,
        billing: &'static str,
        default_model: Option<&'static str>,
    ) -> Self {
        Self {
            id,
            label,
            env,
            base_url,
            billing,
            default_model,
            models_url: "",
            concurrency: None,
            note: "",
            session_header: None,
            cli: None,
        }
    }

    const fn command(id: &'static str, label: &'static str, cli: subprocess::Cli) -> Self {
        Self {
            cli: Some(cli),
            concurrency: Some(1),
            ..Self::api(id, label, &[], "", "external", Some("default"))
        }
    }
}

pub static PROVIDERS: &[Provider] = &[
    Provider {
        id: OPENROUTER,
        label: "OpenRouter",
        env: &["OPENROUTER_API_KEY"],
        base_url: "https://openrouter.ai/api/v1",
        models_url: "https://openrouter.ai/api/v1/models",
        billing: "reported",
        concurrency: None,
        note: "also hosts the Jev judge",
        session_header: None,
        cli: None,
        default_model: None,
    },
    Provider {
        id: "groq",
        label: "Groq",
        env: &["GROQ_API_KEY"],
        base_url: "https://api.groq.com/openai/v1",
        models_url: "https://api.groq.com/openai/v1/models",
        billing: "metered",
        concurrency: Some(4),
        note: "",
        session_header: None,
        cli: None,
        default_model: None,
    },
    Provider {
        id: "zai-coding",
        label: "Z.ai Coding Plan",
        env: &["ZAI_API_KEY"],
        base_url: "https://api.z.ai/api/coding/paas/v4",
        models_url: "https://api.z.ai/api/coding/paas/v4/models",
        billing: "flat",
        concurrency: Some(2),
        note: "subscription; Z.ai licenses it for coding tools, so check its terms before using it for other work",
        session_header: None,
        cli: None,
        default_model: None,
    },
    Provider {
        id: "ollama",
        label: "Ollama Cloud",
        env: &["OLLAMA_CLOUD_API_KEY", "OLLAMA_API_KEY"],
        base_url: "https://ollama.com/v1",
        models_url: "https://ollama.com/v1/models",
        billing: "flat",
        concurrency: Some(2),
        note: "",
        session_header: None,
        cli: None,
        default_model: None,
    },
    Provider {
        id: "opencode-go",
        label: "OpenCode Go",
        env: &["OPENCODE_API_KEY"],
        base_url: "https://opencode.ai/inference/go/openai/v1",
        models_url: "https://opencode.ai/inference/go/openai/v1/models",
        billing: "flat",
        concurrency: Some(4),
        session_header: Some("x-opencode-session"),
        cli: None,
        default_model: None,
        note: "subscription with 5-hour, weekly and monthly usage limits; each writer sends its own stable session ID",
    },
    Provider::api(
        "ollama-local",
        "Ollama (local)",
        &[],
        "http://127.0.0.1:11434/v1",
        "local",
        None,
    ),
    Provider::command("claude", "Claude (subscription)", subprocess::CLAUDE),
    Provider::command("codex", "ChatGPT (subscription)", subprocess::CODEX),
    Provider::command("kimi", "Kimi Code", subprocess::KIMI),
    Provider::command("antigravity", "Antigravity CLI", subprocess::ANTIGRAVITY),
    Provider::command("opencode", "OpenCode CLI", subprocess::OPENCODE),
    Provider::command("muse", "Muse Code", subprocess::MUSE),
    Provider::command("vibe", "Mistral Vibe", subprocess::VIBE),
];

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

#[cfg(any(test, feature = "parity-fixtures"))]
pub(crate) fn is_local_fixture_url(url: &reqwest::Url) -> bool {
    url.host_str()
        .and_then(|host| {
            host.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .ok()
        })
        .is_some_and(|host| host.is_loopback())
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

/// Use a local fixture for byte comparisons through the normal CLI entry point.
#[cfg(feature = "parity-fixtures")]
fn fixture_base(name: &str) -> Result<Option<String>, ProviderError> {
    let value = match std::env::var(name) {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => return Ok(None),
        Err(_) => {
            return Err(ProviderError::new(
                "ValueError",
                format!("{name} must be UTF-8"),
            ));
        }
    };
    let invalid = || {
        ProviderError::new(
            "ValueError",
            format!("{name} must be a loopback HTTP or HTTPS URL"),
        )
    };
    let url = reqwest::Url::parse(&value).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https") || !is_local_fixture_url(&url) {
        return Err(invalid());
    }
    Ok(Some(url.as_str().trim_end_matches('/').to_owned()))
}

#[cfg(not(feature = "parity-fixtures"))]
fn fixture_base(name: &str) -> Result<Option<String>, ProviderError> {
    if std::env::var_os(name).is_some() {
        return Err(ProviderError::new(
            "ValueError",
            format!("{name} requires the parity-fixtures build"),
        ));
    }
    Ok(None)
}

fn fixture_ollama_base() -> Result<Option<String>, ProviderError> {
    fixture_base("DESLOP_TEST_OLLAMA_BASE")
}

fn fixture_openrouter_base() -> Result<Option<String>, ProviderError> {
    fixture_base("DESLOP_TEST_OPENROUTER_BASE")
}

pub fn provider_status() -> Vec<(&'static Provider, bool)> {
    PROVIDERS.iter().map(|p| (p, p.ready())).collect()
}

pub fn parse_spec(spec: &str) -> (&str, &str) {
    let spec = spec.trim();
    match spec.split_once(':') {
        Some(("chatgpt", rest)) if !rest.is_empty() => ("codex", rest),
        Some(("ollama-cloud", rest)) if !rest.is_empty() => ("ollama", rest),
        Some((head, rest)) if provider(head).is_some() && !rest.is_empty() => (head, rest),
        _ => (OPENROUTER, spec),
    }
}

pub fn canonical(spec: &str) -> String {
    let (name, model) = parse_spec(spec);
    format!("{name}:{model}")
}

pub fn short(spec: &str) -> String {
    let (provider, model) = parse_spec(spec);
    let name = model.rsplit('/').next().unwrap_or(model);
    if provider == OPENROUTER {
        name.to_owned()
    } else {
        format!("{name}@{provider}")
    }
}

pub type PriceOverride = (Option<f64>, Option<f64>, bool);

/// An explicit writer preference. Absence preserves the app's existing request defaults.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Ultra,
    Max,
    On,
}

impl ReasoningEffort {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Minimal => "Minimal",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::XHigh => "Extra high",
            Self::Ultra => "Ultra",
            Self::Max => "Maximum",
            Self::On => "On",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Member {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub price_in: Option<f64>,
    #[serde(default)]
    pub price_out: Option<f64>,
    #[serde(default)]
    pub unmetered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_capabilities: Option<ReasoningCapabilities>,
}

impl Member {
    fn from_parts(
        provider_id: &str,
        model: &str,
        price_in: Option<f64>,
        price_out: Option<f64>,
    ) -> Self {
        Self {
            provider: provider_id.to_owned(),
            model: model.to_owned(),
            price_in,
            price_out,
            unmetered: false,
            reasoning_effort: None,
            reasoning_capabilities: None,
        }
    }

    pub fn from_spec(spec: &str) -> Self {
        let (id, model) = parse_spec(spec);
        Self::from_parts(id, model, None, None)
    }

    pub fn from_model(info: &ModelInfo) -> Self {
        // A plan, CLI or local model is not billed by the token, so its list price stays
        // in the picker instead of pricing the writer.
        let per_token = !matches!(
            provider(&info.provider).map(|p| p.billing),
            Some("flat" | "external" | "local")
        );
        let (price_in, price_out) = if per_token {
            (info.price_in, info.price_out)
        } else {
            (None, None)
        };
        Self {
            reasoning_capabilities: info.reasoning_capabilities.clone(),
            ..Self::from_parts(&info.provider, &info.id, price_in, price_out)
        }
    }

    pub fn spec(&self) -> String {
        format!("{}:{}", self.provider, self.model)
    }

    pub fn billing(&self) -> &'static str {
        match provider(&self.provider).map(|p| p.billing) {
            Some("reported") => "reported",
            Some("flat") => "flat",
            Some("external") => "external",
            Some("local") => "local",
            _ if self.price_in.is_some() && self.price_out.is_some() => "tokens",
            _ if self.unmetered => "unmetered",
            _ => "unpriced",
        }
    }

    /// Why this writer cannot be called at all. A missing price does not stop a call,
    /// so Test team can try every model.
    pub fn call_problem(&self) -> Option<String> {
        if provider(&self.provider).is_none() {
            return Some(format!("unknown writer provider {}", self.provider));
        }
        self.reasoning_effort_problem()
    }

    /// Why this writer cannot join a run, which must count every writer's spend.
    pub fn problem(&self) -> Option<String> {
        if let Some(problem) = self.call_problem() {
            return Some(problem);
        }
        (self.billing() == "unpriced").then(|| {
            format!(
                "no known price for {}; set one, or choose not to count its spend",
                self.spec()
            )
        })
    }

    pub fn with_price(
        &self,
        price_in: Option<f64>,
        price_out: Option<f64>,
        unmetered: bool,
    ) -> Self {
        Self {
            price_in,
            price_out,
            unmetered,
            ..self.clone()
        }
    }
}

pub(crate) fn explicit_reasoning_efforts<'a>(
    members: impl IntoIterator<Item = &'a Member>,
) -> indexmap::IndexMap<String, ReasoningEffort> {
    members
        .into_iter()
        .filter_map(|member| Some((member.spec(), member.reasoning_effort?)))
        .collect()
}

pub(crate) fn normalize_reasoning(team: &mut [Member], fallback: Option<&mut Member>) {
    // Runtime has one generator per spec. Prefer the last explicit saved value,
    // including the fallback, and inherit it into rows without a preference.
    let members = team.iter().chain(fallback.as_deref());
    let explicit = explicit_reasoning_efforts(members.clone());
    let capabilities: HashMap<_, _> = members
        .filter_map(|member| Some((member.spec(), member.reasoning_capabilities.clone()?)))
        .collect();
    if explicit.is_empty() && capabilities.is_empty() {
        return;
    }
    for member in team.iter_mut().chain(fallback) {
        let spec = member.spec();
        member.reasoning_effort = explicit.get(&spec).copied();
        member.reasoning_capabilities = capabilities.get(&spec).cloned();
    }
}

pub fn parse_price(text: &str) -> Result<PriceOverride, String> {
    let text = text.trim().to_lowercase();
    match text.as_str() {
        "skip" | "unmetered" | "none" => return Ok((None, None, true)),
        "free" | "0" => return Ok((Some(0.0), Some(0.0), false)),
        _ => {}
    }
    let cleaned = text.replace('$', "");
    let parts: Vec<_> = cleaned
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    let [input, output] = parts.as_slice() else {
        return Err("write the input and output price per million tokens, like 0.10,0.50 (or 'free', or 'skip')".into());
    };
    let parse = |value: &str| {
        parse_numeric_string(value)
            .ok_or_else(|| format!("could not convert string to float: {}", quoted_text(value)))
    };
    let (input, output) = (parse(input)?, parse(output)?);
    if !input.is_finite() || !output.is_finite() || input < 0.0 || output < 0.0 {
        return Err("prices must be zero or more".into());
    }
    Ok((Some(input), Some(output), false))
}

pub(super) fn parse_numeric_string(value: &str) -> Option<f64> {
    let value = value.trim();
    if value.contains('_') {
        let bytes = value.as_bytes();
        for (index, _) in value.match_indices('_') {
            if index == 0
                || index + 1 == bytes.len()
                || !bytes[index - 1].is_ascii_digit()
                || !bytes[index + 1].is_ascii_digit()
            {
                return None;
            }
        }
        return value.replace('_', "").parse().ok();
    }
    value.parse().ok()
}

pub(super) fn numeric(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| parse_numeric_string(value.as_str()?))
}

pub(crate) fn writer_generators(
    members: impl IntoIterator<Item = Member>,
    system: Option<&str>,
    profile: &str,
) -> Result<indexmap::IndexMap<String, ChatGenerator>, ProviderError> {
    members
        .into_iter()
        .map(|member| {
            if let Some(problem) = member.problem() {
                return Err(ProviderError::new("ValueError", problem));
            }
            let key = provider(&member.provider)
                .and_then(Provider::key)
                .unwrap_or_default();
            let generator = ChatGenerator::for_member(&member, &key, system, profile)?;
            Ok((member.spec(), generator))
        })
        .collect()
}

pub(crate) fn writer_specs(list: &str) -> Vec<String> {
    list.split(',')
        .map(crate::preservation::trim)
        .filter(|spec| !spec.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn resolve_members(
    specs: &[String],
    overrides: &HashMap<String, PriceOverride>,
) -> Vec<Member> {
    specs
        .iter()
        .map(|spec| {
            let mut member = Member::from_spec(spec);
            if member.provider == "groq"
                && member.billing() == "unpriced"
                && let Ok(models) = list_models("groq", false)
                && let Some(found) = models.iter().find(|model| model.id == member.model)
            {
                member = Member::from_model(found);
            }
            if let Some(&(input, output, unmetered)) = overrides.get(&member.spec()) {
                member = member.with_price(input, output, unmetered);
            }
            member
        })
        .collect()
}
