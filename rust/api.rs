//! The local HTTP service that owns editing runs.

use crate::{engine::Snapshot, providers::Member, runner};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::blocking::{Client as HttpClient, RequestBuilder};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    future::Future,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::sync::oneshot;
use uuid::Uuid;

pub(crate) const EDITING_PROFILE: &str = "academic";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRun {
    pub text: String,
    /// When omitted, use the locally saved helpers.
    pub team: Option<Vec<Member>>,
    /// Applies when an explicit team is supplied.
    pub backup: Option<Member>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunCreated {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunStatus {
    pub snapshot: Snapshot,
    pub running: bool,
    #[serde(with = "path_wire")]
    pub run_folder: PathBuf,
}

mod path_wire {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::path::{Path, PathBuf};

    pub fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::arguments::display(path))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        let path = String::deserialize(deserializer)?;
        Ok(crate::arguments::path(&path))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunResult {
    pub text: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopMode {
    AfterRound,
    Now,
}

#[derive(Deserialize, Serialize)]
struct StopRequest {
    mode: StopMode,
}

type ApiError = (StatusCode, Json<Value>);
type ApiResult<T> = Result<T, ApiError>;

fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({"error": message.into()})))
}

struct Entry {
    run: runner::Run,
    result: Option<RunResult>,
}

impl Entry {
    fn settle(&mut self) {
        if self.result.is_none() && !self.run.alive() {
            let error = self.run.finish().err();
            self.result = Some(RunResult {
                text: self.run.output(),
                error,
            });
        }
    }
}

#[derive(Default)]
struct RunDefaults {
    study: Option<(Value, PathBuf)>,
}

struct Service {
    authorization: String,
    defaults: RunDefaults,
    runs: Mutex<HashMap<String, Entry>>,
}

impl Drop for Service {
    fn drop(&mut self) {
        let runs = self
            .runs
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        for entry in runs.values() {
            entry.run.state.request_abort();
        }
        for entry in runs.values_mut() {
            let _ = entry.run.finish();
        }
    }
}

fn router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/v1/runs", post(create_run))
        .route("/v1/runs/{id}", get(run_status).delete(forget_run))
        .route("/v1/runs/{id}/stop", post(stop_run))
        .route("/v1/runs/{id}/result", get(run_result))
        .route("/v1/checks", post(check_edit))
        .route(
            "/v1/health",
            get(|| async { Json(json!({"status": "ok"})) }),
        )
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(service.clone(), authorize))
        .with_state(service)
}

async fn authorize(State(service): State<Arc<Service>>, request: Request, next: Next) -> Response {
    if request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        != Some(service.authorization.as_str())
    {
        return error(StatusCode::UNAUTHORIZED, "A valid API token is required.").into_response();
    }
    next.run(request).await
}

async fn create_run(
    State(service): State<Arc<Service>>,
    Json(input): Json<StartRun>,
) -> ApiResult<(StatusCode, Json<RunCreated>)> {
    tokio::task::spawn_blocking(move || {
        if input.team.is_none() && input.backup.is_some() {
            return Err(error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Supply a team to specify a backup helper.",
            ));
        }
        let (settings, folder) = if let Some((settings, folder)) = &service.defaults.study {
            (settings.clone(), Some(folder.as_path()))
        } else {
            let mut settings = input
                .team
                .as_deref()
                .map_or_else(runner::load_settings, |team| {
                    runner::editing_settings(team, input.backup.as_ref())
                });
            settings["profile"] = json!(EDITING_PROFILE);
            (settings, None)
        };
        let run = runner::start(&settings, &input.text, folder)
            .map_err(|message| error(StatusCode::UNPROCESSABLE_ENTITY, message))?;
        let id = Uuid::new_v4().to_string();
        service
            .runs
            .lock()
            .expect("run store")
            .insert(id.clone(), Entry { run, result: None });
        Ok((StatusCode::CREATED, Json(RunCreated { id })))
    })
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not start the run.",
        )
    })?
}

async fn run_status(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> ApiResult<Json<RunStatus>> {
    let mut runs = service.runs.lock().expect("run store");
    let entry = runs.get_mut(&id).ok_or_else(run_missing)?;
    entry.settle();
    Ok(Json(RunStatus {
        snapshot: entry.run.state.snapshot(),
        running: entry.result.is_none(),
        run_folder: entry.run.out_dir.clone(),
    }))
}

async fn stop_run(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    Json(request): Json<StopRequest>,
) -> ApiResult<StatusCode> {
    let runs = service.runs.lock().expect("run store");
    let entry = runs.get(&id).ok_or_else(run_missing)?;
    if entry.run.alive() {
        match request.mode {
            StopMode::AfterRound => entry.run.state.request_stop(),
            StopMode::Now => entry.run.state.request_abort(),
        }
    }
    Ok(StatusCode::ACCEPTED)
}

async fn run_result(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> ApiResult<Json<RunResult>> {
    let mut runs = service.runs.lock().expect("run store");
    let entry = runs.get_mut(&id).ok_or_else(run_missing)?;
    entry.settle();
    entry.result.clone().map(Json).ok_or_else(run_pending)
}

async fn forget_run(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let mut runs = service.runs.lock().expect("run store");
    let entry = runs.get_mut(&id).ok_or_else(run_missing)?;
    entry.settle();
    if entry.result.is_none() {
        return Err(run_pending());
    }
    runs.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

fn run_missing() -> ApiError {
    error(StatusCode::NOT_FOUND, "Run not found.")
}

fn run_pending() -> ApiError {
    error(StatusCode::CONFLICT, "The run is still in progress.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckEdit {
    original: String,
    candidate: String,
}

async fn check_edit(Json(input): Json<CheckEdit>) -> ApiResult<Json<Value>> {
    tokio::task::spawn_blocking(move || {
        Json(crate::preservation::report(
            &input.original,
            &input.candidate,
            EDITING_PROFILE,
        ))
    })
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not check the text.",
        )
    })
}

fn listen(port: u16) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

fn serve(
    listener: TcpListener,
    token: String,
    defaults: RunDefaults,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let service = Arc::new(Service {
        authorization: format!("Bearer {token}"),
        defaults,
        runs: Mutex::new(HashMap::new()),
    });
    runtime.block_on(serve_router(listener, router(service), shutdown))
}

async fn serve_router(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}

/// An API listener that Studio starts and stops with its own process.
pub struct LocalServer {
    client: Client,
    shutdown: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl LocalServer {
    pub fn start() -> Result<Self, String> {
        Self::with_defaults(RunDefaults::default())
    }

    /// Isolated service for the frozen reference study's preselected inputs.
    #[cfg(feature = "parity-fixtures")]
    pub fn for_study(settings: Value, run_folder: PathBuf) -> Result<Self, String> {
        Self::with_defaults(RunDefaults {
            study: Some((settings, run_folder)),
        })
    }

    fn with_defaults(defaults: RunDefaults) -> Result<Self, String> {
        let listener = listen(0).map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let client = Client::new(&format!("http://127.0.0.1:{port}"), &token)?;
        let (shutdown, signal) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("deslop-api".into())
            .spawn(move || {
                if let Err(error) = serve(listener, token, defaults, async {
                    let _ = signal.await;
                }) {
                    eprintln!("The editing API stopped: {error}");
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            client,
            shutdown: Some(shutdown),
            worker: Some(worker),
        })
    }

    pub fn client(&self) -> Client {
        self.client.clone()
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Some(signal) = self.shutdown.take() {
            let _ = signal.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Start the standalone API for local callers.
pub fn serve_standalone() -> Result<(), String> {
    let token = std::env::var("DESLOP_API_TOKEN")
        .ok()
        .filter(|token| token.len() >= 32 && token.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("Set DESLOP_API_TOKEN to a generated secret of at least 32 characters.")?;
    let port = std::env::var("DESLOP_API_PORT")
        .unwrap_or_else(|_| "17341".into())
        .parse()
        .map_err(|_| "DESLOP_API_PORT must be a valid TCP port.")?;
    let listener = listen(port).map_err(|error| error.to_string())?;
    eprintln!(
        "Deslop API listening on http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    let mut signals = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
    ])
    .map_err(|error| error.to_string())?;
    let signal_handle = signals.handle();
    let (shutdown, signal) = oneshot::channel();
    let worker = thread::spawn(move || {
        let _ = signals.forever().next();
        let _ = shutdown.send(());
    });
    let result = serve(listener, token, RunDefaults::default(), async {
        let _ = signal.await;
    });
    signal_handle.close();
    let _ = worker.join();
    result.map_err(|error| error.to_string())
}

#[derive(Clone)]
pub struct Client {
    http: HttpClient,
    base: String,
    token: String,
}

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
            base: base.trim_end_matches('/').to_owned(),
            token: token.into(),
        })
    }

    pub fn address(&self) -> &str {
        &self.base
    }

    pub fn start(&self, request: &StartRun) -> Result<RunCreated, String> {
        self.json(
            self.http
                .post(format!("{}/v1/runs", self.base))
                .json(request),
        )
    }

    pub fn status(&self, id: &str) -> Result<RunStatus, String> {
        self.json(self.http.get(self.run_url(id)?))
    }

    pub fn result(&self, id: &str) -> Result<RunResult, String> {
        self.json(self.http.get(format!("{}/result", self.run_url(id)?)))
    }

    pub fn stop(&self, id: &str, mode: StopMode) -> Result<(), String> {
        let request = self
            .http
            .post(format!("{}/stop", self.run_url(id)?))
            .json(&StopRequest { mode });
        self.send(request).map(|_| ())
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        self.send(self.http.delete(self.run_url(id)?)).map(|_| ())
    }

    pub fn check(&self, original: &str, candidate: &str) -> Result<Value, String> {
        self.json(
            self.http
                .post(format!("{}/v1/checks", self.base))
                .json(&json!({"original": original, "candidate": candidate})),
        )
    }

    fn run_url(&self, id: &str) -> Result<String, String> {
        let id = Uuid::parse_str(id).map_err(|_| "Invalid run ID.")?;
        Ok(format!("{}/v1/runs/{id}", self.base))
    }

    fn json<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, String> {
        self.send(request)?
            .json()
            .map_err(|error| format!("Invalid editing API response: {error}"))
    }

    fn send(&self, request: RequestBuilder) -> Result<reqwest::blocking::Response, String> {
        let response = request
            .bearer_auth(&self.token)
            .send()
            .map_err(|error| format!("Could not reach the editing API: {error}"))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let message = response.text().unwrap_or_default();
        let parsed = serde_json::from_str::<Value>(&message).ok();
        Err(parsed
            .as_ref()
            .and_then(|value| value["error"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Editing API returned {status}: {message}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::RunState;
    use std::time::Instant;

    #[test]
    fn status_round_trips_non_utf8_run_folder_bytes() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let folder = PathBuf::from(OsString::from_vec(b"/tmp/run-\xff".to_vec()));
        let status = RunStatus {
            snapshot: Snapshot::default(),
            running: true,
            run_folder: folder.clone(),
        };
        let response = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<RunStatus>(&response)
                .unwrap()
                .run_folder,
            folder
        );
    }

    #[test]
    fn active_run_can_only_be_released_after_its_stop_is_observed() {
        let work = tempfile::tempdir().unwrap();
        let record = work.path().join("input.txt");
        std::fs::write(&record, "Original.").unwrap();
        let state = RunState::new(json!({}), Some(work.path().to_owned()), "Original.");
        state.lock().status = "running".into();
        let run = runner::Run::control_fixture(state, work.path().to_owned());
        let id = Uuid::new_v4().to_string();
        let token = Uuid::new_v4().to_string();
        let app = router(Arc::new(Service {
            authorization: format!("Bearer {token}"),
            defaults: RunDefaults::default(),
            runs: Mutex::new(HashMap::from([(id.clone(), Entry { run, result: None })])),
        }));
        let listener = listen(0).unwrap();
        let client = Client::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            &token,
        )
        .unwrap();
        let (shutdown, signal) = oneshot::channel();
        let worker = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime
                .block_on(serve_router(listener, app, async {
                    let _ = signal.await;
                }))
                .unwrap();
        });
        assert!(client.status(&id).unwrap().running);
        assert!(
            client
                .result(&id)
                .unwrap_err()
                .contains("still in progress")
        );
        assert!(
            client
                .forget(&id)
                .unwrap_err()
                .contains("still in progress")
        );

        client.stop(&id, StopMode::AfterRound).unwrap();
        let status = client.status(&id).unwrap();
        assert!(status.snapshot.stop_requested);
        assert!(!status.snapshot.abort_requested);
        client.stop(&id, StopMode::Now).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let status = client.status(&id).unwrap();
            if !status.running {
                assert!(status.snapshot.abort_requested);
                assert_eq!(status.snapshot.status, "stopped");
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(client.result(&id).unwrap().text, "Best text.");
        client.forget(&id).unwrap();
        assert!(client.status(&id).unwrap_err().contains("Run not found"));
        assert_eq!(std::fs::read_to_string(record).unwrap(), "Original.");
        shutdown.send(()).unwrap();
        worker.join().unwrap();
    }
}
