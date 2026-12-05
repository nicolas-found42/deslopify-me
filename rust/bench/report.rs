//! Benchmark summary and publication.

use super::{file_error, holdout, progress};
use crate::{
    cli::repr_arg as repr_string,
    json::{str_field, strings},
    math::sum_with_finite_correction,
    observe,
};
use serde_json::{Map, Value, json};
use std::path::Path;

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

pub(super) fn case_counts(rows: &[Value]) -> Value {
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

pub(super) fn publish(path: &Path, mut meta: Value, rows: Vec<Value>) -> Result<(), String> {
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
