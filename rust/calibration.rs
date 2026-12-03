mod evidence;
mod math;
mod plan;
mod report;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::battery::{self, DEFAULT_JUDGE, Param, canonical_digest};
use crate::json::dumps;

type Result<T> = std::result::Result<T, String>;
const SPLITS: &[&str] = &["development", "calibration", "frozen_test"];

fn nonempty(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.trim_matches(python_whitespace).is_empty())
}

pub(crate) fn python_whitespace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(python_whitespace)
        .filter(|word| !word.is_empty())
}

pub(crate) fn word_count(text: &str) -> usize {
    words(text).count()
}

fn probability(value: &Value) -> bool {
    value.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v))
}

pub(crate) fn text_hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

pub(crate) fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n").replace('\r', "\n"))
        .map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn jsonl(text: &str) -> Result<Vec<Value>> {
    text.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
    .enumerate()
    .filter(|(_, line)| !line.trim_matches(python_whitespace).is_empty())
    .map(|(n, line)| {
        serde_json::from_str(line).map_err(|_| format!("invalid JSON on line {}", n + 1))
    })
    .collect()
}

pub(crate) fn path_arg(args: &Value, key: &str) -> PathBuf {
    crate::arguments::path(args[key].as_str().unwrap_or_default())
}

fn print_with_path(before: &str, path: &Path, after: &str) -> Result<()> {
    let path = crate::arguments::display(path);
    crate::arguments::print_stdout(format_args!("{before}{path}{after}\n"))
        .map_err(|error| error.to_string())
}

pub(crate) fn write_output(
    path: &Path,
    bytes: impl AsRef<[u8]>,
    create_parent: bool,
) -> Result<()> {
    if create_parent && let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn write_jsonl<'a>(path: &Path, values: impl Iterator<Item = &'a Value>) -> Result<()> {
    let rows: Vec<_> = values.map(|value| dumps(value, None, false)).collect();
    write_output(path, rows.join("\n") + "\n", true)
}

fn frozen_digest(records: &[Value]) -> Result<String> {
    let columns = [
        "id",
        "family_id",
        "split",
        "genre",
        "word_count",
        "original",
        "text",
        "labels",
        "document_acceptable",
        "label_origin",
        "annotators",
        "adjudicated",
    ];
    let mut test: Vec<_> = records
        .iter()
        .filter(|row| row["split"] == "frozen_test")
        .collect();
    test.sort_by_key(|row| row["id"].as_str());
    let selected = test
        .into_iter()
        .map(|row| {
            columns
                .iter()
                .map(|key| {
                    row.get(key)
                        .cloned()
                        .map(|value| (key.to_string(), value))
                        .ok_or_else(|| format!("missing frozen test key {key}"))
                })
                .collect::<Result<Map<_, _>>>()
                .map(Value::Object)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(canonical_digest(&Value::Array(selected)))
}

fn served_models(value: &Value) -> Result<HashSet<&str>> {
    let expected = DEFAULT_JUDGE.trim_start_matches("typesafe/");
    let normalized = value
        .as_array()
        .filter(|models| !models.is_empty())
        .and_then(|models| {
            models
                .iter()
                .map(|model| {
                    model
                        .as_str()
                        .map(|name| name.strip_prefix("typesafe/").unwrap_or(name))
                        .filter(|name| *name == expected)
                })
                .collect::<Option<HashSet<_>>>()
        });
    normalized
        .ok_or_else(|| "observed served_models must identify the pinned production judge".into())
}

fn score_provenance(value: &Value) -> Result<()> {
    if !value.is_object() {
        return Err("human calibration requires observed typed score provenance".into());
    }
    served_models(&value["served_models"])?;
    if !value["typed_response_count"]
        .as_u64()
        .is_some_and(|count| count > 0)
        || !value["raw_evidence_digest"].as_str().is_some_and(|s| {
            s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    {
        return Err(
            "human calibration requires typed responses and their raw evidence digest".into(),
        );
    }
    Ok(())
}

fn load_dataset(path: &Path, diagnostic: bool) -> Result<(Value, Vec<Value>, String)> {
    let text = read_text(path)?;
    let items = jsonl(&text)?;
    let mut iter = items.into_iter();
    let meta = iter
        .next()
        .filter(|meta| meta["type"] == "metadata")
        .ok_or_else(|| "first JSONL record must be metadata".to_owned())?;
    let records: Vec<_> = iter.collect();
    validate_dataset(&meta, &records, battery::installed(), diagnostic)?;
    Ok((meta, records, text_hash(text)))
}

fn has_exact_keys(value: &Value, keys: &HashSet<&str>) -> bool {
    value.as_object().is_some_and(|map| {
        map.len() == keys.len() && map.keys().all(|key| keys.contains(key.as_str()))
    })
}

fn validate_dataset(
    meta: &Value,
    records: &[Value],
    params: &[Param],
    diagnostic: bool,
) -> Result<()> {
    let ids: HashSet<&str> = params.iter().map(|p| p.id.as_str()).collect();
    if meta["type"] != "metadata" {
        return Err("dataset metadata record is required".into());
    }
    if meta["schema_version"] != 1 || !nonempty(&meta["name"]) {
        return Err("invalid dataset schema version or name".into());
    }
    let label_source = meta["label_source"].as_str().unwrap_or("");
    let human = label_source == "human";
    if !human && label_source != "synthetic_diagnostic" {
        return Err("label_source must be human or synthetic_diagnostic".into());
    }
    if !human && !diagnostic {
        return Err(
            "synthetic diagnostics require --diagnostic and can never validate floors".into(),
        );
    }
    battery::validate_scoring_context(&meta["scorer"], params, human)?;
    if !nonempty(&meta["frozen_at"]) || !nonempty(&meta["annotation_protocol"]) {
        return Err("frozen_at and annotation_protocol are required".into());
    }
    if records.is_empty() {
        return Err("dataset has no records".into());
    }
    let (mut seen, mut splits) = (HashSet::new(), HashSet::new());
    let (mut families, mut text_families) = (HashMap::new(), HashMap::new());
    for row in records {
        if !row.is_object() {
            return Err("every document record must be an object".into());
        }
        for key in ["id", "family_id", "genre", "original", "text"] {
            if !nonempty(&row[key]) {
                return Err(format!("record requires nonempty {key}"));
            }
        }
        let id = row["id"].as_str().unwrap();
        if !seen.insert(id) {
            return Err(format!("duplicate record ID: {id}"));
        }
        let split = row["split"]
            .as_str()
            .filter(|s| SPLITS.contains(s))
            .ok_or_else(|| format!("{id}: invalid split"))?;
        splits.insert(split);
        let family = row["family_id"].as_str().unwrap();
        if families
            .insert(family, split)
            .is_some_and(|prior| prior != split)
        {
            return Err(format!("document-family leakage: {family}"));
        }
        for text in [
            row["original"].as_str().unwrap(),
            row["text"].as_str().unwrap(),
        ] {
            let normalized = words(text).collect::<Vec<_>>().join(" ");
            if text_families
                .insert(normalized, family)
                .is_some_and(|prior| prior != family)
            {
                return Err(format!(
                    "{id}: repeated source/text appears in different document families"
                ));
            }
        }
        let count = row["word_count"]
            .as_u64()
            .filter(|count| *count > 0)
            .ok_or_else(|| format!("{id}: positive word_count required"))?;
        if count != word_count(row["text"].as_str().unwrap()) as u64 {
            return Err(format!(
                "{id}: word_count must count whitespace-separated text words"
            ));
        }
        if !has_exact_keys(&row["labels"], &ids) {
            return Err(format!(
                "{id}: every mandatory parameter needs a human/diagnostic label"
            ));
        }
        if row["labels"]
            .as_object()
            .unwrap()
            .values()
            .any(|value| !value.is_boolean())
        {
            return Err(format!(
                "{id}: labels must be booleans, not judge probabilities"
            ));
        }
        if !has_exact_keys(&row["scores"], &ids) {
            return Err(format!("{id}: scores must contain every mandatory ID"));
        }
        if row["scores"]
            .as_object()
            .unwrap()
            .values()
            .any(|v| !v.is_null() && !probability(v))
        {
            return Err(format!(
                "{id}: invalid score (use null for unavailable evidence)"
            ));
        }
        if !row["hard_gates_pass"].is_boolean() || !row["document_acceptable"].is_boolean() {
            return Err(format!(
                "{id}: hard_gates_pass and document_acceptable must be booleans"
            ));
        }
        if row["document_acceptable"] == true
            && row["labels"]
                .as_object()
                .unwrap()
                .values()
                .any(|label| label == false)
        {
            return Err(format!(
                "{id}: a document with a failing requirement cannot be labeled acceptable"
            ));
        }
        if row["label_origin"] != label_source {
            return Err(format!("{id}: mixed or mislabeled provenance"));
        }
        let annotators = row["annotators"]
            .as_array()
            .filter(|annotators| annotators.iter().all(nonempty) && row["adjudicated"].is_boolean())
            .ok_or_else(|| format!("{id}: annotation provenance required"))?;
        if human {
            if row["adjudicated"] != true
                || annotators
                    .iter()
                    .map(|a| a.as_str().unwrap())
                    .collect::<HashSet<_>>()
                    .len()
                    < 2
            {
                return Err(format!(
                    "{id}: human calibration requires independent annotators and adjudication"
                ));
            }
            score_provenance(&row["score_provenance"])?;
        }
    }
    if splits.len() != SPLITS.len() {
        return Err("development, calibration and frozen_test splits must all be present".into());
    }
    if meta["frozen_test_digest"] != frozen_digest(records)? {
        return Err("frozen test cases or labels changed since freezing".into());
    }
    Ok(())
}

fn compare_framing(args: &Value) -> Result<()> {
    let (_, records, digest) =
        load_dataset(&path_arg(args, "dataset"), args["diagnostic"] == true)?;
    let key = std::env::var("OPENROUTER_API_KEY")
        .map_err(|_| "KeyError: 'OPENROUTER_API_KEY'".to_owned())?;
    use crate::providers::{JevScorer, ScoreRequest};

    let threshold = args["threshold"]
        .as_f64()
        .or_else(|| args["threshold"].as_str()?.parse().ok())
        .unwrap_or(0.8);
    let mut counts = Map::new();
    let mut summary = Map::new();
    let mut cost = 0.0;
    for framing in ["defect", "clean"] {
        let scorer = JevScorer::with_framing(&key, DEFAULT_JUDGE, None, framing)
            .map_err(|e| e.to_string())?;
        let mut tally = Map::new();
        for record in &records {
            let (scores, charge) = scorer
                .score_detailed(ScoreRequest {
                    text: record["text"].as_str().unwrap(),
                    original: record["original"].as_str().unwrap(),
                    profile: "general",
                    allow: &[],
                    context: &json!({}),
                    stage: "calibration_framing",
                    shuffle_seed: None,
                })
                .map_err(|e| e.to_string())?;
            cost += charge;
            for (pid, score) in scores {
                let Some(label) = record["labels"][&pid].as_bool() else {
                    continue;
                };
                let count = tally.entry(pid).or_insert_with(
                    || json!({"false_accept": 0, "false_reject": 0, "bad": 0, "good": 0}),
                );
                let passes = score["score"].as_f64().is_some_and(|s| s >= threshold);
                let (class, error, mistake) = if label {
                    ("good", "false_reject", !passes)
                } else {
                    ("bad", "false_accept", passes)
                };
                count[class] = json!(count[class].as_u64().unwrap() + 1);
                count[error] = json!(count[error].as_u64().unwrap() + u64::from(mistake));
            }
        }
        let total = |name: &str| {
            tally
                .values()
                .map(|row| row[name].as_u64().unwrap())
                .sum::<u64>()
        };
        summary.insert(
            framing.to_owned(),
            json!({
                "false_accept": total("false_accept"), "bad": total("bad"),
                "false_reject": total("false_reject"), "good": total("good"),
            }),
        );
        counts.insert(framing.to_owned(), Value::Object(tally));
    }
    let cost = rounded(cost, 5);
    let report = json!({
        "dataset_digest": digest, "records": records.len(), "threshold": threshold, "cost": cost,
        "summary": summary, "per_parameter": counts,
        "note": "Diagnostic comparison only; it never changes a floor or the production framing."
    });
    let out = path_arg(args, "out");
    let mut encoded = dumps(&report, Some(2), true);
    if !threshold.is_finite() {
        // The original framing report uses json.dumps's non-finite literals.
        let literal = if threshold.is_nan() {
            "NaN"
        } else if threshold.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        };
        encoded = encoded.replacen(
            "  \"threshold\": null,",
            &format!("  \"threshold\": {literal},"),
            1,
        );
    }
    write_output(&out, encoded + "\n", true)?;
    for (framing, totals) in report["summary"].as_object().unwrap() {
        println!(
            "{framing:>7}: false accept {}/{}, false reject {}/{}",
            totals["false_accept"], totals["bad"], totals["false_reject"], totals["good"]
        );
    }
    print_with_path(&format!("cost ${cost:.4}; wrote "), &out, "")
}

pub(crate) fn rounded(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

fn calibrate(args: &Value) -> Result<()> {
    let (meta, records, digest) =
        load_dataset(&path_arg(args, "dataset"), args["diagnostic"] == true)?;
    let policy = report::Policy {
        false_accept: args["max_false_accept"].as_f64().unwrap_or(f64::NAN),
        false_reject: args["max_false_reject"].as_f64().unwrap_or(f64::NAN),
        confidence: args["confidence"].as_f64().unwrap_or(f64::NAN),
    };
    if [policy.false_accept, policy.false_reject, policy.confidence]
        .into_iter()
        .any(|v| !(0.0 < v && v < 1.0))
    {
        return Err(
            "risk targets and confidence must be finite and strictly between 0 and 1".into(),
        );
    }
    let params = battery::installed();
    let frozen_confidence = report::frozen_confidence(policy.confidence, params.len());
    if (1.0 + frozen_confidence) / 2.0 >= 1.0 {
        return Err("p must be in the range 0.0 < p < 1.0".into());
    }
    let report = report::create(&meta, &records, &digest, params, policy);
    let out = path_arg(args, "out");
    write_output(&out, dumps(&report, Some(2), false) + "\n", true)?;
    let families: HashSet<_> = records
        .iter()
        .map(|row| row["family_id"].as_str().unwrap())
        .collect();
    print_with_path(
        &format!(
            "{}: {} records, {} families; wrote ",
            report["status"].as_str().unwrap(),
            records.len(),
            families.len(),
        ),
        &out,
        "",
    )
}

pub fn run(args: &[String]) -> i32 {
    let args = match crate::cli::parse("calibration", args) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let result = match args["command"].as_str() {
        Some("plan") => plan::run_plan(&args, battery::installed().len()),
        Some("template") => plan::run_template(&args),
        Some("prepare") => evidence::prepare(&args),
        Some("freeze") => evidence::freeze(&args),
        Some("compare-framing") => compare_framing(&args),
        _ => calibrate(&args),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
