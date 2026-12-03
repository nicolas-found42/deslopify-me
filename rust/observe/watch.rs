//! Watch event logs as they are appended. The report and watcher use the same summaries.
mod terminal;

use std::io;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{
    self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use regex::Regex;
use serde_json::{Map, Value, json};

use super::report::{
    Lines, StageView, Style, add_stage_times, add_time_and_cost, add_try_outcomes,
    add_verdict_reasons, bold, fmt_seconds, heading, parameter_label, recorded_outcome, text,
    verdict_text,
};
use super::{
    array, display, folder_name, folders, items, num, read_events, string, summarize, truth,
};
use terminal::Terminal;

static ROUND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^round (\d+): .*; (\d+) tries over").unwrap());
static WAIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^waiting (\d+)s before the next round").unwrap());
static STALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(part \d+): )?nothing beat the best.*\((\d+)/(\d+)\)").unwrap()
});
static BEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:(part \d+): )?new best").unwrap());

const KEYS: &str = "↑/↓ Select text · f Follow active text · j/k Scroll details · q Close watcher";

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Queued,
    Input,
    Round,
    Waiting,
    Recheck,
    Final,
    Done,
}

struct Live {
    phase: Phase,
    round: u64,
    planned: u64,
    finished: u64,
    wait_left: f64,
    wait_total: f64,
    parameters: Option<u64>,
    status: String,
    elapsed: Value,
    stalls: Map<String, Value>,
    recent: Vec<(Value, String)>,
}

impl Live {
    fn read(events: &[Value], now: f64, finished: bool) -> Self {
        let start = events
            .iter()
            .find(|event| event["kind"] == "run_start")
            .unwrap_or(&Value::Null);
        let end = events.iter().rfind(|event| event["kind"] == "run_end");
        let mut live = Self {
            phase: if events.is_empty() {
                Phase::Queued
            } else {
                Phase::Input
            },
            round: 0,
            planned: 0,
            finished: 0,
            wait_left: 0.0,
            wait_total: 0.0,
            parameters: start["parameters"].as_u64(),
            status: String::new(),
            elapsed: Value::Null,
            stalls: Map::new(),
            recent: Vec::new(),
        };
        for event in events {
            if event["kind"] == "try" && event["iteration"].as_u64() == Some(live.round) {
                live.finished += 1;
            }
            if event["kind"] != "log" {
                continue;
            }
            let msg = string(&event["msg"]);
            let t = event.get("t").cloned().unwrap_or(json!(0.0));
            live.recent.push((t, msg.trim().to_owned()));
            if let Some(found) = ROUND.captures(msg) {
                live.phase = Phase::Round;
                live.round = found[1].parse().unwrap_or(0);
                live.planned = found[2].parse().unwrap_or(0);
                live.finished = 0;
            } else if let Some(found) = WAIT.captures(msg).filter(|_| truth(&event["ts"])) {
                live.phase = Phase::Waiting;
                live.wait_total = found[1].parse().unwrap_or(0.0);
                live.wait_left = (num(&event["ts"]) + live.wait_total - now).max(0.0);
            } else if msg.contains("re-checking") {
                live.phase = Phase::Recheck;
            } else if msg.starts_with("Final document verification") {
                live.phase = Phase::Final;
            } else if let Some(found) = STALL.captures(msg) {
                let unit = found.get(1).map_or("text", |matched| matched.as_str());
                live.stalls.insert(
                    unit.to_owned(),
                    json!([
                        found[2].parse::<u64>().unwrap_or_default(),
                        found[3].parse::<u64>().unwrap_or_default(),
                    ]),
                );
            } else if let Some(found) = BEST.captures(msg) {
                let unit = found.get(1).map_or("text", |matched| matched.as_str());
                live.stalls.insert(
                    unit.to_owned(),
                    json!([0, start["patience"].as_u64().unwrap_or_default()]),
                );
            }
        }
        if live.phase == Phase::Waiting && live.wait_left == 0.0 {
            live.phase = Phase::Round;
        }
        if let (Some(first), Some(last)) = (events.first(), events.last()) {
            if finished || end.is_some() {
                live.phase = Phase::Done;
                live.status = end.map_or("", |end| string(&end["status"])).to_owned();
            }
            let clock = if live.phase == Phase::Done || last.get("ts").is_none() {
                0.0
            } else {
                (now - num(&last["ts"])).max(0.0)
            };
            live.elapsed = json!(num(&last["t"]) - num(&first["t"]) + clock);
        }
        if live.recent.len() > 10 {
            live.recent.drain(..live.recent.len() - 10);
        }
        live
    }

    fn phase_text(&self) -> String {
        match self.phase {
            Phase::Round => format!(
                "Round {} · {} of {} tries finished",
                self.round, self.finished, self.planned
            ),
            Phase::Waiting => format!(
                "Writer request limit · {:.0} seconds until the next round",
                self.wait_left
            ),
            Phase::Input => "Scoring the input".to_owned(),
            Phase::Recheck => "Re-checking scores near a floor".to_owned(),
            Phase::Final => "Final validation".to_owned(),
            Phase::Queued | Phase::Done => String::new(),
        }
    }
}

struct TextRun {
    name: String,
    summary: Value,
    live: Live,
}

impl TextRun {
    fn status(&self) -> (&'static str, Style) {
        match self.live.phase {
            Phase::Queued => ("Waiting to start", Style::White),
            Phase::Done if self.live.status == "error" => ("Run error", Style::BrightRed),
            Phase::Done if self.live.status == "stopped" => ("Stopped", Style::BrightYellow),
            Phase::Done => match recorded_outcome(&self.summary) {
                Some("PASS") => ("Passed final validation", Style::BrightGreen),
                Some("FAIL") => ("Failed final validation", Style::BrightRed),
                Some("INCOMPLETE") => ("Final validation incomplete", Style::BrightYellow),
                Some("NO_EDITABLE_CONTENT") => ("No editable content", Style::White),
                _ => ("Finished", Style::White),
            },
            _ => ("In progress", Style::BrightCyan),
        }
    }

    fn detail(&self) -> Lines {
        let s = &self.summary;
        let live = &self.live;
        let (status, style) = self.status();
        let mut rows = vec![(Style::Bold, self.name.clone()), (style, status.to_owned())];
        if live.phase == Phase::Queued {
            text(
                &mut rows,
                "This text has no run events yet. The watcher checks for new events.",
            );
            return rows;
        }

        if live.phase == Phase::Done {
            if let Some(code) = recorded_outcome(s) {
                rows.push((style, format!("Outcome {code}")));
            }
            if truth(&s["outcome"]) {
                text(&mut rows, display(&s["outcome"]));
            }
        } else {
            text(&mut rows, live.phase_text());
            if live.phase == Phase::Waiting {
                text(
                    &mut rows,
                    format!("Wait time {:.0} seconds", live.wait_total),
                );
            }
        }
        add_time_and_cost(&mut rows, &live.elapsed, s);

        heading(&mut rows, "Latest parameter check");
        let failing = array(&s["best_failing"]);
        if s["best_n_fail"].is_null() {
            text(
                &mut rows,
                if live.phase == Phase::Done {
                    "This run has no parameter scores."
                } else {
                    "Scores will appear when the judge checks the text."
                },
            );
        } else {
            if let Some(total) = live
                .parameters
                .filter(|_| !failing.is_empty() || s["best_n_fail"] == 0)
            {
                text(
                    &mut rows,
                    format!(
                        "{} of {total} meet their floor.",
                        total.saturating_sub(failing.len() as u64)
                    ),
                );
            } else if failing.is_empty() {
                text(
                    &mut rows,
                    format!(
                        "{} parameter failures recorded.",
                        display(&s["best_n_fail"])
                    ),
                );
            }
            if !failing.is_empty() {
                text(
                    &mut rows,
                    "Below their floor (the lowest score each parameter accepts)",
                );
                for pid in failing {
                    text(&mut rows, parameter_label(string(pid)));
                }
            }
        }

        if !live.stalls.is_empty() && live.phase != Phase::Done {
            heading(&mut rows, "Rounds without a new best text");
            for (unit, values) in &live.stalls {
                let mut chars = unit.chars();
                let leading = chars
                    .next()
                    .map(|ch| ch.to_uppercase().collect::<String>())
                    .unwrap_or_default();
                text(
                    &mut rows,
                    format!(
                        "{leading}{} · {} of {}",
                        chars.as_str().to_lowercase(),
                        display(&values[0]),
                        display(&values[1])
                    ),
                );
            }
        }

        add_try_outcomes(&mut rows, &s["outcomes"]);
        if truth(&s["writer_calls"]) {
            heading(&mut rows, "Writer calls");
            text(
                &mut rows,
                format!(
                    "{} of {} succeeded",
                    display(&s["writer_ok"]),
                    display(&s["writer_calls"])
                ),
            );
            for (name, writer) in items(&s["writers"]) {
                bold(&mut rows, name);
                if !writer["latency_p50"].is_null() {
                    text(
                        &mut rows,
                        format!(
                            "Median time to finish {}",
                            fmt_seconds(&writer["latency_p50"])
                        ),
                    );
                }
                for (error, count) in items(&writer["errors"]) {
                    text(&mut rows, format!("{error} · {}", display(count)));
                }
                if truth(&writer["rate_headers_last"]["retry-after"]) {
                    text(
                        &mut rows,
                        format!(
                            "Provider retry-after header {}",
                            display(&writer["rate_headers_last"]["retry-after"])
                        ),
                    );
                }
            }
        }

        heading(&mut rows, "Run verdict");
        text(
            &mut rows,
            if live.phase == Phase::Done {
                verdict_text(s)
            } else {
                "The run verdict is pending."
            },
        );
        add_verdict_reasons(&mut rows, s);

        let rounds: Vec<_> = array(&s["round_table"])
            .iter()
            .filter(|entry| truth(&entry["iteration"]))
            .collect();
        if !rounds.is_empty() {
            heading(&mut rows, "Parameter results by round");
            for entry in &rounds[rounds.len().saturating_sub(14)..] {
                let counts = if entry["n_fail"].is_null() {
                    "scores unavailable".to_owned()
                } else {
                    format!("{} below their floor", display(&entry["n_fail"]))
                };
                let note = if truth(&entry["accepted"]) {
                    " · new best text"
                } else {
                    ""
                };
                let stopped = if entry["writers_unreachable"] == true {
                    " · no writer call got through"
                } else {
                    ""
                };
                text(
                    &mut rows,
                    format!(
                        "Round {} · {counts}{note}{stopped}",
                        display(&entry["iteration"])
                    ),
                );
            }
        }

        add_stage_times(&mut rows, &s["stage_seconds"], StageView::Watch);

        if !live.recent.is_empty() {
            heading(&mut rows, "Recent log messages");
            for (when, message) in &live.recent {
                text(&mut rows, format!("{} · {message}", fmt_seconds(when)));
            }
        }
        rows
    }
}

struct Watcher<'a> {
    path: &'a Path,
    data: Vec<TextRun>,
    selected: Option<usize>,
    follow: bool,
    detail_scroll: usize,
    list_scroll: usize,
}

impl<'a> Watcher<'a> {
    fn new(path: &'a Path) -> io::Result<Self> {
        let mut watcher = Self {
            path,
            data: Vec::new(),
            selected: None,
            follow: true,
            detail_scroll: 0,
            list_scroll: 0,
        };
        watcher.refresh()?;
        Ok(watcher)
    }

    fn refresh(&mut self) -> io::Result<()> {
        let runs =
            if self.path.join("events.jsonl").is_file() || self.path.join("input.txt").is_file() {
                vec![self.path.to_owned()]
            } else {
                folders(self.path)?
            };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let selected = self.selected.map(|index| self.data[index].name.clone());
        let mut data = Vec::new();
        for folder in runs {
            let finished = folder.join("report.md").is_file();
            let events = read_events(&folder, !finished)?;
            let summary = if events.is_empty() {
                Value::Null
            } else {
                summarize(&events, finished)
            };
            data.push(TextRun {
                name: folder_name(&folder),
                summary,
                live: Live::read(&events, now, finished),
            });
        }
        let active = self
            .follow
            .then(|| {
                data.iter()
                    .position(|run| !matches!(run.live.phase, Phase::Queued | Phase::Done))
            })
            .flatten();
        let previous = selected
            .as_deref()
            .and_then(|name| data.iter().position(|run| run.name == name));
        let next = active
            .or(previous)
            .or_else(|| (!data.is_empty()).then_some(0));
        if next
            .and_then(|index| data.get(index))
            .map(|run| run.name.as_str())
            != selected.as_deref()
        {
            self.detail_scroll = 0;
        }
        self.selected = next;
        self.data = data;
        Ok(())
    }

    fn select(&mut self, next: usize) {
        if next < self.data.len() {
            if self.selected != Some(next) {
                self.detail_scroll = 0;
            }
            self.selected = Some(next);
            self.follow = false;
        }
    }

    fn top(&self) -> String {
        if self.data.is_empty() {
            "Run watcher".to_owned()
        } else {
            let finished = self
                .data
                .iter()
                .filter(|run| run.live.phase == Phase::Done)
                .count();
            let passed = self
                .data
                .iter()
                .filter(|run| {
                    run.live.phase == Phase::Done && recorded_outcome(&run.summary) == Some("PASS")
                })
                .count();
            format!(
                "{finished} of {} finished · {passed} passed",
                self.data.len()
            )
        }
    }

    fn follow_text(&self) -> &'static str {
        if self.follow {
            "Follow is on"
        } else {
            "Follow off. Press f to follow."
        }
    }

    fn detail(&self) -> io::Result<Lines> {
        if let Some(run) = self.selected.and_then(|index| self.data.get(index)) {
            if !run.summary["best_n_fail"].is_null()
                && !array(&run.summary["best_failing"]).is_empty()
            {
                crate::battery::active_policy().map_err(io::Error::other)?;
            }
            Ok(run.detail())
        } else {
            Ok(vec![
                (
                    Style::Plain,
                    format!("No texts found in {}.", self.path.display()),
                ),
                (
                    Style::Plain,
                    "Open a run folder or a benchmark folder.".to_owned(),
                ),
            ])
        }
    }
}

pub(super) fn run(path: &Path, every: f64) -> io::Result<()> {
    let mut watcher = Watcher::new(path)?;
    let mut terminal = Terminal::open()?;
    terminal.mount(&mut watcher)?;
    let interval = if every == 0.0 {
        Duration::MAX
    } else if every.is_nan() {
        Duration::from_millis(1)
    } else {
        Duration::try_from_secs_f64(every)
            .unwrap_or(Duration::MAX)
            .max(Duration::from_nanos(1))
    };
    let mut tick = Instant::now();
    loop {
        terminal.expire_notice()?;
        if !event::poll(
            interval
                .saturating_sub(tick.elapsed())
                .min(Duration::from_secs(1)),
        )? {
            if tick.elapsed() >= interval {
                tick = Instant::now();
                watcher.refresh()?;
                terminal.refresh(&mut watcher, false)?;
            }
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Char('q')
                    if matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::CONTROL) =>
                {
                    break;
                }
                KeyCode::Char('c') if key.modifiers == KeyModifiers::CONTROL => {
                    terminal.notify_exit()?
                }
                KeyCode::Char('f') => {
                    watcher.follow = true;
                    watcher.refresh()?;
                    terminal.refresh(&mut watcher, true)?;
                }
                KeyCode::Char('j') | KeyCode::Char('k') => {
                    let down = key.code == KeyCode::Char('j');
                    watcher.detail_scroll = if down {
                        watcher.detail_scroll.saturating_add(3)
                    } else {
                        watcher.detail_scroll.saturating_sub(3)
                    };
                    terminal.scroll(&mut watcher)?;
                }
                KeyCode::Up
                | KeyCode::Down
                | KeyCode::Enter
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown => {
                    if let Some(current) = watcher.selected {
                        let last = watcher.data.len() - 1;
                        let next = match key.code {
                            KeyCode::Up => current.checked_sub(1).unwrap_or(last),
                            KeyCode::Down => (current + 1) % watcher.data.len(),
                            KeyCode::Home => 0,
                            KeyCode::End => last,
                            KeyCode::PageUp => current.saturating_sub(terminal.list_height),
                            KeyCode::PageDown => (current + terminal.list_height).min(last),
                            _ => current,
                        };
                        if next != current || key.code == KeyCode::Enter {
                            watcher.select(next);
                            terminal.select(&mut watcher, next != current)?;
                        }
                    }
                }
                _ => {}
            },
            Event::Mouse(mouse) => {
                let y = usize::from(mouse.row);
                if y >= terminal.top_height && y < terminal.top_height + terminal.list_height {
                    let next = watcher.list_scroll + y - terminal.top_height;
                    if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                        && next < watcher.data.len()
                    {
                        let changed = watcher.selected != Some(next);
                        watcher.select(next);
                        terminal.select(&mut watcher, changed)?;
                    }
                } else if mouse.kind == MouseEventKind::ScrollDown
                    || mouse.kind == MouseEventKind::ScrollUp
                {
                    watcher.detail_scroll = if mouse.kind == MouseEventKind::ScrollDown {
                        watcher.detail_scroll.saturating_add(3)
                    } else {
                        watcher.detail_scroll.saturating_sub(3)
                    };
                    terminal.scroll(&mut watcher)?;
                }
            }
            Event::Resize(_, _) => terminal.resize(&mut watcher)?,
            _ => {}
        }
        if tick.elapsed() >= interval {
            tick = Instant::now();
            watcher.refresh()?;
            terminal.refresh(&mut watcher, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn watcher_waits_for_a_partial_record_and_rejects_complete_invalid_rows() {
        let scratch = crate::test_support::Scratch::new("watch");
        let path = scratch.0.join("events.jsonl");
        let header = json!({"kind": "run_start", "schema_version": crate::json::RUN_EVENT_SCHEMA_VERSION,
            "t": 0, "ts": 100});
        let mut stream = format!("{header}\n{{\"kind\":\"log\",\"msg\":\"").into_bytes();
        stream.push(0xc3);
        fs::write(&path, &stream).unwrap();
        assert_eq!(read_events(&scratch.0, true).unwrap(), [header]);
        assert!(read_events(&path, false).is_err());

        stream.extend_from_slice(b"\xa9\",\"t\":1,\"ts\":101}\n");
        fs::write(&path, &stream).unwrap();
        let events = read_events(&scratch.0, true).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["msg"], "é");

        stream.extend_from_slice(b"{\n");
        fs::write(&path, &stream).unwrap();
        assert!(read_events(&scratch.0, true).is_err());

        fs::write(&path, r#"{"kind":"run_start","t":0,"ts":100}"#).unwrap();
        let error = read_events(&scratch.0, true).unwrap_err();
        assert!(error.to_string().contains("schema_version"));
    }

    #[test]
    fn report_and_watcher_render_an_active_run() {
        let events = [
            json!({"kind": "run_start", "t": 0}),
            json!({"kind": "writers_throttled", "iteration": 1, "wait": 3, "t": 4}),
            json!({"kind": "try", "outcome": "scored", "t": 8, "ts": 7,
               "stages": {"queue": 0.5, "writer": 1, "score": 5}}),
        ];
        let run = TextRun {
            name: "sample".to_owned(),
            summary: summarize(&events, false),
            live: Live::read(&events, 10.0, false),
        };
        let report = super::super::render(&run.name, &run.summary, 100);
        let details = run.detail();
        let watcher = details
            .iter()
            .map(|(_, line)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let header = "Time spent across all tries\nTries can run at the same time.";
        let queue = "Wait for a free slot (queue) · 0.5s";
        let writer = "Write the edit (writer) · 1.0s";
        let score = "Score parameters (score) · 5.0s";
        assert!(report.contains(&format!("{header}\n{queue}\n{writer}\n{score}")));
        assert!(watcher.contains(&format!("{header}\n{score}\n{writer}")));
        assert!(!watcher.contains(queue));
        assert!(report.contains("Time since start 8.0s"));
        assert!(watcher.contains("Time since start 11s"));
        for view in [&report, &watcher] {
            assert!(view.contains("Where tries ended\nParameters scored (scored) · 1"));
            assert!(
                view.contains(
                    "rounds mostly throttled (not counted toward patience): [1], waited 3s"
                )
            );
            assert!(!view.contains("Recorded cost"));
            assert!(!view.contains("still running"));
        }
    }
}
