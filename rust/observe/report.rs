use std::io::{self, IsTerminal};

pub(super) use crate::terminal::text::wrap_terminal as wrap;
use serde_json::{Map, Value};

use super::summary::{OUTCOMES, STAGES};
use super::{array, display, items, num, repr, string, truth};

pub(super) fn fmt_seconds(seconds: &Value) -> String {
    if seconds.is_null() {
        return "-".to_owned();
    }
    let seconds = num(seconds);
    if seconds >= 10.0 {
        format!("{seconds:.0}s")
    } else {
        format!("{seconds:.1}s")
    }
}

fn label(labels: &[(&str, &str)], key: &str) -> String {
    labels
        .iter()
        .find(|&&(known, _)| key == known)
        .map_or_else(|| key.to_owned(), |&(_, label)| format!("{label} ({key})"))
}

fn outcome_label(key: &str) -> String {
    label(OUTCOMES, key)
}

fn stage_label(key: &str) -> String {
    label(STAGES, key)
}

pub(super) fn parameter_label(key: &str) -> String {
    crate::battery::installed()
        .iter()
        .find(|parameter| parameter.id == key)
        .map_or_else(
            || key.to_owned(),
            |parameter| format!("{} ({key})", parameter.label),
        )
}

pub(super) fn recorded_outcome(summary: &Value) -> Option<&str> {
    summary["outcome_code"]
        .as_str()
        .filter(|code| !code.is_empty())
}

pub(super) fn verdict_text(summary: &Value) -> &'static str {
    match string(&summary["verdict"]) {
        "" if summary["benchmark"].is_object() => "PENDING · Editing has yet to finish.",
        "degraded" => "DEGRADED · Writer problems limited the run.",
        "invalid" => "INVALID · The run could not measure editing.",
        _ if truth(&summary["writer_calls"]) => "VALID · The writers got through.",
        _ => "VALID · No writer calls were recorded.",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    Plain,
    Bold,
    Green,
    Yellow,
    Red,
    White,
    BrightRed,
    BrightYellow,
    BrightGreen,
    BrightCyan,
}

impl Style {
    fn ansi(self) -> Option<(&'static str, &'static str)> {
        let style = match self {
            Self::Plain => return None,
            Self::Bold => "\x1b[1m",
            Self::Green => "\x1b[1;32m",
            Self::Yellow => "\x1b[1;33m",
            Self::Red => "\x1b[1;31m",
            Self::White => "\x1b[37m",
            Self::BrightRed => "\x1b[91m",
            Self::BrightYellow => "\x1b[93m",
            Self::BrightGreen => "\x1b[92m",
            Self::BrightCyan => "\x1b[96m",
        };
        Some((style, "\x1b[0m"))
    }
}

pub(super) type Lines = Vec<(Style, String)>;

pub(super) trait WriteLines {
    fn text(&mut self, content: impl Into<String>);
    fn bold(&mut self, content: impl Into<String>);

    fn heading(&mut self, title: &str) {
        self.text("");
        self.bold(title);
    }
}

impl WriteLines for Lines {
    fn text(&mut self, content: impl Into<String>) {
        self.push((Style::Plain, content.into()));
    }

    fn bold(&mut self, content: impl Into<String>) {
        self.push((Style::Bold, content.into()));
    }
}

fn counts(stats: &Value) -> String {
    items(stats)
        .map(|(key, count)| format!("{key} ×{}", display(count)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn report_rows(name: &str, summary: &Value) -> Lines {
    let s = summary;
    let mut rows = Vec::new();
    rows.bold(name);
    if truth(&s["running"]) {
        rows.text("Run in progress. The verdict is pending.");
    } else {
        let style = match string(&s["verdict"]) {
            "degraded" => Style::Yellow,
            "invalid" => Style::Red,
            "" if s["benchmark"].is_object() => Style::Plain,
            _ => Style::Green,
        };
        rows.push((style, format!("Run verdict · {}", verdict_text(s))));
    }
    if let Some(bench) = s["benchmark"].as_object() {
        rows.text(format!(
            "Benchmark stages · editing {}, holdout {}",
            string(&bench["edit_status"]),
            string(&bench["holdout_status"])
        ));
        rows.text(format!(
            "Uncertain attempts · editing {}, holdout {}",
            num(&bench["uncertain_edit_attempts"]),
            num(&bench["uncertain_holdout_attempts"])
        ));
        if bench["cost"].is_number() {
            rows.text(format!(
                "Benchmark recorded cost · editing ${:.4} · holdout ${:.4} · combined ${:.4}",
                num(&bench["cost"]),
                num(&bench["holdout_cost"]),
                num(&bench["recorded_cost"])
            ));
        }
        if let Some(exact) = bench["exact_unchanged"].as_bool() {
            let retained = if truth(&bench["source_fallback"]) {
                " · source fallback"
            } else {
                ""
            };
            rows.text(format!("Exact unchanged · {exact}{retained}"));
        }
    }
    add_verdict_reasons(&mut rows, s);
    if let Some(code) = recorded_outcome(s) {
        rows.bold(format!("Outcome {code}"));
    }
    if truth(&s["outcome"]) {
        rows.text(display(&s["outcome"]));
    }
    rows.text(round_counts(s));
    add_time_and_cost(&mut rows, &s["wall_s"], s);
    add_try_outcomes(&mut rows, &s["outcomes"]);

    add_stage_times(&mut rows, &s["stage_seconds"], StageView::Report);

    if truth(&s["jev"]) {
        rows.heading("Judge requests by operation");
        let mut operations: Vec<_> = items(&s["jev"]).collect();
        operations.sort_by(|(_, a), (_, b)| num(&b["seconds"]).total_cmp(&num(&a["seconds"])));
        for (operation, stats) in operations {
            rows.bold(operation);
            rows.text(format!(
                "{} requests · {} failed · {} active · {} waiting · recorded cost ${:.4}",
                display(&stats["calls"]),
                display(&stats["failed"]),
                fmt_seconds(&stats["seconds"]),
                fmt_seconds(&stats["wait"]),
                num(&stats["cost"]),
            ));
        }
    }

    if truth(&s["writers"]) {
        rows.heading("Writer statistics");
        for (name, stats) in items(&s["writers"]) {
            rows.bold(name);
            rows.text(format!(
                "{} of {} calls succeeded",
                display(&stats["ok"]),
                display(&stats["calls"])
            ));
            if truth(&stats["errors"]) {
                rows.text(format!("Errors · {}", counts(&stats["errors"])));
            }
            if !stats["latency_p50"].is_null() {
                rows.text(format!(
                    "Median time to finish {} · 95th percentile {}",
                    fmt_seconds(&stats["latency_p50"]),
                    fmt_seconds(&stats["latency_p95"]),
                ));
            }
            if !stats["ttft_p50"].is_null() {
                rows.text(format!(
                    "Median time to first token {}",
                    fmt_seconds(&stats["ttft_p50"])
                ));
            }
            if !stats["tokens_mean"].is_null() {
                rows.text(format!(
                    "Average tokens per reply {}",
                    display(&stats["tokens_mean"])
                ));
            }
            if truth(&stats["finish"]) {
                rows.text(format!(
                    "Why replies finished · {}",
                    counts(&stats["finish"])
                ));
            }
            if let [min, max] = array(&stats["rate_limited_window"]) {
                rows.text(format!(
                    "Requests limited between {} and {} from start",
                    fmt_seconds(min),
                    fmt_seconds(max)
                ));
            }
            if truth(&stats["rate_headers_last"]) {
                rows.text(format!(
                    "Latest provider rate-limit headers · {}",
                    repr(&stats["rate_headers_last"])
                ));
            }
            for reply in array(&stats["unparsable"]) {
                rows.text(format!(
                        "Unreadable reply · finished as {} · {} characters · {} tokens · {} · opening {}",
                        display(&reply["finish_reason"]),
                        display(&reply["raw_chars"]),
                        display(&reply["tokens"]),
                        fmt_seconds(&reply["latency"]),
                        repr(&reply["head"]),
                    ),
                );
            }
        }
    }

    if truth(&s["round_table"]) {
        rows.heading("Rounds");
        for entry in array(&s["round_table"]) {
            let iteration = truth(&entry["iteration"]);
            let label = if iteration {
                format!("Round {}", display(&entry["iteration"]))
            } else {
                "Input check".to_owned()
            };
            let label = if entry["t"].is_null() {
                label
            } else {
                format!(
                    "{label} · started at {} · took {}",
                    fmt_seconds(&entry["t"]),
                    fmt_seconds(&entry["seconds"]),
                )
            };
            rows.bold(label);
            if !entry["tries"].is_null() {
                rows.text(format!("{} tries", display(&entry["tries"])));
            }
            if !entry["n_fail"].is_null() {
                let note = if truth(&entry["accepted"]) && iteration {
                    " · new best text"
                } else {
                    ""
                };
                rows.text(format!(
                    "{} parameter failures{note}",
                    display(&entry["n_fail"])
                ));
            }
            add_outcomes(&mut rows, &entry["outcomes"]);
        }
    }

    if truth(&s["parameters"]) {
        rows.heading("Parameter results");
        for (parameter, values) in items(&s["parameters"]) {
            rows.bold(parameter_label(parameter));
            let input = if truth(&values["input_fails"]) {
                "Input below its floor"
            } else {
                "Input did not fail"
            };
            let best = if truth(&values["best_fails"]) {
                "Best text below its floor"
            } else {
                "Best text did not fail"
            };
            rows.text(format!("{input} · {best}"));
            rows.text(format!(
                "{} tries targeted it · {} scored tries failed · {} fixed it · {} broke it",
                display(&values["targeted"]),
                display(&values["scored_tries_failing"]),
                display(&values["fixed"]),
                display(&values["broke"]),
            ));
        }
    }

    if truth(&s["audit_family"]) {
        for (label, key) in [
            ("Meaning audit rejections", "audit_family"),
            ("Questions that failed most often", "audit_keys"),
        ] {
            rows.heading(label);
            for (key, count) in items(&s[key]) {
                rows.text(format!("{key} · {}", display(count)));
            }
        }
    }
    rows
}

pub(super) fn add_time_and_cost(rows: &mut Lines, elapsed: &Value, summary: &Value) {
    rows.text(format!("Time since start {}", fmt_seconds(elapsed)));
    let jev = &summary["cost_jev"];
    let generation = &summary["cost_gen"];
    if !jev.is_null() || !generation.is_null() {
        rows.text(format!("Recorded cost ${:.4}", num(jev) + num(generation)));
    }
}

pub(super) fn add_verdict_reasons(rows: &mut Lines, summary: &Value) {
    for reason in array(&summary["reasons"])
        .iter()
        .filter(|reason| *reason != "still running")
    {
        rows.text(display(reason));
    }
}

pub(super) fn add_try_outcomes(rows: &mut Lines, outcomes: &Value) {
    if truth(outcomes) {
        rows.heading("Where tries ended");
        add_outcomes(rows, outcomes);
    }
}

pub(super) enum StageView {
    Report,
    Watch,
}

pub(super) fn add_stage_times(rows: &mut Lines, seconds: &Value, view: StageView) {
    let mut stages: Vec<_> = items(seconds)
        .filter(|(_, elapsed)| match view {
            StageView::Report => truth(elapsed),
            StageView::Watch => num(elapsed) >= 1.0,
        })
        .collect();
    if stages.is_empty() {
        return;
    }
    if matches!(view, StageView::Watch) {
        stages.sort_by(|(_, left), (_, right)| num(right).total_cmp(&num(left)));
    }
    rows.heading("Time spent across all tries");
    rows.text("Tries can run at the same time.");
    for (key, elapsed) in stages {
        rows.text(format!("{} · {}", stage_label(key), fmt_seconds(elapsed)));
    }
}

fn add_outcomes(rows: &mut Lines, outcomes: &Value) {
    for (key, value) in items(outcomes) {
        rows.text(format!("{} · {}", outcome_label(key), display(value)));
    }
}

fn round_counts(s: &Value) -> String {
    format!(
        "{} rounds · {} tries · {} of {} writer calls succeeded",
        display(&s["rounds"]),
        display(&s["tries"]),
        display(&s["writer_ok"]),
        display(&s["writer_calls"]),
    )
}

fn built_rows(single: bool, summaries: &Map<String, Value>) -> Lines {
    let mut rows = Vec::new();
    if !single {
        if summaries.is_empty() {
            rows.text("No run records found. Open a run folder or a benchmark folder with an events.jsonl file.",
            );
        } else {
            rows.bold("Benchmark results");
            for (name, record) in summaries {
                let (result, verdict) = if truth(&record["running"]) {
                    ("In progress", String::new())
                } else if record["benchmark"].is_object() && record["verdict"].is_null() {
                    ("Editing pending", String::new())
                } else {
                    (
                        recorded_outcome(record).unwrap_or("Finished"),
                        format!(" · {}", string(&record["verdict"]).to_uppercase()),
                    )
                };
                rows.bold(format!("{name} · {result}{verdict}"));
                rows.text(format!(
                    "{} · time {}",
                    round_counts(record),
                    fmt_seconds(&record["wall_s"])
                ));
            }
            rows.text("");
        }
    }
    for (name, summary) in summaries {
        rows.extend(report_rows(name, summary));
    }
    rows
}

fn format_lines(rows: Lines, width: usize, colors: bool, no_color: bool) -> String {
    let mut output = String::new();
    for (style, row) in rows {
        let style = if no_color && !matches!(style, Style::Plain) {
            Style::Bold
        } else {
            style
        };
        for line in wrap(&row, width) {
            if let Some((before, after)) = colors
                .then(|| style.ansi())
                .flatten()
                .filter(|_| !line.is_empty())
            {
                output.push_str(before);
                output.push_str(&line);
                output.push_str(after);
            } else {
                output.push_str(&line);
            }
            output.push('\n');
        }
    }
    output
}

pub fn render(name: &str, summary: &Value, width: usize) -> String {
    format_lines(report_rows(name, summary), width, false, false)
}

pub fn render_built(single: bool, summaries: &Map<String, Value>, width: usize) -> String {
    format_lines(built_rows(single, summaries), width, false, false)
}

pub(super) fn print(single: bool, summaries: &Map<String, Value>) -> io::Result<()> {
    let out = io::stdout();
    let terminal = match std::env::var("TTY_COMPATIBLE").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => std::env::var("FORCE_COLOR")
            .map_or_else(|_| out.is_terminal(), |force| !force.is_empty()),
    };
    let dumb = terminal
        && std::env::var("TERM")
            .is_ok_and(|term| matches!(term.to_lowercase().as_str(), "dumb" | "unknown"));
    let width = if dumb {
        80
    } else {
        std::env::var("COLUMNS")
            .ok()
            .and_then(|columns| columns.parse::<usize>().ok())
            .filter(|&columns| columns > 0)
            .or_else(|| {
                [libc::STDIN_FILENO, libc::STDOUT_FILENO, libc::STDERR_FILENO]
                    .into_iter()
                    .find_map(super::terminal_size)
                    .map(|size| size.0)
                    .filter(|&columns| columns > 0)
            })
            .unwrap_or(80)
    };
    let no_color = std::env::var("NO_COLOR").is_ok_and(|value| !value.is_empty());
    let formatted = format_lines(
        built_rows(single, summaries),
        width,
        terminal && !dumb,
        no_color,
    );
    crate::output::write_report(&formatted)
}
