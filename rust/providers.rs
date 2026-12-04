use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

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
    pub(super) fn new(name: &'static str, message: impl Into<String>) -> Self {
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
        if self.id == "custom" {
            return self.base().err().map(|error| error.message);
        }
        (!self.env.is_empty() && self.key().is_none()).then(|| {
            format!(
                "{} is not set. Set it and reopen the app from that terminal.",
                self.env_hint()
            )
        })
    }

    pub fn ready(&self) -> bool {
        self.setup_problem().is_none()
    }

    pub fn connection_label(&self) -> &'static str {
        match (self.cli.is_some(), self.id, self.ready()) {
            (true, _, true) => "CLI installed",
            (true, _, false) => "CLI missing",
            (_, "custom", true) => "URL set",
            (_, "custom", false) => "URL needed",
            (_, _, _) if self.env.is_empty() => "Local server",
            (_, _, true) => "API key found",
            _ => "API key missing",
        }
    }

    pub fn show_connection_help(&self) -> bool {
        self.cli.is_some() || !self.ready()
    }

    pub fn connection_help(&self) -> String {
        if let Some(problem) = self.setup_problem() {
            return problem;
        }
        self.cli.map_or_else(
            || self.connection_label().into(),
            |cli| format!("CLI installed. If asked to sign in, {}", cli.signin),
        )
    }

    fn base(&self) -> Result<String, ProviderError> {
        if self.id != "custom" {
            return Ok(self.base_url.into());
        }
        let invalid = || {
            ProviderError::new(
                "ProviderError",
                "Set DESLOP_CUSTOM_BASE_URL to your OpenAI-compatible API base URL (for example http://127.0.0.1:8000/v1) and reopen the app.",
            )
        };
        let value = std::env::var("DESLOP_CUSTOM_BASE_URL").map_err(|_| invalid())?;
        let url = reqwest::Url::parse(value.trim()).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid());
        }
        Ok(url.as_str().trim_end_matches('/').into())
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
        id: "zai",
        label: "Z.ai",
        env: &["ZAI_API_KEY"],
        base_url: "https://api.z.ai/api/paas/v4",
        models_url: "https://api.z.ai/api/paas/v4/models",
        billing: "metered",
        concurrency: Some(3),
        note: "pay-as-you-go API; needs a balance",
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
        id: "meta",
        label: "Meta Model API",
        env: &["META_MUSE_API_KEY", "MODEL_API_KEY"],
        base_url: "https://api.meta.ai/v1",
        models_url: "https://api.meta.ai/v1/models",
        billing: "metered",
        concurrency: Some(4),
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
        "deepseek",
        "DeepSeek",
        &["DEEPSEEK_API_KEY"],
        "https://api.deepseek.com/v1",
        "metered",
        Some("deepseek-chat"),
    ),
    Provider::api(
        "openai",
        "OpenAI",
        &["OPENAI_API_KEY"],
        "https://api.openai.com/v1",
        "metered",
        Some("gpt-5"),
    ),
    Provider::api(
        "anthropic",
        "Anthropic",
        &["ANTHROPIC_API_KEY"],
        "https://api.anthropic.com/v1",
        "metered",
        None,
    ),
    Provider::api(
        "mistral",
        "Mistral",
        &["MISTRAL_API_KEY"],
        "https://api.mistral.ai/v1",
        "metered",
        Some("ministral-8b-latest"),
    ),
    Provider {
        session_header: Some("x-opencode-session"),
        ..Provider::api(
            "opencode-console",
            "OpenCode Console",
            &["OPENCODE_API_KEY"],
            "https://opencode.ai/inference/openai/v1",
            "metered",
            Some("deepseek-v4.1-flash"),
        )
    },
    Provider::api(
        "ollama-local",
        "Ollama (local)",
        &[],
        "http://127.0.0.1:11434/v1",
        "local",
        None,
    ),
    Provider::api(
        "lmstudio",
        "LM Studio (local)",
        &[],
        "http://127.0.0.1:1234/v1",
        "local",
        None,
    ),
    Provider::api(
        "llamacpp",
        "llama.cpp (local)",
        &[],
        "http://127.0.0.1:8080/v1",
        "local",
        None,
    ),
    Provider::api(
        "custom",
        "Custom API",
        &["DESLOP_CUSTOM_API_KEY"],
        "",
        "metered",
        None,
    ),
    Provider::command("claude", "Claude (subscription)", subprocess::CLAUDE),
    Provider::command("codex", "ChatGPT (subscription)", subprocess::CODEX),
    Provider::command("cursor", "Cursor Agent", subprocess::CURSOR),
    Provider::command("kimi", "Kimi Code", subprocess::KIMI),
    Provider::command("antigravity", "Antigravity CLI", subprocess::ANTIGRAVITY),
    Provider::command("opencode", "OpenCode CLI", subprocess::OPENCODE),
    Provider::command("zcode", "ZCode CLI", subprocess::ZCODE),
    Provider::command("omp", "Oh My Pi", subprocess::OMP),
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

pub fn static_price(provider: &str, model: &str) -> Option<(f64, f64)> {
    Some(match (provider, model) {
        ("zai", "glm-4.5" | "glm-4.6" | "glm-4.7") => (0.6, 2.2),
        ("zai", "glm-4.5-air") => (0.2, 1.1),
        ("zai", "glm-5") => (1.0, 3.2),
        ("zai", "glm-5.1" | "glm-5.2" | "glm-5.3") => (1.4, 4.4),
        ("zai", "glm-5.3-flash") => (0.15, 0.5),
        ("zai", "glm-5.3-flashx" | "glm-5.3-flashx-legal") => (0.37, 1.25),
        ("zai", "glm-4.5-flash" | "glm-4.7-flash") => (0.0, 0.0),
        ("meta", "muse-ember-1.0") => (0.10, 0.50),
        ("meta", "muse-spark-1.3") => (1.25, 4.25),
        ("meta", "muse-spark-1.3-contributor") => (0.10, 0.20),
        ("meta", "muse-wonder-1.0") => (4.0, 20.0),
        _ => return None,
    })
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

pub(crate) fn writer_names<K: AsRef<str> + Eq + std::hash::Hash>(
    models: impl IntoIterator<Item = K>,
) -> indexmap::IndexMap<K, String> {
    let mut names: indexmap::IndexMap<_, _> = models
        .into_iter()
        .map(|model| {
            let name = short(model.as_ref());
            (model, name)
        })
        .collect();
    let mut counts = HashMap::new();
    for name in names.values() {
        *counts.entry(name.clone()).or_insert(0usize) += 1;
    }
    for (model, name) in &mut names {
        if counts[name] > 1 {
            *name = model.as_ref().to_owned();
        }
    }
    names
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
        let (price_in, price_out) = if provider(provider_id).map(|p| p.billing) == Some("metered")
            && (price_in.is_none() || price_out.is_none())
        {
            static_price(provider_id, model).map_or((None, None), |(a, b)| (Some(a), Some(b)))
        } else {
            (price_in, price_out)
        };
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
        Self {
            reasoning_capabilities: info.reasoning_capabilities.clone(),
            ..Self::from_parts(&info.provider, &info.id, info.price_in, info.price_out)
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

    pub fn problem(&self) -> Option<String> {
        if provider(&self.provider).is_none() {
            return Some(format!("unknown writer provider {}", self.provider));
        }
        if let Some(problem) = self.reasoning_effort_problem() {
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub context: Option<i64>,
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_capabilities: Option<ReasoningCapabilities>,
}

impl ModelInfo {
    pub fn spec(&self) -> String {
        format!("{}:{}", self.provider, self.id)
    }

    pub(crate) fn new(provider: &str, id: String) -> Self {
        Self {
            provider: provider.to_owned(),
            id,
            name: String::new(),
            context: None,
            price_in: None,
            price_out: None,
            reasoning_capabilities: None,
        }
    }
}

fn per_million(value: &Value) -> Option<f64> {
    let unit = numeric(value).or_else(|| value.as_bool().map(|n| if n { 1.0 } else { 0.0 }))? * 1e6;
    (unit.is_finite() && unit >= 0.0)
        .then(|| format!("{unit:.6}").parse::<f64>().expect("decimal price"))
}

pub fn parse_models(provider: &Provider, payload: &Value) -> Vec<ModelInfo> {
    let list = if payload.is_object() {
        &payload["data"]
    } else {
        payload
    };
    let mut models: Vec<_> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            if !truthy(&model["id"]) {
                return None;
            }
            let mut info = ModelInfo::new(provider.id, value_text(&model["id"]));
            info.reasoning_capabilities = ReasoningCapabilities::from_catalog(provider.id, model);
            match provider.id {
                OPENROUTER | "groq" => {
                    let outputs = if provider.id == OPENROUTER {
                        &model["architecture"]["output_modalities"]
                    } else {
                        &model["output_modalities"]
                    };
                    if let Some(outputs) = outputs.as_array().filter(|outputs| !outputs.is_empty())
                    {
                        let text = Value::String("text".into());
                        if !outputs.contains(&text) || (provider.id == "groq" && outputs.len() != 1)
                        {
                            return None;
                        }
                    }
                    if (provider.id == OPENROUTER && info.id.ends_with(":batch"))
                        || (provider.id == "groq"
                            && ["guard", "whisper", "orpheus"]
                                .iter()
                                .any(|word| info.id.contains(word)))
                    {
                        return None;
                    }
                    if truthy(&model["name"]) {
                        info.name = value_text(&model["name"]);
                    }
                    info.context = if provider.id == "groq" && truthy(&model["context_window"]) {
                        model["context_window"].as_i64()
                    } else {
                        model["context_length"].as_i64()
                    };
                    info.price_in = per_million(&model["pricing"]["prompt"]);
                    info.price_out = per_million(&model["pricing"]["completion"]);
                }
                "anthropic" => {
                    info.name = model["display_name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                }
                "ollama-local"
                    if info.id.starts_with("all-minilm") || info.id.contains("embed") =>
                {
                    return None;
                }
                "meta" => {
                    let name = info.id.strip_prefix("muse-")?;
                    if name.starts_with("image") || name.starts_with("voice") {
                        return None;
                    }
                }
                _ => {}
            }
            Some(info)
        })
        .collect();
    if provider.id == "zai" {
        for id in ["glm-4.7-flash", "glm-4.5-flash"] {
            if !models.iter().any(|info| info.id == id) {
                models.push(ModelInfo::new(provider.id, id.into()));
            }
        }
    }
    if provider.billing == "metered" {
        for info in &mut models {
            if (info.price_in.is_none() || info.price_out.is_none())
                && let Some((input, output)) =
                    static_price(provider.id.trim_end_matches("-coding"), &info.id)
            {
                info.price_in = Some(input);
                info.price_out = Some(output);
            }
        }
    }
    models.sort_by_cached_key(|info| info.id.to_lowercase());
    models
}

type ListingCache = HashMap<&'static str, (Instant, Vec<ModelInfo>)>;
static CACHE: LazyLock<Mutex<ListingCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn list_models(provider_id: &str, refresh: bool) -> Result<Vec<ModelInfo>, ProviderError> {
    let provider = provider(provider_id).ok_or_else(|| {
        ProviderError::new("ProviderError", format!("unknown provider {provider_id}"))
    })?;
    if !refresh
        && let Some((cached_at, models)) = CACHE.lock().unwrap().get(provider.id)
        && cached_at.elapsed() < Duration::from_secs(600)
    {
        return Ok(models.clone());
    }
    if let Some(problem) = provider.setup_problem() {
        return Err(ProviderError::new("ProviderError", problem));
    }
    let mut models = if provider.cli.is_some() {
        vec![]
    } else {
        let fixture_url = match provider.id {
            OPENROUTER => fixture_openrouter_base()?,
            "groq" => fixture_base("DESLOP_TEST_GROQ_BASE")?,
            "ollama" => fixture_ollama_base()?,
            _ => None,
        };
        let url = if let Some(base) = fixture_url {
            format!("{base}/v1/models")
        } else if provider.models_url.is_empty() {
            format!("{}/models", provider.base()?)
        } else {
            provider.models_url.into()
        };
        match list_models_at(provider, &url, &provider.key().unwrap_or_default()) {
            Ok(models) => models,
            Err(error)
                if provider.default_model.is_none()
                    || error.status_code == Some(401)
                    || error.status_code == Some(403) =>
            {
                return Err(error);
            }
            Err(_) => vec![],
        }
    };
    if models.is_empty()
        && let Some(id) = provider.default_model
    {
        let mut model = ModelInfo::new(provider.id, id.into());
        if id == "default" {
            model.name = "CLI default model".into();
        }
        models.push(model);
    }
    CACHE
        .lock()
        .unwrap()
        .insert(provider.id, (Instant::now(), models.clone()));
    Ok(models)
}

pub fn list_models_at(
    provider: &Provider,
    url: &str,
    key: &str,
) -> Result<Vec<ModelInfo>, ProviderError> {
    catalog_json(provider, url, key, None).map(|payload| parse_models(provider, &payload))
}

pub(crate) fn lookup_model_reasoning(
    provider_id: &str,
    model: &str,
    refresh: bool,
) -> Result<Option<ModelInfo>, ProviderError> {
    if provider_id == "ollama" {
        let provider = provider(provider_id).expect("built-in Ollama provider");
        let key = provider.key().ok_or_else(|| {
            ProviderError::new(
                "ProviderError",
                format!("Set {} to check this model.", provider.env_hint()),
            )
        })?;
        let payload = catalog_json(
            provider,
            "https://ollama.com/api/show",
            &key,
            Some(&serde_json::json!({"model": model})),
        )?;
        let mut info = ModelInfo::new(provider_id, model.to_owned());
        info.reasoning_capabilities = ollama_reasoning::from_show(&payload);
        return Ok(Some(info));
    }
    Ok(list_models(provider_id, refresh)?
        .into_iter()
        .find(|info| info.id == model))
}

fn catalog_json(
    provider: &Provider,
    url: &str,
    key: &str,
    body: Option<&Value>,
) -> Result<Value, ProviderError> {
    let target = reqwest::Url::parse(url)
        .map_err(|_| ProviderError::new("ProviderError", "Invalid models URL"))?;
    let host = target.host_str().unwrap_or_default();
    let host = target
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
    let unreachable = |error: reqwest::Error| {
        let reason = if error.is_timeout() {
            "timed out".into()
        } else if let Some(io_error) = http::io_cause(&error)
            && let Some(errno) = io_error.raw_os_error()
        {
            format!("[Errno {errno}] {}", crate::os_reason(io_error))
        } else {
            "Connection error.".into()
        };
        ProviderError::new("ProviderError", format!("cannot reach {host}: {reason}"))
    };
    // urllib makes one identity-coded request and explicitly closes its socket.
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(20))
        .http1_only()
        .http1_title_case_headers()
        .pool_max_idle_per_host(0)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .retry(reqwest::retry::never());
    if provider.id == "anthropic" {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if provider.billing == "local" {
        builder = builder.no_proxy();
    }
    if let Some(roots) = http::custom_roots(true)? {
        builder = builder.tls_built_in_root_certs(false);
        for root in roots {
            builder = builder.add_root_certificate(root);
        }
    }
    let client = builder.build().map_err(unreachable)?;
    let mut request = match body {
        Some(body) => client.post(target).json(body),
        None => client.get(target),
    }
    .header("Accept-Encoding", "identity")
    .header("User-Agent", "deslopify-me")
    .header("Accept", "application/json")
    .header("Connection", "close");
    if provider.id == "anthropic" {
        request = request
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01");
    } else if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    let response = request.send().map_err(unreachable)?;
    let status = response.status();
    if !status.is_success() {
        let message = if matches!(status.as_u16(), 401 | 403) {
            format!(
                "HTTP {status} from {host}. Check {} if your account requires a key.",
                provider
                    .env
                    .first()
                    .copied()
                    .unwrap_or("the server credentials")
            )
        } else {
            format!("HTTP {} from {host}", status.as_u16())
        };
        return Err(ProviderError {
            status_code: Some(status.as_u16()),
            ..ProviderError::new("ProviderError", message)
        });
    }
    let bytes = response.bytes().map_err(unreachable)?;
    let payload = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|_| ProviderError::new("ProviderError", format!("{host} did not return JSON")))?;
    Ok(payload)
}

pub(crate) fn writer_generators(
    members: impl IntoIterator<Item = Member>,
    system: Option<&str>,
    profile: &str,
) -> Result<indexmap::IndexMap<String, ChatGenerator>, ProviderError> {
    members
        .into_iter()
        .map(|member| {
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
