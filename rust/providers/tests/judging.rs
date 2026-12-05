use super::*;

#[test]
fn judge_matches_sdk_body_and_retries_transient_only() {
    let (url, worker) = fixture(2, |index, _| {
        if index == 0 {
            Response {
                status: "429 Too Many Requests",
                content_type: "application/json",
                headers: "retry-after-ms: 0\r\n",
                body: r#"{"error":{"message":"rate limit"}}"#.into(),
            }
        } else {
            json_response(json!({
                "answers": {"q": {"type": "noul", "noul": 0.95}},
                "model": DEFAULT_JUDGE,
                "usage": {"cost":"0.00001"},
            }))
        }
    });
    let scratch = crate::test_support::Scratch::new("jev");
    let dir = scratch.0.join("requests");
    let client = fixture_judge(&url, Some(dir.clone()));
    let questions = Map::from_iter([(
        "q".into(),
        noul(
            json!({"question":"Valid?"}),
            json!({"true":"yes","false":"no"}),
        ),
    )]);
    let response = client.ask(&json!({"example":"é"}), &questions).unwrap();
    assert_eq!(response.cost().unwrap(), 0.00001);
    assert_eq!(response.id, "1");
    let stored = std::fs::read_to_string(dir.join("00001-request.json")).unwrap();
    let receipt: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        receipt,
        json!({
            "model": DEFAULT_JUDGE,
            "schema_version": "deslop-evaluation-v2",
            "payload_version": 2,
            "state": {"example": "é"},
            "questions": questions,
            "evaluator_adapter": NATIVE_EVALUATOR_ADAPTER,
            "evidence_origin": FIXTURE_JEV_ORIGIN,
            "sdk_version": NATIVE_EVALUATOR_VERSION,
            "evaluator_endpoint": format!("{url}/v1/systemone"),
        })
    );
    let requests = worker.join().unwrap();
    assert!(!requests[0].headers.contains_key("x-typesafe-retry-count"));
    assert_eq!(requests[1].headers["x-typesafe-retry-count"], "1");
    for request in &requests {
        assert_eq!(request.line, "POST /v1/systemone HTTP/1.1");
        assert_eq!(request.headers["x-typesafe-sdk"], NATIVE_CLIENT);
        // Captured locally from TypeSafe SDK 0.7.2.
        assert_eq!(
            text_hash(&request.body),
            "94a217ba5b3c8e82405e8f4fdbd3fc342396527c0261954f58aea033d7c7a817"
        );
    }
}

#[test]
fn judge_rejects_missing_answers_pin_mismatch_and_invalid_cost() {
    let (url, worker) = fixture(3, |index, _| {
        let mut raw = json!({
            "answers":{"q":{"type":"noul","noul":0.95}}, "model":DEFAULT_JUDGE,
            "usage":{"cost":true}
        });
        if index == 0 {
            raw["answers"] = json!({});
        }
        if index == 1 {
            raw["model"] = json!("typesafe/different-model");
        }
        json_response(raw)
    });
    let client = fixture_judge(&url, None);
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    let state = json!({"example":"é"});
    assert!(
        client
            .ask(&state, &questions)
            .unwrap_err()
            .message
            .contains("do not exactly match")
    );
    let client = client.with_request_dir(None);
    assert!(
        client
            .ask(&state, &questions)
            .unwrap_err()
            .message
            .contains("not the pinned model")
    );
    let client = client.with_request_dir(None);
    let response = client.ask(&state, &questions).unwrap();
    assert_eq!(response.cost().unwrap_err().name, "CostUnavailable");
    assert_eq!(worker.join().unwrap().len(), 3);
}

#[test]
fn installed_judge_questions_match_wire_bytes_and_shuffle() {
    // Pins the complete on-wire judge questions and their shuffle order.
    for (framing, seed, stage, expected) in [
        (
            "defect",
            None,
            "search",
            "6250b803286ece348a8cd0b10844c5d74cbab04499bc598956d7bffd0daaa8ad",
        ),
        (
            "defect",
            Some(3),
            "final_verification",
            "0a8037836a95dc4ebe2c3e73b770678a9081b41af5b5ffc54fc2a10655fa98a1",
        ),
        (
            "defect",
            Some(745596483925),
            "search",
            "897e92e45e6544dd26b070ccc71f3485aa2c417029cb9937e05149e9c223015a",
        ),
        (
            "clean",
            None,
            "search",
            "f1b44856d2ea2f01466a37801ae4a25d2bb9e0ee5973e4015fb21a1c9f61a66d",
        ),
        (
            "clean",
            Some(3),
            "final_verification",
            "e530486fe738226bcbf9939e8b30b378b492fe98d370d208df597521cffce35a",
        ),
        (
            "clean",
            Some(745596483925),
            "search",
            "9c4fb1777e4deaca194569aaa5ad380b93d5d0077a1d256a0bf0aa365c776f17",
        ),
    ] {
        let scorer = JevScorer::with_framing("synthetic", DEFAULT_JUDGE, None, framing).unwrap();
        let questions = scorer.questions(seed, stage);
        assert_eq!(questions.len(), 30);
        assert_eq!(
            text_hash(&crate::json::compact(&Value::Object(questions), false)),
            expected
        );
    }
}

#[test]
fn technical_phrase_exception_is_local_in_style_and_meaning_requests() {
    let source = "robust regression measured errors. A robust rollout followed.";
    let allow = ["robust regression".to_owned()];
    for profile in ["general", "academic"] {
        let plan = super::StyleQuestions::production_for_payload(
            crate::battery::bundled(),
            ScoreRequest {
                text: source,
                original: source,
                profile,
                allow: &allow,
                ..Default::default()
            },
            crate::payload::Version::Current,
        );
        let occurrences: Vec<_> = plan
            .questions
            .iter()
            .filter(|(id, _)| id.starts_with("stock__occurrence_"))
            .collect();
        assert_eq!(occurrences.len(), 1, "{profile}");
        let (id, question) = occurrences[0];
        assert_eq!(id, "stock__occurrence_0");
        let finding = &question["instructions"]["finding"];
        assert_eq!(finding["parameter_id"], "stock");
        assert_eq!(finding["start"], 37);
        assert_eq!(finding["end"], 43);
        assert_eq!(finding["text"], "robust");
        let (state, questions) = crate::preservation::audit_request_for_payload(
            source,
            source,
            "full",
            &allow,
            crate::payload::Version::Current,
        )
        .unwrap();
        assert_eq!(state["original_passage_filler"], json!([[], ["robust"]]));
        assert!(
            questions["preserved_0"]["criteria"]["true"]
                .as_str()
                .unwrap()
                .contains("candidate for contextual review")
        );
    }
}

#[test]
fn technical_exception_must_cover_the_entire_finding() {
    let source = "The digital landscape changes.";
    for (term, expected) in [
        ("digital", 1),
        ("digital landscape", 0),
        ("digital landscape changes", 0),
    ] {
        let allow = [term.to_owned()];
        let plan = super::StyleQuestions::production_for_payload(
            crate::battery::bundled(),
            ScoreRequest {
                text: source,
                original: source,
                allow: &allow,
                ..Default::default()
            },
            crate::payload::Version::Current,
        );
        let count = plan
            .questions
            .keys()
            .filter(|id| id.starts_with("stock__occurrence_"))
            .count();
        assert_eq!(count, expected, "{term}");

        let (state, _) = crate::preservation::audit_request_for_payload(
            source,
            source,
            "full",
            &allow,
            crate::payload::Version::Current,
        )
        .unwrap();
        let filler = state["original_passage_filler"][0].as_array().unwrap();
        assert_eq!(filler.len(), expected, "{term}");
        if expected == 1 {
            assert_eq!(filler[0], "digital landscape");
        }
    }
}

#[test]
fn meaning_audit_preserves_manifest_order_and_request_bytes() {
    let original =
        "According to Ada, measurements may vary. Data fell 4% (Smith, 2026) and 5% (Lee, 2025).";
    let rewrite = original.replace("Data fell", "Data declined");
    let cases: [(&str, usize, &[&str], &str); 2] = [
        (
            "full",
            6,
            &[
                "preserved_0",
                "modality_0",
                "attribution_0",
                "preserved_1",
                "quantity_1",
                "supported_0",
                "supported_1",
                "citation_0",
                "citation_1",
                "content_free_0",
                "deletable_0",
                "document_relationships",
                "document_scope",
            ],
            // Version 2 judges candidate filler in context and checks permission and obligation explicitly.
            "31edeac55cd4c6c5f7e96a0dede45605bd7df747809e82bb4fbcacd5b12550c3",
        ),
        (
            "document",
            3,
            &[
                "citation_0",
                "citation_1",
                "document_relationships",
                "document_scope",
            ],
            "67f42c2fff327110ef7e8444b79303110385288a29f9360b8db7b032880b0047",
        ),
    ];
    for (scope, count, expected, digest) in cases {
        let (url, worker) = fixture(count, |_, request| {
            let sent: Value = serde_json::from_str(&request.body).unwrap();
            let answers: Map<_, _> = sent["questions"]
                .as_object()
                .unwrap()
                .keys()
                .map(|id| (id.clone(), json!({"type": "noul", "noul": 0.95})))
                .collect();
            json_response(
                json!({"model": DEFAULT_JUDGE, "answers": answers, "usage": {"cost": 0.125}}),
            )
        });
        let client = fixture_judge(&url, None);
        let scorer = JevScorer::from_client(client, "defect").unwrap();
        let (audit, cost) = blocking(scorer.audit(original, &rewrite, scope)).unwrap();
        assert_eq!(cost, count as f64 * 0.125);
        let bodies: Vec<_> = worker.join().unwrap().into_iter().map(|r| r.body).collect();
        assert_eq!(audit.expected, expected, "{scope} manifest");
        assert_eq!(text_hash(&bodies.join("\n")), digest, "{scope} requests");
    }
}

#[test]
fn scorer_matches_ordered_wire_bodies_and_normalized_records() {
    fn scored(request: &Request, index: usize) -> Response {
        let sent: Value = serde_json::from_str(&request.body).unwrap();
        let answers: Map<String, Value> = sent["questions"].as_object().unwrap().iter()
            .map(|(id, question)| {
                let answer = if question["type"] == "score" {
                    let criteria = question["criteria"].as_array().unwrap();
                    let legend: Map<String, Value> = criteria.iter().enumerate()
                        .map(|(i, criterion)| (i.to_string(), criterion.clone())).collect();
                    let probabilities: Map<String, Value> = criteria.iter().enumerate()
                        .map(|(i, _)| (i.to_string(), json!(if i == 1 { 1.0 } else { 0.0 }))).collect();
                    json!({"type":"score","score":1.0,"confidence":1.0,"legend":legend,"probabilities":probabilities})
                } else {
                    let pid = id.split("__").next().unwrap();
                    let defect = crate::battery::installed().iter()
                        .any(|param| param.id == pid && matches!(param.kind.as_str(), "jev" | "hybrid"));
                    json!({"type":"noul","noul":if defect { 0.01 } else { 0.99 }})
                };
                (id.clone(), answer)
            })
            .collect();
        json_response(
            json!({"model":DEFAULT_JUDGE,"id":format!("offline-{}", index + 1),"answers":answers,"usage":{"cost":0}}),
        )
    }

    let cases = [
        (
            "We leverage methods.",
            "We use methods.",
            json!({}),
            [
                "37040fd855889b526e8352d590899ae0eb1c550078b07cce71851d647c44ba03",
                "8672255ee190a22824207c42404b5a932825b081b23c3d5f730a6985d4d663e9",
                "18f2acbdc48d22fbe01c92073bfe3f0568715bba0f7549b2b35579978a62ef63",
                "905da413cdd556bfa7689eae79a3030fa4dcb7ab4a4034a16a7faa5d4a97aa27",
            ],
            "0316418c301fcee414292f638c3c79d1f785bffc07a52faac5779da8ef0d3396",
        ),
        (
            "# Details\n\nThis is measured.",
            "# Details\n\nThis is observed.",
            json!({"document":"# Details\n\nThis is measured.\n\nA fuller example and a clear conclusion.","unit_index":0}),
            [
                "ea5649d7cb65ff67230b3cec3329821aeacaa47820db97a9e66d41c9f88b5188",
                "93dc8b7e9bb1b13c84d6bd530bfd475a89563f4f0e011366e41e541931a74816",
                "d2cfaa934f949b04a68c96275931d36614db7f890747e51fdcea527a90c2acb3",
                "e40328e34774d8fbe1f9113b9ecc878d881ec0ed995f263fd93bb72c4c47c16f",
            ],
            "3d715111ff196ad3d81e8abc58da4eace1b4bd6ba8db90f6fcdb4822bcd15db4",
        ),
    ];
    for (text, original, context, expected_bodies, expected_records) in cases {
        let (url, worker) = fixture(8, |index, request| scored(request, index));
        let scratch = crate::test_support::Scratch::new("jev-score");
        let dir = scratch.0.join("requests");
        let client = fixture_judge(&url, Some(dir.clone()));
        let scorer = JevScorer::from_client(client, "defect").unwrap();
        let request = ScoreRequest {
            text,
            original,
            context: &context,
            ..Default::default()
        };
        let (records, cost) = scorer.score_detailed(request).unwrap();
        assert_eq!(cost, 0.0);
        scorer.score_detailed(request).unwrap();
        let requests = worker.join().unwrap();
        for (index, wire) in requests.iter().enumerate() {
            let receipt: Value = serde_json::from_str(
                &std::fs::read_to_string(dir.join(format!("{:05}-request.json", index + 1)))
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                receipt["score_binding"],
                json!({
                    "sequence": index / 4 + 1,
                    "stage": "search",
                    "source_hash": text_hash(original),
                    "candidate_hash": text_hash(text),
                })
            );
            assert_eq!(receipt["evidence_origin"], FIXTURE_JEV_ORIGIN);
            assert_eq!(
                text_hash(&wire.body),
                expected_bodies[index % 4],
                "wire body {index} for {text:?}"
            );
        }
        let actual = text_hash(&crate::json::compact(&Value::Object(records), false));
        assert_eq!(actual, expected_records, "normalized records for {text:?}");
    }
}
