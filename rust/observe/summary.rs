use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::{array, display, items, num, repr, selected, string, truth};

pub(super) const WRITER_ERRORS: &[&str] = &["writer_transient", "writer_fatal", "writer_other"];
const NOT_CALL: &[&str] = &["skipped", "cancelled", "unknown"];

pub(super) const OUTCOMES: &[(&str, &str)] = &[
    ("skipped", "Writer skipped"),
    ("no_variant", "No edit available"),
    ("writer_transient", "Writer rate limit"),
    ("writer_fatal", "Writer unavailable"),
    ("writer_other", "Writer request failed"),
    ("gates", "Content gates failed"),
    ("duplicate_parent", "Same as the text before the try"),
    ("duplicate", "Same as an earlier try"),
    ("screened", "Sentence check failed"),
    ("semantic", "Meaning audit rejected the try"),
    ("faithful", "Meaning score below its floor"),
    ("scored", "Parameters scored"),
    ("engine_error", "App error"),
    ("cancelled", "Try cancelled"),
    ("unknown", "Unknown"),
];

pub(super) const STAGES: &[(&str, &str)] = &[
    ("prepare", "Prepare the try"),
    ("queue", "Wait for a free slot"),
    ("writer", "Write the edit"),
    ("repair", "Repair the edit"),
    ("checks", "Check content"),
    ("screen", "Check the changed sentence"),
    ("audit", "Check meaning"),
    ("lost_clause", "Find lost claims"),
    ("score", "Score parameters"),
    ("recheck", "Re-check scores near a floor"),
    ("after", "Finish the try"),
];

static LOG_TRY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*try (\d+) (\S+)(?: part \d+)? (.*)$").unwrap());
static LOG_ROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^round (\d+)").unwrap());
static LOG_SCORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\]: \d+ failing").unwrap());
static LOG_AUDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\w+): (?:not preserved|uncertain; review required) \(([\d.]+)\)").unwrap()
});
static BLOCKED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^no writer call got through in round (\d+)").unwrap());
static AUDIT_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"_\d+$").unwrap());

fn tries_from_logs(events: &[Value]) -> Vec<Value> {
    let mut tries = Vec::new();
    let mut iteration = Value::from(0);
    for event in events {
        if event["kind"] == "round" {
            if let Some(value) = event.get("iteration") {
                iteration = value.clone();
            }
            continue;
        }
        if event["kind"] != "log" {
            continue;
        }
        let message = string(&event["msg"]);
        if let Some(round) = LOG_ROUND.captures(message) {
            iteration = json!(round[1].parse::<i64>().unwrap_or_default());
        }
        let Some(found) = LOG_TRY.captures(message) else {
            continue;
        };
        let rest = &found[3];
        let (outcome, error) = if rest.contains("will retry in the next round") {
            (
                "writer_transient",
                Some(json!({"error": rest.split(',').next().unwrap_or_default().trim()})),
            )
        } else if let Some(message) = rest.strip_prefix("error:") {
            let message = message.trim();
            (
                "writer_other",
                Some(
                    json!({"error": message.split(':').next().unwrap_or_default(), "message": message}),
                ),
            )
        } else if rest.contains("content gates") {
            ("gates", None)
        } else if rest.contains("needs semantic review") {
            ("semantic", None)
        } else if rest.contains("rejected:") {
            ("faithful", None)
        } else if LOG_SCORE.is_match(rest) {
            ("scored", None)
        } else {
            continue;
        };
        let mut attempt = json!({
            "iteration": iteration,
            "k": found[1].parse::<i64>().unwrap_or_default() - 1,
            "model": &found[2],
            "outcome": outcome,
            "t": event["t"],
            "from_log": true,
        });
        if let Some(error) = error {
            attempt["writer_error"] = error;
        }
        if outcome == "semantic" {
            attempt["audit_failed"] = Value::Object(
                LOG_AUDIT
                    .captures_iter(rest)
                    .filter_map(|capture| {
                        let score = capture[2].parse::<f64>().ok()?;
                        Some((capture[1].to_owned(), json!(score)))
                    })
                    .collect(),
            );
        }
        tries.push(attempt);
    }
    tries
}

#[derive(Default)]
struct Counts(Map<String, Value>);

impl Counts {
    fn add(&mut self, key: &str) {
        let count = self.0.entry(key.to_owned()).or_insert(json!(0));
        *count = json!(count.as_u64().unwrap_or_default() + 1);
    }

    fn most_common(&self, limit: usize) -> Map<String, Value> {
        let mut entries: Vec<_> = self.0.iter().collect();
        entries.sort_by_key(|(_, count)| std::cmp::Reverse(count.as_u64().unwrap_or_default()));
        entries
            .into_iter()
            .take(limit)
            .map(|(key, count)| (key.clone(), count.clone()))
            .collect()
    }

    fn get(&self, key: &str) -> u64 {
        self.0.get(key).and_then(Value::as_u64).unwrap_or(0)
    }
}

fn is_call(attempt: &Value) -> bool {
    !NOT_CALL.contains(&string(&attempt["outcome"]))
}

fn is_ok_call(attempt: &Value) -> bool {
    is_call(attempt) && !WRITER_ERRORS.contains(&string(&attempt["outcome"]))
}

fn percentile(values: &[&Value], quantile: f64) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let index = ((quantile * values.len() as f64) as usize).min(values.len() - 1);
    let result = values[index];
    if result.as_number().is_some_and(serde_json::Number::is_f64) {
        json!(round(num(result), 2))
    } else {
        result.clone()
    }
}

// Fixed decimal formatting rounds the binary float, including ties, as Python's round does.
fn round(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

// Python 3.12+ uses compensated floating-point summation in sum().
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut high, mut low) = (0.0_f64, 0.0_f64);
    for value in values {
        let total = high + value;
        low += if high.abs() >= value.abs() {
            (high - total) + value
        } else {
            (value - total) + high
        };
        high = total;
    }
    high + low
}

fn writer_stats(tries: &[&Value]) -> Value {
    let timed: Vec<_> = tries
        .iter()
        .map(|attempt| &attempt["writer"])
        .filter(|writer| truth(writer))
        .collect();
    let mut errors = Counts::default();
    let mut finishes = Counts::default();
    let mut rate_headers = &Value::Null;
    let mut limited: Vec<&Value> = Vec::new();
    let mut unparsable = Vec::new();
    for attempt in tries {
        let error = &attempt["writer_error"];
        if truth(error) {
            let mut name = display(&error["error"]);
            if truth(&error["status"]) {
                name.push(' ');
                name.push_str(&display(&error["status"]));
            }
            errors.add(&name);
            if truth(&error["rate_headers"]) {
                rate_headers = &error["rate_headers"];
            }
            if error["error"] == "UnparsableReply" && unparsable.len() < 3 {
                unparsable.push(selected(
                    error,
                    &["finish_reason", "raw_chars", "tokens", "latency", "head"],
                ));
            }
        }
        if attempt["outcome"] == "writer_transient" && !attempt["t"].is_null() {
            limited.push(&attempt["t"]);
        }
    }
    for writer in &timed {
        if truth(&writer["finish_reason"]) {
            finishes.add(&display(&writer["finish_reason"]));
        }
    }
    let sorted_timings = |key| {
        let mut values: Vec<_> = timed.iter().map(|writer| &writer[key]).collect();
        values.sort_by(|left, right| {
            num(left)
                .partial_cmp(&num(right))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        values
    };
    let latencies = sorted_timings("latency");
    let ttfts = sorted_timings("ttft");
    let tokens_mean = if timed.is_empty() {
        None
    } else {
        Some(
            (sum(timed.iter().map(|writer| num(&writer["tokens"]))) / timed.len() as f64)
                .round_ties_even() as i64,
        )
    };
    let rate_window = limited.first().map(|first| {
        let (mut min, mut max) = (*first, *first);
        for &time in &limited[1..] {
            if num(time) < num(min) {
                min = time;
            }
            if num(time) > num(max) {
                max = time;
            }
        }
        [min, max]
    });
    json!({
        "calls": tries.iter().filter(|attempt| is_call(attempt)).count(),
        "ok": tries.iter().filter(|attempt| is_ok_call(attempt)).count(),
        "errors": errors.most_common(usize::MAX),
        "skipped": tries.iter().filter(|attempt| attempt["outcome"] == "skipped").count(),
        "latency_p50": percentile(&latencies, 0.5),
        "latency_p95": percentile(&latencies, 0.95),
        "ttft_p50": percentile(&ttfts, 0.5),
        "tokens_mean": tokens_mean,
        "finish": finishes.0,
        "unparsable": unparsable,
        "rate_headers_last": rate_headers,
        "rate_limited_window": rate_window,
    })
}

fn jev_stats(events: &[Value]) -> Map<String, Value> {
    let mut operations = Map::new();
    for event in events.iter().filter(|event| event["kind"] == "jev_call") {
        let key = format!("{}:{}", display(&event["op"]), display(&event["stage"]));
        let stats = operations.entry(key).or_insert_with(|| {
            json!({
                "calls": 0, "seconds": 0.0, "wait": 0.0, "cost": 0.0, "failed": 0,
            })
        });
        stats["calls"] = json!(stats["calls"].as_u64().unwrap_or_default() + 1);
        stats["failed"] = json!(
            stats["failed"].as_u64().unwrap_or_default() + u64::from(truth(&event["failed"]))
        );
        for (key, digits) in [("seconds", 1), ("wait", 1), ("cost", 5)] {
            stats[key] = json!(round(num(&stats[key]) + num(&event[key]), digits));
        }
    }
    operations
}

fn failing(round: &Value) -> BTreeSet<&str> {
    items(&round["best_failing"])
        .flat_map(|(_, values)| array(values).iter().filter_map(Value::as_str))
        .collect()
}

fn parameter_stats(
    tries: &[&Value],
    input_fails: &BTreeSet<&str>,
    best_fails: &BTreeSet<&str>,
) -> Map<String, Value> {
    let scored: Vec<_> = tries
        .iter()
        .filter(|attempt| attempt["outcome"] == "scored")
        .copied()
        .collect();
    let mut params = input_fails
        .union(best_fails)
        .copied()
        .collect::<BTreeSet<_>>();
    params.extend(
        scored
            .iter()
            .flat_map(|attempt| array(&attempt["failing"]).iter().filter_map(Value::as_str)),
    );
    params
        .into_iter()
        .map(|param| {
            let count = |attempts: &[&Value], key| {
                attempts
                    .iter()
                    .filter(|attempt| array(&attempt[key]).iter().any(|value| value == param))
                    .count()
            };
            (
                param.to_owned(),
                json!({
                    "input_fails": input_fails.contains(param),
                    "best_fails": best_fails.contains(param),
                    "targeted": count(tries, "targets"),
                    "scored_tries_failing": count(&scored, "failing"),
                    "fixed": count(&scored, "fixed"),
                    "broke": count(&scored, "broke"),
                }),
            )
        })
        .collect()
}

struct Validity<'a> {
    from_log: bool,
    needed_work: bool,
    writer_calls: usize,
    writer_ok: usize,
    outcome: &'a str,
    running: bool,
}

fn assess(
    events: &[Value],
    rounds: &[&Value],
    logs: &[&str],
    validity: Validity<'_>,
) -> (&'static str, Vec<String>) {
    let Validity {
        from_log,
        needed_work,
        writer_calls,
        writer_ok,
        outcome,
        running,
    } = validity;
    let blocked = if from_log {
        logs.iter()
            .filter_map(|message| BLOCKED.captures(message))
            .filter_map(|found| found[1].parse::<i64>().ok().map(Value::from))
            .collect::<Vec<_>>()
    } else {
        rounds
            .iter()
            .filter(|entry| {
                num(&entry["iteration"]) > 0.0
                    && truth(&entry["tries"])
                    && sum(items(&entry["outcomes"])
                        .filter(|(outcome, _)| {
                            !WRITER_ERRORS.contains(&outcome.as_str())
                                && !matches!(outcome.as_str(), "skipped" | "cancelled")
                        })
                        .map(|(_, count)| num(count)))
                        == 0.0
            })
            .map(|entry| entry["iteration"].clone())
            .collect()
    };
    let skipped: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "writer_skipped")
        .collect();
    let tripped = if skipped.is_empty() {
        logs.iter()
            .filter(|msg| msg.contains("skipping it for the rest of the run"))
            .map(|msg| msg.trim().to_owned())
            .collect::<Vec<_>>()
    } else {
        skipped
            .iter()
            .map(|e| {
                format!(
                    "{} skipped for the rest of the run ({}) after {}: {}",
                    display(&e["model"]),
                    display(&e["why"]),
                    display(&e["error"]["error"]),
                    string(&e["error"]["message"])
                        .chars()
                        .take(100)
                        .collect::<String>(),
                )
                .trim()
                .to_owned()
            })
            .collect()
    };
    let mut verdict = "valid";
    let mut reasons = Vec::new();
    if needed_work && writer_calls > 0 && writer_ok == 0 {
        verdict = "invalid";
        reasons.push(format!("no writer call succeeded ({writer_calls} attempted): the result does not measure the deslopper"));
    }
    if outcome.contains("could not be reached") || outcome.contains("all writers were skipped") {
        verdict = "invalid";
        reasons.push(format!(
            "the run ended because the writers were unavailable: {}",
            outcome.chars().take(160).collect::<String>()
        ));
    }
    let failed = writer_calls - writer_ok;
    if verdict == "valid" && writer_calls > 0 && failed as f64 / writer_calls as f64 > 0.20 {
        verdict = "degraded";
        reasons.push(format!(
            "{failed} of {writer_calls} writer calls failed ({:.0}%)",
            failed as f64 / writer_calls as f64 * 100.0
        ));
    }
    if !blocked.is_empty() {
        if verdict == "valid" {
            verdict = "degraded";
        }
        reasons.push(format!(
            "rounds with no writer call through: {}",
            repr(&json!(blocked))
        ));
    }
    let throttled: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "writers_throttled")
        .collect();
    if !throttled.is_empty() {
        if verdict == "valid" {
            verdict = "degraded";
        }
        let iterations = throttled
            .iter()
            .map(|e| e["iteration"].clone())
            .collect::<Vec<_>>();
        let wait = sum(throttled.iter().map(|event| num(&event["wait"])));
        reasons.push(format!(
            "rounds mostly throttled (not counted toward patience): {}, waited {wait:.0}s",
            repr(&json!(iterations)),
        ));
    }
    if !tripped.is_empty() {
        if verdict == "valid" {
            verdict = "degraded";
        }
        reasons.extend(tripped);
    }
    if running && !events.is_empty() {
        reasons.push("still running".to_owned());
    }
    (verdict, reasons)
}

pub fn summarize(events: &[Value], finished: bool) -> Value {
    let start = events
        .iter()
        .find(|event| event["kind"] == "run_start")
        .unwrap_or(&Value::Null);
    let end = events
        .iter()
        .rfind(|event| event["kind"] == "run_end")
        .unwrap_or(&Value::Null);
    let mut tries: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "try")
        .collect();
    let legacy;
    let from_log = tries.is_empty() && start.is_null();
    if from_log {
        legacy = tries_from_logs(events);
        tries = legacy.iter().collect();
    }
    let rounds: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "round")
        .collect();
    let logs: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "log")
        .map(|event| string(&event["msg"]))
        .collect();
    let first_t = events.first().map_or(&Value::Null, |event| &event["t"]);
    let last_t = events.last().map_or(&Value::Null, |event| &event["t"]);
    let elapsed = |time: &Value, digits| {
        if let (Some(end), Some(start)) = (time.as_i64(), first_t.as_i64()) {
            json!(i128::from(end) - i128::from(start))
        } else {
            json!(round(num(time) - num(first_t), digits))
        }
    };

    let mut outcomes = Counts::default();
    let mut by_writer: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    let mut audit_keys = Counts::default();
    let mut audit_family = Counts::default();
    for &attempt in &tries {
        outcomes.add(string(&attempt["outcome"]));
        by_writer
            .entry(string(&attempt["model"]))
            .or_default()
            .push(attempt);
        for (key, _) in items(&attempt["audit_failed"]) {
            audit_keys.add(key);
            audit_family.add(&AUDIT_SUFFIX.replace(key, ""));
        }
    }
    let writer_calls = tries.iter().filter(|attempt| is_call(attempt)).count();
    let writer_ok = tries.iter().filter(|attempt| is_ok_call(attempt)).count();
    let writers = by_writer
        .into_iter()
        .map(|(name, attempts)| (name.to_owned(), writer_stats(&attempts)))
        .collect::<Map<String, Value>>();
    let stage_seconds = STAGES
        .iter()
        .map(|&(stage, _)| {
            let values: Vec<_> = tries
                .iter()
                .map(|attempt| attempt["stages"].get(stage))
                .collect();
            let value = if let Some(ints) = values
                .iter()
                .map(|value| value.and_then(Value::as_i64))
                .collect::<Option<Vec<_>>>()
            {
                json!(ints.into_iter().map(i128::from).sum::<i128>())
            } else {
                json!(round(
                    sum(values.into_iter().map(|value| value.map_or(0.0, num))),
                    1
                ))
            };
            (stage.to_owned(), value)
        })
        .collect::<Map<String, Value>>();

    let baseline = rounds
        .iter()
        .find(|entry| entry["iteration"] == 0)
        .copied()
        .unwrap_or(&Value::Null);
    let last = rounds.last().copied().unwrap_or(&Value::Null);
    let input_fails = failing(baseline);
    let best_fails = failing(last);
    let outcome_text = if truth(&end["outcome"]) {
        string(&end["outcome"])
    } else {
        logs.iter()
            .rfind(|message| {
                message.starts_with("STOPPED")
                    || message.starts_with("PASS")
                    || message.starts_with("FAIL")
            })
            .copied()
            .unwrap_or_default()
    };
    let running = end.is_null() && !finished;
    let (verdict, reasons) = assess(
        events,
        &rounds,
        &logs,
        Validity {
            from_log,
            needed_work: !input_fails.is_empty() || truth(&baseline["n_fail"]),
            writer_calls,
            writer_ok,
            outcome: outcome_text,
            running,
        },
    );

    let config = [
        "writers",
        "k",
        "patience",
        "budget",
        "parameters",
        "semantic_floor",
        "words",
        "breaker_limit",
        "dead_rounds",
        "backoff",
    ]
    .into_iter()
    .filter_map(|key| start.get(key).map(|value| (key.to_owned(), value.clone())))
    .collect::<Map<String, Value>>();
    let round_table: Vec<_> = rounds
        .iter()
        .map(|entry| {
            let mut row = selected(
                entry,
                &[
                    "iteration",
                    "seconds",
                    "tries",
                    "outcomes",
                    "n_fail",
                    "accepted",
                    "valid",
                ],
            );
            row["t"] = elapsed(&entry["t"], 2);
            row
        })
        .collect();
    let mut slowest_tries: Vec<_> = tries
        .iter()
        .filter(|attempt| truth(&attempt["seconds"]))
        .collect();
    slowest_tries.sort_by(|a, b| num(&b["seconds"]).total_cmp(&num(&a["seconds"])));
    let slowest_tries: Vec<_> = slowest_tries
        .into_iter()
        .take(3)
        .map(|attempt| selected(attempt, &["iteration", "k", "outcome", "seconds", "stages"]))
        .collect();

    json!({
        "verdict": verdict,
        "reasons": reasons,
        "from_log": from_log,
        "running": running,
        "outcome": outcome_text,
        "outcome_code": end["outcome_code"],
        "success": end["success"],
        "wall_s": elapsed(last_t, 1),
        "rounds": rounds.iter().filter(|entry| num(&entry["iteration"]) > 0.0).count(),
        "cost_jev": end["cost_jev"],
        "cost_gen": end["cost_gen"],
        "config": config,
        "tries": tries.len(),
        "outcomes": OUTCOMES.iter().filter_map(|&(key, _)| {
            let count = outcomes.get(key);
            (count > 0).then(|| (key.to_owned(), json!(count)))
        }).collect::<Map<String, Value>>(),
        "writer_calls": writer_calls,
        "writer_ok": writer_ok,
        "writers": writers,
        "stage_seconds": stage_seconds,
        "jev": jev_stats(events),
        "round_table": round_table,
        "input_failing": input_fails,
        "best_failing": best_fails,
        "best_n_fail": last["n_fail"],
        "parameters": parameter_stats(&tries, &input_fails, &best_fails),
        "audit_family": audit_family.most_common(usize::MAX),
        "audit_keys": audit_keys.most_common(8),
        "slowest_tries": slowest_tries,
    })
}
