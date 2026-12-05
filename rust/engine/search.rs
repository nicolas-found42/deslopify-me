use super::{
    Candidate, Config, EngineApi, EngineError, RECHECK_BAND, Rechecks, Reply, RunState,
    ScoreRequest, Scores, StreamSink, StyleScore, StyleStage, WriterStats,
    archive::{Archive, Entry, Mt19937, failing, mean, n_failing},
    duration_text, prefix,
    report::write_report,
    round,
};
use crate::{
    battery::{
        self, Param, canonical_digest,
        evaluation::{Evaluate, SCHEMA_VERSION},
        text_hash,
    },
    preservation::{self, Audit, Source},
    spec,
    units::{self, Unit},
};
use futures_util::future::try_join_all;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::sync::{OnceCell, Semaphore};

mod assessment;
mod attempts;
mod prompts;
mod round;
use round::RoundWin;

type Result<T> = std::result::Result<T, EngineError>;
type RequestCache<K, V> = Mutex<HashMap<K, Arc<OnceCell<Result<V>>>>>;

struct Island {
    index: usize,
    key: String,
    name: String,
    source: Source,
    archive: Archive,
    seed_entry: Option<Entry>,
    confirmed: HashSet<String>,
    failed: Mutex<VecDeque<String>>,
    stagnant: usize,
    done: bool,
    passed: bool,
    passing: bool,
    why: String,
    wins: usize,
    history: Vec<Value>,
    change: String,
    prev_text: String,
    changed_at: Option<f64>,
}

impl Island {
    fn new(index: usize, name: String, source: Source, size: usize) -> Self {
        Self {
            index,
            key: format!("u{index}"),
            name,
            archive: Archive::new(&source.text, size),
            source,
            seed_entry: None,
            confirmed: HashSet::new(),
            failed: Mutex::new(VecDeque::new()),
            stagnant: 0,
            done: false,
            passed: false,
            passing: false,
            why: String::new(),
            wins: 0,
            history: Vec::new(),
            change: String::new(),
            prev_text: String::new(),
            changed_at: None,
        }
    }

    fn label(&self) -> String {
        if self.name.is_empty() {
            String::new()
        } else {
            format!("{}: ", self.name)
        }
    }

    fn note(&self, message: String, once: bool) {
        let mut failed = locked(&self.failed);
        if once && failed.contains(&message) {
            return;
        }
        if failed.len() == 5 {
            failed.pop_front();
        }
        failed.push_back(message);
    }

    fn record_best(&mut self, floors: &Scores) {
        let best = self.archive.best();
        self.history.push(json!([
            n_failing(&best.scores, floors),
            round(mean(&best.scores), 4)
        ]));
    }
}

#[derive(Default)]
struct Breaker {
    streak: HashMap<String, usize>,
    tripped: HashSet<String>,
    skipped: IndexMap<String, String>,
}

impl Breaker {
    fn limit(config: &Config, model: &str) -> usize {
        config.breaker_limit * config.copies.get(model).copied().unwrap_or(1).max(1)
    }

    fn failed(&mut self, config: &Config, model: &str) -> bool {
        let streak = self.streak.entry(model.into()).or_default();
        *streak += 1;
        *streak >= Self::limit(config, model) && self.tripped.insert(model.into())
    }
}

struct Context<'a, A: EngineApi> {
    config: &'a Config,
    api: &'a A,
    state: &'a RunState,
    original: &'a str,
    parts: Vec<Unit>,
    floors: Scores,
    policy: String,
    calibration: Map<String, Value>,
    jev_sem: Semaphore,
    writer_sem: Semaphore,
    model_sems: HashMap<String, Semaphore>,
    low_confidence: Mutex<HashMap<String, HashSet<String>>>,
    proofs: Mutex<HashSet<(String, String)>>,
    seen: Mutex<HashSet<String>>,
    breaker: Mutex<Breaker>,
    diagnosis: RequestCache<(String, String, String), Vec<Value>>,
    fixes: RequestCache<(String, String), Vec<String>>,
}

fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

fn validate_scores<'a>(
    scores: &'a Scores,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<Scores> {
    battery::evaluation::validate_numeric_scores(scores, expected).map_err(EngineError::evaluation)
}

fn check_cost(value: f64, writer: bool) -> Result<f64> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        let message = if writer {
            "Writer cost is missing or invalid; stopping"
        } else {
            "Provider cost is missing or invalid; stopping rather than assuming a free request"
        };
        Err(EngineError::new("CostUnavailable", message))
    }
}

impl<'a, A: EngineApi> Context<'a, A> {
    fn new(config: &'a Config, api: &'a A, state: &'a RunState, original: &'a str) -> Result<Self> {
        config.validate()?;
        let parts = units::split_units(original, config.unit_words)
            .map_err(|reason| EngineError::new("ValueError", reason))?;
        let floors = config.floors();
        let scoring_context = json!({
            "model": config.jev_model, "sdk_version": api.sdk_version(), "prompt_version": crate::payload::WRITER_PROMPT_VERSION,
            "rubric_hash": battery::rubric_hash(&config.battery), "normalizer_version": spec::NORMALIZER_VERSION,
            "segmenter_version": spec::SEGMENTER_VERSION, "profile": config.profile, "audience": config.audience,
            "allow_hash": canonical_digest(&json!(config.allow)), "unit_words": config.count_text("unit_words", config.unit_words),
            "semantic_audit_version": crate::payload::SEMANTIC_AUDIT_VERSION, "semantic_floor": preservation::AUTO_ACCEPT.to_string(),
            "evidence_origin": api.evidence_origin(), "evaluator_adapter": api.evaluator_adapter()
        });
        let calibration: Map<String, Value> = config
            .battery
            .iter()
            .map(|parameter| {
                let (matches, reason) =
                    parameter.calibration_matches(scoring_context.as_object().unwrap());
                (
                    parameter.id.clone(),
                    json!({"matches": matches, "reason": reason}),
                )
            })
            .collect();
        let policy = battery::evaluation::policy_hash(
            &config.battery,
            &scoring_context,
            &config.allow,
            &floors,
        );
        {
            let mut snapshot = state.lock();
            snapshot.n_units = parts.len();
            snapshot.n_frozen = parts.iter().filter(|part| part.frozen).count();
            snapshot.evaluation_metadata = json!({
                "schema_version": SCHEMA_VERSION, "policy_hash": policy,
                "payload_version": crate::payload::NATIVE_PAYLOAD_VERSION,
                "requested_model": config.jev_model, "sdk_version": api.sdk_version(), "profile": config.profile,
                "scoring_context": scoring_context, "calibration": calibration,
                "evidence_origin": api.evidence_origin(), "evaluator_adapter": api.evaluator_adapter(),
                "served_models": [], "parameters": config.battery, "source_hash": text_hash(original),
                "repeatability_method": "same_evaluator_repeated_request",
                "search_scope": "unit_contribution_in_stable_source_context",
                "final_verifier_method": "fresh_document_counterexample_prompt_and_bidirectional_audit",
                "statistically_independent_judge": false
            });
            if let Some(endpoint) = api.evaluator_endpoint() {
                snapshot.evaluation_metadata["evaluator_endpoint"] = json!(endpoint);
            }
            snapshot.cfg["profile"] = json!(config.profile);
        }
        let original_hash = text_hash(original);
        Ok(Self {
            config,
            api,
            state,
            original,
            parts,
            floors,
            policy,
            calibration,
            jev_sem: Semaphore::new(config.jev_concurrency),
            writer_sem: Semaphore::new(config.writer_concurrency),
            model_sems: config
                .model_concurrency
                .iter()
                .map(|(model, n)| (model.clone(), Semaphore::new(*n)))
                .collect(),
            low_confidence: Mutex::new(HashMap::new()),
            proofs: Mutex::new(HashSet::from([(original_hash.clone(), original_hash)])),
            seen: Mutex::new(HashSet::new()),
            breaker: Mutex::default(),
            diagnosis: Mutex::default(),
            fixes: Mutex::default(),
        })
    }

    fn parameter(&self, id: &str) -> &Param {
        self.config
            .battery
            .iter()
            .find(|parameter| parameter.id == id)
            .expect("validated manifest parameter")
    }

    fn allow(&self, source: &Source) -> Vec<String> {
        self.config.allow.union(&source.allow()).cloned().collect()
    }

    fn context_for(&self, island: &Island, candidate: Option<&str>) -> Result<Value> {
        let index = island.index;
        let mut context = json!({
            "unit_index": index, "unit_count": self.parts.len(),
            "first_editable": self.parts[..index].iter().all(|part| part.frozen),
            "last_editable": self.parts[index + 1..].iter().all(|part| part.frozen),
            "previous": index.checked_sub(1).map(|n| self.parts[n].text.as_str()).unwrap_or_default(),
            "next": self.parts.get(index + 1).map(|part| part.text.as_str()).unwrap_or_default(),
            "source_start": self.parts[index].start, "source_end": self.parts[index].end,
            "section": self.parts[index].section, "audience": self.config.audience,
            "scope_instruction": "Evaluate this unit in its document role; an internal unit is not an artificial opening or ending."
        });
        if let Some(candidate) = candidate.filter(|_| self.parts.len() > 1) {
            let bodies = self
                .parts
                .iter()
                .enumerate()
                .map(|(n, unit)| {
                    if n == index {
                        candidate.to_owned()
                    } else {
                        unit.text.clone()
                    }
                })
                .collect::<Vec<_>>();
            context["document"] =
                json!(units::join_units(&bodies, &self.parts).map_err(EngineError::evaluation)?);
        }
        Ok(context)
    }
}

mod terminal;

enum Finish {
    Verify,
    Stopped(String),
}

impl<A: EngineApi> Context<'_, A> {
    fn assemble(&self, islands: &[Island]) -> Result<String> {
        let mut bodies: Vec<_> = self.parts.iter().map(|unit| unit.text.clone()).collect();
        for island in islands {
            if let Some(entry) = island.archive.entries.first() {
                bodies[island.index].clone_from(&entry.text);
            }
        }
        units::join_units(&bodies, &self.parts).map_err(EngineError::evaluation)
    }

    fn publish(&self, islands: &[Island], mut wins: Vec<RoundWin>) -> Result<()> {
        let Some((lead, leading)) = islands
            .iter()
            .enumerate()
            .min_by_key(|(_, island)| island.archive.best().obj)
        else {
            return Ok(());
        };
        let text = self.assemble(islands)?;
        let scores: Scores = self
            .floors
            .keys()
            .map(|id| {
                let score = islands
                    .iter()
                    .map(|island| island.archive.best().scores[id])
                    .min_by(f64::total_cmp)
                    .unwrap();
                (id.clone(), score)
            })
            .collect();
        let exact =
            preservation::check(&text, &Source::of(self.original, &self.config.profile)).is_empty();
        let repeated = islands
            .iter()
            .all(|island| island.confirmed.contains(&island.archive.best().text));
        let evaluation = self.evaluate(
            &scores,
            Evaluate {
                candidate: &text,
                exact,
                semantic: true,
                repeated,
                ..Evaluate::default()
            },
        );
        let archive = |island: &Island| {
            island
                .archive
                .entries
                .iter()
                .map(|entry| {
                    json!({
                        "text": entry.text, "n_fail": n_failing(&entry.scores, &self.floors),
                        "mean": round(mean(&entry.scores), 4), "origin": entry.origin
                    })
                })
                .collect::<Vec<_>>()
        };
        let units = islands.iter().map(|island| {
            let best = island.archive.best();
            json!({
                "key": island.key, "name": island.name, "text": best.text, "source": island.source.text,
                "scores": best.scores, "n_fail": n_failing(&best.scores, &self.floors),
                "mean": round(mean(&best.scores), 4), "done": island.done, "passed": island.passed,
                "why": island.why, "stagnant": island.stagnant, "wins": island.wins,
                "words": spec::word_count(&best.text), "history": island.history,
                "confirmed": island.confirmed.contains(&best.text), "prev_text": island.prev_text,
                "changed_at": island.changed_at, "change": island.change, "archive": archive(island)
            })
        }).collect();
        let mut served = self.api.served_models();
        served.sort();
        let mut snapshot = self.state.lock();
        snapshot.lead = lead;
        snapshot.units = units;
        snapshot.archive = archive(leading);
        let previous_text = std::mem::replace(&mut snapshot.text, text);
        snapshot.scores = scores;
        let round = snapshot.iteration;
        snapshot.accepted_attempts.total += wins.len();
        snapshot
            .accepted_attempts
            .keys
            .extend(wins.iter().map(|win| crate::engine::AttemptKey {
                round,
                candidate: win.candidate,
            }));
        if let Some(win) = wins.pop() {
            snapshot.prev_text = previous_text;
            snapshot.prev_scores = win.previous_scores;
            snapshot.changed_at = Some(self.state.now());
            snapshot.win = win.summary;
            snapshot.change = win.change;
        }
        snapshot.outcome_code = evaluation["status"].as_str().unwrap_or("INCOMPLETE").into();
        snapshot.evaluation = evaluation;
        snapshot.evaluation_metadata["served_models"] = json!(served);
        Ok(())
    }

    fn evaluate(&self, scores: &Scores, flags: Evaluate<'_>) -> Value {
        battery::evaluation::evaluate(
            &json!(scores),
            &json!(self.floors),
            Evaluate {
                policy: &self.policy,
                ..flags
            },
        )
    }

    async fn settle(&self, island: &mut Island, reopened: bool, iteration: usize) -> Result<()> {
        let label = island.label();
        loop {
            let entry = island.archive.best();
            if n_failing(&entry.scores, &self.floors) != 0 || island.confirmed.contains(&entry.text)
            {
                break;
            }
            let text = entry.text.clone();
            let rechecks = Rechecks::for_style(
                StyleStage::Repeatability,
                &self.style_scores(&text, &entry.scores),
            );
            island.confirmed.insert(text.clone());
            if !rechecks.needs_reply() {
                self.state.log(format!("{label}all mandatory floors pass with margin; document verification remains"), "green");
                continue;
            }
            self.state.lock().phase = format!(
                "{label}re-checking {} near-floor parameters",
                rechecks.ids().len()
            );
            self.state.log(format!("{label}all mandatory floors pass; re-checking {} within {RECHECK_BAND:.2} of their floor", rechecks.ids().len()), "cyan");
            let merged = self
                .recheck(
                    island,
                    &text,
                    entry.scores.clone(),
                    rechecks,
                    "repeatability",
                    iteration,
                )
                .await?;
            let mut failed: Vec<_> = failing(&merged, &self.floors).map(str::to_owned).collect();
            failed.sort_by(|left, right| merged[left].total_cmp(&merged[right]));
            island.archive.rescore(&text, merged, &self.floors);
            if failed.is_empty() {
                self.state.log(
                    format!(
                        "{label}all floors hold after the re-check; document verification remains"
                    ),
                    "green",
                );
            } else {
                let labels = failed
                    .iter()
                    .take(3)
                    .map(|id| self.parameter(id).label.as_str())
                    .collect::<Vec<_>>();
                self.state.log(
                    format!(
                        "{label}re-check failed on {}: {}",
                        failed.len(),
                        labels.join(", ")
                    ),
                    "yellow",
                );
            }
        }
        let best = island.archive.best();
        if n_failing(&best.scores, &self.floors) != 0 || !island.confirmed.contains(&best.text) {
            island.passing = false;
            return Ok(());
        }
        if !island.passing {
            island.passing = true;
            island.stagnant = 0;
        }
        let untouched = best.text == island.source.text;
        let target = self
            .config
            .target_grade
            .is_some_and(|grade| mean(&best.scores) >= grade);
        let near: Vec<_> = best
            .scores
            .iter()
            .filter(|(id, score)| {
                *id != "faithful"
                    && self.floors[id.as_str()] <= **score
                    && **score < self.floors[id.as_str()] + RECHECK_BAND
            })
            .map(|(id, _)| self.parameter(id).label.as_str())
            .collect();
        let margin_done = near.is_empty() || island.stagnant >= self.config.margin_rounds;
        let hold = self.config.endless && reopened;
        if !hold && (untouched || target || (island.stagnant >= self.config.polish && margin_done))
        {
            island.done = true;
            island.passed = true;
            island.why = format!(
                "all {} mandatory floors hold after the near-floor re-check{}",
                self.floors.len(),
                if untouched {
                    " (the text was already acceptable)"
                } else {
                    ""
                }
            );
        } else if !margin_done && island.stagnant == 0 {
            self.state.log(format!("{label}passing, but {} near the line: looking for margin (up to {} rounds without a new best)",
                near.iter().take(3).copied().collect::<Vec<_>>().join(", "), self.config.margin_rounds), "cyan");
        }
        Ok(())
    }

    fn out_of_time(&self) -> bool {
        self.config
            .time_limit
            .is_some_and(|seconds| self.state.elapsed() >= seconds)
    }

    fn out_of_budget(&self) -> bool {
        let snapshot = self.state.lock();
        self.config
            .budget
            .is_some_and(|budget| snapshot.cost_jev + snapshot.cost_gen >= budget)
    }

    async fn pause(&self, seconds: f64) {
        let end = std::time::Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        while !self.state.stop_requested() && !self.state.abort_requested() {
            let remaining = end.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::time::sleep(remaining.min(Duration::from_millis(500))).await;
        }
    }

    fn reopen(&self, islands: &mut [Island], hashes: &mut HashSet<String>) -> Result<()> {
        hashes.insert(text_hash(&self.assemble(islands)?));
        // When the whole draft is one unit, its final style scores can guide
        // the next edit directly. Never assign document scores to a fragment.
        if let [island] = islands {
            let best = island.archive.best().text.clone();
            let snapshot = self.state.lock();
            if snapshot.outcome_code == "FAIL"
                && snapshot.text == best
                && snapshot.final_validation["passed"] == false
                && self.parts.len() == 1
                && n_failing(&snapshot.scores, &self.floors) > 0
            {
                island
                    .archive
                    .rescore(&best, snapshot.scores.clone(), &self.floors);
            }
        }
        for island in islands {
            island.done = false;
            island.passed = false;
            island.stagnant = 0;
        }
        let code = {
            let mut snapshot = self.state.lock();
            snapshot.status = "running".into();
            snapshot.phase = "searching on after final validation".into();
            snapshot.outcome.clear();
            snapshot.success = false;
            snapshot.outcome_code.clone()
        };
        self.state.log(format!("final validation did not pass ({code}); searching on until it passes or you stop the run"), "yellow");
        Ok(())
    }

    fn models(&self) -> Vec<String> {
        let mut all = self.api.models().unwrap_or_else(|| {
            self.config
                .writers
                .iter()
                .chain(&self.config.escalate)
                .cloned()
                .collect::<indexmap::IndexSet<_>>()
                .into_iter()
                .collect()
        });
        {
            let mut snapshot = self.state.lock();
            for name in &all {
                snapshot
                    .model_stats
                    .entry(name.clone())
                    .or_insert_with(|| WriterStats {
                        billing: Some(self.api.billing(name).unwrap_or("reported").into()),
                        ..WriterStats::default()
                    });
            }
        }
        all.retain(|name| {
            self.config.escalate.as_ref() != Some(name) || self.config.writers.contains(name)
        });
        all
    }

    async fn search(&self) -> Result<String> {
        let models = self.models();
        let live = self.parts.iter().filter(|unit| !unit.frozen).count();
        let mut islands = Vec::with_capacity(live);
        for (index, unit) in self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, unit)| !unit.frozen)
        {
            let mut source = Source::of(&unit.text, &self.config.profile);
            let elsewhere: String = self
                .parts
                .iter()
                .enumerate()
                .filter(|(n, _)| *n != index)
                .map(|(_, part)| part.text.as_str())
                .collect();
            source.elsewhere = source
                .names
                .iter()
                .filter(|name| {
                    let pattern = format!(r"\b{}\b", regex::escape(name));
                    regex::Regex::new(&pattern).is_ok_and(|pattern| pattern.is_match(&elsewhere))
                })
                .cloned()
                .collect();
            let name = if live > 1 {
                format!("part {}", islands.len() + 1)
            } else {
                String::new()
            };
            islands.push(Island::new(index, name, source, self.config.archive_size));
        }
        let mut start = json!({
            "schema_version": crate::json::RUN_EVENT_SCHEMA_VERSION,
            "writers": models, "k": self.config.count_value("k", self.config.k),
            "patience": self.config.count_value("patience", self.config.patience),
            "polish": self.config.count_value("polish", self.config.polish), "budget": self.config.budget, "time_limit": self.config.time_limit,
            "profile": self.config.profile, "judge": self.config.jev_model, "parameters": self.floors.len(),
            "floors": self.floors, "semantic_floor": preservation::AUTO_ACCEPT,
            "breaker_limit": self.config.breaker_limit, "dead_rounds": self.config.dead_rounds,
            "backoff": self.config.backoff, "words": spec::word_count(self.original),
            "units": islands.iter().map(|island| json!({
                "key": island.key, "name": island.name, "words": spec::word_count(&island.source.text)
            })).collect::<Vec<_>>(),
            "frozen": self.parts.len() - live, "writer_concurrency": self.config.writer_concurrency,
            "jev_concurrency": self.config.jev_concurrency, "model_concurrency": self.config.model_concurrency,
            "policy_hash": self.policy, "source_hash": text_hash(self.original)
        });
        self.config.record_writer_reasoning_effort(&mut start);
        self.state.event("run_start", start);
        if islands.is_empty() {
            let mut snapshot = self.state.lock();
            snapshot.status = "done".into();
            snapshot.phase = "done".into();
            snapshot.outcome_code = "NO_EDITABLE_CONTENT".into();
            snapshot.outcome = "NO EDITABLE CONTENT: protected content was preserved; no mandatory-parameter pass is claimed.".into();
            snapshot.text = self.original.into();
            snapshot.evaluation = json!({
                "status": "NO_EDITABLE_CONTENT", "passed": false,
                "candidate_hash": text_hash(self.original), "policy_hash": self.policy, "parameters": {}
            });
            return Ok(self.original.into());
        }
        {
            let mut snapshot = self.state.lock();
            snapshot.status = "running".into();
            snapshot.phase = "scoring the input".into();
            snapshot.n_params = self.floors.len();
        }
        self.state.log(
            format!(
                "scoring {live} unit{} on {} parameters (jev-sdk); writers: {}",
                if live > 1 { "s" } else { "" },
                self.floors.len(),
                model_names(&models)
            ),
            "",
        );
        let baselines = try_join_all(
            islands
                .iter()
                .map(|island| self.full_score(island, &island.source.text, 1.0, "search", None)),
        )
        .await?;
        for (island, scores) in islands.iter_mut().zip(baselines) {
            if !island
                .archive
                .offer(&island.source.text, &scores, &self.floors, "start")
            {
                return Err(EngineError::evaluation(
                    "The preserved source did not enter the archive",
                ));
            }
            locked(&self.seen).insert(spec::edit_key(&island.source.text));
            island.seed_entry = Some(island.archive.best().clone());
            island.record_best(&self.floors);
        }
        self.publish(&islands, Vec::new())?;
        {
            let mut snapshot = self.state.lock();
            snapshot.baseline = snapshot.scores.clone();
            snapshot.best_seen = snapshot.scores.clone();
        }
        self.round_record(
            0,
            &islands,
            true,
            live,
            json!({"seconds": round(self.state.elapsed(), 2)}),
        );
        for island in &islands {
            let scores = &island.archive.best().scores;
            self.state.log(
                format!(
                    "{}baseline: {}/{} required parameters pass, mean {:.3}",
                    island.label(),
                    self.floors.len() - n_failing(scores, &self.floors),
                    self.floors.len(),
                    mean(scores)
                ),
                "cyan",
            );
        }
        self.rounds(islands, models).await
    }
}

fn model_names(models: &[String]) -> String {
    models
        .iter()
        .map(|model| super::short(model))
        .collect::<Vec<_>>()
        .join(", ")
}

pub async fn run(
    config: &Config,
    state: &RunState,
    api: &impl EngineApi,
    text: &str,
) -> Result<String> {
    for stage in ["planned", "written", "content_passed", "meaning_passed"] {
        state.count(stage, 0);
    }
    let result = match Context::new(config, api, state, text) {
        Ok(context) => context.search().await,
        Err(error) => {
            let mut start = json!({
                "schema_version": crate::json::RUN_EVENT_SCHEMA_VERSION,
                "source_hash": text_hash(text),
            });
            config.record_writer_reasoning_effort(&mut start);
            state.event("run_start", start);
            Err(error)
        }
    };
    if let Err(error) = &result {
        {
            let mut snapshot = state.lock();
            snapshot.status = "error".into();
            snapshot.phase = "error".into();
            snapshot.outcome_code = "INCOMPLETE".into();
            snapshot.outcome = format!("ERROR: {}: {}", error.kind, prefix(&error.message, 200));
            snapshot.finished_at = Some(state.now());
            snapshot.text = text.into();
            snapshot.success = false;
            snapshot.scores = snapshot.baseline.clone();
            snapshot.evaluation = json!({});
            snapshot.final_validation = json!({});
        }
        state.log(
            format!(
                "engine error: {}: {}",
                error.kind,
                prefix(&error.message, 300)
            ),
            "red",
        );
    }
    {
        let mut snapshot = state.lock();
        snapshot.finished_at.get_or_insert_with(|| state.now());
    }
    let snapshot = state.snapshot();
    state.event("run_end", json!({
        "status": snapshot.status, "outcome_code": snapshot.outcome_code, "success": snapshot.success,
        "outcome": snapshot.outcome, "elapsed": round(snapshot.elapsed, 2), "rounds": snapshot.iteration,
        "cost_jev": round(snapshot.cost_jev, 6), "cost_gen": round(snapshot.cost_gen, 6),
        "calls_jev": snapshot.calls_jev, "calls_gen": snapshot.calls_gen, "funnel": snapshot.funnel,
        "writers": snapshot.model_stats, "unchanged": snapshot.text == text
    }));
    state.check_events()?;
    write_report(config, state)?;
    result
}
