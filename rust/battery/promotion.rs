//! Validate calibration provenance and promote measured policy floors.

use super::{
    DEFAULT_JUDGE, LEGACY_SCORER_ORIGIN, NATIVE_SCORER_ORIGIN, NATIVE_SCORER_VERSION, Param,
    SCORER_CONTEXT_FIELDS, SEMANTIC_FLOOR, canonical_digest, has_scoring_context, manifest_hash,
    nonempty, rubric_hash, valid_probability,
};
use serde_json::Value;
use std::path::Path;

/// Promote a legacy evaluator SDK report that carries the complete report evidence.
pub fn promote(params: &[Param], report: &Value) -> Result<Vec<Param>, String> {
    promote_report(params, report, None)
}

/// Promote a report with access to the dataset and receipts it references.
pub fn promote_at(
    params: &[Param],
    report: &Value,
    report_path: &Path,
) -> Result<Vec<Param>, String> {
    promote_report(params, report, Some(report_path))
}

fn promote_report(
    params: &[Param],
    report: &Value,
    report_path: Option<&Path>,
) -> Result<Vec<Param>, String> {
    validate_promotion(report, params, report_path)?;
    let evidence_id = &report["dataset_digest"];
    let evidence_id = evidence_id.as_str().ok_or("missing dataset digest")?;
    let context = report["scorer"]
        .as_object()
        .expect("validated scoring context");
    Ok(params
        .iter()
        .cloned()
        .map(|mut parameter| {
            parameter.threshold = report["thresholds"][&parameter.id]
                .as_number()
                .expect("validated floor")
                .clone();
            parameter.calibration_status = "validated".into();
            parameter.floor_origin = format!("calibration:{evidence_id}");
            parameter.calibration_context.clone_from(context);
            parameter
        })
        .collect())
}

/// Validate an in-memory legacy evaluator SDK report.
pub fn validate_report_for_promotion(report: &Value, params: &[Param]) -> Result<(), String> {
    validate_promotion(report, params, None)
}

fn validate_promotion(
    report: &Value,
    params: &[Param],
    report_path: Option<&Path>,
) -> Result<(), String> {
    let Some(object) = report
        .as_object()
        .filter(|_| report["schema_version"].as_f64() == Some(1.0))
    else {
        return Err("unsupported calibration report".into());
    };
    let mut body = object.clone();
    body.shift_remove("report_digest");
    if report["report_digest"] != canonical_digest(&Value::Object(body)) {
        return Err("calibration report digest mismatch".into());
    }
    if report["status"] != "validated" || report["label_source"] != "human" {
        return Err("only independently human-labeled validated reports may promote floors".into());
    }
    if report["base_manifest_hash"] != manifest_hash(params)
        || report["rubric_hash"] != rubric_hash(params)
    {
        return Err("report was produced for a different battery".into());
    }
    validate_scoring_context(&report["scorer"], params, true)?;
    let floors = report["thresholds"].as_object().filter(|floors| {
        floors.len() == params.len()
            && params
                .iter()
                .all(|p| valid_probability(floors.get(&p.id).and_then(Value::as_f64), true))
    });
    if floors.is_none() {
        return Err("every mandatory parameter needs a valid calibrated floor".into());
    }
    let frozen = &report["evaluations"]["frozen_test"];
    let satisfies_policy = |metrics: &Value| {
        within_risk(
            metrics,
            report["policy"]["max_false_accept"]
                .as_f64()
                .unwrap_or(f64::NAN),
            report["policy"]["max_false_reject"]
                .as_f64()
                .unwrap_or(f64::NAN),
        )
    };
    let metrics = frozen["per_parameter"].as_object().filter(|metrics| {
        metrics.len() == params.len()
            && params
                .iter()
                .all(|p| metrics.get(&p.id).is_some_and(satisfies_policy))
    });
    if metrics.is_none() {
        return Err("frozen-test parameter risk bounds do not satisfy policy".into());
    }
    if !satisfies_policy(&frozen["mandatory_conjunction"]) {
        return Err("complete mandatory-conjunction risk does not satisfy policy".into());
    }
    let scorer = production_scorer(&report["scorer"])?;
    if scorer == ProductionScorer::LegacySdk
        && [
            "native_receipt_digest",
            "native_receipt_count",
            "native_dataset_path",
        ]
        .into_iter()
        .any(|key| report.get(key).is_some())
    {
        return Err(
            "native calibration receipt metadata requires a native production scorer".into(),
        );
    }
    if scorer == ProductionScorer::NativeRust {
        if [
            "dataset_digest",
            "frozen_test_digest",
            "native_receipt_digest",
        ]
        .into_iter()
        .any(|key| !is_sha256_digest(&report[key]))
        {
            return Err(
                "native calibration report requires valid dataset, frozen-test and receipt digests"
                    .into(),
            );
        }
        if !report["native_receipt_count"]
            .as_u64()
            .is_some_and(|count| count > 0)
            || !nonempty(&report["native_dataset_path"])
        {
            return Err(
                "native calibration report requires the verified receipt count and saved dataset"
                    .into(),
            );
        }
        let report_path =
            report_path.ok_or("native calibration report requires its saved report location")?;
        crate::calibration::verify_native_promotion(report, params, report_path)?;
    }
    Ok(())
}

pub(crate) fn is_sha256_digest(value: &Value) -> bool {
    value.as_str().is_some_and(is_digest_text)
}

pub(crate) fn is_digest_text(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionScorer {
    LegacySdk,
    NativeRust,
}

/// Recognize a production identity independently of the workbook and its scores.
pub fn production_scorer(context: &Value) -> Result<ProductionScorer, String> {
    let adapter = context["evaluator_adapter"].as_str();
    let origin = context["evidence_origin"].as_str();
    let version = context["sdk_version"].as_str();
    match (adapter, origin, version) {
        (Some(LEGACY_SCORER_ORIGIN), Some(LEGACY_SCORER_ORIGIN), Some(version))
            if version.as_bytes().first().is_some_and(u8::is_ascii_digit) =>
        {
            Ok(ProductionScorer::LegacySdk)
        }
        (Some(NATIVE_SCORER_ORIGIN), Some(NATIVE_SCORER_ORIGIN), Some(NATIVE_SCORER_VERSION)) => {
            Ok(ProductionScorer::NativeRust)
        }
        _ => Err("production score provenance requires a matched TypeSafe SDK or native Rust evaluator; injected and fixture scores are diagnostic only".into()),
    }
}

/// Cross-check the scorer fingerprint against the run's top-level receipt.
pub fn validate_receipt_scorer(
    metadata: &Value,
    context: &Value,
) -> Result<ProductionScorer, String> {
    let scorer = production_scorer(context)?;
    let native = scorer == ProductionScorer::NativeRust;
    if ["evaluator_adapter", "evidence_origin"]
        .into_iter()
        .any(|key| metadata[key] != context[key])
        || [("sdk_version", "sdk_version"), ("requested_model", "model")]
            .into_iter()
            .any(|(key, counterpart)| {
                (native || metadata.get(key).is_some()) && metadata[key] != context[counterpart]
            })
    {
        return Err("saved evaluator identity differs from its scoring context".into());
    }
    if native && metadata["evaluator_endpoint"] != crate::providers::PRODUCTION_JEV_ENDPOINT {
        return Err(
            "native evaluator receipt requires the recorded production Jev endpoint".into(),
        );
    }
    if !native && metadata.get("evaluator_endpoint").is_some() {
        return Err("native receipt endpoint metadata requires a native production scorer".into());
    }
    Ok(scorer)
}

pub fn validate_scoring_context(
    context: &Value,
    params: &[Param],
    production: bool,
) -> Result<(), String> {
    if !context.as_object().is_some_and(has_scoring_context) {
        return Err(format!(
            "scorer metadata requires exactly {}",
            SCORER_CONTEXT_FIELDS.join(", ")
        ));
    }
    if context["model"] != DEFAULT_JUDGE || context["rubric_hash"] != rubric_hash(params) {
        return Err(
            "dataset scorer model or rubric differs from the pinned production contract".into(),
        );
    }
    if crate::payload::Version::from_context(context).is_err()
        || context["semantic_floor"] != SEMANTIC_FLOOR.to_string()
    {
        return Err(
            "dataset scoring pipeline versions or semantic floor differ from production".into(),
        );
    }
    let words = context["unit_words"].as_str().expect("nonempty context");
    if !positive_decimal_integer(words) {
        return Err("scorer unit_words must be a positive integer string".into());
    }
    if production {
        production_scorer(context)?;
    }
    Ok(())
}

pub(super) fn positive_decimal_integer(text: &str) -> bool {
    let mut positive = false;
    for ch in text.chars() {
        let Some(digit) = crate::cli::decimal(ch) else {
            return false;
        };
        positive |= digit != '0';
    }
    positive
}

pub(crate) fn within_risk(metrics: &Value, max_accept: f64, max_reject: f64) -> bool {
    [
        ("family_false_accept", max_accept),
        ("family_false_reject", max_reject),
    ]
    .into_iter()
    .all(|(metric, limit)| {
        metrics[metric]["upper_bound"]
            .as_f64()
            .is_some_and(|actual| actual <= limit)
    })
}
