use super::*;
use crate::providers::PRODUCTION_JEV_ENDPOINT;
use crate::{
    battery::{DEFAULT_JUDGE, NATIVE_SCORER_VERSION},
    json::dumps,
};
use serde_json::Map;

struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("deslop-native-evidence-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, dumps(value, Some(2), false)).unwrap();
}

fn context(params: &[Param]) -> Value {
    json!({
        "model": DEFAULT_JUDGE, "sdk_version": NATIVE_SCORER_VERSION,
        "prompt_version": "3.0", "rubric_hash": battery::rubric_hash(params),
        "normalizer_version": "2.0", "segmenter_version": "2.0", "profile": "general",
        "audience": "source", "allow_hash": canonical_digest(&json!([])), "unit_words": "220",
        "semantic_audit_version": "2.0", "semantic_floor": "0.55",
        "evidence_origin": NATIVE_SCORER_ORIGIN, "evaluator_adapter": NATIVE_SCORER_ORIGIN,
    })
}

fn wire(
    root: &Path,
    ordinal: &mut usize,
    state: Value,
    questions: Map<String, Value>,
    answers: Map<String, Value>,
    binding: Option<Value>,
) {
    *ordinal += 1;
    let mut request = json!({
        "model": DEFAULT_JUDGE, "schema_version": SCHEMA_VERSION, "state": state,
        "questions": questions, "evaluator_adapter": NATIVE_SCORER_ORIGIN,
        "evidence_origin": NATIVE_SCORER_ORIGIN, "sdk_version": NATIVE_SCORER_VERSION,
        "evaluator_endpoint": PRODUCTION_JEV_ENDPOINT,
    });
    if let Some(binding) = binding {
        request["score_binding"] = binding;
    }
    save(
        &root.join(format!("requests/{:05}-request.json", *ordinal)),
        &request,
    );
    save(
        &root.join(format!("requests/{:05}-response.json", *ordinal)),
        &json!({
            "model": DEFAULT_JUDGE, "answers": answers, "usage": {"cost": 0.0},
        }),
    );
}

fn style(
    root: &Path,
    ordinal: &mut usize,
    texts: (&str, &str),
    params: &[Param],
    sequence: u64,
    stage: &str,
    fail: bool,
) -> BTreeMap<String, f64> {
    let (source, candidate) = texts;
    let binding = json!({"sequence": sequence, "stage": stage, "source_hash": text_hash(source), "candidate_hash": text_hash(candidate)});
    let mut scores = BTreeMap::new();
    for (pid, question) in production_questions(params, stage) {
        if pid == "heading_style" {
            scores.insert(pid, 1.0);
            continue;
        }
        let views = [
            (
                crate::spec::analysis_view(candidate, "general", false),
                crate::spec::analysis_view(source, "general", false),
            ),
            (
                crate::spec::format_view(candidate),
                crate::spec::format_view(source),
            ),
        ];
        let scope = if stage.starts_with("final_") {
            json!({"scope": "document", "audience": "source"})
        } else {
            json!({"unit_index": 0, "unit_count": 1, "audience": "source"})
        };
        let raw = if question["type"] == "score" {
            let levels = question["criteria"].as_array().unwrap();
            let final_index = levels.len() - 1;
            scores.insert(pid.clone(), 1.0);
            json!({
                "type": "score", "score": final_index, "confidence": 0.99,
                "legend": levels.iter().enumerate().map(|(i, value)| (i.to_string(), value.clone())).collect::<Map<_, _>>(),
                "probabilities": (0..levels.len()).map(|i| (i.to_string(), json!(f64::from(u8::from(i == final_index))))).collect::<Map<_, _>>(),
            })
        } else {
            let defect = if fail && pid == "voice" { 0.9 } else { 0.01 };
            scores.insert(pid.clone(), 1.0 - defect);
            json!({"type":"noul","noul":defect})
        };
        let state = views.iter().flat_map(|view| [false, true].into_iter().map(move |relative| (view,relative)))
            .find_map(|(view,relative)| {
                let mut state = json!({"text": view.0, "profile": "general", "context": scope, "allowed_terms": [], "candidate_findings": []});
                if relative { state["original"] = json!(view.1); }
                receipt_score_state_matches(&pid, &state, source, candidate, "general").then_some(state)
            }).unwrap();
        wire(
            root,
            ordinal,
            state,
            Map::from_iter([(pid.clone(), question)]),
            Map::from_iter([(pid, raw)]),
            Some(binding.clone()),
        );
    }
    scores.insert(
        "faithful".into(),
        if source == candidate { 1.0 } else { 0.97 },
    );
    scores
}

fn semantic(root: &Path, ordinal: &mut usize, source: &str, candidate: &str) -> Map<String, Value> {
    let mut probabilities = Map::new();
    for (state, questions) in preservation::audit_requests(source, candidate, "full").unwrap() {
        let questions = questions
            .into_iter()
            .map(|(id, value)| {
                (
                    id,
                    noul(value["instructions"].clone(), value["criteria"].clone()),
                )
            })
            .collect::<Map<_, _>>();
        let answers = questions
            .keys()
            .map(|id| {
                let value = if id.starts_with("content_free_") {
                    0.01
                } else if id.starts_with("deletable_") {
                    0.03
                } else {
                    0.97
                };
                probabilities.insert(id.clone(), json!(value));
                (id.clone(), json!({"type": "noul", "noul": value}))
            })
            .collect();
        wire(root, ordinal, state, questions, answers, None);
    }
    probabilities
}

/// This is generated solely inside the validator test. No fixture transport is
/// relabelled, and no files from these tests enter production annotation sets.
fn fixture(root: &Path, source: &str, fail: bool) -> Value {
    fs::create_dir_all(root.join("requests")).unwrap();
    let edited = source.replace("contained", "held");
    let candidate = edited.as_str();
    let texts = (source, candidate);
    let params = battery::installed();
    let ctx = context(params);
    let floors: BTreeMap<_, _> = params.iter().map(|p| (p.id.clone(), p.floor())).collect();
    let policy = canonical_digest(&json!({
        "schema_version": SCHEMA_VERSION, "parameters": params, "profile": "general",
        "audience": "source", "allow": [], "model": DEFAULT_JUDGE,
        "semantic_floor": preservation::AUTO_ACCEPT, "floors": floors, "scoring_context": ctx,
    }));
    let mut ordinal = 0;
    if source != candidate {
        semantic(root, &mut ordinal, source, candidate);
    }
    let local = style(root, &mut ordinal, texts, params, 1, "search", false);
    let semantic = semantic(root, &mut ordinal, source, candidate);
    let final_style = style(
        root,
        &mut ordinal,
        texts,
        params,
        2,
        "final_verification",
        fail,
    );
    let mut readings = json!({});
    if fail {
        let again = style(root, &mut ordinal, texts, params, 3, "final_recheck", true);
        readings["voice"] = json!([final_style["voice"], again["voice"]]);
    }
    let combined: BTreeMap<_, _> = floors
        .keys()
        .map(|id| (id.clone(), local[id].min(final_style[id])))
        .collect();
    let source_hash = text_hash(source);
    let candidate_hash = text_hash(candidate);
    let evaluation = evaluate(
        &json!(combined),
        &json!(floors),
        Evaluate {
            candidate,
            policy: &policy,
            exact: true,
            semantic: true,
            repeated: true,
            final_verified: true,
            bound_hash: Some(&candidate_hash),
            ..Evaluate::default()
        },
    );
    assert_eq!(evaluation["status"], if fail { "FAIL" } else { "PASS" });
    let saved = json!({
        "metadata": {
            "schema_version": SCHEMA_VERSION, "scoring_context": ctx, "source_hash": source_hash,
            "profile": "general", "policy_hash": policy, "parameters": params, "requested_model": DEFAULT_JUDGE,
            "served_models": [DEFAULT_JUDGE], "sdk_version": NATIVE_SCORER_VERSION,
            "evaluator_endpoint": PRODUCTION_JEV_ENDPOINT, "evaluator_adapter": NATIVE_SCORER_ORIGIN,
            "evidence_origin": NATIVE_SCORER_ORIGIN,
            "native_final_score_receipt": {
                "evidence_origin": NATIVE_SCORER_ORIGIN,
                "source_hash": source_hash, "candidate_hash": candidate_hash, "policy_hash": policy,
                "audit_scope": "full", "allow": [], "local_scores": local, "final_scores": final_style,
                "final_recheck_readings": readings, "semantic_probabilities": semantic,
            }
        }, "returned_text": evaluation, "final_verification": evaluation,
    });
    let (index, _) = units::split_units(source, 220)
        .unwrap()
        .into_iter()
        .enumerate()
        .find(|(_, unit)| !unit.frozen)
        .unwrap();
    save(&root.join("evaluation.json"), &saved);
    save(
        &root.join("history.json"),
        &json!({"units": [{
        "key": format!("u{index}"), "source": source, "text": candidate, "scores": local, "confirmed": true,
    }], "final_scores": combined}),
    );
    let mut event = evaluation;
    event["kind"] = json!("final_validation");
    let audit_event = json!({
        "kind": "semantic_audit", "stage": "final_verification", "scope": "full",
        "source_hash": source_hash, "candidate_hash": candidate_hash, "policy_hash": policy,
        "accepted": true, "probabilities": semantic,
    });
    crate::calibration::write_jsonl(
        &root.join("events.jsonl"),
        [&audit_event, &event].into_iter(),
    )
    .unwrap();
    fs::write(root.join("input.txt"), source).unwrap();
    fs::write(root.join("best.txt"), candidate).unwrap();
    saved
}

#[test]
fn native_receipts_round_trip_prepare_freeze_and_report_replay() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let cases = root.join("cases.jsonl");
    let params = battery::installed();
    let rows: Vec<_> = ["development", "calibration", "frozen_test"].into_iter().enumerate().map(|(i,split)| {
        let dir = root.join(split);
        fixture(&dir, &format!("The fixture tank number {i} contained plain water. The tank remained sealed."), i != 0);
        json!({"id": split, "family_id": split, "genre": "technical", "split": split, "run_dir": split})
    }).collect();
    crate::calibration::write_jsonl(&cases, rows.iter()).unwrap();
    let parsed = root.join("pending/annotations.jsonl");
    crate::calibration::evidence::prepare(
        &json!({"cases": cases, "name": "controlled native evidence", "out": parsed}),
    )
    .unwrap();
    let mut prepared = crate::calibration::jsonl(&read_text(&parsed).unwrap()).unwrap();
    prepared[0]["annotation_protocol"] = json!("software-only fixture");
    prepared[0]["frozen_at"] = json!("2026-01-01T00:00:00+00:00");
    for (i, row) in prepared[1..].iter_mut().enumerate() {
        row["annotators"] = json!(["fixture reviewer one", "fixture reviewer two"]);
        row["adjudicated"] = json!(true);
        row["document_acceptable"] = json!(i == 0);
        for p in params {
            row["labels"][&p.id] = json!(i == 0 || p.id != "voice");
        }
        assert!(row["score_provenance"]["native_score_receipt"].is_object());
        assert!(Path::new(row["evidence_directory"].as_str().unwrap()).is_relative());
    }
    crate::calibration::write_jsonl(&parsed, prepared.iter()).unwrap();
    let frozen = root.join("different/frozen.jsonl");
    crate::calibration::evidence::freeze(&json!({"annotations": parsed, "out": frozen})).unwrap();
    let report_path = root.join("reports/native.json");
    let policy = json!({"max_false_accept": 0.10, "max_false_reject": 0.10, "confidence": 0.95});
    let (report, rows) =
        crate::calibration::build_report(&frozen, &report_path, params, &policy, false).unwrap();
    assert_eq!(report["status"], "insufficient_data");
    assert_eq!(report["native_receipt_count"], 3);
    assert_eq!(report["native_dataset_path"], "../different/frozen.jsonl");
    assert!(rows.iter().any(|row| row["document_acceptable"] == false));
    save(&report_path, &report);
    crate::calibration::verify_native_promotion(&report, params, &report_path).unwrap();

    let mut prior_rounding = report.clone();
    let metrics = &mut prior_rounding["evaluations"]["frozen_test"]["mandatory_conjunction"]["family_false_accept"];
    metrics["interval"][1] = json!(metrics["interval"][1].as_f64().unwrap().next_down());
    assert!(
        crate::calibration::verify_native_promotion(&prior_rounding, params, &report_path).is_err()
    );
    prior_rounding
        .as_object_mut()
        .unwrap()
        .shift_remove("report_digest");
    prior_rounding["report_digest"] = json!(canonical_digest(&prior_rounding));
    crate::calibration::verify_native_promotion(&prior_rounding, params, &report_path).unwrap();

    prior_rounding["evaluations"]["frozen_test"]["mandatory_conjunction"]["family_false_accept"]
        ["upper_bound"] = json!(0.4);
    prior_rounding
        .as_object_mut()
        .unwrap()
        .shift_remove("report_digest");
    prior_rounding["report_digest"] = json!(canonical_digest(&prior_rounding));
    assert!(
        crate::calibration::verify_native_promotion(&prior_rounding, params, &report_path).is_err()
    );

    let mut tampered = report;
    tampered["native_receipt_digest"] = json!("a".repeat(64));
    tampered
        .as_object_mut()
        .unwrap()
        .shift_remove("report_digest");
    tampered["report_digest"] = json!(canonical_digest(&tampered));
    assert!(
        crate::calibration::verify_native_promotion(&tampered, params, &report_path)
            .unwrap_err()
            .contains("differs")
    );
}

#[test]
fn native_receipt_checks_low_waiver_answers_without_applying_the_mandatory_floor() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let source = "The tank held 17 liters. The tank remained sealed.";
    let saved = fixture(root, source, false);
    let params = battery::installed();
    let probabilities = &saved["metadata"]["native_final_score_receipt"]["semantic_probabilities"];
    assert_eq!(probabilities["content_free_1"], 0.01);
    assert_eq!(probabilities["deletable_1"], 0.03);
    verify_saved(root, &saved, source, source, params).unwrap();

    let (path, mut response) = request_files(&root.join("requests"), "-response.json")
        .unwrap()
        .into_values()
        .find_map(|path| {
            let receipt = read_receipt(&path).unwrap();
            receipt["answers"].get("content_free_1")?;
            Some((path, receipt))
        })
        .expect("fixture waiver response");
    response["answers"]["content_free_1"]["noul"] = json!(0.12);
    save(&path, &response);
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("probabilities disagree with the typed replies")
    );
    response["answers"]
        .as_object_mut()
        .unwrap()
        .shift_remove("content_free_1");
    save(&path, &response);
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("answer IDs")
    );
}

#[test]
fn native_semantic_replay_requires_both_waivers_and_rechecks_only_mandatory_answers() {
    let inputs = |preserved, content_free, deletable| {
        BTreeMap::from([
            ("preserved_1".into(), preserved),
            ("content_free_1".into(), content_free),
            ("deletable_1".into(), deletable),
            ("document_scope".into(), vec![0.99, 0.1, 0.1]),
        ])
    };
    let audit = replay_audit(inputs(
        vec![0.53, 0.63, 0.75],
        vec![0.01, 0.99, 0.9],
        vec![0.03, 0.99, 0.9],
    ))
    .unwrap();
    assert_eq!(audit.probabilities["content_free_1"], 0.01);
    assert_eq!(audit.probabilities["deletable_1"], 0.03);
    assert_eq!(audit.probabilities["document_scope"], 0.99);
    assert_eq!(minimum_preservation(&audit).unwrap(), 0.63);

    let waived = |deletable| {
        BTreeMap::from([
            ("preserved_1".into(), vec![0.2]),
            ("content_free_1".into(), vec![0.9]),
            ("deletable_1".into(), vec![deletable]),
            ("document_scope".into(), vec![0.99]),
        ])
    };
    assert_eq!(
        minimum_preservation(&replay_audit(waived(0.8)).unwrap()).unwrap(),
        0.99
    );
    assert!(
        replay_audit(waived(0.03))
            .unwrap_err()
            .contains("mandatory floor")
    );
}

#[test]
fn native_receipt_rejects_changed_candidate_scores_endpoint_and_disconnected_responses() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let source = "The pressure valve on the cooling tank opened.";
    let saved = fixture(root, source, false);
    let params = battery::installed();
    verify_saved(root, &saved, source, source, params).unwrap();

    let mut candidate = saved.clone();
    candidate["returned_text"]["candidate_hash"] = json!("0".repeat(64));
    assert!(
        verify_saved(root, &candidate, source, source, params)
            .unwrap_err()
            .contains("not bound")
    );

    let mut scores = saved.clone();
    for section in ["returned_text", "final_verification"] {
        scores[section]["parameters"]["voice"]["score"] = json!(1.0);
    }
    assert!(
        verify_saved(root, &scores, source, source, params)
            .unwrap_err()
            .contains("scores or certification")
    );

    let request = root.join("requests/00001-request.json");
    let original_request = read_receipt(&request).unwrap();
    let mut endpoint = original_request.clone();
    endpoint["evaluator_endpoint"] = json!("http://127.0.0.1/v1/systemone");
    save(&request, &endpoint);
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("production evaluator")
    );
    save(&request, &original_request);

    let response = root.join("requests/00001-response.json");
    let mut disconnected = read_receipt(&response).unwrap();
    let original_response = disconnected.clone();
    disconnected["answers"].as_object_mut().unwrap().clear();
    save(&response, &disconnected);
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("answer IDs")
    );

    let original_json = dumps(&original_response, None, false);
    fs::write(
        &response,
        format!(r#"{{"model":"typesafe/jev-dev",{}"#, &original_json[1..]),
    )
    .unwrap();
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("duplicate JSON key")
    );

    let mut backend = original_response;
    backend["model"] = json!("typesafe/jev-dev");
    save(&response, &backend);
    assert!(
        verify_saved(root, &saved, source, source, params)
            .unwrap_err()
            .contains("served model")
    );
}
