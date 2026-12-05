//! Reports from saved JSONL logs and the live run watcher.
mod report;
mod summary;
mod watch;

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::{Map, Value};

use crate::json::{display, truthy as truth};

pub use report::{render, render_built};
pub use summary::summarize;

pub fn load(path: &Path) -> io::Result<Vec<Value>> {
    read_events(path, false)
}

pub(crate) fn read_events(path: &Path, follow: bool) -> io::Result<Vec<Value>> {
    let path = if path.is_dir() {
        path.join("events.jsonl")
    } else {
        path.to_owned()
    };
    let contents = match fs::read(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    parse_event_log(&contents, follow)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn parse_event_log(contents: &[u8], follow: bool) -> io::Result<Vec<Value>> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
    let mut events = Vec::new();
    for (index, line) in contents.split_inclusive(|byte| *byte == b'\n').enumerate() {
        // Polling may catch an incomplete JSON or UTF-8 record before the writer's newline.
        let may_be_partial = follow && !line.ends_with(b"\n");
        let line = match std::str::from_utf8(line) {
            Ok(line) => line,
            Err(_) if may_be_partial => break,
            Err(_) => return Err(invalid(format!("invalid UTF-8 on line {}", index + 1))),
        };
        if line.trim().is_empty() {
            continue;
        }
        let event = match crate::json::parse_event(line) {
            Some(event) => event,
            None if may_be_partial => break,
            None => return Err(invalid(format!("invalid run event on line {}", index + 1))),
        };
        if event["kind"].as_str().is_none_or(str::is_empty)
            || !event["t"].is_number()
            || !event["ts"].is_number()
        {
            return Err(invalid(format!("invalid run event on line {}", index + 1)));
        }
        events.push(event);
    }
    crate::json::validate_run_event_version(&events).map_err(invalid)?;
    Ok(events)
}

fn folders(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut folders: Vec<_> = fs::read_dir(path)?
        .map(|child| child.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    folders.retain(|child| child.is_dir());
    folders.sort();
    Ok(folders)
}

pub fn build(path: &Path) -> std::io::Result<(bool, Map<String, Value>)> {
    if path.join("manifest.json").is_file() {
        let rows = crate::bench::observed_rows(path)?;
        let active = crate::bench::run_active(path)?;
        let mut summaries = Map::new();
        for (id, dir, row) in rows {
            let recorded = row["edit_status"] == "recorded";
            let events = read_events(&dir, !recorded)?;
            let mut summary = summarize(&events, recorded);
            summary["verdict"] = row["verdict"].clone();
            summary["running"] =
                serde_json::json!(active && !recorded && row["edit_status"] != "pending");
            if recorded {
                for (source, target) in [
                    ("outcome", "outcome"),
                    ("success", "success"),
                    ("outcome_code", "outcome_code"),
                    ("verdict_reasons", "reasons"),
                ] {
                    summary[target] = row[source].clone();
                }
            }
            summary["benchmark"] = selected(
                &row,
                &[
                    "arm",
                    "edit_status",
                    "edit_attempts",
                    "edit_recovered",
                    "holdout_status",
                    "uncertain_edit_attempts",
                    "uncertain_holdout_attempts",
                    "cost",
                    "holdout_cost",
                    "recorded_cost",
                    "source_fallback",
                    "exact_unchanged",
                    "unchanged",
                    "kept",
                    "measurements",
                    "holdout_errors",
                    "holdout_calls",
                    "holdout_seconds",
                    "holdout_missing_usage_calls",
                    "edit_judge_calls",
                    "edit_judge_questions",
                    "edit_judge_answered",
                    "edit_writer_calls",
                    "edit_observed_seconds",
                    "edit_missing_usage_calls",
                    "interrupted_edit_usage",
                ],
            );
            summaries.insert(id, summary);
        }
        return Ok((false, summaries));
    }
    let is_file = path.is_file();
    let single = is_file || path.join("events.jsonl").is_file();
    let runs = if single {
        vec![path.to_owned()]
    } else {
        folders(path)?
            .into_iter()
            .filter(|child| child.join("events.jsonl").exists())
            .collect()
    };
    let mut summaries = Map::new();
    for entry in runs {
        let folder = if is_file {
            entry.parent().unwrap_or(Path::new(""))
        } else {
            &entry
        };
        let name = folder_name(folder);
        let summary = summarize(&load(&entry)?, folder.join("report.md").is_file());
        summaries.insert(name, summary);
    }

    let results = path.join("results.json");
    if results.exists() {
        let document = read_benchmark_results(&fs::read_to_string(results)?)?;
        let mut by_id = Map::new();
        for row in array(&document["rows"]) {
            by_id.insert(string(&row["id"]).to_owned(), row.clone());
        }
        for (name, summary) in &mut summaries {
            if let Some(result) = by_id.get(name).filter(|_| !truth(&summary["outcome"])) {
                summary["outcome"] = result
                    .get("outcome")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                summary["success"] = result["success"].clone();
                summary["outcome_code"] = result["outcome_code"].clone();
            }
        }
    }
    Ok((single, summaries))
}

fn read_benchmark_results(input: &str) -> serde_json::Result<Value> {
    let parsed = serde_json::from_str(input);
    if parsed.is_ok() {
        return parsed;
    }

    // Historical benchmark summaries include non-finite holdout scores. The
    // observer reads each row's identifier and outcome and can ignore those scores.
    let mut sanitized = String::with_capacity(input.len());
    let mut cursor = 0;
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = input[cursor..].chars().next() {
        if !in_string {
            let remaining = &input[cursor..];
            let token = ["NaN", "Infinity", "-Infinity"].into_iter().find(|token| {
                remaining
                    .strip_prefix(token)
                    .is_some_and(|after| after.starts_with([',', '}', ']', ' ', '\r', '\n', '\t']))
            });
            if let Some(token) = token {
                sanitized.push_str("null");
                cursor += token.len();
                continue;
            }
        }
        if escaped {
            escaped = false;
        } else if ch == '"' {
            in_string = !in_string;
        } else if ch == '\\' && in_string {
            escaped = true;
        }
        sanitized.push(ch);
        cursor += ch.len_utf8();
    }
    serde_json::from_str(&sanitized)
}

fn folder_name(path: &Path) -> String {
    // Keep explicit '..' in absolute paths without resolving symlinks.
    if path.as_os_str().is_empty() || path == Path::new(".") {
        return crate::arguments::from_os(
            std::env::current_dir()
                .unwrap_or_default()
                .file_name()
                .unwrap_or_default(),
        );
    }
    if path.ends_with("..") {
        return "..".to_owned();
    }
    crate::arguments::from_os(path.file_name().unwrap_or_default())
}

pub fn run(args: &[String]) -> i32 {
    let parsed = match crate::cli::parse("observe", args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let original_path = string(&parsed["path"]);
    let path = crate::arguments::path(if original_path.is_empty() {
        "."
    } else {
        original_path
    });
    let is_watch = parsed["command"] == "watch";
    if !path.exists() {
        return crate::cli::error(
            "observe",
            &format!(
                "Cannot find {}. Use the path to a run folder or a benchmark folder.",
                crate::arguments::display(&path)
            ),
        );
    }
    if is_watch && !path.is_dir() {
        return crate::cli::error(
            "observe",
            "The watcher needs a run folder or a benchmark folder.",
        );
    }

    let result = if is_watch {
        let interval = parsed["every"]
            .as_f64()
            .or_else(|| parsed["every"].as_str().and_then(crate::cli::parse_float))
            .unwrap_or(1.0);
        watch::run(&path, interval)
    } else {
        build(&path).and_then(|(single, summaries)| {
            // Validate the active policy for both display and JSON output.
            if summaries
                .values()
                .any(|summary| truth(&summary["parameters"]))
            {
                crate::battery::active_policy().map_err(std::io::Error::other)?;
            }
            if truth(&parsed["json"]) {
                crate::output::print_paths(format_args!(
                    "{}\n",
                    crate::json::dumps_path_keys(&Value::Object(summaries), Some(1))
                ))
            } else {
                report::print(single, &summaries)
            }
        })
    };
    crate::output::finish_observer(result)
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn run_bounds(events: &[Value]) -> (&Value, Option<&Value>) {
    let start = events
        .iter()
        .find(|event| event["kind"] == "run_start")
        .unwrap_or(&Value::Null);
    let end = events.iter().rfind(|event| event["kind"] == "run_end");
    (start, end)
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn items(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn selected(value: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .map(|key| ((*key).to_owned(), value[*key].clone()))
            .collect(),
    )
}

fn repr(value: &Value) -> String {
    crate::json::repr(value, crate::cli::repr)
}

fn terminal_size(fd: std::os::fd::RawFd) -> Option<(usize, usize)> {
    let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
    // SAFETY: TIOCGWINSZ writes a winsize to this valid pointer on success.
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0 {
        let size = unsafe { size.assume_init() };
        Some((usize::from(size.ws_col), usize::from(size.ws_row)))
    } else {
        None
    }
}
