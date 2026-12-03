use super::{
    Config, EngineError, RunState, Snapshot,
    archive::{mean, root_diff},
};
use crate::{battery::text_hash, json::dumps, spec};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

fn score_at(scores: &super::Scores, id: &str) -> String {
    scores
        .get(id)
        .map_or_else(|| "missing".into(), |score| format!("{score:.2}"))
}

fn report(config: &Config, state: &Snapshot) -> String {
    let params = &config.battery;
    let total = params.len();
    let below = |scores: &super::Scores| {
        let mut failing = Vec::new();
        for parameter in params {
            let score = scores.get(&parameter.id).copied().unwrap_or_default();
            if score < parameter.floor() {
                failing.push((score, parameter));
            }
        }
        failing.sort_by(|(left, _), (right, _)| left.total_cmp(right));
        failing
    };
    let final_fail = below(&state.scores);
    let stuck = below(&state.best_seen);
    let n_ok = total - final_fail.len();
    let n_ok0 = total - below(&state.baseline).len();
    let source = &state.source_text;
    let diff = (!source.is_empty()).then(|| root_diff(source, &state.text, 8));
    let mut lines = vec![
        "# Deslopify report".into(),
        String::new(),
        format!("**Outcome:** {}", if state.outcome.is_empty() { &state.status } else { &state.outcome }),
        format!("**Rounds:** {} | **Elapsed:** {:.0}s | **Cost:** jev ${:.4} ({} calls), ", state.iteration, state.elapsed, state.cost_jev, state.calls_jev)
            + &format!("writers ${:.4} ({} calls), total ${:.4}", state.cost_gen, state.calls_gen, state.cost_jev + state.cost_gen),
        format!("**Mandatory parameters:** {n_ok}/{total} meet their floor (the input met {n_ok0}/{total}). **Descriptive mean:** {:.3} (input {:.3}). A mean never authorizes acceptance. Every parameter must pass on all required scopes and the final assembled text.", mean(&state.scores), mean(&state.baseline)),
        format!("**Certification:** {}. Candidate SHA-256: `{}`. Policy: `{}`.", state.outcome_code, text_hash(&state.text), state.evaluation_metadata["policy_hash"].as_str().unwrap_or("unavailable")),
        "**Calibration:** per-parameter calibration status is recorded in evaluation.json. Provisional floors are policy choices, not validated accuracy guarantees. Repeated calls check stability; the final document verifier uses a separate review prompt and semantic audit, not a statistically independent model.".into(),
        format!("**Words:** {} in, {} out{}.",
            if source.is_empty() { "?".into() } else { spec::word_count(source).to_string() },
            spec::word_count(&state.text), diff.as_ref().map_or_else(String::new, |diff|
                format!("; {:.0}% of the input's words survive in order", diff.kept * 100.0))),
        String::new(),
        "## Result".into(),
        String::new(),
        "```text".into(),
        state.text.clone(),
        "```".into()
    ];
    if !source.is_empty() && state.text.trim() == source.trim() {
        lines.extend(["".into(), "The result equals the input.".into()]);
    }
    if state.units.len() > 1 {
        lines.extend(
            [
                "",
                "## Units",
                "",
                "| unit | words | failing | mean | state |",
                "|---|---|---|---|---|",
            ]
            .map(str::to_owned),
        );
        for unit in &state.units {
            let status = match (unit["passed"].as_bool(), unit["why"].as_str()) {
                (Some(true), _) => "unit floors pass; repeat checked",
                (_, Some(reason)) if !reason.is_empty() => reason,
                _ => "still searching when the run ended",
            };
            lines.push(format!(
                "| {} | {} | {} | {:.3} | {status} |",
                unit["name"].as_str().unwrap_or_default(),
                unit["words"],
                unit["n_fail"],
                unit["mean"].as_f64().unwrap_or_default()
            ));
        }
    }
    if !state.model_stats.is_empty() {
        lines.extend([
            "", "## Writers", "",
            "tries = calls made; valid = passed the gates and were scored; elite = entered the top-5 archive; wins = produced a new best. ttft = mean seconds to the first token; latency = mean (slowest) seconds per call; tok/s = tokens per second once generating.",
            "", "| model | tries | valid | elite | wins | errors | skipped | cost | ttft | latency (slowest) | tok/s |",
            "|---|---|---|---|---|---|---|---|---|---|---|",
        ].map(str::to_owned));
        for (name, writer) in &state.model_stats {
            let speed = if writer.timed == 0 {
                "n/a | n/a | n/a".into()
            } else {
                let tps = if writer.tok > 0 && writer.gen_s > 0.0 {
                    format!("{:.1} tok/s", writer.tok as f64 / writer.gen_s)
                } else {
                    "n/a".into()
                };
                format!(
                    "{:.1} s | {:.1} s ({:.1} s) | {tps}",
                    writer.ttft_s / writer.timed as f64,
                    writer.lat_s / writer.timed as f64,
                    writer.lat_max
                )
            };
            lines.push(format!(
                "| {name} | {} | {} | {} | {} | {} | {} | {} | {speed} |",
                writer.tries,
                writer.valid,
                writer.elite,
                writer.wins,
                writer.errors,
                if writer.tripped { "yes" } else { "no" },
                writer.cost_text(4, false)
            ));
        }
    }
    if !state.funnel.is_empty() {
        lines.extend(["".into(), "## Where the tries ended".into(), "".into()]);
        let tally = state
            .funnel
            .iter()
            .map(|(stage, n)| format!("{stage} {n}"))
            .collect::<Vec<_>>();
        lines.push(format!("{}.", tally.join(", ")));
    }
    if let Some(diff) = diff.filter(|diff| !diff.added.is_empty() || !diff.dropped.is_empty()) {
        lines.extend(["".into(), "## What changed".into(), "".into()]);
        let phrases = |items: &[String]| {
            items
                .iter()
                .map(|item| format!("“{item}”"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        if !diff.dropped.is_empty() {
            lines.push(format!(
                "Dropped from the input: {}",
                phrases(&diff.dropped)
            ));
        }
        if !diff.added.is_empty() {
            lines.push(format!("Added: {}", phrases(&diff.added)));
        }
    }
    lines.extend([
        "".into(),
        "## Required parameters still below their threshold".into(),
        "".into(),
    ]);
    if final_fail.is_empty() {
        lines.push("None. Final preservation and verification must also pass before the result is certified.".into());
    } else {
        lines.extend([
            "| score | needs | best any candidate reached | parameter |".into(),
            "|---|---|---|---|".into(),
        ]);
        for (score, parameter) in final_fail {
            lines.push(format!(
                "| {score:.2} | {:.2} | {:.2} | {}: {} |",
                parameter.floor(),
                state
                    .best_seen
                    .get(&parameter.id)
                    .copied()
                    .unwrap_or_default(),
                parameter.id,
                parameter.q
            ));
        }
    }
    if !stuck.is_empty() {
        lines.extend([
            "".into(),
            "## Required, and never reached its threshold in ANY scored candidate".into(),
            "".into(),
        ]);
        for (score, parameter) in stuck {
            lines.push(format!(
                "- {}: {} (best seen {score:.2})",
                parameter.id, parameter.q
            ));
        }
    }
    lines.extend([
        "".into(),
        format!("## All {total} parameters"),
        "".into(),
        "| id | req | needs | input | final | parameter |".into(),
        "|---|---|---|---|---|---|".into(),
    ]);
    for parameter in params {
        let id = &parameter.id;
        lines.push(format!(
            "| {id} | yes | {:.2} | {} | {} | {} |",
            parameter.floor(),
            score_at(&state.baseline, id),
            score_at(&state.scores, id),
            parameter.q
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

pub(crate) fn file_failure(path: &Path, error: io::Error) -> EngineError {
    let kind = match error.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        io::ErrorKind::NotADirectory => "NotADirectoryError",
        io::ErrorKind::BrokenPipe => "BrokenPipeError",
        io::ErrorKind::Interrupted => "InterruptedError",
        _ => "OSError",
    };
    EngineError::new(
        kind,
        crate::file_error(&error, &crate::arguments::display(path)),
    )
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), EngineError> {
    fs::write(path, bytes).map_err(|error| file_failure(path, error))
}

pub(crate) fn write_report(config: &Config, state: &RunState) -> Result<(), EngineError> {
    let Some(path) = &state.out_dir else {
        return Ok(());
    };
    fs::create_dir_all(path).map_err(|error| file_failure(path, error))?;
    let snapshot = state.snapshot();
    write(&path.join("best.txt"), &snapshot.text)?;
    write(&path.join("report.md"), report(config, &snapshot))?;
    let evaluation = json!({
        "metadata": snapshot.evaluation_metadata,
        "returned_text": snapshot.evaluation,
        "final_verification": snapshot.final_validation,
    });
    write(
        &path.join("evaluation.json"),
        dumps(&evaluation, Some(2), false),
    )?;
    let history: Value = json!({
        "rounds": snapshot.rounds, "final_scores": snapshot.scores, "baseline": snapshot.baseline,
        "best_seen": snapshot.best_seen, "model_stats": snapshot.model_stats, "archive": snapshot.archive,
        "units": snapshot.units, "funnel": snapshot.funnel,
    });
    write(&path.join("history.json"), dumps(&history, Some(1), true))?;
    Ok(())
}
