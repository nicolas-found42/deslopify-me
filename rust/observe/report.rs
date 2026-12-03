use std::io::{self, IsTerminal};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::summary::{OUTCOMES, STAGES};
use super::{array, display, items, num, repr, string, truth};

static OUTCOME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(PASS|FAIL|INCOMPLETE|NO_EDITABLE_CONTENT)\b").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\S+\s*").unwrap());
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
    if truth(&summary["outcome_code"]) {
        return summary["outcome_code"].as_str();
    }
    if truth(&summary["success"]) {
        return Some("PASS");
    }
    if !truth(&summary["running"]) {
        return OUTCOME
            .find(string(&summary["outcome"]))
            .map(|matched| matched.as_str());
    }
    None
}

pub(super) fn verdict_text(summary: &Value) -> &'static str {
    match string(&summary["verdict"]) {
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

pub(super) fn text(rows: &mut Lines, content: impl Into<String>) {
    rows.push((Style::Plain, content.into()));
}

pub(super) fn bold(rows: &mut Lines, content: impl Into<String>) {
    rows.push((Style::Bold, content.into()));
}

pub(super) fn heading(rows: &mut Lines, content: &str) {
    text(rows, "");
    bold(rows, content);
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
    bold(&mut rows, name);
    if truth(&s["running"]) {
        text(&mut rows, "Run in progress. The verdict is pending.");
    } else {
        let style = match string(&s["verdict"]) {
            "degraded" => Style::Yellow,
            "invalid" => Style::Red,
            _ => Style::Green,
        };
        rows.push((style, format!("Run verdict · {}", verdict_text(s))));
    }
    add_verdict_reasons(&mut rows, s);
    if let Some(code) = recorded_outcome(s) {
        bold(&mut rows, format!("Outcome {code}"));
    }
    if truth(&s["outcome"]) {
        text(&mut rows, display(&s["outcome"]));
    }
    text(&mut rows, round_counts(s));
    add_time_and_cost(&mut rows, &s["wall_s"], s);
    if truth(&s["from_log"]) {
        text(
            &mut rows,
            "This older run records tries as log messages. Detailed timings are unavailable.",
        );
    }
    add_try_outcomes(&mut rows, &s["outcomes"]);

    add_stage_times(&mut rows, &s["stage_seconds"], StageView::Report);

    if truth(&s["jev"]) {
        heading(&mut rows, "Judge requests by operation");
        let mut operations: Vec<_> = items(&s["jev"]).collect();
        operations.sort_by(|(_, a), (_, b)| num(&b["seconds"]).total_cmp(&num(&a["seconds"])));
        for (operation, stats) in operations {
            bold(&mut rows, operation);
            text(
                &mut rows,
                format!(
                    "{} requests · {} failed · {} active · {} waiting · recorded cost ${:.4}",
                    display(&stats["calls"]),
                    display(&stats["failed"]),
                    fmt_seconds(&stats["seconds"]),
                    fmt_seconds(&stats["wait"]),
                    num(&stats["cost"]),
                ),
            );
        }
    }

    if truth(&s["writers"]) {
        heading(&mut rows, "Writer statistics");
        for (name, stats) in items(&s["writers"]) {
            bold(&mut rows, name);
            text(
                &mut rows,
                format!(
                    "{} of {} calls succeeded",
                    display(&stats["ok"]),
                    display(&stats["calls"])
                ),
            );
            if truth(&stats["errors"]) {
                text(&mut rows, format!("Errors · {}", counts(&stats["errors"])));
            }
            if !stats["latency_p50"].is_null() {
                text(
                    &mut rows,
                    format!(
                        "Median time to finish {} · 95th percentile {}",
                        fmt_seconds(&stats["latency_p50"]),
                        fmt_seconds(&stats["latency_p95"]),
                    ),
                );
            }
            if !stats["ttft_p50"].is_null() {
                text(
                    &mut rows,
                    format!(
                        "Median time to first token {}",
                        fmt_seconds(&stats["ttft_p50"])
                    ),
                );
            }
            if !stats["tokens_mean"].is_null() {
                text(
                    &mut rows,
                    format!(
                        "Average tokens per reply {}",
                        display(&stats["tokens_mean"])
                    ),
                );
            }
            if truth(&stats["finish"]) {
                text(
                    &mut rows,
                    format!("Why replies finished · {}", counts(&stats["finish"])),
                );
            }
            if let [min, max] = array(&stats["rate_limited_window"]) {
                text(
                    &mut rows,
                    format!(
                        "Requests limited between {} and {} from start",
                        fmt_seconds(min),
                        fmt_seconds(max)
                    ),
                );
            }
            if truth(&stats["rate_headers_last"]) {
                text(
                    &mut rows,
                    format!(
                        "Latest provider rate-limit headers · {}",
                        repr(&stats["rate_headers_last"])
                    ),
                );
            }
            for reply in array(&stats["unparsable"]) {
                text(
                    &mut rows,
                    format!(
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
        heading(&mut rows, "Rounds");
        for entry in array(&s["round_table"]) {
            let iteration = truth(&entry["iteration"]);
            let label = if iteration {
                format!("Round {}", display(&entry["iteration"]))
            } else {
                "Input check".to_owned()
            };
            bold(
                &mut rows,
                format!(
                    "{label} · started at {} · took {}",
                    fmt_seconds(&entry["t"]),
                    fmt_seconds(&entry["seconds"]),
                ),
            );
            if !entry["tries"].is_null() {
                text(&mut rows, format!("{} tries", display(&entry["tries"])));
            }
            if !entry["n_fail"].is_null() {
                let note = if truth(&entry["accepted"]) && iteration {
                    " · new best text"
                } else {
                    ""
                };
                text(
                    &mut rows,
                    format!("{} parameter failures{note}", display(&entry["n_fail"])),
                );
            }
            add_outcomes(&mut rows, &entry["outcomes"]);
        }
    }

    if truth(&s["parameters"]) {
        heading(&mut rows, "Parameter results");
        for (parameter, values) in items(&s["parameters"]) {
            bold(&mut rows, parameter_label(parameter));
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
            text(&mut rows, format!("{input} · {best}"));
            text(
                &mut rows,
                format!(
                    "{} tries targeted it · {} scored tries failed · {} fixed it · {} broke it",
                    display(&values["targeted"]),
                    display(&values["scored_tries_failing"]),
                    display(&values["fixed"]),
                    display(&values["broke"]),
                ),
            );
        }
    }

    if truth(&s["audit_family"]) {
        for (label, key) in [
            ("Meaning audit rejections", "audit_family"),
            ("Questions that failed most often", "audit_keys"),
        ] {
            heading(&mut rows, label);
            for (key, count) in items(&s[key]) {
                text(&mut rows, format!("{key} · {}", display(count)));
            }
        }
    }
    rows
}

pub(super) fn add_time_and_cost(rows: &mut Lines, elapsed: &Value, summary: &Value) {
    text(rows, format!("Time since start {}", fmt_seconds(elapsed)));
    let jev = &summary["cost_jev"];
    let generation = &summary["cost_gen"];
    if !jev.is_null() || !generation.is_null() {
        text(
            rows,
            format!("Recorded cost ${:.4}", num(jev) + num(generation)),
        );
    }
}

pub(super) fn add_verdict_reasons(rows: &mut Lines, summary: &Value) {
    for reason in array(&summary["reasons"])
        .iter()
        .filter(|reason| *reason != "still running")
    {
        text(rows, display(reason));
    }
}

pub(super) fn add_try_outcomes(rows: &mut Lines, outcomes: &Value) {
    if truth(outcomes) {
        heading(rows, "Where tries ended");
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
    heading(rows, "Time spent across all tries");
    text(rows, "Tries can run at the same time.");
    for (key, elapsed) in stages {
        text(
            rows,
            format!("{} · {}", stage_label(key), fmt_seconds(elapsed)),
        );
    }
}

fn add_outcomes(rows: &mut Lines, outcomes: &Value) {
    for (key, value) in items(outcomes) {
        text(rows, format!("{} · {}", outcome_label(key), display(value)));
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
            text(
                &mut rows,
                "No run records found. Open a run folder or a benchmark folder with an events.jsonl file.",
            );
        } else {
            bold(&mut rows, "Benchmark results");
            for (name, record) in summaries {
                let (result, verdict) = if truth(&record["running"]) {
                    ("In progress", String::new())
                } else {
                    (
                        recorded_outcome(record).unwrap_or("Finished"),
                        format!(" · {}", string(&record["verdict"]).to_uppercase()),
                    )
                };
                bold(&mut rows, format!("{name} · {result}{verdict}"));
                text(
                    &mut rows,
                    format!(
                        "{} · time {}",
                        round_counts(record),
                        fmt_seconds(&record["wall_s"])
                    ),
                );
            }
            text(&mut rows, "");
        }
    }
    for (name, summary) in summaries {
        rows.extend(report_rows(name, summary));
    }
    rows
}

fn expand_tabs(line: &str) -> String {
    let mut expanded = String::new();
    for (index, part) in line.split('\t').enumerate() {
        if index > 0 {
            let spaces = 8 - cell_width(&expanded) % 8;
            expanded.extend(std::iter::repeat_n(' ', spaces));
        }
        expanded.push_str(part);
    }
    expanded
}

// Keep combining marks with the preceding character when measuring cells.
// Individual regional indicators are allowed split points.
fn cell_spans(value: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut chars = value.char_indices();
    let mut measured = None;
    while let Some((start, ch)) = chars.next() {
        match ch {
            '\u{200d}' => {
                if spans.is_empty() {
                    spans.push((start, 0));
                } else {
                    chars.next();
                }
            }
            '\u{fe0f}' => {
                if let Some((_, width)) = spans.last_mut() {
                    if let Some(previous) = measured
                        && *width == 1
                        && format!("{previous}\u{fe0f}").width() == 2
                    {
                        *width = 2;
                        measured = None;
                    }
                } else {
                    spans.push((start, 0));
                }
            }
            _ => {
                let width = match ch {
                    '\u{2028}' | '\u{2029}' | '\u{1f3fb}'..='\u{1f3ff}' => 0,
                    _ => ch.width().unwrap_or(0),
                };
                if width > 0 || spans.is_empty() {
                    spans.push((start, width));
                    if width > 0 {
                        measured = Some(ch);
                    }
                }
            }
        }
    }
    spans
}

fn cell_width(value: &str) -> usize {
    if value.bytes().all(|byte| (32..127).contains(&byte)) {
        value.len()
    } else {
        cell_spans(value).iter().map(|(_, width)| width).sum()
    }
}

fn clip_to_width(line: &str, width: usize) -> String {
    let cut = line.chars().count().saturating_sub(width);
    let trailing = line
        .chars()
        .rev()
        .take_while(|ch| ch.is_whitespace())
        .count();
    let trimmed = line
        .chars()
        .take(line.chars().count() - cut.min(trailing))
        .collect::<String>();
    if cell_width(&trimmed) <= width {
        return trimmed;
    }
    let mut remaining = width;
    for (index, cells) in cell_spans(&trimmed) {
        if cells > remaining {
            return trimmed[..index].to_owned() + &" ".repeat(remaining);
        }
        remaining -= cells;
    }
    trimmed
}

pub(crate) fn wrap(row: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let row = row.replace(['\x07', '\x08', '\x0b', '\x0c', '\r'], "");
    let mut rows = Vec::new();
    for line in row.split('\n') {
        let line = expand_tabs(line);
        let mut offset = 0;
        let mut breaks = Vec::new();
        for word in WORD.find_iter(&line) {
            let start = word.start();
            let trimmed_width = cell_width(word.as_str().trim_end());
            if offset + trimmed_width <= width {
                offset += cell_width(word.as_str());
            } else if trimmed_width > width {
                let mut fold_start = start;
                offset = 0;
                for (index, cells) in cell_spans(word.as_str()) {
                    if offset + cells > width {
                        if fold_start > 0 {
                            breaks.push(fold_start);
                        }
                        fold_start = start + index;
                        offset = 0;
                    }
                    offset += cells;
                }
                if offset > 0 && fold_start > 0 {
                    breaks.push(fold_start);
                }
            } else if offset != 0 && start > 0 {
                breaks.push(start);
                offset = cell_width(word.as_str());
            }
        }
        let mut start = 0;
        for end in breaks.into_iter().chain(std::iter::once(line.len())) {
            rows.push(clip_to_width(&line[start..end], width));
            start = end;
        }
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
