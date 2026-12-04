//! PROTOTYPE — shared in-memory app state and a fake run engine.
//!
//! Every variant renders this same state, so switching variants never loses the
//! draft, the writer team, or a run in progress. Nothing here calls a provider:
//! the "run" is a timer that walks hand-written edits through the real stages
//! (gates → screen → meaning audit → scored) so the shells have live data.

use std::time::Instant;

// ---------------------------------------------------------------------------
// Parameters: the real 31 from rust/battery/bundled.json

#[derive(Clone)]
pub struct Param {
    pub id: String,
    pub group: String,
    pub label: String,
    pub floor: f32,
    pub fix: String,
    pub question: String,
}

fn load_params() -> Vec<Param> {
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("../../rust/battery/bundled.json")).unwrap();
    raw["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Param {
            id: p["id"].as_str().unwrap_or("").into(),
            group: p["group"].as_str().unwrap_or("").into(),
            label: p["label"].as_str().unwrap_or("").into(),
            floor: p["threshold"].as_f64().unwrap_or(0.7) as f32,
            fix: p["fix"].as_str().unwrap_or("").into(),
            question: p["q"].as_str().unwrap_or("").into(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Sample draft, split into units, each with hand-written edit versions.

pub const SAMPLE_DRAFT: &str = "In today's fast-paced digital landscape, teams face a myriad of challenges when it comes to managing their reports. Our comprehensive platform offers a seamless, robust, and intuitive solution that empowers every stakeholder.

It's important to note that the new scheduler reduces build times by 38% on average. Not only does it save time, but it also cuts cloud costs, enhances developer happiness, and fosters a culture of innovation.

```sh
deslop --writers groq:openai/gpt-oss-20b report.md
```

Of course, challenges remain. While the rollout faced some hurdles, the team remains committed to excellence. Ultimately, the future of reporting is bright, and we're excited to embark on this journey together!";

struct UnitScript {
    versions: &'static [&'static str],
    /// Parameters failing at the start, by id, with their starting score.
    failing: &'static [(&'static str, f32)],
}

const SCRIPTS: &[UnitScript] = &[
    UnitScript {
        versions: &[
            "In today's fast-paced digital landscape, teams face a myriad of challenges when it comes to managing their reports. Our comprehensive platform offers a seamless, robust, and intuitive solution that empowers every stakeholder.",
            "Teams face many challenges when they manage their reports. Our comprehensive platform offers a seamless, robust, and intuitive solution that empowers every stakeholder.",
            "Teams struggle to manage their reports. Our platform offers a simple, reliable way for every stakeholder to manage them.",
            "Teams struggle to keep their reports in order. Our platform gives everyone involved one simple place to manage them.",
        ],
        failing: &[("throat", 0.31), ("stock", 0.22), ("rule_of_three", 0.48), ("puffery", 0.40), ("generic_content", 0.55)],
    },
    UnitScript {
        versions: &[
            "It's important to note that the new scheduler reduces build times by 38% on average. Not only does it save time, but it also cuts cloud costs, enhances developer happiness, and fosters a culture of innovation.",
            "The new scheduler reduces build times by 38% on average. Not only does it save time, but it also cuts cloud costs, enhances developer happiness, and fosters a culture of innovation.",
            "The new scheduler cuts average build times by 38%. It also lowers cloud costs and makes developers happier.",
        ],
        failing: &[("meta", 0.35), ("enumeration_scaffold", 0.44), ("puffery", 0.51), ("rule_of_three", 0.58)],
    },
    UnitScript {
        versions: &["```sh\ndeslop --writers groq:openai/gpt-oss-20b report.md\n```"],
        failing: &[],
    },
    UnitScript {
        versions: &[
            "Of course, challenges remain. While the rollout faced some hurdles, the team remains committed to excellence. Ultimately, the future of reporting is bright, and we're excited to embark on this journey together!",
            "Challenges remain. While the rollout faced some hurdles, the team remains committed to excellence. Ultimately, the future of reporting is bright, and we're excited to embark on this journey together!",
            "Challenges remain. The rollout faced some hurdles, and the team remains committed to fixing them.",
            "The rollout had problems, and the team is still working through them.",
        ],
        failing: &[("challenges_formula", 0.27), ("closer", 0.18), ("pep", 0.33), ("positive_skew", 0.42), ("transition_overuse", 0.52)],
    },
];

pub struct Unit {
    pub index: usize,
    pub frozen: bool,
    pub versions: Vec<String>,
    /// Index into `versions` of the best text so far.
    pub level: usize,
    pub scores: Vec<f32>,
    start_scores: Vec<f32>,
    pub best_try: Option<usize>,
    pub passed: bool,
}

impl Unit {
    pub fn original(&self) -> &str {
        &self.versions[0]
    }
    pub fn best(&self) -> &str {
        &self.versions[self.level]
    }
    pub fn previous(&self) -> &str {
        &self.versions[self.level.saturating_sub(1)]
    }
    pub fn failing(&self, params: &[Param]) -> usize {
        if self.frozen {
            return 0;
        }
        self.scores.iter().zip(params).filter(|(s, p)| **s < p.floor).count()
    }
    pub fn failing_at_start(&self, params: &[Param]) -> usize {
        if self.frozen {
            return 0;
        }
        self.start_scores.iter().zip(params).filter(|(s, p)| **s < p.floor).count()
    }
    pub fn words(&self) -> usize {
        self.best().split_whitespace().count()
    }
}

// ---------------------------------------------------------------------------
// Writers and the model catalog

#[derive(Clone, PartialEq)]
pub enum TestStatus {
    Untested,
    Testing,
    Ok(u32),
    Error(String),
}

#[derive(Clone)]
pub struct Writer {
    pub model: String,
    pub effort: String,
    pub price: Option<String>,
    pub test: TestStatus,
    pub skipped: bool,
}

impl Writer {
    pub fn new(model: &str, price: Option<&str>) -> Self {
        Writer {
            model: model.into(),
            effort: "Default".into(),
            price: price.map(Into::into),
            test: TestStatus::Untested,
            skipped: false,
        }
    }
    pub fn provider(&self) -> &str {
        self.model.split_once(':').map(|(p, _)| p).unwrap_or("openrouter")
    }
    pub fn short(&self) -> &str {
        let m = self.model.split_once(':').map(|(_, m)| m).unwrap_or(&self.model);
        m.rsplit('/').next().unwrap_or(m)
    }
}

pub const EFFORTS: &[&str] = &["Default", "Off", "Low", "Medium", "High"];

pub struct CatalogModel {
    pub provider: &'static str,
    pub model: &'static str,
    pub context: &'static str,
    pub price: Option<&'static str>,
}

pub const CATALOG: &[CatalogModel] = &[
    CatalogModel { provider: "groq", model: "groq:openai/gpt-oss-20b", context: "131k", price: Some("$0.10 / $0.50") },
    CatalogModel { provider: "groq", model: "groq:openai/gpt-oss-120b", context: "131k", price: Some("$0.15 / $0.75") },
    CatalogModel { provider: "groq", model: "groq:llama-3.3-70b-versatile", context: "131k", price: Some("$0.59 / $0.79") },
    CatalogModel { provider: "openrouter", model: "mistralai/mistral-small-3.2", context: "128k", price: Some("$0.05 / $0.10") },
    CatalogModel { provider: "openrouter", model: "google/gemma-3-27b-it", context: "96k", price: Some("$0.07 / $0.25") },
    CatalogModel { provider: "openrouter", model: "qwen/qwen3-30b-a3b", context: "40k", price: Some("$0.08 / $0.29") },
    CatalogModel { provider: "openrouter", model: "anthropic/claude-haiku-5-5", context: "200k", price: Some("$1.00 / $5.00") },
    CatalogModel { provider: "cerebras", model: "cerebras:qwen-3-235b", context: "64k", price: Some("$0.60 / $1.20") },
    CatalogModel { provider: "together", model: "together:deepseek-ai/DeepSeek-V3.1", context: "128k", price: None },
    CatalogModel { provider: "ollama", model: "ollama:llama3.2:3b", context: "8k", price: Some("free") },
    CatalogModel { provider: "claude-cli", model: "claude-cli:sonnet", context: "200k", price: Some("plan") },
];

pub const PROVIDERS: &[&str] = &["all", "openrouter", "groq", "cerebras", "together", "ollama", "claude-cli"];

// ---------------------------------------------------------------------------
// Tries

pub const FOCUSES: &[&str] = &["cut filler", "plain words", "one sentence", "pick variant", "recombine", "restore"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    Writing,
    Gates,
    Screen,
    Audit,
    Scoring,
    Done(Ending),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ending {
    WriterError,
    Gates,
    Duplicate,
    Screened,
    Meaning,
    Scored,
    NoVariant,
}

pub const ENDINGS: &[Ending] = &[
    Ending::WriterError,
    Ending::Gates,
    Ending::Duplicate,
    Ending::Screened,
    Ending::Meaning,
    Ending::NoVariant,
    Ending::Scored,
];

impl Ending {
    pub fn label(self) -> &'static str {
        match self {
            Ending::WriterError => "writer error",
            Ending::Gates => "content gates",
            Ending::Duplicate => "duplicate",
            Ending::Screened => "screen",
            Ending::Meaning => "meaning audit",
            Ending::Scored => "scored",
            Ending::NoVariant => "no variant",
        }
    }
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Writing => "writing",
            Stage::Gates => "content gates",
            Stage::Screen => "screen",
            Stage::Audit => "meaning audit",
            Stage::Scoring => "scoring",
            Stage::Done(e) => e.label(),
        }
    }
    /// 0..=4 position along the pipeline.
    pub fn step(self) -> usize {
        match self {
            Stage::Writing => 0,
            Stage::Gates => 1,
            Stage::Screen => 2,
            Stage::Audit => 3,
            Stage::Scoring => 4,
            Stage::Done(e) => match e {
                Ending::WriterError => 0,
                Ending::Gates | Ending::Duplicate | Ending::NoVariant => 1,
                Ending::Screened => 2,
                Ending::Meaning => 3,
                Ending::Scored => 4,
            },
        }
    }
}

pub struct Try {
    pub id: usize,
    pub unit: usize,
    pub writer: usize,
    pub focus: &'static str,
    pub round: usize,
    pub parent: Option<usize>,
    pub stage: Stage,
    planned: Ending,
    stage_started: f32,
    pub started: f32,
    /// Index into the unit's versions this try produced (for the text view).
    pub text_level: usize,
    pub improved: bool,
    pub failing_after: usize,
    pub note: String,
    pub cost: f32,
}

// ---------------------------------------------------------------------------
// App-wide state

#[derive(Clone, Copy, PartialEq)]
pub enum Phase {
    Setup,
    Running,
    Validating,
    Result,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Pass,
    Fail,
    Incomplete,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::Incomplete => "INCOMPLETE",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum TextView {
    FromInput,
    FromLast,
    Clean,
}

impl TextView {
    pub fn label(self) -> &'static str {
        match self {
            TextView::FromInput => "changes from input",
            TextView::FromLast => "changes from last edit",
            TextView::Clean => "best text",
        }
    }
    pub fn next(self) -> Self {
        match self {
            TextView::FromInput => TextView::FromLast,
            TextView::FromLast => TextView::Clean,
            TextView::Clean => TextView::FromInput,
        }
    }
}

pub struct LogLine {
    pub t: f32,
    pub text: String,
}

pub struct State {
    pub params: Vec<Param>,
    pub draft: String,
    pub writers: Vec<Writer>,
    pub fallback: Option<Writer>,
    pub profile: &'static str,

    pub phase: Phase,
    pub outcome: Option<Outcome>,
    pub units: Vec<Unit>,
    pub tries: Vec<Try>,
    pub log: Vec<LogLine>,
    pub round: usize,
    pub cost: f32,
    pub stop_requested: bool,
    pub view: TextView,
    pub selected_unit: usize,
    pub selected_try: Option<usize>,
    pub toast: Option<(String, f32)>,
    /// Simulation speed multiplier (screenshot mode runs faster).
    pub speed: f32,

    started_at: Option<Instant>,
    last_spawn: f32,
    validating_since: f32,
    rng: u64,
    clock: Instant,
}

pub const PROFILES: &[&str] = &["general", "academic"];

impl State {
    pub fn new() -> Self {
        let mut s = State {
            params: load_params(),
            draft: SAMPLE_DRAFT.into(),
            writers: vec![
                Writer::new("groq:openai/gpt-oss-20b", Some("$0.10 / $0.50")),
                Writer::new("mistralai/mistral-small-3.2", Some("$0.05 / $0.10")),
                Writer::new("together:deepseek-ai/DeepSeek-V3.1", None),
            ],
            fallback: Some(Writer::new("anthropic/claude-haiku-5-5", Some("$1.00 / $5.00"))),
            profile: "general",
            phase: Phase::Setup,
            outcome: None,
            units: vec![],
            tries: vec![],
            log: vec![],
            round: 0,
            cost: 0.0,
            stop_requested: false,
            view: TextView::FromInput,
            selected_unit: 0,
            selected_try: None,
            toast: None,
            speed: 1.0,
            started_at: None,
            last_spawn: 0.0,
            validating_since: 0.0,
            rng: 0x2545F4914F6CDD1D,
            clock: Instant::now(),
        };
        s.units = s.build_units();
        s
    }

    fn build_units(&self) -> Vec<Unit> {
        SCRIPTS
            .iter()
            .enumerate()
            .map(|(i, sc)| {
                let mut scores: Vec<f32> = self
                    .params
                    .iter()
                    .enumerate()
                    .map(|(k, p)| (p.floor + 0.08 + ((i * 7 + k * 13) % 17) as f32 / 100.0).min(0.99))
                    .collect();
                for (id, v) in sc.failing {
                    if let Some(k) = self.params.iter().position(|p| p.id == *id) {
                        scores[k] = *v;
                    }
                }
                Unit {
                    index: i,
                    frozen: sc.failing.is_empty(),
                    versions: sc.versions.iter().map(|s| s.to_string()).collect(),
                    level: 0,
                    start_scores: scores.clone(),
                    scores,
                    best_try: None,
                    passed: sc.failing.is_empty(),
                }
            })
            .collect()
    }

    pub fn now(&self) -> f32 {
        self.started_at.map(|t| t.elapsed().as_secs_f32() * self.speed).unwrap_or(0.0)
    }

    pub fn wall(&self) -> f32 {
        self.clock.elapsed().as_secs_f32()
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % 10_000) as f32 / 10_000.0
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        let t = self.wall();
        self.toast = Some((text.into(), t));
    }

    fn log(&mut self, text: impl Into<String>) {
        let t = self.now();
        self.log.push(LogLine { t, text: text.into() });
    }

    // ---- setup actions ---------------------------------------------------

    /// Problems Setup lists before a run can start.
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        if self.draft.trim().is_empty() {
            out.push("The text box is empty.".into());
        }
        if self.writers.is_empty() {
            out.push("Add at least one writer.".into());
        }
        for w in &self.writers {
            if w.price.is_none() {
                out.push(format!("{} has no known price. Press p to enter one.", w.model));
            }
        }
        out
    }

    pub fn add_writer(&mut self, m: &CatalogModel) {
        self.writers.push(Writer::new(m.model, m.price));
        self.notify(format!("Added {}", m.model));
    }

    pub fn test_team(&mut self) {
        for i in 0..self.writers.len() {
            let r = self.rand();
            self.writers[i].test = if self.writers[i].price.is_none() && r < 0.5 {
                TestStatus::Error("HTTP 402: insufficient balance".into())
            } else {
                TestStatus::Ok(300 + (r * 900.0) as u32)
            };
        }
        self.notify("Tested the team");
    }

    pub fn start_run(&mut self) {
        if !self.problems().is_empty() {
            self.notify("Fix the problems listed in Setup first");
            return;
        }
        self.units = self.build_units();
        self.tries.clear();
        self.log.clear();
        self.round = 1;
        self.cost = 0.0;
        self.outcome = None;
        self.stop_requested = false;
        self.selected_try = None;
        self.selected_unit = 0;
        self.started_at = Some(Instant::now());
        self.last_spawn = 0.0;
        self.phase = Phase::Running;
        let n = self.units.len();
        let frozen = self.units.iter().filter(|u| u.frozen).count();
        self.log(format!("run started: {n} units ({frozen} frozen), {} writers, judge typesafe/jev-1.14-20261014", self.writers.len()));
        self.log("round 1");
    }

    pub fn stop_after_round(&mut self) {
        if self.phase == Phase::Running {
            self.stop_requested = true;
            self.log("stop requested: finishing this round");
        }
    }

    pub fn stop_now(&mut self) {
        if matches!(self.phase, Phase::Running | Phase::Validating) {
            self.finish(Outcome::Incomplete, "stopped by hand");
        }
    }

    pub fn back_to_setup(&mut self, reuse: bool) {
        if reuse {
            self.draft = self.result_text();
        }
        self.phase = Phase::Setup;
        self.started_at = None;
        self.units = self.build_units();
        self.tries.clear();
        self.outcome = None;
    }

    pub fn result_text(&self) -> String {
        self.units.iter().map(|u| u.best().to_string()).collect::<Vec<_>>().join("\n\n")
    }

    pub fn input_text(&self) -> String {
        self.units.iter().map(|u| u.original().to_string()).collect::<Vec<_>>().join("\n\n")
    }

    pub fn mean_score(&self) -> f32 {
        let mut sum = 0.0;
        let mut n = 0;
        for u in self.units.iter().filter(|u| !u.frozen) {
            for s in &u.scores {
                sum += s;
                n += 1;
            }
        }
        if n == 0 { 1.0 } else { sum / n as f32 }
    }

    /// Document-level view of a parameter: the weakest unit's score.
    pub fn doc_score(&self, k: usize) -> f32 {
        self.units
            .iter()
            .filter(|u| !u.frozen)
            .map(|u| u.scores[k])
            .fold(1.0, f32::min)
    }

    pub fn failing_params(&self) -> usize {
        (0..self.params.len()).filter(|&k| self.doc_score(k) < self.params[k].floor).count()
    }

    pub fn active_tries(&self) -> usize {
        self.tries.iter().filter(|t| !matches!(t.stage, Stage::Done(_))).count()
    }

    pub fn ending_counts(&self) -> Vec<(Ending, usize)> {
        ENDINGS
            .iter()
            .map(|e| (*e, self.tries.iter().filter(|t| t.stage == Stage::Done(*e)).count()))
            .collect()
    }

    pub fn stage_counts(&self) -> [usize; 5] {
        let mut c = [0; 5];
        for t in &self.tries {
            for (i, slot) in c.iter_mut().enumerate() {
                if t.stage.step() >= i {
                    *slot += 1;
                }
            }
        }
        c
    }

    // ---- the fake engine -------------------------------------------------

    pub fn tick(&mut self) {
        match self.phase {
            Phase::Running => self.tick_running(),
            Phase::Validating => {
                if self.now() - self.validating_since > 2.5 {
                    self.log("final validation: 31/31 parameters, content gates and document meaning audit passed");
                    self.finish(Outcome::Pass, "every unit passed final validation");
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, outcome: Outcome, why: &str) {
        for t in self.tries.iter_mut() {
            if !matches!(t.stage, Stage::Done(_)) {
                t.stage = Stage::Done(Ending::WriterError);
                t.note = "stopped".into();
            }
        }
        self.outcome = Some(outcome);
        self.phase = Phase::Result;
        self.log(format!("outcome {}: {why}", outcome.label()));
    }

    fn tick_running(&mut self) {
        let now = self.now();
        // Advance in-flight tries.
        for i in 0..self.tries.len() {
            if matches!(self.tries[i].stage, Stage::Done(_)) {
                continue;
            }
            let dur = match self.tries[i].stage {
                Stage::Writing => 1.4,
                Stage::Gates => 0.3,
                Stage::Screen => 0.6,
                Stage::Audit => 1.1,
                Stage::Scoring => 0.9,
                Stage::Done(_) => 0.0,
            };
            if now - self.tries[i].stage_started < dur {
                continue;
            }
            self.advance_try(i, now);
        }

        // Spawn new tries, one writer slot at a time.
        let active_units: Vec<usize> = self.units.iter().filter(|u| !u.passed).map(|u| u.index).collect();
        if active_units.is_empty() {
            if self.active_tries() == 0 {
                self.phase = Phase::Validating;
                self.validating_since = now;
                self.log("every unit passes: final validation on the assembled document");
            }
            return;
        }
        let slots = self.writers.iter().filter(|w| !w.skipped).count().max(1) * active_units.len();
        let this_round = self.tries.iter().filter(|t| t.round == self.round).count();
        if this_round >= slots {
            if self.tries.iter().all(|t| t.round < self.round || matches!(t.stage, Stage::Done(_))) {
                if self.stop_requested {
                    self.finish(Outcome::Incomplete, "stopped after the round");
                    return;
                }
                self.round += 1;
                let r = self.round;
                self.log(format!("round {r}"));
            }
            return;
        }
        if now - self.last_spawn < 0.45 {
            return;
        }
        self.last_spawn = now;
        let unit = active_units[this_round % active_units.len()];
        let writer = (this_round / active_units.len()) % self.writers.len();
        let r = self.rand();
        let focus = FOCUSES[(r * FOCUSES.len() as f32) as usize % FOCUSES.len()];
        let r2 = self.rand();
        let planned = match r2 {
            x if x < 0.05 => Ending::WriterError,
            x if x < 0.17 => Ending::Gates,
            x if x < 0.30 => Ending::Duplicate,
            x if x < 0.38 => Ending::Screened,
            x if x < 0.58 => Ending::Meaning,
            x if x < 0.62 => Ending::NoVariant,
            _ => Ending::Scored,
        };
        let parent = {
            let scored: Vec<usize> = self
                .tries
                .iter()
                .filter(|t| t.unit == unit && t.stage == Stage::Done(Ending::Scored))
                .map(|t| t.id)
                .collect();
            if scored.is_empty() || self.rand() < 0.2 {
                self.units[unit].best_try.or(None)
            } else if self.rand() < 0.6 {
                self.units[unit].best_try
            } else {
                let k = (self.rand() * scored.len() as f32) as usize % scored.len();
                Some(scored[k])
            }
        };
        let id = self.tries.len();
        let round = self.round;
        self.tries.push(Try {
            id,
            unit,
            writer,
            focus,
            round,
            parent,
            stage: Stage::Writing,
            planned,
            stage_started: now,
            started: now,
            text_level: self.units[unit].level,
            improved: false,
            failing_after: self.units[unit].failing(&self.params),
            note: String::new(),
            cost: 0.0004 + r2 * 0.0011,
        });
    }

    fn advance_try(&mut self, i: usize, now: f32) {
        let planned = self.tries[i].planned;
        let next = match self.tries[i].stage {
            Stage::Writing if planned == Ending::WriterError => Stage::Done(Ending::WriterError),
            Stage::Writing => Stage::Gates,
            Stage::Gates => match planned {
                Ending::Gates | Ending::Duplicate | Ending::NoVariant => Stage::Done(planned),
                _ if matches!(self.tries[i].focus, "one sentence" | "pick variant") => Stage::Screen,
                _ => Stage::Audit,
            },
            Stage::Screen if planned == Ending::Screened => Stage::Done(Ending::Screened),
            Stage::Screen => Stage::Audit,
            Stage::Audit if planned == Ending::Meaning || planned == Ending::Screened => Stage::Done(Ending::Meaning),
            Stage::Audit => Stage::Scoring,
            Stage::Scoring => Stage::Done(Ending::Scored),
            s => s,
        };
        self.tries[i].stage = next;
        self.tries[i].stage_started = now;
        let w = self.tries[i].writer;
        if self.tries[i].stage.step() >= 1 && self.tries[i].cost > 0.0 {
            self.cost += self.tries[i].cost;
            self.tries[i].cost = -self.tries[i].cost; // mark as counted
        }
        let u = self.tries[i].unit;
        let id = self.tries[i].id;
        if let Stage::Done(e) = next {
            let wname = self.writers.get(w).map(|w| w.short().to_string()).unwrap_or_default();
            match e {
                Ending::Scored => {
                    let unit = &self.units[u];
                    let max = unit.versions.len() - 1;
                    let improve = unit.level < max && self.rand() < 0.55;
                    if improve {
                        let unit = &mut self.units[u];
                        unit.level += 1;
                        unit.best_try = Some(id);
                        let progress = unit.level as f32 / max as f32;
                        for k in 0..unit.scores.len() {
                            let start = unit.start_scores[k];
                            let target = (self.params[k].floor + 0.06 + (k % 5) as f32 * 0.02).min(0.99).max(start);
                            unit.scores[k] = start + (target - start) * progress;
                        }
                        let failing = unit.failing(&self.params);
                        if unit.level == max {
                            unit.passed = true;
                        }
                        let passed = unit.passed;
                        self.tries[i].improved = true;
                        self.tries[i].text_level = self.units[u].level;
                        self.tries[i].failing_after = failing;
                        self.tries[i].note = "new best text".into();
                        self.log(format!("unit {} improved by try #{id} ({wname}): {failing} parameters below floor", u + 1));
                        if passed {
                            self.log(format!("unit {} passes all 31 parameters", u + 1));
                        }
                    } else {
                        let f = self.units[u].failing(&self.params) + 1;
                        self.tries[i].failing_after = f;
                        self.tries[i].note = format!("{f} below floor, not better than best");
                    }
                }
                Ending::Meaning => {
                    self.tries[i].note = "dropped the qualification \"on average\"".into();
                    self.log(format!("try #{id} ({wname}) failed the meaning audit: faithful 0.41 < 0.55"));
                }
                Ending::Gates => {
                    self.tries[i].note = "changed a number: 38% → 40%".into();
                }
                Ending::Duplicate => self.tries[i].note = "identical to its parent".into(),
                Ending::Screened => self.tries[i].note = "flagged defect still present".into(),
                Ending::WriterError => {
                    self.tries[i].note = "HTTP 429 rate limit; waited 4 s".into();
                    self.log(format!("{wname}: rate limited, round delayed"));
                }
                Ending::NoVariant => self.tries[i].note = "nothing to offer".into(),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Word diff for the text views

#[derive(Clone, Copy, PartialEq)]
pub enum DiffKind {
    Same,
    Added,
    Removed,
}

pub fn word_diff(old: &str, new: &str) -> Vec<(DiffKind, String)> {
    let a: Vec<&str> = old.split(' ').collect();
    let b: Vec<&str> = new.split(' ').collect();
    let (n, m) = (a.len(), b.len());
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] { dp[i + 1][j + 1] + 1 } else { dp[i + 1][j].max(dp[i][j + 1]) };
        }
    }
    let mut out: Vec<(DiffKind, String)> = vec![];
    let mut push = |k: DiffKind, w: &str| {
        if let Some(last) = out.last_mut() {
            if last.0 == k {
                last.1.push(' ');
                last.1.push_str(w);
                return;
            }
        }
        out.push((k, w.to_string()));
    };
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            push(DiffKind::Same, a[i]);
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            push(DiffKind::Removed, a[i]);
            i += 1;
        } else {
            push(DiffKind::Added, b[j]);
            j += 1;
        }
    }
    while i < n {
        push(DiffKind::Removed, a[i]);
        i += 1;
    }
    while j < m {
        push(DiffKind::Added, b[j]);
        j += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Actions palette and help topics (same content in every variant)

pub struct Action {
    pub name: &'static str,
    pub key: &'static str,
    pub id: ActionId,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ActionId {
    StartRun,
    AddWriter,
    TestTeam,
    LoadFile,
    WritingDesk,
    StopAfterRound,
    StopNow,
    ToggleView,
    Copy,
    Save,
    Reuse,
    BackToSetup,
    Help,
}

pub const ACTIONS: &[Action] = &[
    Action { name: "Start run", key: "Ctrl+R", id: ActionId::StartRun },
    Action { name: "Add writer", key: "Ctrl+N", id: ActionId::AddWriter },
    Action { name: "Test team", key: "Ctrl+T", id: ActionId::TestTeam },
    Action { name: "Load text file", key: "Ctrl+O", id: ActionId::LoadFile },
    Action { name: "Writing desk", key: "F8", id: ActionId::WritingDesk },
    Action { name: "Stop after this round", key: "S", id: ActionId::StopAfterRound },
    Action { name: "Stop now", key: "X", id: ActionId::StopNow },
    Action { name: "Change text view", key: "V", id: ActionId::ToggleView },
    Action { name: "Copy result", key: "C", id: ActionId::Copy },
    Action { name: "Save result", key: "W", id: ActionId::Save },
    Action { name: "Use result as new draft", key: "U", id: ActionId::Reuse },
    Action { name: "Back to setup", key: "B", id: ActionId::BackToSetup },
    Action { name: "How to use the app", key: "F1", id: ActionId::Help },
];

pub const HELP: &[(&str, &str)] = &[
    ("Writers and the judge", "Writers are inexpensive models that propose edits. The judge, TypeSafe Jev, answers typed questions about the text with a probability. Code turns those answers into pass or fail; the judge never writes and writers never decide."),
    ("Parameters and floors", "A parameter is one question about the text. A floor is the lowest score it accepts. A text passes only when every one of the 31 parameters reaches its floor. A high average never counts."),
    ("Units", "The text is cut at paragraph breaks into units of about 220 words, edited on their own. Code blocks, quotes, citations and other protected material survive character for character; a unit of only protected material is frozen."),
    ("Tries", "A try is one writer call for one unit. It passes the content gates, an optional screen, the meaning audit in both directions, then scoring. Each try ends in exactly one place."),
    ("The search", "Each round runs one try per writer slot per active unit. A unit keeps its best text and an archive of five; near-floor readings are re-checked."),
    ("Acceptance", "When every unit passes, the assembled document gets fresh readings, content gates and a document meaning audit. PASS, FAIL, INCOMPLETE or NO_EDITABLE_CONTENT."),
];

impl State {
    pub fn run_action(&mut self, id: ActionId) -> Option<ActionId> {
        match id {
            ActionId::StartRun => self.start_run(),
            ActionId::TestTeam => self.test_team(),
            ActionId::LoadFile => {
                self.draft = SAMPLE_DRAFT.into();
                self.notify("Loaded report.md (prototype: sample text)");
            }
            ActionId::StopAfterRound => self.stop_after_round(),
            ActionId::StopNow => self.stop_now(),
            ActionId::ToggleView => self.view = self.view.next(),
            ActionId::Copy => self.notify("Copied the result to the clipboard (prototype: not really)"),
            ActionId::Save => self.notify("Saved deslopified.txt (prototype: not really)"),
            ActionId::Reuse => self.back_to_setup(true),
            ActionId::BackToSetup => self.back_to_setup(false),
            // Opening dialogs is the variant's job.
            ActionId::AddWriter | ActionId::WritingDesk | ActionId::Help => return Some(id),
        }
        None
    }

    pub fn phase_label(&self) -> &'static str {
        match self.phase {
            Phase::Setup => "setup",
            Phase::Running => "running",
            Phase::Validating => "final validation",
            Phase::Result => "result",
        }
    }
}
