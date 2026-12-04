use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::{array, display, items, num, repr, selected, string, truth};
use crate::math::{compensated_sum, round};

pub(super) const WRITER_ERRORS: &[&str] = &["writer_transient", "writer_fatal", "writer_other"];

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

crate::regexes! { AUDIT_SUFFIX = r"_\d+$"; }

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

fn writer_call_counts<'a>(attempts: impl IntoIterator<Item = &'a Value>) -> (u64, u64) {
    attempts.into_iter().fold((0, 0), |(calls, ok), attempt| {
        let failed = WRITER_ERRORS.contains(&string(&attempt["outcome"]));
        // Older records can identify the primary call by its stage or error.
        let primary = failed || attempt["stages"].get("writer").is_some();
        let attempt_calls = attempt["writer_calls"]
            .as_u64()
            .unwrap_or(u64::from(primary));
        let attempt_ok = attempt["writer_ok"]
            .as_u64()
            .unwrap_or(u64::from(primary && !failed));
        (calls + attempt_calls, ok + attempt_ok.min(attempt_calls))
    })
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
            (compensated_sum(timed.iter().map(|writer| num(&writer["tokens"])))
                / timed.len() as f64)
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
    let (calls, ok) = writer_call_counts(tries.iter().copied());
    json!({
        "calls": calls,
        "ok": ok,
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
        .flat_map(|(_, values)| crate::json::strings(values))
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
            .flat_map(|attempt| crate::json::strings(&attempt["failing"])),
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
    writer_unavailable: bool,
    needed_work: bool,
    writer_calls: u64,
    writer_ok: u64,
    outcome: &'a str,
    running: bool,
}

fn assess(
    events: &[Value],
    blocked: &BTreeSet<u64>,
    validity: Validity<'_>,
) -> (&'static str, Vec<String>) {
    let Validity {
        writer_unavailable,
        needed_work,
        writer_calls,
        writer_ok,
        outcome,
        running,
    } = validity;
    let tripped: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "writer_skipped")
        .map(|event| {
            format!(
                "{} skipped for the rest of the run ({}) after {}: {}",
                display(&event["model"]),
                display(&event["why"]),
                display(&event["error"]["error"]),
                string(&event["error"]["message"])
                    .chars()
                    .take(100)
                    .collect::<String>(),
            )
            .trim_end()
            .to_owned()
        })
        .collect();
    let mut verdict = "valid";
    let mut reasons = Vec::new();
    if needed_work && writer_calls > 0 && writer_ok == 0 {
        verdict = "invalid";
        reasons.push(format!("no writer call succeeded ({writer_calls} attempted): the result does not measure the deslopper"));
    }
    if writer_unavailable {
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
        let wait = compensated_sum(throttled.iter().map(|event| num(&event["wait"])));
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
    let (start, end) = super::run_bounds(events);
    let end = end.unwrap_or(&Value::Null);
    let tries: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "try")
        .collect();
    let rounds: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "round")
        .collect();
    let unreachable: BTreeMap<_, _> = events
        .iter()
        .filter(|event| event["kind"] == "writers_unreachable")
        .filter_map(|event| Some((event["iteration"].as_u64()?, event)))
        .collect();
    let blocked: BTreeSet<_> = unreachable.keys().copied().collect();
    let mut rows: BTreeMap<_, _> = rounds
        .iter()
        .filter_map(|&event| Some((event["iteration"].as_u64()?, event)))
        .collect();
    for (&iteration, event) in &unreachable {
        rows.entry(iteration).or_insert(event);
    }
    let round_count = rows.keys().filter(|&&iteration| iteration > 0).count();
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
    let (writer_calls, writer_ok) = writer_call_counts(tries.iter().copied());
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
                    compensated_sum(values.into_iter().map(|value| value.map_or(0.0, num))),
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
    let outcome_text = string(&end["outcome"]);
    let running = end.is_null() && !finished;
    let writer_unavailable = !end.is_null()
        && events.iter().any(|event| {
            event["kind"] == "writers_exhausted"
                || (event["kind"] == "writers_unreachable" && event["terminal"] == true)
        });
    let (verdict, reasons) = assess(
        events,
        &blocked,
        Validity {
            writer_unavailable,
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
    let round_table: Vec<_> = rows
        .into_iter()
        .map(|(iteration, entry)| {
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
            if entry["kind"] == "round" {
                row["t"] = elapsed(&entry["t"], 2);
            }
            if blocked.contains(&iteration) {
                row["writers_unreachable"] = json!(true);
            }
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
        "running": running,
        "outcome": outcome_text,
        "outcome_code": end["outcome_code"],
        "success": end["success"],
        "wall_s": elapsed(last_t, 1),
        "rounds": round_count,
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
