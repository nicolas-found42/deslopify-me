use super::{
    DEFAULT_JUDGE, NATIVE_CLIENT, NATIVE_EVALUATOR_VERSION, ProviderError, TRUSTED_JEV_ORIGIN,
    chat::redact, fixture_openrouter_base, http, numeric, python_repr, python_str, truthy,
};
use reqwest::Client;
use reqwest::header::HeaderMap;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

pub const NATIVE_EVALUATOR_ADAPTER: &str = TRUSTED_JEV_ORIGIN;
pub const FIXTURE_JEV_ORIGIN: &str = "typesafe_rust_fixture";
pub const DIAGNOSTIC_JEV_ORIGIN: &str = "typesafe_rust_diagnostic";

#[derive(Clone, Copy, Eq, PartialEq)]
enum EndpointRoute {
    Production,
    Fixture,
    Diagnostic,
}

pub const PRODUCTION_JEV_ENDPOINT: &str = "https://openrouter.ai/api/v1/systemone";
use crate::battery::evaluation::SCHEMA_VERSION;

#[derive(serde::Serialize)]
pub(super) struct ScoreBinding<'a> {
    pub sequence: usize,
    pub stage: &'a str,
    pub source_hash: &'a str,
    pub candidate_hash: &'a str,
}

pub fn noul(instructions: Value, criteria: Value) -> Value {
    question("noul", instructions, criteria)
}
pub fn choice(instructions: Value, criteria: Value) -> Value {
    question("choice", instructions, criteria)
}
pub fn score(instructions: Value, criteria: Value) -> Value {
    question("score", instructions, criteria)
}

fn question(kind: &str, instructions: Value, criteria: Value) -> Value {
    let mut question = Map::from_iter([("type".into(), json!(kind))]);
    if !instructions.is_null() {
        question.insert("instructions".into(), instructions);
    }
    if !criteria.is_null() {
        question.insert("criteria".into(), criteria);
    }
    Value::Object(question)
}

#[derive(Clone, Debug)]
pub struct JevResponse {
    pub raw: Value,
    pub id: String,
    pub model: String,
}

impl JevResponse {
    pub fn answers(&self) -> &Map<String, Value> {
        self.raw["answers"]
            .as_object()
            .expect("validated Jev response")
    }

    pub fn cost(&self) -> Result<f64, ProviderError> {
        numeric(&self.raw["usage"]["cost"]).filter(|cost| cost.is_finite() && *cost >= 0.0)
            .ok_or_else(|| ProviderError::new("CostUnavailable", "Provider cost is missing or invalid; stopping rather than assuming a free request"))
    }
}

pub struct JevClient {
    client: Client,
    key: String,
    endpoint: String,
    route: EndpointRoute,
    model: String,
    request_dir: Option<PathBuf>,
    request_number: AtomicUsize,
    max_request_tokens: usize,
    max_state_question_tokens: usize,
    served_models: Mutex<BTreeSet<String>>,
}

impl JevClient {
    pub fn new(
        key: &str,
        model: &str,
        request_dir: Option<PathBuf>,
    ) -> Result<Self, ProviderError> {
        match fixture_openrouter_base()? {
            Some(base_url) => Self::at(key, model, request_dir, &base_url),
            None => Self::connect(
                key,
                model,
                request_dir,
                PRODUCTION_JEV_ENDPOINT,
                EndpointRoute::Production,
            ),
        }
    }

    /// Explicit endpoint injection always produces diagnostic evidence.
    /// The base URL precedes `/v1/systemone`, as in the TypeSafe SDK.
    pub fn at(
        key: &str,
        model: &str,
        request_dir: Option<PathBuf>,
        base_url: &str,
    ) -> Result<Self, ProviderError> {
        let endpoint = format!("{}/v1/systemone", base_url.trim_end_matches('/'));
        Self::connect(key, model, request_dir, &endpoint, EndpointRoute::Fixture)
    }

    fn connect(
        key: &str,
        model: &str,
        request_dir: Option<PathBuf>,
        endpoint: &str,
        route: EndpointRoute,
    ) -> Result<Self, ProviderError> {
        let invalid_url = || {
            ProviderError::new(
                "TypeSafeError",
                "Evaluator endpoint must be an HTTP or HTTPS URL without credentials, query, or fragment",
            )
        };
        let url = reqwest::Url::parse(endpoint).map_err(|_| invalid_url())?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid_url());
        }
        let key = key.trim();
        if key.is_empty() {
            return Err(ProviderError::new(
                "TypeSafeError",
                "No API key was provided. Pass api_key or set the TYPESAFE_API_KEY environment variable.",
            ));
        }
        if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(ProviderError::new(
                "TypeSafeError",
                "API key must contain only printable ASCII characters without whitespace.",
            ));
        }
        Ok(Self {
            client: http::client_builder(Duration::from_secs(10), 20)?
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(transport_error)?,
            key: key.to_owned(),
            endpoint: url.to_string(),
            route,
            model: model.to_owned(),
            request_dir,
            request_number: AtomicUsize::new(0),
            max_request_tokens: 60000,
            max_state_question_tokens: 30000,
            served_models: Mutex::new(BTreeSet::new()),
        })
    }

    pub fn with_budgets(
        mut self,
        max_request_tokens: usize,
        max_state_question_tokens: usize,
    ) -> Self {
        self.max_request_tokens = max_request_tokens;
        self.max_state_question_tokens = max_state_question_tokens;
        self
    }

    pub fn with_request_dir(&self, request_dir: Option<PathBuf>) -> Self {
        Self {
            client: self.client.clone(),
            key: self.key.clone(),
            endpoint: self.endpoint.clone(),
            route: self.route,
            model: self.model.clone(),
            request_dir,
            request_number: AtomicUsize::new(0),
            max_request_tokens: self.max_request_tokens,
            max_state_question_tokens: self.max_state_question_tokens,
            served_models: Mutex::new(BTreeSet::new()),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn evidence_origin(&self) -> &'static str {
        match self.route {
            EndpointRoute::Production if self.model == DEFAULT_JUDGE => TRUSTED_JEV_ORIGIN,
            EndpointRoute::Fixture => FIXTURE_JEV_ORIGIN,
            _ => DIAGNOSTIC_JEV_ORIGIN,
        }
    }

    pub(super) fn diagnostic(&mut self) {
        if self.route == EndpointRoute::Production {
            self.route = EndpointRoute::Diagnostic;
        }
    }

    pub fn served_models(&self) -> Vec<String> {
        self.served_models.lock().unwrap().iter().cloned().collect()
    }

    pub async fn batches(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<Vec<JevResponse>, ProviderError> {
        self.batches_with_receipt(state, questions, None).await
    }

    pub(super) async fn batches_with_receipt(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
        binding: Option<&ScoreBinding<'_>>,
    ) -> Result<Vec<JevResponse>, ProviderError> {
        let batches = crate::battery::evaluation::question_batches(
            state,
            questions,
            self.max_request_tokens,
            self.max_state_question_tokens,
        )
        .map_err(|message| {
            let name = if message.contains("context budget;") {
                "ContextBudgetExceeded"
            } else {
                "ValueError"
            };
            ProviderError::new(name, message)
        })?;
        let mut responses = Vec::with_capacity(batches.len());
        for batch in batches {
            responses.push(
                self.ask_with_receipt(
                    state,
                    batch.as_object().expect("batched questions mapping"),
                    binding,
                )
                .await?,
            );
        }
        Ok(responses)
    }

    pub fn ask(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<JevResponse, ProviderError> {
        super::blocking(self.ask_async(state, questions))
    }

    pub async fn ask_async(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<JevResponse, ProviderError> {
        self.ask_with_receipt(state, questions, None).await
    }

    async fn ask_with_receipt(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
        binding: Option<&ScoreBinding<'_>>,
    ) -> Result<JevResponse, ProviderError> {
        let request_number = self.request_number.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(dir) = &self.request_dir {
            fs::create_dir_all(dir).map_err(io_error)?;
            let mut receipt = json!({
                "model": self.model,
                "schema_version": SCHEMA_VERSION,
                "state": state,
                "questions": questions,
                "evaluator_adapter": NATIVE_EVALUATOR_ADAPTER,
                "evidence_origin": self.evidence_origin(),
                "sdk_version": NATIVE_EVALUATOR_VERSION,
                "evaluator_endpoint": self.endpoint,
            });
            if let Some(binding) = binding {
                receipt["score_binding"] = json!(binding);
            }
            self.log_request(request_number, "request", &receipt)?;
        }
        validate_questions(questions)?;
        let body = json!({"state": state, "model": self.model, "questions": questions});
        let raw = self.send(&body).await?;
        self.log_request(request_number, "response", &raw)?;

        let answers = raw["answers"]
            .as_object()
            .ok_or_else(|| evaluation_error("Evaluator response has no typed answers mapping"))?;
        if answers.len() != questions.len()
            || !questions.keys().all(|key| answers.contains_key(key))
        {
            return Err(evaluation_error(
                "Evaluator answer IDs do not exactly match the requested questions",
            ));
        }
        let model = raw["model"]
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                evaluation_error("Evaluator response omitted the served model version")
            })?;
        {
            let mut served = self.served_models.lock().unwrap();
            served.insert(model.to_owned());
            if served.len() > 1 {
                return Err(evaluation_error(
                    "Evaluator model changed during this run; results require a fresh evaluation",
                ));
            }
        }
        let versioned = self.model.rsplit_once('-').is_some_and(|(_, part)| {
            part.len() == 8 && part.bytes().all(|byte| byte.is_ascii_digit())
        });
        let normalize = |name: &str| name.strip_prefix("typesafe/").unwrap_or(name).to_owned();
        if versioned && normalize(model) != normalize(&self.model) {
            return Err(evaluation_error(format!(
                "Evaluator served {}, not the pinned model {}",
                python_repr(model),
                python_repr(&self.model)
            )));
        }
        let id = if truthy(&raw["id"]) {
            python_str(&raw["id"])
        } else {
            request_number.to_string()
        };
        Ok(JevResponse {
            model: model.to_owned(),
            id,
            raw,
        })
    }

    /// The benchmark Lab interprets IDs and model names using its own receipt policy.
    pub fn ask_lab(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<Value, ProviderError> {
        super::blocking(self.ask_lab_async(state, questions))
    }

    pub async fn ask_lab_async(
        &self,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<Value, ProviderError> {
        validate_questions(questions)?;
        let body = json!({"state": state, "model": self.model, "questions": questions});
        self.send(&body).await
    }

    fn log_request(
        &self,
        number: usize,
        direction: &str,
        payload: &Value,
    ) -> Result<(), ProviderError> {
        if let Some(dir) = &self.request_dir {
            let bytes = crate::json::dumps(payload, Some(2), false);
            fs::write(dir.join(format!("{number:05}-{direction}.json")), bytes)
                .map_err(io_error)?;
        }
        Ok(())
    }

    async fn send(&self, payload: &Value) -> Result<Value, ProviderError> {
        let started = Instant::now();
        for attempt in 0..=2 {
            match self.send_attempt(payload, attempt).await {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let retryable = matches!(
                        error.name,
                        "TypeSafeAPIConnectionError" | "TypeSafeAPITimeoutError"
                    ) || matches!(error.status_code, Some(408 | 429 | 500..=599));
                    if !retryable || attempt >= 2 {
                        return Err(error);
                    }
                    let delay = sdk_retry_after(&error.rate_headers).unwrap_or_else(|| {
                        let exponential = 0.5 * 2_f64.powi(attempt as i32);
                        (exponential * (1.0 - rand::random::<f64>() * 0.25) * 1000.0)
                            .round_ties_even()
                            / 1000.0
                    });
                    if started.elapsed().as_secs_f64() + delay >= 20.0 {
                        return Err(error);
                    }
                    tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                }
            }
        }
        unreachable!("retry count bounded")
    }

    async fn send_attempt(&self, payload: &Value, attempt: usize) -> Result<Value, ProviderError> {
        let mut request = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.key)
            .header("Accept", "application/json")
            .header("User-Agent", NATIVE_CLIENT)
            .header("X-TypeSafe-SDK", NATIVE_CLIENT)
            .header("X-TypeSafe-Runtime", runtime_header())
            .json(payload);
        if attempt > 0 {
            request = request.header("X-TypeSafe-Retry-Count", attempt.to_string());
        }
        let response = request.send().await.map_err(transport_error)?;
        let status = response.status();
        let headers = response.headers().clone();
        let mut body = http::body(response).await.map_err(body_error)?;
        let mut bytes = Vec::new();
        body.read_to_end(&mut bytes).await.map_err(body_error)?;
        if !status.is_success() {
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
            let detail = error_detail(&body).unwrap_or_else(|| {
                if body.is_null() || bytes.is_empty() {
                    return "status code (no body)".into();
                }
                let text = body
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| body.to_string());
                if text.chars().count() > 200 {
                    text.chars().take(200).chain(['…']).collect()
                } else {
                    text
                }
            });
            return Err(self.http_error(
                status.as_u16(),
                &headers,
                status_error_type(status.as_u16()),
                detail,
            ));
        }

        let invalid = |path: &str| {
            self.http_error(
                status.as_u16(),
                &headers,
                "TypeSafeAPIResponseValidationError",
                format!("Invalid response data at {}.", python_repr(path)),
            )
        };
        let raw: Value = serde_json::from_slice(&bytes).map_err(|_| invalid(""))?;
        if let Err(path) = validate_sdk_answer(&raw) {
            return Err(invalid(&path));
        }
        Ok(raw)
    }

    fn http_error(
        &self,
        status: u16,
        headers: &HeaderMap,
        kind: &'static str,
        detail: String,
    ) -> ProviderError {
        let mut message = format!("POST {}: {status} {detail}", self.endpoint);
        if let Some(id) = headers
            .get("x-typesafe-request-id")
            .and_then(|value| value.to_str().ok())
        {
            message.push_str(&format!(" (request_id={id})"));
        }
        ProviderError::from_http(status, headers, kind, redact(&message, &self.key))
    }
}

fn validate_questions(questions: &Map<String, Value>) -> Result<(), ProviderError> {
    let invalid = |message| ProviderError::new("TypeSafeError", message);
    if questions.is_empty() {
        return Err(invalid("At least one question is required.".into()));
    }
    for (key, question) in questions {
        let kind = question["type"].as_str().filter(|name| !name.is_empty())
            .ok_or_else(|| invalid(format!(r#"Question "{key}" must be a question object or a dictionary with a nonempty string "type"."#)))?;
        if matches!(kind, "choice" | "score") && question.get("criteria").is_none() {
            return Err(invalid(format!(r#"Question "{key}" requires "criteria"."#)));
        }
        if kind == "score" && !truthy(&question["criteria"]) {
            return Err(invalid(format!(
                r#"Score question "{key}" has no criteria; at least one score is required."#
            )));
        }
    }
    Ok(())
}

fn validate_sdk_answer(raw: &Value) -> Result<(), String> {
    if !raw.is_object() {
        return Err("".into());
    }
    // The SDK inspects each answer tag before validating the complete response.
    if let Some(answers) = raw["answers"].as_object() {
        for (key, answer) in answers {
            if !answer["type"].is_string() {
                return Err(format!("answers.{key}.type"));
            }
        }
    }
    if !raw["model"].is_string() {
        return Err("model".into());
    }
    if !raw["usage"].is_object() {
        return Err("usage".into());
    }
    for field in ["input_tokens", "output_tokens"] {
        let count = &raw["usage"][field];
        if !count.is_null() && !count.is_i64() && !count.is_u64() {
            return Err(format!("usage.{field}"));
        }
    }
    if let Some(answers) = raw["answers"].as_object() {
        for (key, answer) in answers {
            let invalid = |field| Err(format!("answers.{key}.{field}"));
            let kind = answer["type"].as_str().unwrap_or_default();
            match kind {
                "noul" if !answer["noul"].is_number() => return invalid("noul"),
                "choice" | "score" => {
                    if kind == "choice" && !answer["choice"].is_string() {
                        return invalid("choice");
                    }
                    if kind == "score" && !answer["score"].is_number() {
                        return invalid("score");
                    }
                    if !answer["confidence"].is_number() {
                        return invalid("confidence");
                    }
                    if kind == "score" {
                        let legend = answer["legend"]
                            .as_object()
                            .ok_or_else(|| format!("answers.{key}.legend"))?;
                        for (position, description) in legend {
                            if position.parse::<i64>().is_err()
                                || !(description.is_string()
                                    || description.is_array()
                                    || description.is_object())
                            {
                                return invalid("legend");
                            }
                        }
                    }
                    let probabilities = answer["probabilities"]
                        .as_object()
                        .ok_or_else(|| format!("answers.{key}.probabilities"))?;
                    for (position, value) in probabilities {
                        if !value.is_number()
                            || (kind == "score" && position.parse::<i64>().is_err())
                        {
                            return Err(format!("answers.{key}.probabilities.{position}"));
                        }
                    }
                }
                _ => {}
            }
        }
    } else if raw.get("answers").is_some() {
        return Err("answers".into());
    }
    Ok(())
}

fn error_detail(body: &Value) -> Option<String> {
    let detail = &body["detail"];
    let error = &body["error"];
    let text = body
        .as_str()
        .or_else(|| error.as_str())
        .or_else(|| error["message"].as_str())
        .or_else(|| body["message"].as_str())
        .or_else(|| detail.as_str())
        .or_else(|| detail["message"].as_str());
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        return Some(text.into());
    }
    let errors: Vec<_> = detail
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let message = entry["msg"].as_str()?;
            let path = entry["loc"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|value| value.as_str() != Some("body"))
                .map(python_str)
                .collect::<Vec<_>>()
                .join(".");
            Some(if path.is_empty() {
                message.to_owned()
            } else {
                format!("{path}: {message}")
            })
        })
        .collect();
    (!errors.is_empty()).then(|| errors.join("; "))
}

fn runtime_header() -> String {
    let (os, arch) = if cfg!(target_os = "macos") {
        (
            "darwin",
            if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                std::env::consts::ARCH
            },
        )
    } else {
        (std::env::consts::OS, std::env::consts::ARCH)
    };
    format!("rust ({os}; {arch})")
}

fn sdk_retry_after(headers: &std::collections::HashMap<String, String>) -> Option<f64> {
    let parse_number = |raw: &str| {
        let raw = raw.trim();
        if raw.is_empty() {
            Some(0.0)
        } else {
            raw.parse::<f64>().ok()
        }
    };
    if let Some(milliseconds) = headers
        .get("retry-after-ms")
        .and_then(|value| parse_number(value))
        .filter(|delay| delay.is_finite() && *delay >= 0.0)
    {
        return Some(milliseconds / 1000.0);
    }
    let value = headers.get("retry-after")?;
    if let Some(seconds) = parse_number(value) {
        return (seconds.is_finite() && seconds >= 0.0).then_some(seconds);
    }
    let date = httpdate::parse_http_date(value).ok()?;
    Some(
        date.duration_since(std::time::SystemTime::now())
            .unwrap_or_default()
            .as_secs_f64(),
    )
}

fn status_error_type(status: u16) -> &'static str {
    match status {
        400 => "TypeSafeBadRequestError",
        401 => "TypeSafeAuthenticationError",
        403 => "TypeSafePermissionDeniedError",
        404 => "TypeSafeNotFoundError",
        422 => "TypeSafeUnprocessableEntityError",
        429 => "TypeSafeRateLimitError",
        500..=599 => "TypeSafeInternalServerError",
        _ => "TypeSafeAPIError",
    }
}

fn transport_error(error: reqwest::Error) -> ProviderError {
    if error.is_timeout() {
        ProviderError::new(
            "TypeSafeAPITimeoutError",
            "Request timed out (timeout=10.0).",
        )
    } else {
        let refused = http::io_cause(&error).is_some_and(|cause| {
            matches!(
                cause.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::HostUnreachable
            )
        });
        let reason = if refused {
            "Connection error: All connection attempts failed"
        } else {
            "Connection error."
        };
        ProviderError::new("TypeSafeAPIConnectionError", reason)
    }
}

fn body_error(error: std::io::Error) -> ProviderError {
    if http::is_timeout(&error) {
        ProviderError::new(
            "TypeSafeAPITimeoutError",
            "Request timed out (timeout=10.0).",
        )
    } else {
        ProviderError::new("TypeSafeAPIConnectionError", "Connection error.")
    }
}

fn io_error(error: std::io::Error) -> ProviderError {
    ProviderError::new("OSError", error.to_string())
}

pub(super) fn evaluation_error(message: impl Into<String>) -> ProviderError {
    ProviderError::new("EvaluationError", message)
}
