//! Corpus selection, execution and reports for the exploratory benchmark.

pub mod corpus;
mod evidence;
mod holdout;
mod progress;
mod report;

pub(crate) use progress::{observed_rows, run_active};

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::Local;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::battery::Param;
use crate::cli::repr_arg as repr_string;
use crate::engine::{self, Config, RunState, Scores, Snapshot};
use crate::json::str_field;
use crate::math::{round, sum_with_finite_correction};
use crate::observe;
use crate::providers::{self, JevClient, JevScorer, Member, ProviderError};
use crate::{preservation, spec};

pub use corpus::{Case, cases_for};
use evidence::{add_interrupted_usage, editing_usage, recover_native_edit};
use report::publish;
pub use report::summarize;

struct Settings {
    writers: Vec<String>,
    temperatures: Vec<f64>,
    meta: Value,
    parallel: usize,
    system_file: Option<PathBuf>,
    tag: String,
}

impl Settings {
    fn from_args(args: &Value) -> Result<Self, String> {
        let writers = providers::writer_specs(str_field(args, "writers"));
        let temp = str_field(args, "temp");
        let temperatures = temp
            .split(',')
            .map(|t| {
                crate::cli::parse_float(t).ok_or_else(|| {
                    format!(
                        "ValueError: could not convert string to float: {}",
                        repr_string(t)
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let parallel = args["parallel"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or("--parallel must be a positive number of concurrent texts")?;
        if temperatures.iter().any(|value| !value.is_finite()) {
            return Err("--temp requires finite values".into());
        }
        if args["tolerance"] != 0 {
            return Err("ValueError: Every parameter is mandatory; tolerance must be zero".into());
        }
        if !args["threshold"].is_null() {
            return Err(
                "ValueError: Global threshold overrides are disabled; use a versioned per-parameter policy"
                    .into(),
            );
        }
        if args["polish"].as_i64().unwrap_or(0) < 0
            || args["patience"].as_i64().unwrap_or(0) < 1
            || args["k"].as_i64().unwrap_or(0) < 1
        {
            return Err("ValueError: Invalid search limits".into());
        }
        let system_file = args["system_file"].as_str().map(crate::arguments::path);
        let system = system_file
            .as_ref()
            .map_or_else(|| "default".into(), |p| p.to_string_lossy().into_owned());
        let meta = json!({
            "writers":writers,
            "budget":args["budget"],
            "k":args["k"],
            "patience":args["patience"],
            "polish":args["polish"],
            "tolerance":args["tolerance"],
            "set":args["set"],
            "system":system,
            "temp":temp,
            "parallel": parallel,
            "arm": "editor",
        });
        Ok(Self {
            writers,
            temperatures,
            parallel,
            meta,
            system_file,
            tag: str_field(args, "tag").into(),
        })
    }

    fn configure_engine(
        &self,
        args: &Value,
        battery: Vec<Param>,
    ) -> (Config, IndexMap<String, Member>) {
        let mut copies = IndexMap::new();
        let mut members = IndexMap::new();
        for member in providers::resolve_members(&self.writers, &HashMap::new()) {
            let spec = member.spec();
            *copies.entry(spec.clone()).or_insert(0) += 1;
            members.insert(spec, member);
        }
        let cfg = Config {
            k: args["k"].as_u64().unwrap_or_default() as usize,
            budget: float_arg(&args["budget"]),
            patience: args["patience"].as_u64().unwrap_or_default() as usize,
            polish: args["polish"].as_u64().unwrap_or_default() as usize,
            tolerance: args["tolerance"].as_u64().unwrap_or_default() as usize,
            writers: copies.keys().cloned().collect(),
            threshold: float_arg(&args["threshold"]),
            temp_range: self.temperatures.clone(),
            copies,
            battery,
            ..Config::default()
        };
        (cfg, members)
    }
}

fn create_run_dir(tag: &str) -> std::io::Result<PathBuf> {
    let mut name = Local::now().format("%Y%m%d-%H%M%S").to_string();
    if !tag.is_empty() {
        name.push('-');
        name.push_str(tag);
    }
    let folder = crate::workspace()
        .join("bench")
        .join(crate::arguments::path(&name));
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(&folder)?;
    Ok(folder)
}

pub fn run(args: &[String]) -> i32 {
    crate::cli::run_command("bench", args, |parsed| {
        if parsed["resume"].is_string()
            && crate::cli::parse_explicit("bench", args)
                .ok()
                .and_then(|explicit| explicit.as_object().map(Map::len))
                != Some(1)
        {
            return Err(
                "--resume uses the settings from manifest.json. Pass only --resume PATH.".into(),
            );
        }
        execute(parsed)
    })
}

fn file_error(err: io::Error) -> String {
    err.to_string()
}

fn describe_path_error(err: &io::Error, path: &Path) -> String {
    let name = match err.kind() {
        io::ErrorKind::AlreadyExists => "FileExistsError",
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    };
    format!(
        "{name}: {}",
        crate::file_error(err, &crate::arguments::display(path))
    )
}

fn provider_error(err: ProviderError) -> String {
    format!("{}: {}", err.name, err)
}

fn float_arg(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok())
}

fn run_state(cfg: &Config, directory: PathBuf, text: &str) -> RunState {
    RunState::new(cfg.state_metadata(), Some(directory), text)
}

fn average(scores: &Scores) -> Option<f64> {
    (!scores.is_empty()).then(|| {
        round(
            sum_with_finite_correction(scores.values().copied()) / scores.len() as f64,
            3,
        )
    })
}

fn at_floor(value: Option<&f64>, floor: f64) -> bool {
    value.is_some_and(|value| (floor..=1.0).contains(value))
}

fn signals(text: &str, profile: &str) -> Map<String, Value> {
    spec::computed_scores(text, &[], profile)
        .into_iter()
        .filter_map(|(id, score)| {
            score
                .as_f64()
                .filter(|score| *score < 0.8)
                .map(|score| (id, Value::from(round(score, 2))))
        })
        .collect()
}

fn benchmark_row(
    item: &Case,
    text: &str,
    state: &Snapshot,
    health: &Value,
    battery: &[Param],
    seconds: f64,
    profile: &str,
) -> Value {
    let failing = battery
        .iter()
        .filter(|p| !at_floor(state.scores.get(&p.id), p.floor()))
        .map(|p| &p.id)
        .collect::<Vec<_>>();
    let req_in = battery
        .iter()
        .filter(|p| at_floor(state.baseline.get(&p.id), p.floor()))
        .count();

    json!({
        "verdict":health["verdict"],
        "verdict_reasons":health["reasons"],
        "writer_calls":health["writer_calls"],
        "writer_ok":health["writer_ok"],
        "try_outcomes":health["outcomes"],
        "stage_seconds":health["stage_seconds"],
        "id":item.id,
        "genre":item.genre,
        "expect":item.expect,
        "success":state.success,
        "outcome":state.outcome.chars().take(120).collect::<String>(),
        "rounds":state.iteration,
        "seconds":round(seconds, 1),
        "cost":state.cost_jev + state.cost_gen,
        "edit_writer_cost":state.cost_gen,
        "edit_judge_cost":state.cost_jev,
        "words_in":preservation::word_count(&item.text),
        "words_out":preservation::word_count(text),
        "text_in":item.text,
        "text_out":text,
        "unchanged":preservation::trim(text) == preservation::trim(&item.text),
        "exact_unchanged":text == item.text,
        "source_fallback":text == item.text && !state.success && state.outcome_code != "NO_EDITABLE_CONTENT",
        "measurements": {
            "mean_in": measurement(&state.baseline),
            "mean_out": measurement(&state.scores),
        },
        "kept":round(crate::engine::closeness_lex(&item.text, text), 3),
        "req_in":req_in,
        "req_out":battery.len() - failing.len(),
        "n_req":battery.len(),
        "mean_in":average(&state.baseline),
        "mean_out":average(&state.scores),
        "failing":failing,
        "computed_in":signals(&item.text, profile),
        "computed_out":signals(text, profile),
        "gates_ok":spec::check(text, &spec::Source::of(&item.text, profile)).is_empty(),
        "funnel":state.funnel,
        "units":state.units.len(),
        "outcome_code":state.outcome_code,
        "evaluation":state.evaluation,
        "final_validation":state.final_validation,
        "evaluation_metadata":state.evaluation_metadata,
    })
}

fn measurement(scores: &Scores) -> Value {
    json!({
        "value": average(scores),
        "reason": scores.is_empty().then_some("no_scores"),
        "question_count": scores.len(),
    })
}

async fn run_one(
    item: Case,
    cfg: Arc<Config>,
    api: Arc<engine::LiveEngineApi>,
    case_path: PathBuf,
    slots: Arc<Semaphore>,
) -> Result<(), String> {
    let _slot = slots.acquire().await.map_err(|err| err.to_string())?;
    let mut progress = progress::Progress::load(&case_path).map_err(file_error)?;
    if progress.edit().result().is_some() {
        return Ok(());
    }
    let path = progress.edit_dir(&case_path);
    let restored = if progress.edit().status() == "uncertain" {
        let events = observe::read_events(&path, true).map_err(file_error)?;
        recover_native_edit(&path, &item, &events)
            .map_err(file_error)?
            .map(|snapshot| (path, snapshot, events))
    } else {
        None
    };
    let recovered = restored.is_some();
    let (path, snapshot, events, seconds) = match restored {
        Some((path, snapshot, events)) => {
            let elapsed = snapshot.elapsed;
            (path, snapshot, events, elapsed)
        }
        None => {
            let path = progress.begin_edit(&case_path).map_err(file_error)?;
            fs::create_dir_all(&path).map_err(file_error)?;
            fs::write(path.join("input.txt"), &item.text).map_err(file_error)?;
            let api = api.with_request_dir(Some(path.join("requests")));
            let state = run_state(&cfg, path.clone(), &item.text);
            let start = Instant::now();
            let result = engine::run(&cfg, &state, &api, &item.text).await;
            if !path.join("history.json").is_file() {
                return Err(format!(
                    "{}: {}",
                    item.id,
                    result.err().map_or_else(
                        || "Editing artifacts are incomplete".into(),
                        |error| error.to_string()
                    )
                ));
            }
            let events = observe::load(&path).map_err(file_error)?;
            (
                path,
                state.snapshot(),
                events,
                start.elapsed().as_secs_f64(),
            )
        }
    };
    let mut health = observe::summarize(&events, true);
    if snapshot.status == "error" {
        health["verdict"] = json!("invalid");
        health["reasons"]
            .as_array_mut()
            .expect("observer reasons")
            .push(json!(snapshot.outcome));
    }
    let mut row = benchmark_row(
        &item,
        &snapshot.text,
        &snapshot,
        &health,
        &cfg.battery,
        seconds,
        &cfg.profile,
    );
    let mut usage = editing_usage(&path, &events, &health, false).map_err(file_error)?;
    usage["edit_writer_recorded_cost"] = json!(snapshot.cost_gen);
    row["cost"] = json!(
        snapshot.cost_gen
            + usage["edit_judge_recorded_cost"]
                .as_f64()
                .unwrap_or_default()
    );
    row["edit_recovered"] = json!(recovered);
    row.as_object_mut()
        .expect("benchmark row")
        .extend(usage.as_object().expect("editing usage").clone());
    progress::save(
        &path.join("observe.txt"),
        observe::render(&item.id, &health, 170).as_bytes(),
    )
    .map_err(file_error)?;
    progress.finish_edit(&case_path, row).map_err(file_error)
}

fn selected_cases(args: &Value) -> Result<Vec<Case>, String> {
    let set = str_field(args, "set");
    let cases = cases_for(set, "");
    if cases.is_empty() {
        return Err(format!(
            "The {set} benchmark set has no cases. Choose --set pairs, heldout or all."
        ));
    }
    let Some(ids) = args["ids"].as_str() else {
        return Ok(cases);
    };
    let requested: Vec<_> = ids.split(',').map(str::trim).collect();
    if requested.iter().any(|id| id.is_empty()) {
        return Err("--ids requires a nonempty comma-separated list of case IDs".into());
    }
    for id in &requested {
        if !cases.iter().any(|case| &case.id == id) {
            return Err(format!(
                "Unknown case ID {id:?} in --set {set}. Choose an ID in that set."
            ));
        }
    }
    Ok(cases
        .into_iter()
        .filter(|case| requested.contains(&case.id.as_str()))
        .collect())
}

fn execute(args: &Value) -> Result<(), String> {
    let resume = args["resume"].as_str().map(crate::arguments::path);
    let saved = resume
        .as_ref()
        .map(|path| progress::Manifest::load(path))
        .transpose()
        .map_err(|error| format!("Cannot resume benchmark: {error}"))?;
    let args = saved.as_ref().map_or(args, |manifest| &manifest.args);
    let mut settings = Settings::from_args(args)?;
    let cases = selected_cases(args)?;
    let battery = crate::battery::load_installed()?.into_owned();
    let key = crate::providers::openrouter_key()?;
    let scorer =
        JevScorer::new(&key, crate::battery::DEFAULT_JUDGE, None).map_err(provider_error)?;
    let system = settings
        .system_file
        .as_ref()
        .map(|file| {
            fs::read_to_string(file)
                .map(|text| crate::normalize_newlines(&text))
                .map_err(|err| describe_path_error(&err, file))
        })
        .transpose()?;
    let (cfg, members) = settings.configure_engine(args, battery.clone());
    cfg.validate().map_err(|error| error.to_string())?;
    let generators =
        providers::writer_generators(members.into_values(), system.as_deref(), &cfg.profile)
            .map_err(provider_error)?;
    let holdout = Arc::new(JevClient::new(&key, &cfg.jev_model, None).map_err(provider_error)?);
    settings.meta["engine"] = cfg.state_metadata();
    settings.meta["app_version"] = json!(env!("CARGO_PKG_VERSION"));
    let binary = std::env::current_exe()
        .and_then(fs::read)
        .map_err(file_error)?;
    settings.meta["binary_sha256"] = json!(format!("{:x}", Sha256::digest(binary)));
    settings.meta["policy_sha256"] = json!(crate::battery::canonical_digest(&json!(cfg.battery)));
    settings.meta["bundled_policy_sha256"] = json!(crate::battery::canonical_digest(&json!(
        crate::battery::bundled()
    )));
    settings.meta["writer_settings"] = json!(
        generators
            .iter()
            .map(|(model, generator)| (model.clone(), generator.benchmark_identity()))
            .collect::<Map<String, Value>>()
    );
    settings.meta["holdout_plan"] = holdout::plan(&cfg.battery, args["alternate_style"] == true);
    settings.meta["judge_endpoint"] = json!(holdout.endpoint());
    settings.meta["judge_adapter"] = json!(crate::providers::NATIVE_EVALUATOR_VERSION);
    let manifest = progress::Manifest::new(args.clone(), settings.meta, &cases);

    let path = match (resume, saved) {
        (Some(path), Some(saved)) => {
            if saved != manifest {
                return Err("Cannot resume benchmark: the binary, selected inputs, policy, prompts or provider settings differ from manifest.json".into());
            }
            path
        }
        _ => create_run_dir(&settings.tag).map_err(file_error)?,
    };
    let _lock = progress::lock(&path).map_err(file_error)?;
    manifest.save(&path).map_err(file_error)?;
    crate::output::print_paths(format_args!(
        "results: {}\n",
        crate::arguments::display(&path)
    ))
    .map_err(file_error)?;
    let cfg = Arc::new(cfg);
    let api = Arc::new(engine::LiveEngineApi::new(scorer, generators, battery));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(file_error)?;
    runtime.block_on(async {
        let slots = Arc::new(Semaphore::new(settings.parallel.min(cases.len())));
        let mut tasks = JoinSet::new();
        for item in cases {
            let case_path = path.join(&item.id);
            tasks.spawn(run_one(
                item,
                Arc::clone(&cfg),
                Arc::clone(&api),
                case_path,
                Arc::clone(&slots),
            ));
        }
        finish_tasks(tasks).await?;
        let records = || -> Result<Vec<Value>, String> {
            Ok(observed_rows(&path)
                .map_err(file_error)?
                .into_iter()
                .map(|(_, _, row)| row)
                .collect())
        };
        // The aggregate is readable while holdout work is in flight.
        progress::write_results(&path, &manifest.meta, &records()?).map_err(file_error)?;

        let slots = Arc::new(Semaphore::new(settings.parallel.min(manifest.cases.len())));
        let plan = Arc::new(manifest.meta["holdout_plan"].clone());
        let mut tasks = JoinSet::new();
        for case in &manifest.cases {
            let path = path.join(&case.id);
            let (holdout, slots, plan) =
                (Arc::clone(&holdout), Arc::clone(&slots), Arc::clone(&plan));
            tasks.spawn(async move { holdout::run(&holdout, &path, &plan, &slots).await });
        }
        finish_tasks(tasks).await?;
        publish(&path, manifest.meta.clone(), records()?)
    })
}

async fn finish_tasks(mut tasks: JoinSet<Result<(), String>>) -> Result<(), String> {
    let mut errors = Vec::new();
    while let Some(task) = tasks.join_next().await {
        if let Err(error) = task
            .map_err(|error| error.to_string())
            .and_then(|result| result)
        {
            errors.push(error);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::{report::case_counts, *};
    use crate::engine::{EngineApi, EngineError, Reply, ScoreRequest, ScoreResponse, StreamSink};

    #[test]
    fn summary_distinguishes_exact_retention_and_counts_records_without_a_verdict() {
        let source = "Water the plants.\n";
        let item = Case {
            id: "fixture".into(),
            text: source.into(),
            expect: "unchanged".into(),
            genre: "note".into(),
        };
        let config = Config::default();
        let state = run_state(&config, PathBuf::new(), source);
        let row = benchmark_row(
            &item,
            source.trim_end(),
            &state.snapshot(),
            &Value::Null,
            &[],
            0.0,
            &config.profile,
        );
        assert_eq!(row["unchanged"], true);
        assert_eq!(row["exact_unchanged"], false);
        assert_eq!(row["kept"], 1.0);
        let rows = [
            json!({"id": "recorded", "cost": 0.0749, "edit_attempts": 1, "verdict": "valid", "holdout_status": "recorded", "measurements": {"holdout_faith": {"answered_questions": 2}}}),
            json!({"id": "unanswered", "edit_attempts": 1, "edit_status": "uncertain"}),
            json!({"id": "pending", "edit_status": "pending"}),
        ];
        assert_eq!(
            case_counts(&rows),
            json!({"planned": 3, "attempted": 2, "answered": 1, "valid": 1, "comparable": 1})
        );
        let summary = summarize(&rows, &json!({"holdout_cost": 0.0002}));
        assert!(
            summary.contains("Editing $0.0749; holdout $0.0002; combined $0.0751."),
            "{summary}"
        );
    }

    #[test]
    fn interrupted_edit_includes_recorded_writer_cost_and_missing_usage() {
        let dir = tempfile::tempdir().unwrap();
        let events = [
            json!({"kind":"run_start","schema_version":crate::json::RUN_EVENT_SCHEMA_VERSION,"t":0,"ts":100}),
            json!({"kind":"try","outcome":"scored","writer_calls":2,"writer_ok":1,"writer_cost":0.0123,
                   "writer":{"tokens":10,"prompt_tokens":20},"t":1,"ts":101}),
            json!({"kind":"try","outcome":"scored","writer_calls":1,"writer_ok":1,"writer_cost":0.0002,"t":2,"ts":102}),
        ];
        let log = events
            .iter()
            .map(|event| format!("{event}\n"))
            .collect::<String>();
        fs::write(dir.path().join("events.jsonl"), log).unwrap();
        let mut row = json!({"cost":0.001, "edit_writer_recorded_cost":0.001});
        add_interrupted_usage(&mut row, &[dir.path().to_path_buf()]).unwrap();
        assert_eq!(row["edit_writer_calls"], 3);
        assert_eq!(row["edit_writer_missing_usage_calls"], 2);
        assert_eq!(
            row["interrupted_edit_usage"][0]["edit_writer_recorded_cost"],
            0.0125
        );
        for key in ["cost", "edit_writer_recorded_cost"] {
            assert!((row[key].as_f64().unwrap() - 0.0135).abs() < 1e-12);
        }
    }

    struct FailingWriters {
        models: Vec<String>,
        scores: Scores,
    }

    #[async_trait::async_trait]
    impl EngineApi for FailingWriters {
        fn models(&self) -> Option<Vec<String>> {
            Some(self.models.clone())
        }

        async fn score(&self, _: ScoreRequest<'_>) -> Result<ScoreResponse, EngineError> {
            Ok(ScoreResponse {
                scores: self.scores.clone(),
                cost: 0.0,
                records: None,
            })
        }

        async fn audit(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(preservation::Audit, f64), EngineError> {
            panic!("the unchanged source already has a preservation proof")
        }

        async fn rewrite(
            &self,
            _: &str,
            _: &str,
            _: f64,
            _: StreamSink,
        ) -> Result<Reply, EngineError> {
            Err(EngineError::new("ValueError", "unexpected writer response"))
        }
    }

    #[tokio::test]
    async fn benchmark_weights_resolved_writers_in_slot_planning_and_breaker_limits() {
        const WEIGHTED: &str = "openrouter:zeta/first";
        const SINGLE: &str = "openrouter:alpha/second";
        const SOURCE: &str = "The valve keeps the tank cool.";

        for writers in [
            ["zeta/first", "zeta/first", "alpha/second"],
            [WEIGHTED, "alpha/second", "zeta/first"],
        ] {
            let args = crate::cli::parse(
                "bench",
                &[
                    "--writers".into(),
                    writers.join(","),
                    "--k".into(),
                    "12".into(),
                ],
            )
            .unwrap();
            let settings = Settings::from_args(&args).unwrap();
            assert_eq!(settings.meta["writers"], json!(writers));

            let (mut cfg, members) =
                settings.configure_engine(&args, crate::battery::bundled().to_vec());
            assert_eq!(cfg.writers, [WEIGHTED, SINGLE]);
            assert_eq!(cfg.copies[WEIGHTED], 2);
            assert_eq!(cfg.copies[SINGLE], 1);
            cfg.max_iters = Some(1);
            cfg.backoff = 0.0;
            cfg.writer_concurrency = 1;
            let api = FailingWriters {
                models: members.into_keys().collect(),
                scores: cfg
                    .battery
                    .iter()
                    .filter(|param| param.id != "faithful")
                    .map(|param| (param.id.clone(), 0.0))
                    .collect(),
            };
            assert_eq!(api.models, [WEIGHTED, SINGLE]);

            let state = RunState::new(cfg.state_metadata(), None, SOURCE);
            assert_eq!(
                engine::run(&cfg, &state, &api, SOURCE).await.unwrap(),
                SOURCE
            );
            let snapshot = state.snapshot();
            assert_eq!(snapshot.cands.len(), 12);
            for (model, planned, tried) in [(WEIGHTED, 8, 6), (SINGLE, 4, 3)] {
                assert_eq!(
                    snapshot
                        .cands
                        .iter()
                        .filter(|candidate| candidate.model == model)
                        .count(),
                    planned
                );
                assert_eq!(snapshot.model_stats[model].tries, tried);
                assert!(snapshot.model_stats[model].tripped);
            }
        }
    }
}
