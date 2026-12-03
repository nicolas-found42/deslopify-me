//! Versioned manifest for mandatory editorial requirements.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};

pub mod evaluation;

pub const DEFAULT_JUDGE: &str = "typesafe/jev-1.14-20261014";
pub const LEGACY_SCORER_ORIGIN: &str = "typesafe_sdk";
pub const NATIVE_SCORER_ORIGIN: &str = "typesafe_rust";
pub const NATIVE_SCORER_VERSION: &str = concat!("native-rust/", env!("CARGO_PKG_VERSION"));
pub const SCHEMA_VERSION: u32 = 3;
pub const RUBRIC_VERSION: &str = "3.3";
pub const DEFAULT_FLOOR: f64 = 0.70;
pub const SEMANTIC_FLOOR: f64 = 0.55;
pub const CODE_DECIDABLE: &[&str] = &["heading_style"];
pub const SCORER_CONTEXT_FIELDS: &[&str] = &[
    "model",
    "sdk_version",
    "prompt_version",
    "rubric_hash",
    "normalizer_version",
    "segmenter_version",
    "profile",
    "audience",
    "allow_hash",
    "unit_words",
    "semantic_audit_version",
    "semantic_floor",
    "evaluator_adapter",
    "evidence_origin",
];

// The installed resource can be replaced by a validated local policy.
// Generation and the native-only fallback use the reviewed version.
const MANIFEST: &str = include_str!("battery/bundled.json");
const PROXY_FLOORS: &[u8] = include_bytes!("battery/proxy_floors.json");

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub id: String,
    pub group: String,
    pub label: String,
    pub q: String,
    pub source: String,
    pub required: bool,
    pub kind: String,
    pub levels: Vec<String>,
    pub score_q: String,
    pub threshold: Number,
    pub scope: String,
    pub criteria: Map<String, Value>,
    pub acceptable_levels: Vec<usize>,
    pub rubric_version: String,
    pub calibration_status: String,
    pub floor_origin: String,
    pub calibration_context: Map<String, Value>,
    pub fix: String,
    pub aggregate: String,
}

impl Param {
    pub fn floor(&self) -> f64 {
        self.threshold.as_f64().expect("validated probability")
    }

    pub fn calibration_matches(&self, context: &Map<String, Value>) -> (bool, String) {
        if self.calibration_status != "validated" {
            return (false, self.calibration_status.clone());
        }
        let changed: Vec<_> = SCORER_CONTEXT_FIELDS
            .iter()
            .copied()
            .filter(|key| self.calibration_context.get(*key) != context.get(*key))
            .collect();
        if changed.is_empty() {
            (true, "validated".into())
        } else {
            (
                false,
                format!("calibration context differs: {}", changed.join(", ")),
            )
        }
    }
}

pub fn bundled() -> &'static [Param] {
    static MANIFEST_ROWS: OnceLock<Vec<Param>> = OnceLock::new();
    MANIFEST_ROWS.get_or_init(|| load_text(MANIFEST).expect("invalid built-in battery manifest"))
}

fn load_default_at(path: &Path) -> Result<Cow<'static, [Param]>, String> {
    match fs::read_to_string(path) {
        Ok(contents) => load_text(&contents).map(Cow::Owned),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Cow::Borrowed(bundled())),
        Err(error) => Err(file_error(&error, path)),
    }
}

/// Read the current default on disk, as each new run or promotion does.
pub fn load_installed() -> Result<Cow<'static, [Param]>, String> {
    load_default_at(&crate::battery_path())
}

/// The initial validated policy for command defaults and display labels.
pub(crate) fn active_policy() -> Result<&'static [Param], &'static str> {
    static ACTIVE: OnceLock<Result<Cow<'static, [Param]>, String>> = OnceLock::new();
    ACTIVE
        .get_or_init(load_installed)
        .as_deref()
        .map_err(String::as_str)
}

pub fn installed() -> &'static [Param] {
    active_policy().expect("invalid installed acceptance policy")
}

fn builtin_ids() -> &'static BTreeSet<String> {
    static IDS: OnceLock<BTreeSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let manifest: Value =
            serde_json::from_str(MANIFEST).expect("invalid built-in battery JSON");
        manifest["parameters"]
            .as_array()
            .expect("missing built-in parameters")
            .iter()
            .map(|row| row["id"].as_str().expect("missing built-in ID").to_owned())
            .collect()
    })
}

pub fn validate(params: &[Param], require_complete: bool) -> Result<(), String> {
    if params.is_empty() {
        return Err("battery must be a nonempty list".into());
    }
    let ids: BTreeSet<_> = params.iter().map(|param| param.id.clone()).collect();
    if ids.len() != params.len() {
        return Err("battery has duplicate parameter IDs".into());
    }
    if require_complete && &ids != builtin_ids() {
        let missing: Vec<_> = builtin_ids().difference(&ids).map(String::as_str).collect();
        let extra: Vec<_> = ids.difference(builtin_ids()).map(String::as_str).collect();
        return Err(format!(
            "battery IDs differ: missing={}, unexpected={}",
            repr_strings(missing),
            repr_strings(extra)
        ));
    }
    for param in params {
        validate_parameter(param)?;
    }
    if require_complete
        && params
            .iter()
            .any(|p| p.id == "faithful" && p.kind != "gate")
    {
        return Err("faithful must remain a preservation gate".into());
    }
    Ok(())
}

fn validate_parameter(p: &Param) -> Result<(), String> {
    let error = |message: &str| Err(format!("{}: {message}", p.id));
    for (key, value) in [
        ("id", &p.id),
        ("group", &p.group),
        ("label", &p.label),
        ("q", &p.q),
        ("source", &p.source),
        ("rubric_version", &p.rubric_version),
        ("floor_origin", &p.floor_origin),
        ("fix", &p.fix),
    ] {
        if value.trim().is_empty() {
            return error(&format!("{key} must be nonempty"));
        }
    }
    if !p.required {
        return error("every parameter must be mandatory");
    }
    if !matches!(p.kind.as_str(), "hybrid" | "jev" | "score" | "gate")
        || !matches!(p.scope.as_str(), "unit" | "document" | "both")
    {
        return error("invalid kind or scope");
    }
    if !matches!(
        p.aggregate.as_str(),
        "worst_occurrence" | "document_rate" | "global"
    ) || (p.kind == "hybrid") != (p.aggregate != "global")
    {
        return error("only hybrid parameters aggregate located candidates, and every hybrid must");
    }
    if !valid_probability(p.threshold.as_f64(), true) {
        return error("floor must be finite and in (0, 1]");
    }
    if p.criteria.len() != 2
        || !p.criteria.contains_key("true")
        || !p.criteria.contains_key("false")
    {
        return error("criteria must have exactly true and false");
    }
    if !p.criteria.values().all(nonempty) {
        return error("both criteria must be nonempty");
    }
    if p.criteria["true"].as_str().unwrap().trim() == p.criteria["false"].as_str().unwrap().trim() {
        return error("acceptable and unacceptable criteria must differ");
    }
    if p.rubric_version != RUBRIC_VERSION {
        return error("unsupported rubric version");
    }
    if !matches!(
        p.calibration_status.as_str(),
        "pending" | "insufficient_data" | "validated"
    ) {
        return error("invalid calibration status");
    }
    if p.calibration_status == "validated" {
        if !p.floor_origin.starts_with("calibration:") {
            return error("validated floor requires calibration provenance");
        }
        if !has_scoring_context(&p.calibration_context) {
            return error("validated floor requires its complete scoring context");
        }
    }
    if p.kind == "score" {
        if p.levels.len() < 2
            || p.levels.iter().any(|s| s.trim().is_empty())
            || p.score_q.trim().is_empty()
        {
            return error("Score requires ordered levels and a question");
        }
        let acceptable: BTreeSet<_> = p.acceptable_levels.iter().copied().collect();
        if acceptable.is_empty()
            || acceptable.len() != p.acceptable_levels.len()
            || acceptable.iter().any(|i| *i >= p.levels.len())
        {
            return error("explicit, unique acceptable Score levels required");
        }
        if acceptable.len() == p.levels.len() {
            return error("at least one Score level must be unacceptable");
        }
    } else if !p.levels.is_empty() || !p.acceptable_levels.is_empty() || !p.score_q.is_empty() {
        return error("only Score parameters may declare levels");
    }
    Ok(())
}

fn nonempty(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn has_scoring_context(context: &Map<String, Value>) -> bool {
    context.len() == SCORER_CONTEXT_FIELDS.len()
        && SCORER_CONTEXT_FIELDS
            .iter()
            .all(|k| context.get(*k).is_some_and(nonempty))
}

fn valid_probability(value: Option<f64>, positive: bool) -> bool {
    value.is_some_and(|v| (0.0..=1.0).contains(&v) && (!positive || v > 0.0))
}

pub fn text_hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub fn canonical_digest(value: &Value) -> String {
    let mut sorted = value.clone();
    sorted.sort_all_objects();
    text_hash(&crate::json::compact(&sorted, false))
}

pub fn manifest_hash(params: &[Param]) -> String {
    canonical_digest(&json!({"schema_version": SCHEMA_VERSION, "parameters": params}))
}

fn definition(param: &Param, exclude_version: bool) -> Value {
    let mut row = serde_json::to_value(param).expect("serializable parameter");
    let fields = row.as_object_mut().expect("parameter is an object");
    for key in [
        "threshold",
        "calibration_status",
        "floor_origin",
        "calibration_context",
        "fix",
    ] {
        fields.shift_remove(key);
    }
    if exclude_version {
        fields.shift_remove("rubric_version");
    }
    row
}

pub fn rubric_hash(params: &[Param]) -> String {
    canonical_digest(&Value::Array(
        params.iter().map(|p| definition(p, false)).collect(),
    ))
}

pub fn param_hash(param: &Param) -> String {
    canonical_digest(&definition(param, true))
}

pub fn manifest_metadata(params: &[Param]) -> Value {
    let status = if !params.is_empty() && params.iter().all(|p| p.calibration_status == "validated")
    {
        "validated"
    } else if params
        .iter()
        .any(|p| p.calibration_status == "insufficient_data")
    {
        "insufficient_data"
    } else {
        "pending"
    };
    json!({
        "schema_version": SCHEMA_VERSION,
        "rubric_version": RUBRIC_VERSION,
        "judge_model": DEFAULT_JUDGE,
        "manifest_hash": manifest_hash(params),
        "calibration_status": status,
        "acceptance": "all_parameters_all_scopes",
    })
}

struct RejectDuplicateKeys;

impl<'de> DeserializeSeed<'de> for RejectDuplicateKeys {
    type Value = Value;

    fn deserialize<D: de::Deserializer<'de>>(self, input: D) -> Result<Value, D::Error> {
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for RejectDuplicateKeys {
    type Value = Value;

    fn expecting(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("JSON with unique object keys")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = input.next_element_seed(RejectDuplicateKeys)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let mut entries = Map::new();
        while let Some(key) = input.next_key::<String>()? {
            if entries.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate JSON key: {key}")));
            }
            entries.insert(key, input.next_value_seed(RejectDuplicateKeys)?);
        }
        Ok(Value::Object(entries))
    }
}

pub fn load(path: &Path) -> Result<Vec<Param>, String> {
    load_text(&fs::read_to_string(path).map_err(|e| file_error(&e, path))?)
}

pub(crate) fn parse_unique_json(input: &str) -> Result<Value, String> {
    let mut decoder = serde_json::Deserializer::from_str(input);
    let document = RejectDuplicateKeys
        .deserialize(&mut decoder)
        .map_err(|e| e.to_string())?;
    decoder.end().map_err(|e| e.to_string())?;
    Ok(document)
}

pub fn load_text(input: &str) -> Result<Vec<Param>, String> {
    let document = parse_unique_json(input)?;
    if document.as_object().is_none_or(|entries| {
        entries.len() != 2 || !entries.contains_key("meta") || !entries.contains_key("parameters")
    }) {
        return Err("manifest requires exactly meta and parameters".into());
    }
    let meta = &document["meta"];
    if meta["schema_version"].as_f64() != Some(SCHEMA_VERSION.into()) {
        return Err(
            "unsupported or missing battery schema version; regenerate the manifest".into(),
        );
    }
    if meta["judge_model"] != DEFAULT_JUDGE {
        return Err("manifest judge model differs from the pinned scoring model".into());
    }
    let rows = document["parameters"]
        .as_array()
        .ok_or("parameters must be an array")?;
    // The first built-in row lists all schema fields.
    let builtin: Value = serde_json::from_str(MANIFEST).expect("built-in battery JSON");
    let known_fields = builtin["parameters"][0]
        .as_object()
        .expect("built-in parameter");
    let params = rows
        .iter()
        .map(|row| {
            let fields = row.as_object().filter(|fields| {
                fields.len() == known_fields.len()
                    && fields.keys().all(|key| known_fields.contains_key(key))
            });
            if fields.is_none() {
                return Err(
                    "each parameter must provide every schema field and no unknown fields".into(),
                );
            }
            if !row["threshold"].is_number() {
                return Err(format!(
                    "{}: explicit numeric floor required",
                    row["id"].as_str().unwrap_or_default()
                ));
            }
            serde_json::from_value(row.clone()).map_err(|_| "invalid parameter data".into())
        })
        .collect::<Result<Vec<Param>, String>>()?;
    validate(&params, true)?;
    if meta["manifest_hash"] != manifest_hash(&params) {
        return Err("manifest hash mismatch; regenerate instead of editing unchecked JSON".into());
    }
    if meta["rubric_version"] != RUBRIC_VERSION {
        return Err("manifest rubric version mismatch".into());
    }
    Ok(params)
}

fn dump(path: &Path, params: &[Param], mut notes: Map<String, Value>) -> Result<(), String> {
    validate(params, true)?;
    notes.extend(
        manifest_metadata(params)
            .as_object()
            .expect("metadata object")
            .clone(),
    );
    let document = json!({"meta": notes, "parameters": params});
    fs::write(
        path,
        format!("{}\n", crate::json::dumps(&document, Some(2), false)),
    )
    .map_err(|e| file_error(&e, path))
}

fn definition_rows() -> Vec<Param> {
    bundled()
        .iter()
        .cloned()
        .map(|mut parameter| {
            parameter.threshold = Number::from_f64(DEFAULT_FLOOR).unwrap();
            parameter.calibration_status = "pending".into();
            parameter.floor_origin = "provisional_policy".into();
            parameter.calibration_context.clear();
            parameter
        })
        .collect()
}

pub fn build(proxy_floors: Option<&[u8]>) -> Result<(Vec<Param>, Map<String, Value>), String> {
    let mut params = definition_rows();
    let origin = match proxy_floors {
        Some(bytes) => apply_proxy_floors(&mut params, bytes)?,
        None => None,
    };
    if let Some(faithful) = params.iter_mut().find(|p| p.id == "faithful") {
        faithful.threshold = Number::from_f64(SEMANTIC_FLOOR).unwrap();
        faithful.floor_origin = "semantic_audit_floor".into();
    }
    validate(&params, true)?;
    let floors = match origin {
        Some(origin) => format!(
            "Judged parameters use corpus proxy floors ({origin}, proxy_floors.json): the 2nd percentile of human passages, kept within 0.30-0.70. Others use 0.70."
        ),
        None => "Every parameter uses the 0.70 default floor.".into(),
    };
    let notes = json!({
        "note": "Every requirement is mandatory. Floors are proxy-calibrated or provisional policy, not validated claims.",
        "floors": floors,
        "development": "Synthetic screening does not approve requirements or thresholds."
    });
    Ok((params, notes.as_object().expect("notes object").clone()))
}

fn apply_proxy_floors(params: &mut [Param], bytes: &[u8]) -> Result<Option<String>, String> {
    let proxy: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if proxy.is_null() || proxy.as_object().is_some_and(Map::is_empty) {
        return Ok(None);
    }
    let origin = format!(
        "proxy_corpus:{:.12}",
        format!("{:x}", Sha256::digest(bytes))
    );
    let whole_rubric_matches = proxy["rubric_hash"] == rubric_hash(params);
    let floors = proxy["parameters"]
        .as_object()
        .ok_or("missing proxy floor parameters")?;
    let mut applied = false;
    for parameter in params {
        let Some(row) = floors.get(&parameter.id) else {
            continue;
        };
        let matches_definition = match row.get("definition_hash") {
            Some(hash) => hash == &param_hash(parameter),
            None => whole_rubric_matches,
        };
        if matches_definition {
            parameter.threshold = row["floor"]
                .as_number()
                .cloned()
                .ok_or_else(|| format!("{}: explicit numeric floor required", parameter.id))?;
            parameter.floor_origin.clone_from(&origin);
            applied = true;
        }
    }
    Ok(applied.then_some(origin))
}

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
    let metrics = frozen["per_parameter"].as_object().filter(|metrics| {
        metrics.len() == params.len()
            && params.iter().all(|p| {
                metrics
                    .get(&p.id)
                    .is_some_and(|m| within_risk(m, &report["policy"]))
            })
    });
    if metrics.is_none() {
        return Err("frozen-test parameter risk bounds do not satisfy policy".into());
    }
    if !within_risk(&frozen["mandatory_conjunction"], &report["policy"]) {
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
    value
        .as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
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
    if context["prompt_version"] != "3.0"
        || [
            "normalizer_version",
            "segmenter_version",
            "semantic_audit_version",
        ]
        .iter()
        .any(|k| context[*k] != "2.0")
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

fn positive_decimal_integer(text: &str) -> bool {
    if text.is_ascii() {
        return text.bytes().all(|digit| digit.is_ascii_digit())
            && text.bytes().any(|digit| digit != b'0');
    }
    static DECIMAL: OnceLock<regex::Regex> = OnceLock::new();
    let decimal = DECIMAL.get_or_init(|| regex::Regex::new(r"^\p{Nd}$").unwrap());
    let is_decimal = |digit: char| decimal.is_match(digit.encode_utf8(&mut [0; 4]));
    let mut positive = false;
    for digit in text.chars() {
        if !is_decimal(digit) {
            return false;
        }
        if !positive {
            // Unicode decimal sets are ordered runs of ten. Adjacent sets
            // (such as the mathematical alphabets) can be joined.
            let preceding = (0..u32::from(digit))
                .rev()
                .take_while(|&code| char::from_u32(code).is_some_and(is_decimal))
                .count();
            positive = !preceding.is_multiple_of(10);
        }
    }
    positive
}

fn within_risk(metrics: &Value, policy: &Value) -> bool {
    [
        ("family_false_accept", "max_false_accept"),
        ("family_false_reject", "max_false_reject"),
    ]
    .into_iter()
    .all(|(metric, limit)| {
        metrics[metric]["upper_bound"]
            .as_f64()
            .zip(policy[limit].as_f64())
            .is_some_and(|(actual, limit)| actual <= limit)
    })
}

fn repr_strings(strings: Vec<&str>) -> String {
    let items: Vec<_> = strings.into_iter().map(quote_diagnostic).collect();
    format!("[{}]", items.join(", "))
}

fn quote_diagnostic(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut repr = quote.to_string();
    for ch in value.chars() {
        match ch {
            '\\' => repr.push_str("\\\\"),
            '\n' => repr.push_str("\\n"),
            '\r' => repr.push_str("\\r"),
            '\t' => repr.push_str("\\t"),
            c if c == quote => {
                repr.push('\\');
                repr.push(c);
            }
            c if c.is_control() && u32::from(c) <= 0xff => {
                repr.push_str(&format!("\\x{:02x}", u32::from(c)))
            }
            c => repr.push(c),
        }
    }
    repr.push(quote);
    repr
}

fn file_error(error: &std::io::Error, path: &Path) -> String {
    let kind = match error.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory",
        std::io::ErrorKind::IsADirectory => "Is a directory",
        std::io::ErrorKind::PermissionDenied => "Permission denied",
        _ => {
            return format!(
                "{error}: {}",
                crate::cli::repr_arg(&crate::arguments::display(path))
            );
        }
    };
    format!(
        "[Errno {}] {kind}: {}",
        error.raw_os_error().unwrap_or_default(),
        crate::cli::repr_arg(&crate::arguments::display(path))
    )
}

fn execute_make(options: &MakeOptions, workspace: &Path) -> Result<(), String> {
    let resources = crate::battery_path()
        .parent()
        .expect("battery resource directory")
        .to_owned();
    let workspace_proxy = workspace.join("proxy_floors.json");
    let local_proxy = if workspace_proxy.is_file() {
        workspace_proxy
    } else {
        resources.join("proxy_floors.json")
    };
    let proxy = if local_proxy.exists() || resources.is_dir() {
        match fs::read(&local_proxy) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(file_error(&error, &local_proxy)),
        }
    } else {
        Some(PROXY_FLOORS.to_vec())
    };
    let (mut params, mut notes) = build(proxy.as_deref())?;
    if let Some(calibration) = &options.calibration {
        let baseline = load_installed()?;
        if rubric_hash(&baseline) != rubric_hash(&params) {
            return Err("installed evaluator rubric differs from the reviewed builder; regenerate and recalibrate".into());
        }
        let text = fs::read_to_string(calibration).map_err(|e| file_error(&e, calibration))?;
        let report: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        params = promote_at(&baseline, &report, calibration)?;
        notes.insert(
            "calibration_report".into(),
            calibration.to_string_lossy().as_ref().into(),
        );
    }
    let default_out = workspace.join("battery_deslop.json");
    dump(
        options.out.as_deref().unwrap_or(&default_out),
        &params,
        notes,
    )?;
    crate::arguments::print_line(format_args!(
        "Wrote {} mandatory parameters; calibration={}; hash={}",
        params.len(),
        params[0].calibration_status,
        manifest_hash(&params)
    ))
}

struct MakeOptions {
    calibration: Option<PathBuf>,
    out: Option<PathBuf>,
}

pub fn make_main(args: &[String], workspace: &Path) -> i32 {
    let values = match crate::cli::parse("make_battery", args) {
        Ok(values) => values,
        Err(status) => return status,
    };
    let options = MakeOptions {
        calibration: values["calibration"]
            .as_str()
            .map(crate::path_string)
            .as_deref()
            .map(crate::arguments::path),
        out: values["out"]
            .as_str()
            .map(crate::path_string)
            .as_deref()
            .map(crate::arguments::path),
    };
    match execute_make(&options, workspace) {
        Ok(()) => 0,
        Err(error) => {
            crate::arguments::print_stderr(format_args!("deslop-make-battery: {error}"));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoring_context(origin: &str, version: &str) -> Value {
        json!({
            "model": DEFAULT_JUDGE,
            "sdk_version": version,
            "prompt_version": "3.0",
            "rubric_hash": rubric_hash(bundled()),
            "normalizer_version": "2.0",
            "segmenter_version": "2.0",
            "profile": "general",
            "audience": "source",
            "allow_hash": canonical_digest(&json!([])),
            "unit_words": "220",
            "semantic_audit_version": "2.0",
            "semantic_floor": SEMANTIC_FLOOR.to_string(),
            "evaluator_adapter": origin,
            "evidence_origin": origin,
        })
    }

    fn seal_report(report: &mut Value) {
        report
            .as_object_mut()
            .unwrap()
            .shift_remove("report_digest");
        report["report_digest"] = canonical_digest(report).into();
    }

    fn synthetic_promotion_report(origin: &str, version: &str) -> Value {
        let params = bundled();
        let metrics = json!({
            "family_false_accept": {"upper_bound": 0.02},
            "family_false_reject": {"upper_bound": 0.06}
        });
        let mut report = json!({
            "schema_version": 1,
            "status": "validated",
            "label_source": "human",
            "base_manifest_hash": manifest_hash(params),
            "rubric_hash": rubric_hash(params),
            "scorer": scoring_context(origin, version),
            "dataset_digest": text_hash("synthetic promotion dataset"),
            "frozen_test_digest": text_hash("synthetic frozen test"),
            "thresholds": params.iter().map(|p| (p.id.clone(), json!(0.83))).collect::<Map<_, _>>(),
            "policy": {"max_false_accept": 0.05, "max_false_reject": 0.10, "confidence": 0.95},
            "evaluations": {"frozen_test": {
                "per_parameter": params.iter().map(|p| (p.id.clone(), metrics.clone())).collect::<Map<_, _>>(),
                "mandatory_conjunction": metrics,
            }},
        });
        if origin == NATIVE_SCORER_ORIGIN {
            report["native_receipt_digest"] = text_hash("synthetic receipt index").into();
            report["native_receipt_count"] = json!(33);
            report["native_dataset_path"] = "dataset.jsonl".into();
        }
        seal_report(&mut report);
        report
    }

    #[test]
    fn production_contexts_accept_legacy_and_native_and_reject_mixed_or_fixture_identities() {
        let legacy = scoring_context(LEGACY_SCORER_ORIGIN, "0.7.2");
        let native = scoring_context(NATIVE_SCORER_ORIGIN, NATIVE_SCORER_VERSION);
        assert_eq!(production_scorer(&legacy), Ok(ProductionScorer::LegacySdk));
        assert_eq!(production_scorer(&native), Ok(ProductionScorer::NativeRust));
        for (field, value) in [
            ("sdk_version", "native-rust/99.0.0"),
            ("sdk_version", "0.7.2"),
            ("evaluator_adapter", LEGACY_SCORER_ORIGIN),
            ("evidence_origin", LEGACY_SCORER_ORIGIN),
            ("evidence_origin", "typesafe_rust_fixture"),
            ("evidence_origin", "injected"),
        ] {
            let mut changed = native.clone();
            changed[field] = value.into();
            assert!(validate_scoring_context(&changed, bundled(), true).is_err());
            assert!(validate_scoring_context(&changed, bundled(), false).is_ok());
        }
        for version in [
            NATIVE_SCORER_VERSION,
            "offline-injected-scorer",
            "test-fixture",
        ] {
            let invalid_legacy = scoring_context(LEGACY_SCORER_ORIGIN, version);
            assert!(production_scorer(&invalid_legacy).is_err());
        }
    }

    #[test]
    fn native_receipt_context_binds_version_model_and_production_endpoint() {
        let native = scoring_context(NATIVE_SCORER_ORIGIN, NATIVE_SCORER_VERSION);
        let receipt = json!({
            "evaluator_adapter": NATIVE_SCORER_ORIGIN,
            "evidence_origin": NATIVE_SCORER_ORIGIN,
            "sdk_version": NATIVE_SCORER_VERSION,
            "requested_model": DEFAULT_JUDGE,
            "evaluator_endpoint": crate::providers::PRODUCTION_JEV_ENDPOINT,
        });
        assert_eq!(
            validate_receipt_scorer(&receipt, &native),
            Ok(ProductionScorer::NativeRust),
        );
        for (field, value) in [
            ("sdk_version", json!("native-rust/99.0.0")),
            ("requested_model", json!("typesafe/jev-latest")),
            ("evidence_origin", json!("typesafe_rust_fixture")),
            (
                "evaluator_endpoint",
                json!("http://127.0.0.1:9000/v1/systemone"),
            ),
            ("evaluator_endpoint", Value::Null),
        ] {
            let mut changed = receipt.clone();
            changed[field] = value;
            assert!(validate_receipt_scorer(&changed, &native).is_err());
        }
        let legacy = scoring_context(LEGACY_SCORER_ORIGIN, "0.7.2");
        let legacy_receipt = json!({
            "evaluator_adapter": LEGACY_SCORER_ORIGIN,
            "evidence_origin": LEGACY_SCORER_ORIGIN,
        });
        assert_eq!(
            validate_receipt_scorer(&legacy_receipt, &legacy),
            Ok(ProductionScorer::LegacySdk),
        );
        let mut mixed_receipt = legacy_receipt;
        mixed_receipt["evaluator_endpoint"] = crate::providers::PRODUCTION_JEV_ENDPOINT.into();
        assert!(validate_receipt_scorer(&mixed_receipt, &legacy).is_err());
    }

    #[test]
    fn promotion_preserves_legacy_context_and_requires_bound_native_evidence() {
        let params = bundled();
        let legacy = synthetic_promotion_report(LEGACY_SCORER_ORIGIN, "0.7.2");
        let promoted = promote(params, &legacy).unwrap();
        for parameter in promoted {
            assert_eq!(parameter.floor(), 0.83);
            assert_eq!(parameter.calibration_status, "validated");
            assert_eq!(json!(parameter.calibration_context), legacy["scorer"]);
        }

        let native = synthetic_promotion_report(NATIVE_SCORER_ORIGIN, NATIVE_SCORER_VERSION);
        let mut mixed_report = native.clone();
        mixed_report["scorer"] = scoring_context(LEGACY_SCORER_ORIGIN, "0.7.2");
        seal_report(&mut mixed_report);
        assert!(
            promote(params, &mixed_report)
                .unwrap_err()
                .contains("requires a native production scorer")
        );
        assert_eq!(
            promote(params, &native).unwrap_err(),
            "native calibration report requires its saved report location",
        );
        for field in [
            "dataset_digest",
            "frozen_test_digest",
            "native_receipt_digest",
        ] {
            let mut changed = native.clone();
            changed[field] = "invalid".into();
            assert_eq!(
                promote(params, &changed).unwrap_err(),
                "calibration report digest mismatch",
            );
            seal_report(&mut changed);
            assert!(
                promote(params, &changed)
                    .unwrap_err()
                    .contains("valid dataset")
            );
        }
        let mut exceeded_risk = native.clone();
        exceeded_risk["evaluations"]["frozen_test"]["mandatory_conjunction"]["family_false_accept"]
            ["upper_bound"] = json!(0.11);
        seal_report(&mut exceeded_risk);
        assert!(
            promote(params, &exceeded_risk)
                .unwrap_err()
                .contains("complete mandatory-conjunction risk")
        );
    }

    #[test]
    fn native_promotion_reopens_the_report_relative_dataset_after_digest_validation() {
        let directory =
            std::env::temp_dir().join(format!("deslop-native-report-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(directory.join("reports")).unwrap();
        let dataset = directory.join("dataset.jsonl");
        let invalid = "{\"type\":\"not_metadata\"}\n";
        fs::write(&dataset, invalid).unwrap();
        let mut report = synthetic_promotion_report(NATIVE_SCORER_ORIGIN, NATIVE_SCORER_VERSION);
        report["native_dataset_path"] = "../dataset.jsonl".into();
        report["dataset_digest"] = text_hash(invalid).into();
        seal_report(&mut report);
        let path = directory.join("reports/promotion.json");
        fs::write(&path, report.to_string()).unwrap();

        let result = promote_at(bundled(), &report, &path);
        fs::remove_dir_all(directory).unwrap();
        assert_eq!(result.unwrap_err(), "first JSONL record must be metadata");
    }

    #[test]
    fn installed_policy_is_validated_and_kept_separate_from_the_builder() {
        let directory =
            std::env::temp_dir().join(format!("deslop-battery-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("battery_deslop.json");
        assert!(matches!(load_default_at(&path).unwrap(), Cow::Borrowed(_)));

        let mut local = bundled().to_vec();
        local[0].label = "synthetic installed parameter label".into();
        local[0].threshold = Number::from_f64(0.79).unwrap();
        dump(&path, &local, Map::new()).unwrap();
        let installed = load_default_at(&path).unwrap();
        assert!(matches!(installed, Cow::Owned(_)));
        assert_eq!(installed[0].label, local[0].label);
        assert_eq!(installed[0].floor(), 0.79);
        let (rebuilt, _) = build(Some(PROXY_FLOORS)).unwrap();
        assert_eq!(manifest_hash(&rebuilt), manifest_hash(bundled()));

        fs::write(&path, "{}").unwrap();
        assert_eq!(
            load_default_at(&path).unwrap_err(),
            "manifest requires exactly meta and parameters"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn unit_word_context_requires_a_positive_decimal_integer() {
        for value in ["15", "0015", "٢٣", "०२", "𝟶𝟏", "0٢"] {
            assert!(positive_decimal_integer(value), "{value}");
        }
        for value in ["", "0", "٠", "००", "𝟎𝟶", "½", "²", " 1"] {
            assert!(!positive_decimal_integer(value), "{value}");
        }
    }

    #[test]
    fn bundled_proxy_floors_rebuild_the_manifest_byte_for_byte() {
        let (parameters, mut notes) = build(Some(PROXY_FLOORS)).unwrap();
        notes.extend(manifest_metadata(&parameters).as_object().unwrap().clone());
        let manifest = json!({"meta": notes, "parameters": parameters});
        assert_eq!(
            format!("{}\n", crate::json::dumps(&manifest, Some(2), false)),
            MANIFEST
        );
    }

    #[test]
    fn measured_floors_follow_only_their_matching_definition() {
        let parameters = installed();
        let stock = parameters.iter().find(|p| p.id == "stock").unwrap();
        let proxy = json!({
            "rubric_hash": rubric_hash(parameters),
            "parameters": {
                "stock": {"floor": 0.42, "definition_hash": param_hash(stock)},
                "voice": {"floor": 0.42, "definition_hash": "stale"},
                "faithful": {"floor": 0.42}
            },
        });
        let (rebuilt, _) = build(Some(proxy.to_string().as_bytes())).unwrap();
        assert_eq!(rebuilt.len(), 31);
        let floor = |id| rebuilt.iter().find(|p| p.id == id).unwrap().floor();
        assert_eq!(floor("stock"), 0.42);
        assert_eq!(floor("voice"), DEFAULT_FLOOR);
        assert_eq!(floor("faithful"), SEMANTIC_FLOOR);
    }

    #[test]
    fn loading_rejects_changed_manifests_and_duplicate_json_keys() {
        let mut data: Value = serde_json::from_str(MANIFEST).unwrap();
        data["parameters"][0]["threshold"] = json!(0.99);
        assert!(
            load_text(&data.to_string())
                .unwrap_err()
                .contains("manifest hash mismatch")
        );
        let duplicate = MANIFEST.replacen(r#""meta": {"#, r#""meta": {}, "meta": {"#, 1);
        assert!(
            load_text(&duplicate)
                .unwrap_err()
                .contains("duplicate JSON key: meta")
        );
    }
}
