use super::{EngineError, Scores, report::file_failure, round};
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone, Default, Serialize)]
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
            unit: unit.into(),
            reached: "queued".into(),
            ..Self::default()
        }
    }

    pub(crate) fn in_progress(&self) -> bool {
        Self::status_in_progress(&self.status)
    }

    pub(crate) fn status_in_progress(status: &str) -> bool {
        matches!(
            status,
            "queued" | "generating" | "checking" | "repairing" | "faithful?" | "scoring"
        )
    }

    pub(crate) fn change_status(&mut self, status: &str) {
        self.status = status.into();
        if self.in_progress() {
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
            Some("local") => "local".into(),
            Some("external") => if compact { "CLI" } else { "outside estimate" }.into(),
            Some("unmetered") => if compact { "n/a" } else { "not counted" }.into(),
            _ => format!("{}{:.digits$}", if compact { "" } else { "$" }, self.cost),
        }
    }
}

/// The engine assigns candidate numbers within each round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct AttemptKey {
    pub round: usize,
    pub candidate: usize,
}

/// Full candidate details are only available for the two most recent rounds.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
pub struct AcceptedAttempts {
    pub total: usize,
    pub keys: Vec<AttemptKey>,
}

#[derive(Debug, Clone, Default)]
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
    /// The previous round's candidates as they ended, kept for one round so a viewer
    /// that polls between rounds still sees how each attempt finished.
    pub prev_cands: Vec<Candidate>,
    pub accepted_attempts: AcceptedAttempts,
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
    pub(crate) log_start: usize,
    pub stop_requested: bool,
    pub abort_requested: bool,
}

impl Snapshot {
    pub fn logs_since(&self, cursor: &mut usize) -> impl Iterator<Item = &(f64, String, String)> {
        let skip = cursor.saturating_sub(self.log_start);
        *cursor = self.log_start + self.logq.len();
        self.logq.iter().skip(skip)
    }
}

enum EventLog {
    Starting(Vec<String>),
    Active,
    Failed(EngineError),
}

const EVENT_LOG_FILE: &str = "events.jsonl";

struct Shared {
    snapshot: Mutex<Snapshot>,
    events: Mutex<EventLog>,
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

impl RunState {
    pub fn new(cfg: Value, out_dir: Option<PathBuf>, source_text: &str) -> Self {
        Self::with_clock(cfg, out_dir, source_text, crate::wall_time)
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
                    status: "starting".into(),
                    phase: "starting".into(),
                    outcome_code: "INCOMPLETE".into(),
                    evaluation: json!({}),
                    evaluation_metadata: json!({}),
                    final_validation: json!({}),
                    diff_mode: "source".into(),
                    win: json!({}),
                    n_units: 1,
                    source_text: source_text.into(),
                    logq: VecDeque::with_capacity(300),
                    ..Snapshot::default()
                }),
                events: Mutex::new(EventLog::Starting(Vec::new())),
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
                state.log_start += 1;
            }
            state
                .logq
                .push_back((elapsed, message.clone(), style.into()));
        }
        self.event("log", json!({"msg": message}));
    }

    pub fn event(&self, kind: &str, details: Value) {
        let Some(folder) = &self.out_dir else {
            return;
        };
        let mut events = self
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner());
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
        // A stop request can arrive during initialization. Hold those events
        // with their original timestamps until the versioned header is written.
        let pending = match &mut *events {
            EventLog::Starting(pending) if kind == "run_start" => std::mem::take(pending),
            EventLog::Starting(pending) => {
                pending.push(line);
                return;
            }
            EventLog::Active => Vec::new(),
            EventLog::Failed(_) => return,
        };
        let path = folder.join(EVENT_LOG_FILE);
        let result = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| {
                writeln!(file, "{line}")?;
                for line in pending {
                    writeln!(file, "{line}")?;
                }
                Ok(())
            });
        *events = match result {
            Ok(()) => EventLog::Active,
            Err(error) => EventLog::Failed(file_failure(&path, error)),
        };
    }

    /// Open the ledger at a complete record boundary, even while the run appends to it.
    pub(crate) fn open_event_log(&self) -> io::Result<(File, u64)> {
        let events = self
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match &*events {
            EventLog::Starting(_) => return Err(io::ErrorKind::NotFound.into()),
            EventLog::Failed(error) => return Err(io::Error::other(error.to_string())),
            EventLog::Active => {}
        }
        let folder = self.out_dir.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let file = File::open(folder.join(EVENT_LOG_FILE))?;
        let length = file.metadata()?.len();
        Ok((file, length))
    }

    pub(crate) fn check_events(&self) -> Result<(), EngineError> {
        let events = self
            .shared
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match &*events {
            EventLog::Failed(error) => Err(error.clone()),
            _ => Ok(()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_cursor_advances_after_the_buffer_wraps() {
        let state = RunState::new(json!({}), None, "");
        let mut cursor = 0;
        for index in 0..300 {
            state.log(index.to_string(), "");
        }
        let first = state.snapshot();
        assert_eq!(first.logs_since(&mut cursor).count(), 300);
        state.log("next", "");
        let next = state.snapshot();
        assert_eq!(
            next.logs_since(&mut cursor)
                .map(|(_, message, _)| message.as_str())
                .collect::<Vec<_>>(),
            ["next"]
        );
        assert_eq!(next.logs_since(&mut cursor).count(), 0);
        for index in 0..301 {
            state.log(index.to_string(), "");
        }
        let wrapped = state.snapshot();
        let messages: Vec<_> = wrapped.logs_since(&mut cursor).collect();
        assert_eq!(messages.len(), 300);
        assert_eq!(messages[0].1, "1");
        assert_eq!(messages[299].1, "300");
    }
}
