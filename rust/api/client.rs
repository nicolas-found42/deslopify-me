//! Blocking loopback client for local applications.

use super::{
    HelperTest, ProviderReadiness, RunCreated, RunResult, RunStatus, StartRun, StopMode,
    StopRequest,
};
use crate::providers::{Member, ModelInfo};
use reqwest::{
    StatusCode,
    blocking::{Client as HttpClient, RequestBuilder},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{fmt, time::Duration};
use uuid::Uuid;

#[derive(Clone)]
pub struct Client {
    http: HttpClient,
    base: reqwest::Url,
    token: String,
}

#[derive(Debug)]
pub enum ClientError {
    InvalidRunId,
    Transport(reqwest::Error),
    InvalidResponse(reqwest::Error),
    Http { status: StatusCode, message: String },
}

impl ClientError {
    pub fn status(&self) -> Option<StatusCode> {
        match self {
            Self::Http { status, .. } => Some(*status),
            _ => None,
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRunId => f.write_str("Invalid run ID."),
            Self::Transport(err) => write!(f, "Could not reach the editing API: {err}"),
            Self::InvalidResponse(err) => write!(f, "Invalid editing API response: {err}"),
            Self::Http { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for ClientError {}

impl Client {
    pub fn new(base: &str, token: &str) -> Result<Self, String> {
        let addr = reqwest::Url::parse(base).map_err(|_| "Invalid editing API address.")?;
        if addr.scheme() != "http"
            || addr.host_str() != Some("127.0.0.1")
            || !addr.username().is_empty()
            || addr.password().is_some()
            || addr.path() != "/"
            || addr.query().is_some()
            || addr.fragment().is_some()
        {
            return Err("Use a loopback HTTP API address such as http://127.0.0.1:17341.".into());
        }
        let http = HttpClient::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(4))
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            http,
            base: addr,
            token: token.into(),
        })
    }

    pub fn address(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    pub fn start(&self, request: &StartRun) -> Result<RunCreated, ClientError> {
        self.json(
            self.http
                .post(format!("{}/v1/runs", self.address()))
                .json(request),
        )
    }

    pub fn start_with_id(&self, id: Uuid, request: &StartRun) -> Result<RunCreated, ClientError> {
        self.json(
            self.http
                .put(format!("{}/v1/runs/{id}", self.address()))
                .json(request),
        )
    }

    pub fn status(&self, id: &str) -> Result<RunStatus, ClientError> {
        self.json(self.http.get(self.run_url(id)?))
    }

    pub fn result(&self, id: &str) -> Result<RunResult, ClientError> {
        self.json(self.http.get(format!("{}/result", self.run_url(id)?)))
    }

    pub fn stop(&self, id: &str, mode: StopMode) -> Result<(), ClientError> {
        let request = self
            .http
            .post(format!("{}/stop", self.run_url(id)?))
            .json(&StopRequest { mode });
        self.send(request).map(|_| ())
    }

    pub fn forget(&self, id: &str) -> Result<(), ClientError> {
        self.send(self.http.delete(self.run_url(id)?)).map(|_| ())
    }

    pub fn check(&self, original: &str, candidate: &str) -> Result<Value, ClientError> {
        self.json(
            self.http
                .post(format!("{}/v1/checks", self.address()))
                .json(&json!({"original": original, "candidate": candidate})),
        )
    }

    pub fn providers(&self) -> Result<Vec<ProviderReadiness>, ClientError> {
        self.json(self.http.get(format!("{}/v1/providers", self.address())))
    }

    pub fn models(&self, provider: &str, refresh: bool) -> Result<Vec<ModelInfo>, ClientError> {
        self.json(
            self.http
                .get(self.provider_url(provider, "models"))
                .query(&[("refresh", refresh)])
                .timeout(Duration::from_secs(60)),
        )
    }

    pub fn reasoning(&self, provider: &str, model: &str) -> Result<Option<ModelInfo>, ClientError> {
        self.json(
            self.http
                .get(self.provider_url(provider, "reasoning"))
                .query(&[("model", model)])
                .timeout(Duration::from_secs(60)),
        )
    }

    pub fn test_helper(&self, member: &Member) -> Result<HelperTest, ClientError> {
        self.json(
            self.http
                .post(format!("{}/v1/helpers/test", self.address()))
                .json(member)
                .timeout(Duration::from_secs(200)),
        )
    }

    fn provider_url(&self, provider: &str, resource: &str) -> reqwest::Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("loopback HTTP base has a path")
            .pop_if_empty()
            .extend(["v1", "providers", provider, resource]);
        url
    }

    fn run_url(&self, id: &str) -> Result<String, ClientError> {
        let id = Uuid::parse_str(id).map_err(|_| ClientError::InvalidRunId)?;
        Ok(format!("{}/v1/runs/{id}", self.address()))
    }

    fn json<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, ClientError> {
        self.send(request)?
            .json()
            .map_err(ClientError::InvalidResponse)
    }

    fn send(&self, request: RequestBuilder) -> Result<reqwest::blocking::Response, ClientError> {
        let response = request
            .bearer_auth(&self.token)
            .send()
            .map_err(ClientError::Transport)?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let message = response.text().unwrap_or_default();
        let parsed = serde_json::from_str::<Value>(&message).ok();
        let message = parsed
            .as_ref()
            .and_then(|value| value["error"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Editing API returned {status}: {message}"));
        Err(ClientError::Http { status, message })
    }
}
