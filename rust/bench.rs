//! Corpus selection, execution and reports for the exploratory benchmark.

pub mod corpus;
mod holdout;
mod progress;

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
use crate::json::{str_field, strings};
use crate::math::{round, sum_with_finite_correction};
use crate::observe;
use crate::providers::{self, JevClient, JevScorer, Member, ProviderError};
use crate::{preservation, spec};

pub use corpus::{Case, cases_for};

fn float_field(row: &Value, field: &str) -> f64 {
    row[field].as_f64().unwrap_or(f64::NAN)
}

fn mean(rows: &[&Value], field: &str) -> f64 {
    let values: Vec<_> = rows.iter().filter_map(|row| row[field].as_f64()).collect();
    sum_with_finite_correction(values.iter().copied()) / values.len() as f64
}

fn precise(value: f64, decimals: usize) -> String {
    if value.is_nan() {
        "unavailable".into()
    } else {
        format!("{value:.decimals$}")
    }
}

fn value_repr(value: &Value) -> String {
    crate::json::repr(value, repr_string)
}

fn metric_repr(row: &Value, key: &str) -> String {
    if let Some(value) = row[key].as_f64() {
        return precise(value, 3);
    }
    let metric = &row["measurements"][key];
    let reason = metric["reason"]
        .as_str()
        .unwrap_or("missing measurement")
        .replace('_', " ");
    format!(
        "unavailable ({reason}, {} questions)",
        metric["question_count"].as_u64().unwrap_or_default()
    )
}

/// Format the benchmark summary for complete and incomplete case records.
pub fn summarize(rows: &[Value], meta: &Value) -> String {
    let mut lines = vec![
        "# Deslopify exploratory benchmark".into(),
        String::new(),
        "Synthetic/legacy examples and alternate questions are diagnostics, not an independent human validation or threshold calibration.".into(),
        String::new(),
        format!("Arm `{}` · set `{}`", meta["arm"].as_str().unwrap_or("editor"), str_field(meta, "set")),
        String::new(),
        "| text | genre | run | passes | req in→out | mean in→out | holdout slop in→out | holdout faith | words in→out | kept | exact | edit s | holdout s | edit $ | holdout $ | left failing |".into(),
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|".into(),
    ];
    for row in rows {
        let failing = strings(&row["failing"]).collect::<Vec<_>>().join(", ");
        lines.push(format!(
            "| {} | {} | {} {}/{} | {}{} | {}→{}/{} | {}→{} | {}→{} | {} | {}→{} | {} | {} | {} | {} | {} | {} | {} |",
            str_field(row, "id"),
            str_field(row, "genre"),
            row["verdict"].as_str().unwrap_or("?"),
            row.get("writer_ok").map(value_repr).unwrap_or_else(|| "?".into()),
            row.get("writer_calls").map(value_repr).unwrap_or_else(|| "?".into()),
            if row["success"] == true { "yes" } else { "no" },
            if row["source_fallback"] == true { " (source fallback)" } else if row["unchanged"] == true { " (unchanged)" } else { "" },
            row["req_in"], row["req_out"], row["n_req"],
            metric_repr(row, "mean_in"), metric_repr(row, "mean_out"),
            metric_repr(row, "holdout_slop_in"), metric_repr(row, "holdout_slop_out"),
            metric_repr(row, "holdout_faith"), row["words_in"], row["words_out"],
            value_repr(&row["kept"]), value_repr(&row["exact_unchanged"]), value_repr(&row["seconds"]),
            precise(float_field(row, "holdout_seconds"), 1), precise(float_field(row, "cost"), 4),
            precise(float_field(row, "holdout_cost"), 4),
            if failing.is_empty() { "-" } else { &failing },
        ));
    }

    lines.extend([
        String::new(),
        "**Run** shows the editing verdict and successful writer calls. Check the reasons below when a case is degraded or invalid.".into(),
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
    let summed =
        |field| sum_with_finite_correction(rows.iter().filter_map(|row| row[field].as_f64()));
    let edit_cost = summed("cost");
    let holdout_cost = meta["holdout_cost"]
        .as_f64()
        .unwrap_or_else(|| summed("holdout_cost"));
    let counts = case_counts(rows);
    lines.push(format!(
        "**Cases.** {} planned, {} attempted, {} answered, {} valid, {} comparable. {} passed.",
        counts["planned"],
        counts["attempted"],
        counts["answered"],
        counts["valid"],
        counts["comparable"],
        rows.iter().filter(passes).count(),
    ));
    lines.push(format!(
        "**Recorded cost.** Editing ${}; holdout ${}; combined ${}. Mean editing time {}s.",
        precise(edit_cost, 4),
        precise(holdout_cost, 4),
        precise(edit_cost + holdout_cost, 4),
        precise(mean(&all, "seconds"), 1),
    ));
    lines.push(format!(
        "**Usage and interruptions.** {} editing and {} holdout calls lack usable usage. {} editing and {} holdout attempts have uncertain provider activity.",
        summed("edit_missing_usage_calls") as u64, summed("holdout_missing_usage_calls") as u64,
        summed("uncertain_edit_attempts") as u64, summed("uncertain_holdout_attempts") as u64,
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
            "**{} ({}):** exact unchanged={}, trimmed unchanged={}, kept {}% of its words, holdout faithfulness {}.",
            str_field(row, "id"),
            str_field(row, "expect"),
            value_repr(&row["exact_unchanged"]),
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

fn case_counts(rows: &[Value]) -> Value {
    let attempted = rows
        .iter()
        .filter(|row| row["edit_attempts"].as_u64().unwrap_or_default() > 0);
    let answered = rows.iter().filter(|row| {
        row["measurements"]["holdout_faith"]["answered_questions"]
            .as_u64()
            .unwrap_or_default()
            > 0
    });
    let valid = rows.iter().filter(|row| row["verdict"] == "valid");
    let comparable = valid
        .clone()
        .filter(|row| row["holdout_status"] == "recorded");
    json!({
        "planned": rows.len(), "attempted": attempted.count(), "answered": answered.count(),
        "valid": valid.count(), "comparable": comparable.count(),
    })
}

fn publish(path: &Path, mut meta: Value, rows: Vec<Value>) -> Result<(), String> {
    let sum = |key| sum_with_finite_correction(rows.iter().filter_map(|row| row[key].as_f64()));
    let count = |key| rows.iter().filter_map(|row| row[key].as_u64()).sum::<u64>();
    meta["counts"] = case_counts(&rows);
    meta["edit_cost"] = json!(sum("cost"));
    meta["holdout_cost"] = json!(sum("holdout_cost"));
    meta["recorded_cost"] = json!(sum("cost") + sum("holdout_cost"));
    meta["calls"] = json!({
        "writer": count("edit_writer_calls"), "editing_judge": count("edit_judge_calls"), "holdout": count("holdout_calls"),
        "editing_missing_usage": count("edit_missing_usage_calls"), "holdout_missing_usage": count("holdout_missing_usage_calls"),
        "uncertain_edit_attempts": count("uncertain_edit_attempts"), "uncertain_holdout_attempts": count("uncertain_holdout_attempts"),
    });
    meta["questions"] = json!({
        "editing_requested": count("edit_judge_questions"), "editing_answered": count("edit_judge_answered"),
        "holdout_planned": rows.iter().map(|row| holdout::METRICS.iter().filter_map(|key| row["measurements"][key]["question_count"].as_u64()).sum::<u64>()).sum::<u64>(),
        "holdout_answered": rows.iter().map(|row| holdout::METRICS.iter().filter_map(|key| row["measurements"][key]["answered_questions"].as_u64()).sum::<u64>()).sum::<u64>(),
        "holdout_valid": rows.iter().map(|row| holdout::METRICS.iter().filter_map(|key| row["measurements"][key]["valid_questions"].as_u64()).sum::<u64>()).sum::<u64>(),
    });
    meta["seconds"] =
        json!({"editing": sum("edit_observed_seconds"), "holdout": sum("holdout_seconds")});
    meta["source_fallbacks"] = json!(
        rows.iter()
            .filter(|row| row["source_fallback"] == true)
            .count()
    );
    progress::write_results(path, &meta, &rows).map_err(file_error)?;
    let summary = summarize(&rows, &meta);
    progress::save(&path.join("summary.md"), summary.as_bytes()).map_err(file_error)?;
    let (single, summaries) = observe::build(path).map_err(file_error)?;
    progress::save(
        &path.join("observe.txt"),
        observe::render_built(single, &summaries, 170).as_bytes(),
    )
    .map_err(file_error)?;
    crate::output::print_line(format_args!("{summary}"))?;
    Ok(())
}

#[derive(Debug)]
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

fn terminal_writer_cost(end: &Value) -> Option<f64> {
    let total = end["cost_gen"].as_f64().filter(|cost| *cost >= 0.0)?;
    let models = end["writers"].as_object();
    let per_model_costs: Option<Vec<_>> = models.and_then(|models| {
        models
            .values()
            .map(|stats| stats["cost"].as_f64().filter(|cost| *cost >= 0.0))
            .collect()
    });
    Some(
        per_model_costs
            .filter(|costs| !costs.is_empty())
            .map_or(total, sum_with_finite_correction),
    )
}

fn editing_usage(
    path: &Path,
    events: &[Value],
    health: &Value,
    partial: bool,
) -> io::Result<Value> {
    let requests = path.join("requests");
    let mut calls = 0;
    let mut questions = 0;
    let mut answered = 0;
    let mut missing_judge = 0;
    let mut recorded_judge_cost = Vec::new();
    if requests.exists() {
        for entry in fs::read_dir(&requests)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(prefix) = name
                .to_str()
                .and_then(|name| name.strip_suffix("-request.json"))
            else {
                continue;
            };
            let read = |file: PathBuf| -> io::Result<Value> {
                let result = fs::read(file).and_then(|bytes| Ok(serde_json::from_slice(&bytes)?));
                if partial {
                    Ok(result.unwrap_or(Value::Null))
                } else {
                    result
                }
            };
            let request = read(entry.path())?;
            let response = requests.join(format!("{prefix}-response.json"));
            let response = if response.exists() {
                read(response)?
            } else {
                Value::Null
            };
            calls += 1;
            if let Some(ids) = request["questions"].as_object() {
                questions += ids.len();
                answered += ids
                    .keys()
                    .filter(|id| response["answers"].get(*id).is_some())
                    .count();
            }
            if let Some(cost) = response["usage"]["cost"]
                .as_f64()
                .filter(|cost| *cost >= 0.0)
            {
                recorded_judge_cost.push(cost);
            } else {
                missing_judge += 1;
            }
        }
    }
    let terminal_cost = events
        .iter()
        .rfind(|event| event["kind"] == "run_end")
        .and_then(terminal_writer_cost);
    let tries = events.iter().filter(|event| event["kind"] == "try");
    let writer_cost = |event: &Value| event["writer_cost"].as_f64().filter(|cost| *cost >= 0.0);
    let recorded_writer_cost = terminal_cost
        .unwrap_or_else(|| sum_with_finite_correction(tries.clone().filter_map(writer_cost)));
    let known_writers = tries
        .filter(|event| {
            (terminal_cost.is_some() || writer_cost(event).is_some())
                && event["writer"]["tokens"].is_u64()
                && event["writer"]["prompt_tokens"].is_u64()
        })
        .count();
    let writer_calls = health["writer_calls"].as_u64().unwrap_or_default();
    let missing_writer_usage = writer_calls.saturating_sub(known_writers as u64);
    Ok(json!({
        "edit_writer_calls": writer_calls,
        "edit_writer_recorded_cost": recorded_writer_cost,
        "edit_judge_calls": calls, "edit_judge_questions": questions, "edit_judge_answered": answered,
        "edit_judge_recorded_cost": sum_with_finite_correction(recorded_judge_cost),
        "edit_judge_missing_usage_calls": missing_judge, "edit_writer_missing_usage_calls": missing_writer_usage,
        "edit_missing_usage_calls": missing_judge as u64 + missing_writer_usage,
    }))
}

fn add_interrupted_usage(row: &mut Value, attempts: &[PathBuf]) -> io::Result<()> {
    row["edit_observed_seconds"] = row["seconds"].clone();
    if attempts.is_empty() {
        return Ok(());
    }
    let mut interrupted = Vec::new();
    for path in attempts {
        let events = observe::read_events(path, true)?;
        let health = observe::summarize(&events, false);
        let mut usage = editing_usage(path, &events, &health, true)?;
        usage["edit_observed_seconds"] = health["wall_s"].clone();
        usage["cost"] = json!(
            usage["edit_judge_recorded_cost"]
                .as_f64()
                .unwrap_or_default()
                + usage["edit_writer_recorded_cost"]
                    .as_f64()
                    .unwrap_or_default()
        );
        for key in [
            "edit_writer_calls",
            "edit_judge_calls",
            "edit_judge_questions",
            "edit_judge_answered",
            "edit_judge_missing_usage_calls",
            "edit_writer_missing_usage_calls",
            "edit_missing_usage_calls",
        ] {
            row[key] = json!(
                row[key].as_u64().unwrap_or_default() + usage[key].as_u64().unwrap_or_default()
            );
        }
        for key in [
            "cost",
            "edit_observed_seconds",
            "edit_judge_recorded_cost",
            "edit_writer_recorded_cost",
        ] {
            row[key] = json!(
                row[key].as_f64().unwrap_or_default() + usage[key].as_f64().unwrap_or_default()
            );
        }
        interrupted.push(usage);
    }
    row["interrupted_edit_usage"] = json!(interrupted);
    Ok(())
}

// A native run writes its terminal event and result artifacts before returning to
// the benchmark. Read those artifacts back if the benchmark checkpoint is missing.
fn recover_native_edit(path: &Path, item: &Case, events: &[Value]) -> io::Result<Option<Snapshot>> {
    let Some(end) = events.last().filter(|event| event["kind"] == "run_end") else {
        return Ok(None);
    };
    let Some(start) = events.first().filter(|event| event["kind"] == "run_start") else {
        return Ok(None);
    };
    let source_hash = crate::battery::text_hash(&item.text);
    if start["source_hash"] != source_hash {
        return Ok(None);
    }

    let read_json = |file: &str| -> io::Result<Value> {
        Ok(serde_json::from_slice(&fs::read(path.join(file))?)?)
    };
    let read = || -> io::Result<Option<Snapshot>> {
        let input = fs::read_to_string(path.join("input.txt"))?;
        let text = fs::read_to_string(path.join("best.txt"))?;
        let report = fs::read_to_string(path.join("report.md"))?;
        let evaluations = read_json("evaluation.json")?;
        let history = read_json("history.json")?;
        let text_hash = crate::battery::text_hash(&text);
        let code = end["outcome_code"].as_str().unwrap_or_default();
        let status = end["status"].as_str().unwrap_or_default();
        let outcome = end["outcome"].as_str().unwrap_or_default();
        let returned = &evaluations["returned_text"];
        let metadata = &evaluations["metadata"];
        let has_binding = returned["candidate_hash"] == text_hash
            && metadata["source_hash"] == source_hash
            && metadata["policy_hash"] == start["policy_hash"];
        if input != item.text
            || code.is_empty()
            || outcome.is_empty()
            || !matches!(status, "done" | "stopped" | "error")
            || !report.contains(&format!(
                "**Certification:** {code}. Candidate SHA-256: `{text_hash}`."
            ))
            || end["unchanged"] != json!(text == item.text)
            || !(has_binding || status == "error" && text == item.text && returned == &json!({}))
        {
            return Ok(None);
        }
        let (Some(writer_cost), Some(judge_cost)) = (
            terminal_writer_cost(end),
            end["cost_jev"].as_f64().filter(|cost| *cost >= 0.0),
        ) else {
            return Ok(None);
        };
        let success = serde_json::from_value(end["success"].clone())?;
        let iteration = serde_json::from_value(end["rounds"].clone())?;
        let elapsed = serde_json::from_value(end["elapsed"].clone())?;
        Ok(Some(Snapshot {
            text,
            status: status.into(),
            outcome: outcome.into(),
            outcome_code: code.into(),
            success,
            elapsed,
            iteration,
            cost_gen: writer_cost,
            cost_jev: judge_cost,
            scores: serde_json::from_value(history["final_scores"].clone())?,
            baseline: serde_json::from_value(history["baseline"].clone())?,
            units: serde_json::from_value(history["units"].clone())?,
            funnel: serde_json::from_value(history["funnel"].clone())?,
            evaluation: returned.clone(),
            evaluation_metadata: metadata.clone(),
            final_validation: evaluations["final_verification"].clone(),
            ..Snapshot::default()
        }))
    };
    match read() {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            ) =>
        {
            Ok(None)
        }
        result => result,
    }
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
    progress.finish_edit(&case_path, row).map_err(file_error)?;
    progress::save(
        &path.join("observe.txt"),
        observe::render(&item.id, &health, 170).as_bytes(),
    )
    .map_err(file_error)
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
    use super::*;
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
