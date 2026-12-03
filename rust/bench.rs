//! Corpus selection, execution and reports for the exploratory benchmark.

pub mod corpus;
mod holdout;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::Local;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::battery::Param;
use crate::cli::repr_arg as repr_string;
use crate::engine::{self, Config, EngineApi, RunState, Scores, Snapshot};
use crate::math::{round, sum_with_finite_correction};
use crate::observe;
use crate::providers::{self, ChatGenerator, JevClient, JevScorer, Member, ProviderError};
use crate::{preservation, spec};

pub use corpus::{Case, cases_for};

fn str_field<'a>(row: &'a Value, field: &str) -> &'a str {
    row[field].as_str().unwrap_or_default()
}

fn float_field(row: &Value, field: &str) -> f64 {
    row[field].as_f64().unwrap_or(f64::NAN)
}

fn mean(rows: &[&Value], field: &str) -> f64 {
    sum_with_finite_correction(rows.iter().map(|row| float_field(row, field))) / rows.len() as f64
}

fn precise(value: f64, decimals: usize) -> String {
    if value.is_nan() {
        "nan".into()
    } else {
        format!("{value:.decimals$}")
    }
}

fn value_repr(value: &Value) -> String {
    crate::json::repr(value, repr_string)
}

fn format_meta(meta: &Value) -> String {
    let Some(nonfinite_budget) = meta["budget"]
        .as_str()
        .and_then(|budget| budget.parse::<f64>().ok())
    else {
        return value_repr(meta);
    };
    let expected = format!("'budget': {}", value_repr(&meta["budget"]));
    let budget = if nonfinite_budget.is_nan() {
        "nan"
    } else if nonfinite_budget.is_sign_negative() {
        "-inf"
    } else {
        "inf"
    };
    value_repr(meta).replacen(&expected, &format!("'budget': {budget}"), 1)
}

fn metric_repr(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::Null) => "nan".into(),
        Some(value) => value_repr(value),
        None => "None".into(),
    }
}

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// Serialize the summary with the original headings, ordering, and spacing.
pub fn summarize(rows: &[Value], meta: &Value) -> String {
    let mut lines = vec![
        "# Deslopify exploratory benchmark".into(),
        String::new(),
        "Synthetic/legacy examples and alternate questions are diagnostics, not an independent human validation or threshold calibration.".into(),
        String::new(),
        format_meta(meta),
        String::new(),
        "| text | genre | run | passes | req in→out | mean in→out | holdout slop in→out | holdout faith | words in→out | kept | rounds | s | $ | left failing |".into(),
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|".into(),
    ];
    for row in rows {
        let failing = strings(&row["failing"]).collect::<Vec<_>>().join(", ");
        lines.push(format!(
            "| {} | {} | {} {}/{} | {}{} | {}→{}/{} | {}→{} | {}→{} | {} | {}→{} | {} | {} | {} | {} | {} |",
            str_field(row, "id"),
            str_field(row, "genre"),
            row["verdict"].as_str().unwrap_or("?"),
            row.get("writer_ok").map(value_repr).unwrap_or_else(|| "?".into()),
            row.get("writer_calls").map(value_repr).unwrap_or_else(|| "?".into()),
            if row["success"] == true { "yes" } else { "no" },
            if row["unchanged"] == true { " (unchanged)" } else { "" },
            row["req_in"], row["req_out"], row["n_req"],
            value_repr(&row["mean_in"]), value_repr(&row["mean_out"]),
            metric_repr(row, "holdout_slop_in"), metric_repr(row, "holdout_slop_out"),
            metric_repr(row, "holdout_faith"), row["words_in"], row["words_out"],
            value_repr(&row["kept"]), row["rounds"], value_repr(&row["seconds"]),
            precise(float_field(row, "cost"), 4),
            if failing.is_empty() { "-" } else { &failing },
        ));
    }

    lines.extend([
        String::new(),
        "**Run** is the run's validity (`deslop-observe`) and writer calls that succeeded. A text whose writers never got through reports".into(),
        "\"unchanged\" without measuring the deslopper.".into(),
        String::new(),
    ]);
    let bad: Vec<_> = rows
        .iter()
        .filter(|row| !row["verdict"].is_null() && row["verdict"] != "valid")
        .collect();
    lines.extend(bad.iter().map(|row| {
        format!(
            "- **{}** {}: {}",
            str_field(row, "id"),
            str_field(row, "verdict"),
            strings(&row["verdict_reasons"])
                .collect::<Vec<_>>()
                .join("; "),
        )
    }));
    lines.push(String::new());
    let passes = |row: &&Value| row["success"] == true;
    if bad.is_empty() {
        lines.push(String::new());
    } else {
        let valid: Vec<_> = rows
            .iter()
            .filter(|row| row.get("verdict").is_none_or(|v| v == "valid"))
            .collect();
        lines.push(format!(
            "**Passing (valid runs only):** {}/{}.",
            valid.iter().copied().filter(passes).count(),
            valid.len(),
        ));
    }

    let all: Vec<_> = rows.iter().collect();
    let needed: Vec<_> = rows
        .iter()
        .filter(|row| row["expect"] == "deslop")
        .collect();
    let total = sum_with_finite_correction(rows.iter().map(|row| float_field(row, "cost")));
    lines.push(format!(
        "**Passing:** {}/{}. **Total cost:** ${}. **Mean seconds per text:** {}.",
        rows.iter().filter(passes).count(),
        rows.len(),
        precise(total, 4),
        precise(mean(&all, "seconds"), 1),
    ));
    lines.push(format!(
        "**Texts that needed deslopifying ({}):** required parameters {} → {} of {}; mean score {} → {}; holdout slop {} → {}; holdout faithfulness {}.",
        needed.len(),
        precise(mean(&needed, "req_in"), 1),
        precise(mean(&needed, "req_out"), 1),
        needed.first().and_then(|row| row["n_req"].as_u64()).unwrap_or(0),
        precise(mean(&needed, "mean_in"), 3),
        precise(mean(&needed, "mean_out"), 3),
        precise(mean(&needed, "holdout_slop_in"), 3),
        precise(mean(&needed, "holdout_slop_out"), 3),
        precise(mean(&needed, "holdout_faith"), 3),
    ));
    let signal_total = |field| {
        rows.iter()
            .filter_map(|row| row[field].as_object().map(Map::len))
            .sum::<usize>()
    };
    lines.push(format!(
        "**Deterministic candidate signals left:** {} (input: {}); these require contextual adjudication.",
        signal_total("computed_out"),
        signal_total("computed_in"),
    ));
    for row in rows
        .iter()
        .filter(|row| row["expect"] == "unchanged" || row["expect"] == "formal")
    {
        lines.push(format!(
            "**{} ({}):** unchanged={}, kept {}% of its words, holdout faithfulness {}.",
            str_field(row, "id"),
            str_field(row, "expect"),
            value_repr(&row["unchanged"]),
            precise(float_field(row, "kept") * 100.0, 0),
            metric_repr(row, "holdout_faith"),
        ));
    }
    lines.extend([String::new(), "## Texts, in and out".into(), String::new()]);
    for row in rows {
        lines.extend([
            format!("### {} ({})", str_field(row, "id"), str_field(row, "genre")),
            String::new(),
            "In:".into(),
            String::new(),
            "```text".into(),
            str_field(row, "text_in").into(),
            "```".into(),
            String::new(),
            "Out:".into(),
            String::new(),
            "```text".into(),
            str_field(row, "text_out").into(),
            "```".into(),
            String::new(),
        ]);
    }
    lines.join("\n") + "\n"
}

fn write_results(path: &Path, meta: Value, rows: Vec<Value>) -> Result<(), String> {
    let document = json!({"meta":meta,"rows":rows});
    let data = crate::json::dumps(&document, Some(1), false);
    // Benchmark results use NaN for undefined holdout means and missing alternate questions.
    // serde_json emits null for nonfinite floats.
    let data = ["holdout_slop_in", "holdout_slop_out", "holdout_faith"]
        .iter()
        .fold(data, |text, key| {
            text.replace(
                &format!("\n   \"{key}\": null"),
                &format!("\n   \"{key}\": NaN"),
            )
        });
    let data = match document["meta"]["budget"]
        .as_str()
        .and_then(|budget| budget.parse::<f64>().ok())
    {
        Some(value) => {
            let token = if value.is_nan() {
                "NaN"
            } else if value.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            };
            data.replacen(
                &format!("\n  \"budget\": {}", document["meta"]["budget"]),
                &format!("\n  \"budget\": {token}"),
                1,
            )
        }
        None => data,
    };
    fs::write(path.join("results.json"), data).map_err(file_error)?;
    let rows = document["rows"].as_array().expect("benchmark rows");
    if rows.iter().any(|row| {
        row["expect"] == "deslop" && (row["mean_in"].is_null() || row["mean_out"].is_null())
    }) {
        return Err("Benchmark row lacks a required input or output mean".into());
    }
    let summary = summarize(rows, &document["meta"]);
    fs::write(path.join("summary.md"), &summary).map_err(file_error)?;
    let (single, summaries) = observe::build(path).map_err(file_error)?;
    fs::write(
        path.join("observe.txt"),
        observe::render_built(single, &summaries, 170),
    )
    .map_err(file_error)?;
    crate::output::print_line(format_args!("{summary}"))?;
    crate::output::print_paths(format_args!(
        "results: {}\n",
        crate::arguments::display(path)
    ))
    .map_err(file_error)?;
    Ok(())
}

#[derive(Debug)]
struct Settings {
    writers: Vec<String>,
    temperatures: Vec<f64>,
    meta: Value,
    parallel: i64,
    system_file: Option<PathBuf>,
    tag: String,
}

impl Settings {
    fn from_args(args: &Value) -> Result<Self, String> {
        let writers = str_field(args, "writers")
            .split(',')
            .map(crate::preservation::trim)
            .filter(|writer| !writer.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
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
            "holdout_cost":0.0,
        });
        Ok(Self {
            writers,
            temperatures,
            parallel: args["parallel"].as_i64().unwrap_or_default(),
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
    let args = match crate::cli::parse("bench", args) {
        Ok(args) => args,
        Err(status) => return status,
    };
    match execute(&args) {
        Ok(()) => 0,
        Err(message) => {
            crate::output::print_stderr(format_args!("{message}"));
            1
        }
    }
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
    RunState::new(
        json!({
            "writers": cfg.writers,
            "jev_model": cfg.jev_model,
            "k": cfg.k,
            "budget": cfg.budget,
            "patience": cfg.patience,
            "polish": cfg.polish,
            "threshold": cfg.threshold,
        }),
        Some(directory),
        text,
    )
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
        "cost":round(state.cost_jev + state.cost_gen, 4),
        "words_in":preservation::word_count(&item.text),
        "words_out":preservation::word_count(text),
        "text_in":item.text,
        "text_out":text,
        "unchanged":preservation::trim(text) == preservation::trim(&item.text),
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

async fn run_one(
    item: Case,
    cfg: Arc<Config>,
    api: Arc<impl EngineApi>,
    path: PathBuf,
    slots: Arc<Semaphore>,
) -> Result<Value, String> {
    fs::create_dir(&path).map_err(file_error)?;
    let state = run_state(&cfg, path.clone(), &item.text);
    let slot = slots.acquire().await.map_err(|err| err.to_string())?;
    let start = Instant::now();
    let result = engine::run(&cfg, &state, api.as_ref(), &item.text).await;
    drop(slot);
    let mut snapshot = state.snapshot();
    let text = match result {
        Ok(text) => text,
        Err(error) => {
            snapshot.outcome = format!("ERROR {error}");
            if snapshot.text.is_empty() {
                item.text.clone()
            } else {
                snapshot.text.clone()
            }
        }
    };
    let health = observe::summarize(&observe::load(&path).map_err(file_error)?, true);
    fs::write(
        path.join("observe.txt"),
        observe::render(&item.id, &health, 170),
    )
    .map_err(file_error)?;
    Ok(benchmark_row(
        &item,
        &text,
        &snapshot,
        &health,
        &cfg.battery,
        start.elapsed().as_secs_f64(),
        &cfg.profile,
    ))
}

async fn collect_rows(
    cases: Vec<Case>,
    cfg: Arc<Config>,
    api: Arc<impl EngineApi + 'static>,
    root: &Path,
    parallel: usize,
) -> Result<Vec<Value>, String> {
    let slots = Arc::new(Semaphore::new(parallel.min(cases.len())));
    let mut tasks = JoinSet::new();
    let mut rows = vec![Value::Null; cases.len()];
    for (idx, case) in cases.into_iter().enumerate() {
        let cfg = Arc::clone(&cfg);
        let api = Arc::clone(&api);
        let path = root.join(&case.id);
        let slots = Arc::clone(&slots);
        tasks.spawn(
            async move { Ok::<_, String>((idx, run_one(case, cfg, api, path, slots).await?)) },
        );
    }
    while let Some(task) = tasks.join_next().await {
        let (idx, row) = task.map_err(|err| err.to_string())??;
        rows[idx] = row;
    }
    Ok(rows)
}

fn execute(args: &Value) -> Result<(), String> {
    let key = std::env::var("OPENROUTER_API_KEY")
        .map_err(|_| "KeyError: 'OPENROUTER_API_KEY'".to_owned())?;
    let settings = Settings::from_args(args)?;
    let cases = cases_for(str_field(args, "set"), str_field(args, "ids"));
    let battery = crate::battery::load_installed()?.into_owned();
    let path = create_run_dir(&settings.tag).map_err(file_error)?;
    let parallel = usize::try_from(settings.parallel)
        .map_err(|_| "ValueError: Semaphore initial value must be >= 0")?;
    let scorer =
        JevScorer::new(&key, crate::battery::DEFAULT_JUDGE, None).map_err(provider_error)?;
    let system = settings
        .system_file
        .as_ref()
        .map(|file| {
            fs::read_to_string(file)
                .map(|text| text.replace("\r\n", "\n").replace('\r', "\n"))
                .map_err(|err| describe_path_error(&err, file))
        })
        .transpose()?;
    let (cfg, members) = settings.configure_engine(args, battery.clone());
    let cfg = Arc::new(cfg);
    let generators = members
        .into_iter()
        .map(|(spec, member)| {
            let provider = providers::provider(&member.provider).expect("resolved writer provider");
            let key = provider.key().unwrap_or_default();
            ChatGenerator::for_member(&member, &key, system.as_deref(), &cfg.profile)
                .map(|generator| (spec, generator))
                .map_err(provider_error)
        })
        .collect::<Result<IndexMap<_, _>, _>>()?;
    let api = Arc::new(engine::LiveEngineApi::new(scorer, generators, battery));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(file_error)?;
    let mut rows = runtime.block_on(collect_rows(
        cases,
        Arc::clone(&cfg),
        Arc::clone(&api),
        &path,
        parallel,
    ))?;
    drop(api);
    let holdout = JevClient::new(&key, &cfg.jev_model, None).map_err(provider_error)?;
    let cost = runtime.block_on(holdout::extend(holdout, &mut rows, &cfg.battery))?;
    let mut meta = settings.meta;
    meta["holdout_cost"] = json!(cost);
    write_results(&path, meta, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{EngineError, Reply, ScoreRequest, ScoreResponse, StreamSink};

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
