use super::*;
use crate::providers::{PRODUCTION_JEV_ENDPOINT, noul};
use crate::{
    battery::{DEFAULT_JUDGE, NATIVE_SCORER_VERSION},
    json::dumps,
};
use serde_json::Map;

use crate::test_support::Scratch;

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
    readings: &[(&str, f64, f64)],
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
        let reading = readings.iter().find(|(id, _, _)| *id == pid);
        let raw = if question["type"] == "score" {
            let levels = question["criteria"].as_array().unwrap();
            let final_index = levels.len() - 1;
            let (mass, confidence) =
                reading.map_or((1.0, 0.99), |&(_, score, confidence)| (score, confidence));
            scores.insert(pid.clone(), mass);
            let probabilities = (0..levels.len()).map(|i| {
                let probability = match i {
                    0 => 1.0 - mass,
                    i if i == final_index => mass,
                    _ => 0.0,
                };
                (i.to_string(), json!(probability))
            });
            json!({
                "type": "score", "score": final_index as f64 * mass, "confidence": confidence,
                "legend": levels.iter().enumerate().map(|(i, value)| (i.to_string(), value.clone())).collect::<Map<_, _>>(),
                "probabilities": probabilities.collect::<Map<_, _>>(),
            })
        } else {
            let defect = reading.map_or(0.01, |&(_, score, _)| 1.0 - score);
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
    let local = style(root, &mut ordinal, texts, params, 1, "search", &[]);
    let semantic = semantic(root, &mut ordinal, source, candidate);
    let mut final_style = style(
        root,
        &mut ordinal,
        texts,
        params,
        2,
        "final_verification",
        if fail {
            &[("voice", 0.125, 0.99), ("plain", 1.0, 0.1)]
        } else {
            &[]
        },
    );
    let mut readings = json!({});
    if fail {
        let again = style(
            root,
            &mut ordinal,
            texts,
            params,
            3,
            "final_recheck",
            &[
                ("voice", 0.25, 0.99),
                ("plain", 0.0, 0.99),
                ("pep", 0.0625, 0.99),
            ],
        );
        let last = style(
            root,
            &mut ordinal,
            texts,
            params,
            4,
            "final_recheck",
            &[
                ("voice", 0.0625, 0.99),
                ("plain", 0.875, 0.99),
                ("pep", 0.0625, 0.99),
            ],
        );
        readings["voice"] = json!([final_style["voice"], again["voice"]]);
        readings["plain"] = json!([final_style["plain"], again["plain"], last["plain"]]);
        final_style.insert("plain".into(), last["plain"]);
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
    let start_event = json!({
        "kind": "run_start", "schema_version": crate::json::RUN_EVENT_SCHEMA_VERSION,
    });
    crate::calibration::write_jsonl(
        &root.join("events.jsonl"),
        [&start_event, &audit_event, &event].into_iter(),
    )
    .unwrap();
    fs::write(root.join("input.txt"), source).unwrap();
    fs::write(root.join("best.txt"), candidate).unwrap();
    saved
}

#[test]
fn native_receipts_round_trip_prepare_freeze_and_report_replay() {
    let scratch = Scratch::new("native-evidence");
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
    let scratch = Scratch::new("native-evidence");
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
fn semantic_replay_requires_exactly_the_replies_the_initial_audit_calls_for() {
    let replay = |first: &[f64], second: &[f64]| {
        replay_audit(BTreeMap::from([
            ("preserved_0".into(), first.to_vec()),
            ("document_scope".into(), second.to_vec()),
        ]))
    };
    for (first, second, reason) in [
        (&[0.50][..], &[0.99][..], "missing a mandatory repeat"),
        (&[0.53, 0.70], &[0.99, 0.10], "missing a mandatory repeat"),
        (&[0.55, 0.20], &[0.99, 0.10], "unused replies"),
        (&[0.53, 0.52, 0.99], &[0.99, 0.10, 0.10], "unused replies"),
        (&[0.53, 0.52], &[0.99, 0.10], "failed the mandatory checks"),
        (&[0.53], &[0.49], "failed its mandatory floor"),
        (&[0.53, 0.56], &[0.99], "lacks complete ordered replies"),
    ] {
        let error = replay(first, second).unwrap_err();
        assert!(error.contains(reason), "{first:?}, {second:?}: {error}");
    }

    // Only the split question gets a third reading. The other failure
    // settles on the lower of its first two readings and still fails.
    let error = replay(&[0.53, 0.70, 0.80], &[0.52, 0.51, 0.99]).unwrap_err();
    assert!(error.contains("document_scope: uncertain; review required (0.510)"));
    assert!(!error.contains("preserved_0"));
}

#[test]
fn native_receipt_rejects_changed_candidate_scores_endpoint_and_disconnected_responses() {
    let scratch = Scratch::new("native-evidence");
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

#[test]
fn final_style_rechecks_bind_each_reading_to_the_matching_typed_round() {
    let scratch = Scratch::new("native-evidence");
    let root = &scratch.0;
    let source = "The pressure valve on the cooling tank opened.";
    let saved = fixture(root, source, true);
    let params = battery::installed();
    let verify = |saved: &Value| verify_saved(root, saved, source, source, params);
    verify(&saved).unwrap();

    let receipt = &saved["metadata"]["native_final_score_receipt"];
    assert_eq!(receipt["local_scores"]["voice"], 0.99);
    assert_eq!(receipt["final_scores"]["voice"], 0.125);
    assert_eq!(receipt["final_scores"]["plain"], 0.875);
    assert_eq!(receipt["final_scores"]["pep"], 0.99);
    let field = "final_recheck_readings";
    let mut altered = saved.clone();
    for (readings, reason) in [
        (json!({"voice": [0.125, 0.25]}), "requiring a repeat"),
        (
            json!({"voice": [0.125, 0.25], "plain": [1.0, 0.0, 0.75]}),
            "differs from the typed response",
        ),
        (
            json!({"voice": [0.125, 0.25, 0.0625], "plain": [1.0, 0.0, 0.875]}),
            "unused responses",
        ),
    ] {
        altered["metadata"]["native_final_score_receipt"][field] = readings;
        let error = verify(&altered).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }

    let requests = root.join("requests");
    let request_paths = request_files(&requests, "-request.json").unwrap();
    let mut extra_ordinal = request_paths.len();
    let (&last_round_start, _) = request_paths
        .iter()
        .find(|(_, path)| read_receipt(path).unwrap()["score_binding"]["sequence"] == 4)
        .unwrap();
    style(
        root,
        &mut extra_ordinal,
        (source, source),
        params,
        5,
        "final_recheck",
        &[],
    );
    assert!(
        verify(&saved)
            .unwrap_err()
            .contains("extra recheck receipt")
    );

    for ordinal in last_round_start..=extra_ordinal {
        for suffix in ["request", "response"] {
            fs::remove_file(requests.join(format!("{ordinal:05}-{suffix}.json"))).unwrap();
        }
    }
    assert!(
        verify(&saved)
            .unwrap_err()
            .contains("rechecks are incomplete")
    );
}

#[test]
fn unit_style_rechecks_use_all_failures_and_the_latest_search_confidence() {
    let params = battery::installed();
    let source = "The cooling tank contained water.";
    let edited = "The cooling tank held water.";
    let metadata = json!({
        "requested_model": DEFAULT_JUDGE, "served_models": [DEFAULT_JUDGE],
        "evaluator_endpoint": PRODUCTION_JEV_ENDPOINT, "evidence_origin": NATIVE_SCORER_ORIGIN,
        "evaluator_adapter": NATIVE_SCORER_ORIGIN, "sdk_version": NATIVE_SCORER_VERSION,
    });
    type Round<'a> = (&'a str, &'a [(&'a str, f64, f64)]);
    let replay = |candidate: &str, rounds: &[Round<'_>]| {
        let scratch = Scratch::new("native-evidence");
        let root = &scratch.0;
        let mut ordinal = 0;
        for (index, &(stage, readings)) in rounds.iter().enumerate() {
            style(
                root,
                &mut ordinal,
                (source, candidate),
                params,
                index as u64 + 1,
                stage,
                readings,
            );
        }
        let pairs = load_pairs(root, &metadata).unwrap();
        let sets = score_sets(&pairs).unwrap();
        replay_unit_style(
            &sets.values().collect::<Vec<_>>(),
            source,
            candidate,
            "general",
            &[],
            params,
        )
    };

    let near_failure: Round<'_> = ("search", &[("voice", 0.28125, 0.99)]);
    let clear_failure: Round<'_> = ("search", &[("voice", 0.28125, 0.99), ("pep", 0.125, 0.99)]);
    let recheck: Round<'_> = ("search_recheck", &[("voice", 0.3125, 0.99)]);
    let tiebreak: Round<'_> = (
        "search_recheck",
        &[("voice", 0.3125, 0.99), ("plain", 1.0, 0.1)],
    );
    let confirm: Round<'_> = (
        "repeatability",
        &[("voice", 0.34375, 0.99), ("plain", 0.875, 0.99)],
    );

    let settled = replay(edited, &[near_failure, recheck, tiebreak, confirm]).unwrap();
    assert_eq!(settled["voice"], 0.3125);
    assert_eq!(settled["plain"], 0.875);
    assert!(
        replay(edited, &[near_failure, recheck, tiebreak])
            .unwrap_err()
            .contains("incomplete")
    );

    assert_eq!(replay(edited, &[clear_failure]).unwrap()["voice"], 0.28125);
    assert!(
        replay(edited, &[clear_failure, recheck])
            .unwrap_err()
            .contains("unexpected")
    );
    assert_eq!(replay(source, &[near_failure]).unwrap()["voice"], 0.28125);
    assert!(
        replay(source, &[near_failure, recheck])
            .unwrap_err()
            .contains("unexpected")
    );

    let near_pass: Round<'_> = ("search", &[("voice", 0.3125, 0.99)]);
    assert!(
        replay(source, &[near_pass])
            .unwrap_err()
            .contains("incomplete")
    );
    let settled = replay(source, &[near_pass, confirm]).unwrap();
    assert_eq!(settled["voice"], 0.3125);
    assert_eq!(settled["plain"], 1.0);
}

#[tokio::test]
async fn style_replay_matches_live_polarity_and_confidence() {
    use crate::providers::{JevClient, JevScorer, ScoreRequest, tests::typed_answers_fixture};

    let mut params: Vec<_> = battery::installed()
        .iter()
        .filter(|param| matches!(param.id.as_str(), "plain" | "stock" | "voice"))
        .cloned()
        .collect();
    let plain = params.iter_mut().find(|param| param.id == "plain").unwrap();
    plain.kind = "jev".into();
    let levels = std::mem::take(&mut plain.levels);
    let acceptable_levels = std::mem::take(&mut plain.acceptable_levels);
    plain.score_q.clear();
    let voice = params.iter_mut().find(|param| param.id == "voice").unwrap();
    voice.kind = "score".into();
    voice.score_q.clone_from(&voice.q);
    voice.levels = levels;
    voice.acceptable_levels = acceptable_levels;

    let source = "We examine the data.";
    let candidate = "We delve into the data.";
    let (url, finish) = typed_answers_fixture(2, |index, id, question| match id {
        "plain" => json!({"type":"noul", "noul":0.875, "confidence":0.125}),
        "stock" => json!({"type":"noul", "noul":0.0625}),
        id if id.starts_with("stock__occurrence_") => {
            json!({"type":"noul", "noul":0.125, "confidence":0.125})
        }
        "voice" => {
            let levels = question["criteria"].as_array().unwrap();
            let score = levels.len() - 1;
            let mass = if index == 0 { 1.0 } else { 0.875 };
            let legend = levels
                .iter()
                .enumerate()
                .map(|(i, value)| (i.to_string(), value.clone()));
            let probabilities = (0..levels.len()).map(|i| {
                let probability = match i {
                    0 => 1.0 - mass,
                    i if i == score => mass,
                    _ => 0.0,
                };
                (i.to_string(), json!(probability))
            });
            json!({
                "type":"score", "score": score as f64 * mass,
                "confidence": 0.125, "legend": legend.collect::<Map<_, _>>(),
                "probabilities": probabilities.collect::<Map<_, _>>(),
            })
        }
        _ => panic!("unexpected style question {id}"),
    });

    let scratch = Scratch::new("style-replay");
    let client = JevClient::at("synthetic", DEFAULT_JUDGE, Some(scratch.0.clone()), &url).unwrap();
    let scorer = JevScorer::from_client(client, "defect").unwrap();
    let request = ScoreRequest {
        text: candidate,
        original: source,
        ..Default::default()
    };
    let (live, _) = scorer
        .score_detailed_with_battery(request, &params)
        .await
        .unwrap();
    let repeat = ScoreRequest {
        stage: "repeatability",
        ..request
    };
    let (repeated, _) = scorer
        .score_detailed_with_battery(repeat, &params)
        .await
        .unwrap();
    finish();

    let pairs: Vec<_> = (1..=2)
        .map(|ordinal| Pair {
            ordinal,
            request: read_receipt(&scratch.0.join(format!("{ordinal:05}-request.json"))).unwrap(),
            response: read_receipt(&scratch.0.join(format!("{ordinal:05}-response.json"))).unwrap(),
        })
        .collect();
    let sets = score_sets(&pairs).unwrap();
    let round = style_scores(&sets[&1], &params, source, candidate, "general", &[]).unwrap();
    assert_eq!(live["plain"]["score"], 0.875);
    assert!(live["plain"]["confidence"].is_null());
    assert_eq!(live["plain"]["raw"]["confidence"], 0.125);
    assert_eq!(live["stock"]["score"], 0.875);
    assert_eq!(live["stock"]["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(live["stock"]["evidence"][0]["raw"]["confidence"], 0.125);
    assert!(live["stock"]["confidence"].is_null());
    assert_eq!(live["voice"]["confidence"], 0.125);
    for (id, score) in &round.scores {
        assert_eq!(live[id]["score"], *score, "{id}");
    }
    let rechecks = StyleRechecks::plan(
        StyleStage::Repeatability,
        &style_recheck_inputs(&round, &params),
    );
    assert_eq!(rechecks.ids().collect::<Vec<_>>(), ["voice"]);
    let scores = replay_unit_style(
        &sets.values().collect::<Vec<_>>(),
        source,
        candidate,
        "general",
        &[],
        &params,
    )
    .unwrap();
    assert_eq!(
        scores["voice"],
        repeated["voice"]["score"].as_f64().unwrap()
    );
    assert_eq!(scores["plain"], round.scores["plain"]);
    assert_eq!(scores["stock"], round.scores["stock"]);
}
