//! Model discovery, catalog parsing, and provider-specific metadata.

use super::{
    OPENROUTER, Provider, ProviderError, ReasoningCapabilities, fixture_base, fixture_ollama_base,
    fixture_openrouter_base, http, numeric, ollama_reasoning, provider, truthy, value_text,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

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

/// A price already in USD per million tokens.
fn rate(value: &Value) -> Option<f64> {
    numeric(value).filter(|n| n.is_finite() && *n >= 0.0)
}

pub fn parse_models(provider: &Provider, payload: &Value) -> Vec<ModelInfo> {
    let list = if payload.is_object() {
        &payload["data"]
    } else {
        payload
    };
    // Ollama Cloud lists each model's context window in a separate `models` array.
    let ollama_contexts: HashMap<&str, i64> = payload["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            Some((
                model["slug"].as_str()?,
                model["context_window"].as_i64().filter(|n| *n > 0)?,
            ))
        })
        .collect();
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
            if matches!(provider.id, OPENROUTER | "groq" | "opencode-go") && truthy(&model["name"])
            {
                info.name = value_text(&model["name"]);
            }
            match provider.id {
                OPENROUTER | "groq" => {
                    info.context = if provider.id == "groq" && truthy(&model["context_window"]) {
                        model["context_window"].as_i64()
                    } else {
                        model["context_length"].as_i64()
                    };
                    info.price_in = per_million(&model["pricing"]["prompt"]);
                    info.price_out = per_million(&model["pricing"]["completion"]);
                }
                "opencode-go" => {
                    info.context = model["limit"]["context"].as_i64().filter(|n| *n > 0);
                    // List prices, which set how fast each call uses up the plan's allowance.
                    info.price_in = rate(&model["cost"]["text"]["input"]["price"]);
                    info.price_out = rate(&model["cost"]["text"]["output"]["price"]);
                }
                _ => info.context = ollama_contexts.get(info.id.as_str()).copied(),
            }
            Some(info)
        })
        .collect();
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
    let mut models = if let Some(cli) = provider.cli {
        let mut models: Vec<_> = cli
            .served_models()
            .unwrap_or_default()
            .into_iter()
            .map(|served| {
                let mut info = ModelInfo::new(provider.id, served.id);
                info.name = served.name;
                info.context = served.context;
                (info.price_in, info.price_out) = served.price.unzip();
                info
            })
            .collect();
        models.sort_by_cached_key(|info| info.id.to_lowercase());
        models.dedup_by(|a, b| a.id == b.id);
        models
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
            format!("{}/models", provider.base_url)
        } else {
            provider.models_url.into()
        };
        match list_models_at(provider, &url, &provider.key().unwrap_or_default()) {
            Ok(mut models) => {
                if provider.id == "ollama-local" {
                    add_local_contexts(provider, &url, &mut models);
                }
                models
            }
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
    if (models.is_empty() || provider.cli.is_some())
        && let Some(id) = provider.default_model
        && !models.iter().any(|info| info.id == id)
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

/// Local Ollama gives each model's context window only in its details.
pub(super) fn add_local_contexts(provider: &Provider, models_url: &str, models: &mut [ModelInfo]) {
    let Some(base) = models_url.strip_suffix("/v1/models") else {
        return;
    };
    let url = format!("{base}/api/show");
    for model in models {
        let body = serde_json::json!({"model": model.id});
        if let Ok(show) = catalog_json(provider, &url, "", Some(&body)) {
            model.context = show_context(&show);
        }
    }
}

/// The model's maximum context from Ollama's `/api/show`, stored under its architecture.
pub(super) fn show_context(show: &Value) -> Option<i64> {
    let info = &show["model_info"];
    let architecture = info["general.architecture"].as_str().unwrap_or_default();
    info[format!("{architecture}.context_length")]
        .as_i64()
        .filter(|n| *n > 0)
}

pub(super) fn catalog_json(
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
    if !key.is_empty() {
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
