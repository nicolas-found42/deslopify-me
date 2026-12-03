use super::{EngineError, Scores, report::file_failure, round};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub k: usize,
    pub focus: String,
    pub status: String,
    pub model: String,
    pub label: String,
    pub parent: usize,
    pub text: String,
    pub change: String,
    pub reason: String,
    pub n_fail: Option<usize>,
    pub unit: String,
    pub mean: Option<f64>,
    pub scores: Option<Scores>,
    pub base: String,
    pub raw: String,
    pub started: Option<f64>,
    pub ended: Option<f64>,
    pub reached: String,
}

impl Candidate {
    pub(crate) fn new(
        k: usize,
        focus: &str,
        model: &str,
        label: &str,
        parent: usize,
        unit: &str,
    ) -> Self {
        Self {
            k,
            focus: focus.into(),
            status: "queued".into(),
            model: model.into(),
            label: label.into(),
            parent,
            text: String::new(),
            change: String::new(),
            reason: String::new(),
            n_fail: None,
            unit: unit.into(),
            mean: None,
            scores: None,
            base: String::new(),
            raw: String::new(),
            started: None,
            ended: None,
            reached: "queued".into(),
        }
    }

    pub(crate) fn change_status(&mut self, status: &str) {
        self.status = status.into();
        if matches!(
            status,
            "queued" | "generating" | "checking" | "repairing" | "faithful?" | "scoring"
        ) {
            self.reached = status.into();
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WriterStats {
    pub tries: usize,
    pub valid: usize,
    pub elite: usize,
    pub wins: usize,
    pub errors: usize,
    pub tripped: bool,
    pub cost: f64,
    pub repaired: usize,
    pub timed: usize,
    pub ttft_s: f64,
    pub lat_s: f64,
    pub lat_max: f64,
    pub tok: usize,
    pub gen_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billing: Option<String>,
}

impl WriterStats {
    pub fn cost_text(&self, digits: usize, compact: bool) -> String {
        match self.billing.as_deref() {
            Some("flat") => "plan".into(),
            Some("unmetered") => if compact { "n/a" } else { "not counted" }.into(),
            _ => format!("{}{:.digits$}", if compact { "" } else { "$" }, self.cost),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub cfg: Value,
    pub started: f64,
    pub finished_at: Option<f64>,
    pub elapsed: f64,
    pub status: String,
    pub phase: String,
    pub outcome: String,
    pub success: bool,
    pub outcome_code: String,
    pub evaluation: Value,
    pub evaluation_metadata: Value,
    pub final_validation: Value,
    pub iteration: usize,
    pub text: String,
    pub change: String,
    pub scores: Scores,
    pub prev_scores: Scores,
    pub baseline: Scores,
    pub best_seen: Scores,
    pub cands: Vec<Candidate>,
    pub rounds: Vec<Value>,
    pub cost_jev: f64,
    pub cost_gen: f64,
    pub calls_jev: usize,
    pub calls_gen: usize,
    pub model_stats: IndexMap<String, WriterStats>,
    pub archive: Vec<Value>,
    pub units: Vec<Value>,
    pub lead: usize,
    pub view: Option<usize>,
    pub spotlight: Option<usize>,
    pub diff_mode: String,
    pub prev_text: String,
    pub changed_at: Option<f64>,
    pub win: Value,
    pub n_units: usize,
    pub n_frozen: usize,
    pub n_params: usize,
    pub source_text: String,
    pub funnel: IndexMap<String, usize>,
    pub logq: VecDeque<(f64, String, String)>,
    pub stop_requested: bool,
    pub abort_requested: bool,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    output: Mutex<()>,
    event_failure: Mutex<Option<EngineError>>,
    stop: AtomicBool,
    abort: AtomicBool,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    started: f64,
}

#[derive(Clone)]
pub struct RunState {
    pub out_dir: Option<PathBuf>,
    shared: Arc<Shared>,
}

pub(crate) fn wall_time() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

impl RunState {
    pub fn new(cfg: Value, out_dir: Option<PathBuf>, source_text: &str) -> Self {
        Self::with_clock(cfg, out_dir, source_text, wall_time)
    }

    pub fn with_clock(
        cfg: Value,
        out_dir: Option<PathBuf>,
        source_text: &str,
        clock: impl Fn() -> f64 + Send + Sync + 'static,
    ) -> Self {
        let started = clock();
        Self {
            out_dir,
            shared: Arc::new(Shared {
                snapshot: Mutex::new(Snapshot {
                    cfg,
                    started,
                    finished_at: None,
                    elapsed: 0.0,
                    status: "starting".into(),
                    phase: "starting".into(),
                    outcome: String::new(),
                    success: false,
                    outcome_code: "INCOMPLETE".into(),
                    evaluation: json!({}),
                    evaluation_metadata: json!({}),
                    final_validation: json!({}),
                    iteration: 0,
                    text: String::new(),
                    change: String::new(),
                    scores: Scores::new(),
                    prev_scores: Scores::new(),
                    baseline: Scores::new(),
                    best_seen: Scores::new(),
                    cands: Vec::new(),
                    rounds: Vec::new(),
                    cost_jev: 0.0,
                    cost_gen: 0.0,
                    calls_jev: 0,
                    calls_gen: 0,
                    model_stats: IndexMap::new(),
                    archive: Vec::new(),
                    units: Vec::new(),
                    lead: 0,
                    view: None,
                    spotlight: None,
                    diff_mode: "source".into(),
                    prev_text: String::new(),
                    changed_at: None,
                    win: json!({}),
                    n_units: 1,
                    n_frozen: 0,
                    n_params: 0,
                    source_text: source_text.into(),
                    funnel: IndexMap::new(),
                    logq: VecDeque::with_capacity(300),
                    stop_requested: false,
                    abort_requested: false,
                }),
                output: Mutex::new(()),
                event_failure: Mutex::new(None),
                stop: AtomicBool::new(false),
                abort: AtomicBool::new(false),
                clock: Box::new(clock),
                started,
            }),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.lock().clone();
        snapshot.elapsed = snapshot.finished_at.unwrap_or_else(|| self.now()) - snapshot.started;
        snapshot.stop_requested = self.stop_requested();
        snapshot.abort_requested = self.abort_requested();
        snapshot
    }

    pub fn elapsed(&self) -> f64 {
        self.lock().finished_at.unwrap_or_else(|| self.now()) - self.shared.started
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Snapshot> {
        self.shared
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn now(&self) -> f64 {
        (self.shared.clock)()
    }

    pub fn request_stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    pub fn request_abort(&self) {
        self.request_stop();
        self.shared.abort.store(true, Ordering::Relaxed);
    }

    pub fn stop_requested(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }

    pub fn abort_requested(&self) -> bool {
        self.shared.abort.load(Ordering::Relaxed)
    }

    pub fn set_view(&self, view: Option<usize>) {
        self.lock().view = view;
    }

    pub fn set_spotlight(&self, spotlight: Option<usize>) {
        self.lock().spotlight = spotlight;
    }

    pub fn set_diff_mode(&self, mode: &str) {
        self.lock().diff_mode = mode.into();
    }

    pub(crate) fn update_candidate(&self, candidate: &Candidate) {
        if let Some(current) = self.lock().cands.get_mut(candidate.k) {
            // Streaming can add bytes while the search records milestones for a try.
            let mut updated = candidate.clone();
            if updated.raw.is_empty() {
                updated.raw.clone_from(&current.raw);
            }
            *current = updated;
        }
    }

    pub(crate) fn stream(&self, key: usize, fragment: &str) {
        if let Some(candidate) = self.lock().cands.get_mut(key) {
            candidate.raw.push_str(fragment);
        }
    }

    pub(crate) fn clear_stream(&self, key: usize) {
        if let Some(candidate) = self.lock().cands.get_mut(key) {
            candidate.raw.clear();
        }
    }

    pub fn log(&self, message: impl Into<String>, style: &str) {
        let message = message.into();
        let elapsed = self.now() - self.shared.started;
        {
            let mut state = self.lock();
            if state.logq.len() == 300 {
                state.logq.pop_front();
            }
            state
                .logq
                .push_back((elapsed, message.clone(), style.into()));
        }
        self.event("log", json!({"msg": message}));
    }

    pub fn event(&self, kind: &str, details: Value) {
        if let Some(folder) = &self.out_dir {
            let now = self.now();
            let mut record = Map::new();
            record.insert("t".into(), json!(round(now - self.shared.started, 2)));
            record.insert("ts".into(), json!(round(now, 2)));
            record.insert("kind".into(), json!(kind));
            if let Value::Object(details) = details {
                record.extend(details);
            }
            let record = Value::Object(record);
            let line = if kind == "run_start" {
                crate::json::dumps_counts(&record, None, false)
            } else {
                crate::json::dumps(&record, None, false)
            };
            let _write = self
                .shared
                .output
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let path = folder.join("events.jsonl");
            let result = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut file| writeln!(file, "{line}"));
            if let Err(error) = result {
                self.shared
                    .event_failure
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .get_or_insert_with(|| file_failure(&path, error));
            }
        }
    }

    pub(crate) fn check_events(&self) -> Result<(), EngineError> {
        let failure = self
            .shared
            .event_failure
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match failure.as_ref() {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    pub(crate) fn count(&self, key: &str, count: usize) {
        *self.lock().funnel.entry(key.into()).or_default() += count;
    }

    pub(crate) fn add_cost(&self, cost: f64, model: Option<&str>) {
        let mut state = self.lock();
        match model {
            Some(model) => {
                state.cost_gen += cost;
                state.calls_gen += 1;
                if let Some(stats) = state.model_stats.get_mut(model) {
                    stats.cost += cost;
                }
            }
            None => {
                state.cost_jev += cost;
                state.calls_jev += 1;
            }
        }
    }
}
