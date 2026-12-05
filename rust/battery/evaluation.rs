//! Fail-closed scoring records and certification.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use super::{canonical_digest, quote_diagnostic, repr_strings, text_hash};
use crate::math::compensated_sum;

pub const SCHEMA_VERSION: &str = "deslop-evaluation-v2";
const SCORE_ROUNDING_UNIT: f64 = 0.005;

/// Bind the scoring policy used during a run to its saved evaluator context.
pub(crate) fn policy_hash(
    params: &[super::Param],
    context: &Value,
    allow: &impl serde::Serialize,
    floors: &impl serde::Serialize,
) -> String {
    canonical_digest(&json!({
        "schema_version": SCHEMA_VERSION, "parameters": params, "profile": context["profile"],
        "audience": context["audience"], "allow": allow, "model": context["model"],
        "semantic_floor": crate::preservation::AUTO_ACCEPT, "floors": floors, "scoring_context": context
    }))
}

pub fn probability(value: &Value, label: &str) -> Result<f64, String> {
    let value = value.as_f64().ok_or_else(|| {
        let kind = match value {
            Value::Null => "NoneType",
            Value::Bool(_) => "bool",
            Value::String(_) => "str",
            Value::Array(_) => "list",
            Value::Object(_) => "dict",
            Value::Number(_) => "int",
        };
        format!("{label}: expected a numeric probability, not {kind}")
    })?;
    bounded_probability(value, label)
}

fn bounded_probability(value: f64, label: &str) -> Result<f64, String> {
    if !(0.0..=1.0).contains(&value) {
        return Err(format!("{label}: probability must be finite and in [0, 1]"));
    }
    Ok(value)
}

pub fn validate_scores<'a>(
    scores: &'a Value,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<Map<String, Value>, String> {
    collect_scores(scores, expected)
}

// JSON records and numeric maps share one manifest check and one ID order.
pub(crate) fn collect_scores<'a, V, M>(
    scores: &'a Value,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<M, String>
where
    V: From<f64>,
    M: FromIterator<(String, V)>,
{
    let Some(scores) = scores.as_object() else {
        return Err("Scores must be a mapping keyed by every parameter ID".into());
    };
    score_ids(scores.keys().map(String::as_str), expected)?
        .into_iter()
        .map(|id| probability(&scores[id], id).map(|value| (id.to_owned(), value.into())))
        .collect()
}

pub(crate) fn validate_numeric_scores<'a>(
    scores: &'a IndexMap<String, f64>,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<IndexMap<String, f64>, String> {
    score_ids(scores.keys().map(String::as_str), expected)?
        .into_iter()
        .map(|id| {
            let value = scores[id];
            if !value.is_finite() {
                return Err(format!(
                    "{id}: expected a numeric probability, not NoneType"
                ));
            }
            bounded_probability(value, id).map(|value| (id.to_owned(), value))
        })
        .collect()
}

fn score_ids<'a>(
    present: impl IntoIterator<Item = &'a str>,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeSet<&'a str>, String> {
    let ids: BTreeSet<_> = expected.into_iter().collect();
    if ids.is_empty() {
        return Err("An empty scoring manifest cannot certify text".into());
    }
    let present: BTreeSet<_> = present.into_iter().collect();
    if ids != present {
        return Err(format!(
            "Score IDs differ from the manifest; missing={}, unexpected={}",
            repr_strings(ids.difference(&present).copied().collect()),
            repr_strings(present.difference(&ids).copied().collect())
        ));
    }
    Ok(ids)
}

crate::struct_defaults! {
    pub struct AnswerOptions<'a> {
        kind: &'a str = "";
        levels: &'a [String] = &[];
        acceptable_levels: &'a [usize] = &[];
        candidate: &'a str = "";
        original: &'a str = "";
        context: &'a Value = &Value::Null;
        stage: &'a str = "search";
        model: &'a str = "";
        request_id: &'a str = "";
        rubric_version: &'a str = "";
        calibration_status: &'a str = "provisional";
        evidence: &'a [Value] = &[];
        invert: bool = false;
    }
}

pub(crate) struct Normalized {
    pub(crate) score: f64,
    probabilities: Value,
    legend: Value,
    pub(crate) expected_level: Value,
    pub(crate) confidence: Value,
    normalization: Value,
}

fn check_type(pid: &str, raw: &Value, expected: &str) -> Result<(), String> {
    if !raw.is_object() {
        return Err(format!("{pid}: missing typed answer"));
    }
    if raw["type"] != expected {
        let received = match &raw["type"] {
            Value::String(s) => quote_diagnostic(s),
            Value::Null => "None".into(),
            Value::Bool(true) => "True".into(),
            Value::Bool(false) => "False".into(),
            value => value.to_string(),
        };
        return Err(format!(
            "{pid}: expected {expected} answer, received {received}"
        ));
    }
    Ok(())
}

pub(crate) fn question_levels(question: &Value) -> Option<Vec<String>> {
    question["criteria"]
        .as_array()?
        .iter()
        .map(|level| level.as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn noul_probability(pid: &str, raw: &Value) -> Result<f64, String> {
    check_type(pid, raw, "noul")?;
    probability(&raw["noul"], pid)
}

pub(crate) fn normalize(
    pid: &str,
    raw: &Value,
    options: &AnswerOptions<'_>,
) -> Result<Normalized, String> {
    if options.kind == "score" {
        check_type(pid, raw, "score")?;
        normalize_score(pid, raw, options.levels, options.acceptable_levels)
    } else {
        let value = noul_probability(pid, raw)?;
        let (score, normalization) = if options.invert {
            (
                1.0 - value,
                json!({
                    "polarity": "defect_present",
                    "defect_probability": value,
                    "score": "1 - defect_probability"
                }),
            )
        } else {
            (value, json!({}))
        };
        Ok(Normalized {
            score,
            probabilities: json!({}),
            legend: json!({}),
            expected_level: Value::Null,
            confidence: Value::Null,
            normalization,
        })
    }
}

pub fn answer_record(pid: &str, raw: &Value, options: AnswerOptions<'_>) -> Result<Value, String> {
    let record = normalize(pid, raw, &options)?;
    Ok(json!({
        "parameter": pid,
        "score": record.score,
        "kind": options.kind,
        "candidate_hash": text_hash(options.candidate),
        "original_hash": text_hash(options.original),
        "context_hash": canonical_digest(options.context),
        "stage": options.stage,
        "model": options.model,
        "request_id": options.request_id,
        "rubric_version": options.rubric_version,
        "calibration_status": options.calibration_status,
        "expected_level": record.expected_level,
        "probabilities": record.probabilities,
        "legend": record.legend,
        "confidence": record.confidence,
        "evidence": options.evidence,
        "raw": raw,
        "normalization": record.normalization,
    }))
}

fn normalize_score(
    pid: &str,
    raw: &Value,
    levels: &[String],
    acceptable_levels: &[usize],
) -> Result<Normalized, String> {
    let err = |message: &str| Err(format!("{pid}: {message}"));
    if levels.len() < 2
        || acceptable_levels.is_empty()
        || acceptable_levels.iter().any(|i| *i >= levels.len())
    {
        return err("Score rubric requires explicit valid acceptable levels");
    }
    let (Some(probabilities), Some(legend)) =
        (raw["probabilities"].as_object(), raw["legend"].as_object())
    else {
        return err("complete Score probabilities and legend are required");
    };
    let probabilities: Map<String, Value> = probabilities
        .iter()
        .map(|(key, value)| {
            probability(value, &format!("{pid}.probabilities.{key}"))
                .map(|p| (key.clone(), p.into()))
        })
        .collect::<Result<_, _>>()?;
    let size = levels.len();
    let keys: Vec<_> = (0..size).map(|i| i.to_string()).collect();
    if probabilities.len() != size
        || legend.len() != size
        || !keys
            .iter()
            .all(|key| probabilities.contains_key(key) && legend.contains_key(key))
    {
        return err("Score distribution/legend does not cover exactly the declared levels");
    }
    let total = compensated_sum(probabilities.values().map(as_probability));
    let sum_tolerance = size as f64 * SCORE_ROUNDING_UNIT + 1e-9;
    if total <= 0.0 || (total - 1.0).abs() > sum_tolerance {
        return err("Score probability sum exceeds the documented serialization-rounding bound");
    }
    if keys
        .iter()
        .zip(levels)
        .any(|(key, level)| legend[key] != level.as_str())
    {
        return err("returned Score legend differs from the requested rubric");
    }
    let Some(expectation) = raw["score"]
        .as_f64()
        .filter(|val| (0.0..=(size - 1) as f64).contains(val))
    else {
        return err("invalid expected rubric level");
    };
    let expectation_tolerance = ((0..size).sum::<usize>() + 1) as f64 * SCORE_ROUNDING_UNIT + 1e-9;
    let distribution_expectation = compensated_sum(
        probabilities
            .iter()
            .map(|(key, p)| key.parse::<f64>().expect("valid level index") * as_probability(p)),
    );
    if (expectation - distribution_expectation).abs() > expectation_tolerance {
        return err("expected level disagrees with its probability distribution");
    }
    let confidence = probability(&raw["confidence"], &format!("{pid}.confidence"))?;
    let accepted_mass = compensated_sum(
        acceptable_levels
            .iter()
            .map(|i| as_probability(&probabilities[&keys[*i]])),
    );
    let normalized_mass = accepted_mass / total;
    Ok(Normalized {
        score: 1.0_f64.min(accepted_mass).min(normalized_mass),
        probabilities: Value::Object(probabilities),
        legend: Value::Object(legend.clone()),
        expected_level: raw["score"].clone(),
        confidence: confidence.into(),
        normalization: json!({
            "raw_probability_sum": total,
            "raw_acceptable_mass": accepted_mass,
            "normalized_acceptable_mass": normalized_mass,
            "acceptance_method": "min(raw_mass, normalized_mass)",
            "probability_sum_rounding_bound": sum_tolerance,
            "expectation_rounding_bound": expectation_tolerance,
        }),
    })
}

fn as_probability(value: &Value) -> f64 {
    value.as_f64().expect("validated score probability")
}

#[derive(Default)]
pub struct Evaluate<'a> {
    pub candidate: &'a str,
    pub policy: &'a str,
    pub exact: bool,
    pub semantic: bool,
    pub repeated: bool,
    pub final_verified: bool,
    pub bound_hash: Option<&'a str>,
    pub extra_errors: &'a [String],
}

pub fn evaluate(scores: &Value, floors: &Value, options: Evaluate<'_>) -> Value {
    let mut errors = options.extra_errors.to_vec();
    let mut parameters = Map::new();
    let empty = Map::new();
    let floors = floors.as_object().unwrap_or(&empty);
    let checked: Result<BTreeMap<String, f64>, _> =
        collect_scores(scores, floors.keys().map(String::as_str));
    if let Err(error) = &checked {
        errors.push(error.clone());
    }
    if floors.is_empty() {
        errors.push("No mandatory criteria configured".into());
    }
    for (pid, floor) in floors {
        let assessment = probability(floor, &format!("{pid}.floor")).and_then(|floor| {
            if floor <= 0.0 {
                return Err(format!(
                    "{pid}.floor: a mandatory acceptance floor must be greater than zero"
                ));
            }
            let score = match &checked {
                Ok(values) => values[pid],
                // Report every assessable row even when the full score map is invalid.
                Err(_) => probability(&scores[pid], pid)?,
            };
            let passed = score >= floor;
            Ok(json!({
                "score": score,
                "floor": floor,
                "passed": passed,
                "status": if passed { "PASS" } else { "FAIL" },
                "margin": score - floor,
            }))
        });
        let assessment = assessment.unwrap_or_else(|error| {
            errors.push(error);
            json!({
                "score": null,
                "floor": if floor.is_number() || floor.is_boolean() { floor } else { &Value::Null },
                "passed": false,
                "status": "INCOMPLETE",
                "margin": null,
            })
        });
        parameters.insert(pid.clone(), assessment);
    }
    let candidate_hash = text_hash(options.candidate);
    if options
        .bound_hash
        .is_some_and(|bound| bound != candidate_hash)
    {
        errors.push("Evaluation evidence belongs to a different candidate hash".into());
    }
    let complete = errors.is_empty();
    let passed = complete
        && parameters
            .values()
            .all(|parameter| parameter["passed"] == true)
        && options.exact
        && options.semantic
        && options.repeated
        && options.final_verified;
    let status = if passed {
        "PASS"
    } else if !complete || !options.repeated || !options.final_verified {
        "INCOMPLETE"
    } else {
        "FAIL"
    };
    let mut seen = BTreeSet::new();
    errors.retain(|err| seen.insert(err.clone()));
    json!({
        "candidate_hash": candidate_hash,
        "policy_hash": options.policy,
        "status": status,
        "complete": complete,
        "passed": passed,
        "parameters": parameters,
        "errors": errors,
        "exact_preservation": options.exact,
        "semantic_preservation": options.semantic,
        "repeatability_checked": options.repeated,
        "final_verifier_checked": options.final_verified,
        "schema_version": SCHEMA_VERSION,
    })
}

pub fn estimated_tokens(value: &Value) -> usize {
    // ceil(bytes / 2.5), allowing room for longer tokens and JSON delimiters.
    (crate::json::compact(value, false).len() * 2).div_ceil(5)
}

pub fn question_batches(
    state: &Value,
    questions: &Map<String, Value>,
    max_request_tokens: usize,
    max_state_question_tokens: usize,
) -> Result<Vec<Value>, String> {
    if questions.is_empty() {
        return Ok(Vec::new());
    }
    if max_request_tokens == 0 || max_state_question_tokens == 0 {
        return Err("Evaluator context budgets must be positive".into());
    }
    let state_size = estimated_tokens(&json!({"state": state})) + 256;
    let mut size = state_size;
    let mut batches = Vec::new();
    let mut batch = Map::new();
    for (key, question) in questions {
        let cost = estimated_tokens(&json!({key: question})) + 32;
        if state_size + cost > max_request_tokens.min(max_state_question_tokens) {
            return Err(format!(
                "Complete state and question {} exceed the configured context budget; no content was truncated",
                quote_diagnostic(key)
            ));
        }
        if !batch.is_empty() && size + cost > max_request_tokens {
            batches.push(Value::Object(std::mem::take(&mut batch)));
            size = state_size;
        }
        batch.insert(key.clone(), question.clone());
        size += cost;
    }
    batches.push(Value::Object(batch));
    Ok(batches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_rounding_can_lower_but_never_raise_acceptance_mass() {
        let levels: Vec<_> = ["Weak", "Acceptable", "Clear"].map(str::to_owned).into();
        let options = || AnswerOptions {
            kind: "score",
            levels: &levels,
            acceptable_levels: &[1, 2],
            ..Default::default()
        };
        let mut raw = json!({
            "type": "score",
            "score": 0.21,
            "confidence": 0.9,
            "legend": {"0": "Weak", "1": "Acceptable", "2": "Clear"},
            "probabilities": {"0": 0.8, "1": 0.2, "2": 0.01},
        });
        let over = answer_record("plain", &raw, options()).unwrap();
        assert!(over["score"].as_f64().unwrap() < 0.21);
        raw["probabilities"]["1"] = json!(0.18);
        raw["score"] = json!(0.20);
        let under = answer_record("plain", &raw, options()).unwrap();
        assert_eq!(
            under["score"],
            under["normalization"]["raw_acceptable_mass"]
        );
        raw["probabilities"]["1"] = json!(true);
        assert_eq!(
            answer_record("plain", &raw, options()).unwrap_err(),
            "plain.probabilities.1: expected a numeric probability, not bool"
        );
    }

    #[test]
    fn validated_scores_follow_manifest_id_order_and_normalize_numbers() {
        let scores = json!({"z": 0, "a": 1});
        let checked = validate_scores(&scores, ["z", "a", "z"]).unwrap();
        assert_eq!(checked.keys().collect::<Vec<_>>(), ["a", "z"]);
        assert!(checked["a"].is_f64());
        assert_eq!(checked["z"], json!(0.0));
    }

    #[test]
    fn incomplete_evaluation_preserves_rows_and_diagnostic_order() {
        let floors = json!({"z": true, "a": 0.5, "valid": 0.8});
        let mut scores = json!({"z": -1, "a": false, "valid": 0.8});
        let result = evaluate(&scores, &floors, Evaluate::default());
        assert_eq!(result["status"], "INCOMPLETE");
        assert_eq!(
            result["errors"],
            json!([
                "a: expected a numeric probability, not bool",
                "z.floor: expected a numeric probability, not bool",
            ])
        );
        assert_eq!(
            result["parameters"]["valid"],
            json!({
                "status": "PASS", "score": 0.8, "floor": 0.8, "margin": 0.0, "passed": true
            })
        );
        assert_eq!(result["parameters"]["z"]["floor"], true);
        assert_eq!(result["parameters"]["a"]["score"], Value::Null);

        scores.as_object_mut().unwrap().shift_remove("a");
        scores["extra"] = json!(1);
        let result = evaluate(&scores, &floors, Evaluate::default());
        assert_eq!(
            result["errors"],
            json!([
                "Score IDs differ from the manifest; missing=['a'], unexpected=['extra']",
                "z.floor: expected a numeric probability, not bool",
                "a: expected a numeric probability, not NoneType",
            ])
        );
        assert_eq!(result["parameters"]["valid"]["passed"], true);
    }

    #[test]
    fn each_required_floor_and_final_evidence_can_block_certification() {
        let parameters = crate::battery::installed();
        let scores: Map<_, _> = parameters
            .iter()
            .map(|p| (p.id.clone(), json!(0.99)))
            .collect();
        let floors: Map<_, _> = parameters
            .iter()
            .map(|p| (p.id.clone(), json!(p.threshold)))
            .collect();
        let floors = Value::Object(floors);
        let options = || Evaluate {
            candidate: "Candidate.",
            exact: true,
            semantic: true,
            repeated: true,
            final_verified: true,
            ..Default::default()
        };
        assert_eq!(
            evaluate(&Value::Object(scores.clone()), &floors, options())["status"],
            "PASS"
        );
        for p in parameters {
            let mut scores = scores.clone();
            scores.insert(p.id.clone(), json!(p.floor() - 0.001));
            let evaluated = evaluate(&Value::Object(scores), &floors, options());
            assert_eq!(evaluated["status"], "FAIL", "{}", p.id);
            assert_eq!(evaluated["parameters"][&p.id]["status"], "FAIL", "{}", p.id);
        }
        let stale = evaluate(
            &Value::Object(scores),
            &floors,
            Evaluate {
                bound_hash: Some("different"),
                ..options()
            },
        );
        assert_eq!(stale["status"], "INCOMPLETE");
        assert_eq!(
            stale["errors"],
            json!(["Evaluation evidence belongs to a different candidate hash"])
        );
    }
}
