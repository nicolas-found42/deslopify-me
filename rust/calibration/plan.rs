use crate::json::dumps;
use serde_json::{Map, Value, json};

use super::{
    Result,
    math::{binomial_upper, power},
    write_jsonl,
};

const GENRES: &[&str] = &[
    "work email",
    "internal memo",
    "technical documentation",
    "support reply",
    "formal notice",
    "essay or opinion",
    "academic abstract",
    "academic methods",
    "product or marketing copy",
    "personal note",
    "meeting summary",
    "news-style report",
];

fn passages_needed(rate: f64, confidence: f64, failures: usize) -> Result<usize> {
    if failures == 0 {
        if confidence.is_nan() {
            return Err("cannot convert float NaN to integer".into());
        }
        if 1.0 - rate == 1.0 {
            return Err("float division by zero".into());
        }
        if rate == 1.0 || confidence >= 1.0 {
            return Err("math domain error".into());
        }
        return Ok(((1.0 - confidence).ln() / (1.0 - rate).ln()).ceil() as usize);
    }
    if !(0.0 < confidence && confidence < 1.0) {
        return Err("invalid binomial counts/confidence".into());
    }
    let (mut low, mut high) = (failures + 1, 1_000_000);
    if binomial_upper(failures, high, confidence) > rate {
        return Err("no sample size within the search limit reaches that bound".into());
    }
    while low < high {
        let middle = (low + high) / 2;
        if binomial_upper(failures, middle, confidence) <= rate {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(low)
}

pub(super) fn compute(parameters: i64, target: f64, confidence: f64) -> Result<Value> {
    if !(0.0 < target && target < 1.0 && parameters >= 1) {
        return Err(
            "target pass rate must be in (0, 1) and there must be at least one parameter".into(),
        );
    }
    let alpha = 1.0 - power(target, 1.0 / parameters as f64);
    let promotion_confidence = 1.0 - (1.0 - confidence) / (2.0 * (parameters as f64 + 1.0));
    let clean_pass = |rate: f64, units: i64| power(1.0 - rate, parameters as f64 * units as f64);
    let rates = [alpha, 0.005, 0.01, 0.02, 0.05, 0.10]
        .into_iter()
        .map(|rate| (format!("{:.3}%", rate * 100.0), json!(clean_pass(rate, 1))))
        .collect::<Map<String, Value>>();
    let mut needed = Map::new();
    for failures in 0..=2 {
        let noun = if failures == 1 { "failure" } else { "failures" };
        needed.insert(
            format!("{:.0}% confidence, {failures} {noun}", confidence * 100.0),
            json!(passages_needed(alpha, confidence, failures)?),
        );
    }
    needed.insert(
        format!("promotion ({promotion_confidence:.5} per comparison), 0 failures"),
        json!(passages_needed(alpha, promotion_confidence, 0)?),
    );
    let multi_unit = [1, 3, 5, 10]
        .into_iter()
        .map(|units| {
            (
                format!("{units} x 220-word units"),
                json!(clean_pass(alpha, units)),
            )
        })
        .collect::<Map<String, Value>>();
    Ok(json!({
        "parameters": parameters,
        "target_clean_pass_rate": target,
        "sidak_per_parameter_fpr": alpha,
        "clean_pass_rate_at": rates,
        "clean_passages_needed": needed,
        "multi_unit_clean_pass_rate_at_sidak_fpr": multi_unit,
        "notes": [
            "Rates assume independent parameters; correlated false positives make the joint pass rate higher than shown.",
            "Each clean passage should be 150-250 words of real human writing, spread across genres, with families kept in one split.",
            "Worst-unit aggregation compounds per unit; document-rate parameters are judged once per text and compound less."
        ]
    }))
}

fn thousands(n: u64) -> String {
    let number = n.to_string();
    let leading = (number.len() - 1) % 3 + 1;
    let mut result = number[..leading].to_owned();
    for chunk in number[leading..].as_bytes().chunks_exact(3) {
        result.push(',');
        result.push_str(std::str::from_utf8(chunk).expect("decimal digits"));
    }
    result
}

fn human_format(result: &Value) -> String {
    let mut lines = vec![
        format!(
            "{} mandatory parameters, target: {:.0}% of clean passages pass all of them.",
            result["parameters"],
            result["target_clean_pass_rate"].as_f64().unwrap() * 100.0
        ),
        format!(
            "Per-parameter false-positive budget (Sidak): {:.4}%",
            result["sidak_per_parameter_fpr"].as_f64().unwrap() * 100.0
        ),
        String::new(),
        "Clean pass rate if every parameter has this false-positive rate:".to_owned(),
    ];
    for (rate, value) in result["clean_pass_rate_at"].as_object().unwrap() {
        lines.push(format!(
            "  {rate:>8}  ->  {:.1}%",
            value.as_f64().unwrap() * 100.0
        ));
    }
    lines.push(String::new());
    lines.push("Clean passages needed to show the budget is met:".into());
    for (label, count) in result["clean_passages_needed"].as_object().unwrap() {
        lines.push(format!("  {label}: {}", thousands(count.as_u64().unwrap())));
    }
    lines.push(String::new());
    lines.push("Documents split into units, at the Sidak budget:".into());
    for (label, value) in result["multi_unit_clean_pass_rate_at_sidak_fpr"]
        .as_object()
        .unwrap()
    {
        lines.push(format!(
            "  {label}: {:.1}%",
            value.as_f64().unwrap() * 100.0
        ));
    }
    lines.push(String::new());
    for note in result["notes"].as_array().unwrap() {
        lines.push(format!("- {}", note.as_str().unwrap()));
    }
    lines.join("\n")
}

pub(super) fn run_plan(args: &Value, default_parameters: usize) -> Result<()> {
    let parameters = match args["parameters"].as_i64() {
        None | Some(0) => default_parameters as i64,
        Some(value) => value,
    };
    let result = compute(
        parameters,
        args["target_pass"].as_f64().unwrap_or(f64::NAN),
        args["confidence"].as_f64().unwrap_or(f64::NAN),
    )?;
    let output = if args["json"].as_bool().unwrap_or(false) {
        dumps(&result, Some(2), true)
    } else {
        human_format(&result)
    };
    crate::arguments::print_line(format_args!("{output}"))
}

pub(super) fn run_template(args: &Value) -> Result<()> {
    let count = args["per_genre"].as_i64().unwrap_or(40);
    let mut rows = Vec::new();
    for genre in GENRES {
        let slug = genre.replace(' ', "-");
        for i in 0..count {
            let share = i as f64 / count as f64;
            let split = if share < 0.6 {
                "development"
            } else if share < 0.6 + 0.2 {
                "calibration"
            } else {
                "frozen_test"
            };
            let family = format!("{slug}-{:03}", i + 1);
            rows.push(json!({
                "id": format!("case-{family}"),
                "family_id": family,
                "split": split,
                "genre": genre,
                "run_dir": "",
                "source_note": "",
                "target_words": "150-250",
                "instructions": "Paste a real human-written passage, run deslop on it, and put the run directory in run_dir. Every variant of this passage must keep this family_id.",
            }));
        }
    }
    let out = super::path_arg(args, "out");
    write_jsonl(&out, rows.iter())?;
    super::print_with_path(
        &format!(
            "Wrote {} cases across {} genres to ",
            rows.len(),
            GENRES.len()
        ),
        &out,
        "; fill run_dir, then run `deslop-calibrate prepare`.",
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_battery_plan_retains_the_required_sample_sizes() {
        let plan = super::compute(31, 0.9, 0.95).unwrap();
        assert_eq!(
            plan["clean_passages_needed"],
            serde_json::json!({
                "95% confidence, 0 failures": 882,
                "95% confidence, 1 failure": 1397,
                "95% confidence, 2 failures": 1854,
                "promotion (0.99922 per comparison), 0 failures": 2106,
            })
        );
    }
}
