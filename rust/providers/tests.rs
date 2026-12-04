use super::*;
use crate::battery::text_hash;
use serde_json::{Map, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};

#[test]
fn ollama_model_detail_lookup_posts_the_requested_model() {
    let (url, worker) = fixture(1, |_, request| {
        assert_eq!(request.line.trim(), "POST /api/show HTTP/1.1");
        assert_eq!(request.headers["authorization"], "Bearer synthetic");
        assert_eq!(
            serde_json::from_str::<Value>(&request.body).unwrap(),
            json!({"model":"some/model:tag"})
        );
        json_response(json!({"thinking":{"values":[false,true],"default":true}}))
    });
    let result = catalog_json(
        provider("ollama").unwrap(),
        &format!("{url}/api/show"),
        "synthetic",
        Some(&json!({"model":"some/model:tag"})),
    )
    .unwrap();
    let info = ollama_reasoning::from_show(&result).unwrap();
    assert_eq!(info.efforts, [ReasoningEffort::Off, ReasoningEffort::On]);
    worker.join().unwrap();
}

fn fixture_writer(url: &str) -> ChatGenerator {
    ChatGenerator::for_member_at(
        &Member::from_spec("deepseek/deepseek-v4-flash"),
        "synthetic",
        None,
        "general",
        url,
    )
    .unwrap()
}

fn fixture_judge(url: &str, requests: Option<std::path::PathBuf>) -> JevClient {
    JevClient::at("synthetic", DEFAULT_JUDGE, requests, url).unwrap()
}

struct Request {
    line: String,
    headers: HashMap<String, String>,
    body: String,
}

struct Response {
    status: &'static str,
    content_type: &'static str,
    headers: &'static str,
    body: String,
}

fn fixture(
    count: usize,
    mut respond: impl FnMut(usize, &Request) -> Response + Send + 'static,
) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        (0..count)
            .map(|index| {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut start = String::new();
                reader.read_line(&mut start).unwrap();
                let mut headers = HashMap::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() { break; }
                    let (name, value) = line.split_once(':').unwrap();
                    headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                }
                let mut bytes = vec![0; headers.get("content-length").map_or(0, |n| n.parse().unwrap())];
                reader.read_exact(&mut bytes).unwrap();
                let request = Request {
                    line: start.trim().to_owned(),
                    headers,
                    body: String::from_utf8(bytes).unwrap(),
                };
                let response = respond(index, &request);
                write!(stream,
                    "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}",
                    response.status, response.content_type, response.body.len(), response.headers, response.body,
                ).unwrap();
                request
            })
            .collect()
    });
    (url, worker)
}

fn json_response(body: Value) -> Response {
    Response {
        status: "200 OK",
        content_type: "application/json",
        headers: "",
        body: body.to_string(),
    }
}

pub(crate) fn typed_answers_fixture(
    count: usize,
    answer: impl Fn(usize, &str, &Value) -> Value + Send + 'static,
) -> (String, impl FnOnce()) {
    let (url, worker) = fixture(count, move |index, request| {
        let sent: Value = serde_json::from_str(&request.body).unwrap();
        let answers = sent["questions"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, question)| (id.clone(), answer(index, id, question)))
            .collect::<Map<_, _>>();
        json_response(json!({"model": DEFAULT_JUDGE, "answers": answers, "usage": {"cost": 0}}))
    });
    (url, move || {
        worker.join().unwrap();
    })
}

fn writer_reply() -> Response {
    let chunks = [
        json!({"choices": [{"delta": {"reasoning_content": "planning"}}]}),
        json!({"choices": [{"delta": {"content": "{\"text\":\"pré"}}]}),
        json!({"choices": [{"delta": {"content": "face\nline\",\"change\":\"clarified\"}"}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"completion_tokens": 12, "prompt_tokens": 15, "cost": "0.00003"}}),
    ];
    let mut body = String::from(": ping\r\n\r\n");
    for chunk in chunks {
        body.push_str(&format!("data: {chunk}\r\n\r\n"));
    }
    body.push_str("data: [DONE]\r\n\r\n");
    Response {
        status: "200 OK",
        content_type: "text/event-stream",
        headers: "",
        body,
    }
}

#[test]
fn openrouter_writer_matches_sdk_body_and_streams_only_content() {
    let (url, worker) = fixture(1, |_, _| writer_reply());
    let member = Member::from_spec("deepseek/deepseek-v4-flash");
    let generator =
        ChatGenerator::for_member_at(&member, "synthetic", Some("system text"), "general", &url)
            .unwrap();
    let mut fragments = Vec::new();
    let reply = generator
        .rewrite("exemple é", 0.2, |fragment| {
            fragments.push(fragment.to_owned())
        })
        .unwrap();
    assert_eq!(reply.text, "préface\nline");
    assert_eq!(reply.change, "clarified");
    assert_eq!(reply.cost, 0.00003);
    assert_eq!(reply.timing.tokens, Some(12));
    assert_eq!(reply.timing.prompt_tokens, Some(15));
    assert_eq!(reply.timing.finish_reason.as_deref(), Some("stop"));
    assert_eq!(
        fragments,
        ["{\"text\":\"pré", "face\nline\",\"change\":\"clarified\"}"]
    );
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].line, "POST /chat/completions HTTP/1.1");
    assert_eq!(requests[0].headers["authorization"], "Bearer synthetic");
    assert_eq!(requests[0].headers["user-agent"], NATIVE_CLIENT);
    // Captured with OpenAI 3.24.0 to pin the chat completion wire format.
    assert_eq!(
        text_hash(&requests[0].body),
        "0873f682ff2a2688a8f2cad3ca1b65a60e17d54e3b49c82d971ee01a6395ee96"
    );
}

#[test]
fn adaptive_writer_drops_named_field_and_keeps_session() {
    let (url, worker) = fixture(3, |index, _| {
        if index == 0 {
            Response {
                status: "400 Bad Request",
                content_type: "application/json",
                headers: "",
                body: r#"{"error":{"message":"response_format is unsupported"}}"#.into(),
            }
        } else {
            writer_reply()
        }
    });
    let member = Member::from_spec("opencode-go:deepseek-v4.1-flash");
    let generator =
        ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    for _ in 0..2 {
        assert_eq!(generator.rewrite("plain", 0.3, |_| {}).unwrap().cost, 0.0);
    }
    let requests = worker.join().unwrap();
    let bodies: Vec<Value> = requests
        .iter()
        .map(|req| serde_json::from_str(&req.body).unwrap())
        .collect();
    assert_eq!(bodies[0]["response_format"]["type"], "json_object");
    for body in &bodies[1..] {
        assert!(body.get("response_format").is_none());
        assert_eq!(body["reasoning_effort"], "none");
    }
    let id = &requests[0].headers["x-opencode-session"];
    assert!(id.starts_with("deslopify-me-"));
    for req in &requests {
        assert_eq!(req.headers["x-opencode-session"], *id);
        assert_eq!(req.headers["user-agent"], "deslopify-me");
    }
}

#[test]
fn reasoning_options_distinguish_unknown_disabled_toggle_and_named_catalog_levels() {
    use ReasoningEffort::{High, Low, Max, Medium, Minimal, Off, On, XHigh};
    let models = parse_models(
        provider(OPENROUTER).unwrap(),
        &json!({"data": [
            {"id":"fixture/unknown"},
            {"id":"fixture/plain","supported_parameters":["temperature"]},
            {"id":"fixture/toggle","supported_parameters":["reasoning"],"reasoning":{"mandatory":false,"supports_max_tokens":true}},
            {"id":"fixture/effort","supported_parameters":["reasoning","reasoning_effort"],"reasoning":{"mandatory":true,"supported_efforts":["high","low","unknown","none","high"]}},
            {"id":"fixture/gateway","supported_parameters":["reasoning","reasoning_effort"],"reasoning":{"mandatory":false,"supported_efforts":null}},
        ]}),
    );
    let member = |id: &str| {
        let model = models
            .iter()
            .find(|info| info.id == format!("fixture/{id}"))
            .unwrap();
        Member::from_model(model)
    };
    assert!(!member("unknown").reasoning_capabilities_known());
    assert!(member("plain").reasoning_capabilities_known());
    assert!(member("plain").reasoning_effort_options().is_empty());
    assert_eq!(member("toggle").reasoning_effort_options(), [Off, On]);
    assert_eq!(member("effort").reasoning_effort_options(), [Low, High]);
    assert_eq!(
        member("gateway").reasoning_effort_options(),
        [Off, Minimal, Low, Medium, High, XHigh, Max]
    );

    let mut unsupported = member("plain");
    unsupported.reasoning_effort = Some(High);
    assert!(unsupported.reasoning_effort_problem().is_some());
    assert!(
        ChatGenerator::for_member_at(
            &unsupported,
            "synthetic",
            None,
            "general",
            "http://127.0.0.1:1"
        )
        .is_err()
    );
}

#[test]
fn openrouter_explicit_reasoning_uses_supported_parameters_and_preserves_price_limit() {
    let models = parse_models(
        provider(OPENROUTER).unwrap(),
        &json!({"data": [{
            "id":"deepseek/deepseek-v4-flash",
            "supported_parameters":["reasoning","reasoning_effort","max_tokens"],
            "reasoning":{"mandatory":false,"supported_efforts":["high","none"]},
            "top_provider":{"max_completion_tokens":12000},
        }]}),
    );
    let mut member = Member::from_model(&models[0]);
    member.reasoning_effort = Some(ReasoningEffort::High);
    let (url, worker) = fixture(1, |_, _| writer_reply());
    let generator =
        ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    assert_eq!(
        generator.rewrite("plain", 0.8, |_| {}).unwrap().text,
        "préface\nline"
    );
    let requests = worker.join().unwrap();
    let sent: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["reasoning"], json!({"effort":"high"}));
    assert_eq!(sent["max_tokens"], 12000);
    assert_eq!(
        sent["provider"],
        json!({
            "sort":"latency","max_price":{"prompt":0.05,"completion":0.08},"require_parameters":true,
        })
    );
    assert!(!sent.as_object().unwrap().contains_key("temperature"));
    assert!(!sent.as_object().unwrap().contains_key("response_format"));
}

#[test]
fn opencode_go_reasoning_uses_only_levels_advertised_for_chat_completions() {
    let models = parse_models(
        provider("opencode-go").unwrap(),
        &json!({"data": [
            {
                "id":"fixture-chat",
                "capabilities":{"reasoning":{"supported":true,"effort":["low","high","max"]}},
                "api":{"chat-completions":{"base_url":"https://opencode.ai/inference/go/openai/v1"}},
                "limit":{"output":9216}
            },
            {
                "id":"fixture-messages",
                "capabilities":{"reasoning":{"supported":true,"effort":["low","high"]}},
                "api":{"messages":{}}
            }
        ]}),
    );
    let mut member = Member::from_model(&models[0]);
    assert_eq!(
        member.reasoning_effort_options(),
        [
            ReasoningEffort::Low,
            ReasoningEffort::High,
            ReasoningEffort::Max
        ]
    );
    assert!(
        Member::from_model(&models[1])
            .reasoning_effort_options()
            .is_empty()
    );
    member.reasoning_effort = Some(ReasoningEffort::Max);
    let (url, worker) = fixture(1, |_, _| writer_reply());
    let generator =
        ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    generator.rewrite("plain", 0.8, |_| {}).unwrap();
    let requests = worker.join().unwrap();
    let sent: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(sent["reasoning_effort"], "max");
    assert_eq!(sent["max_tokens"], 9216);
}

#[test]
fn explicit_effort_survives_an_optional_field_retry_and_a_rejection_is_reported() {
    let (url, worker) = fixture(3, |index, _| match index {
        0 => Response {
            status: "400 Bad Request",
            content_type: "application/json",
            headers: "",
            body: r#"{"error":{"message":"response_format is unsupported"}}"#.into(),
        },
        1 => writer_reply(),
        _ => Response {
            status: "422 Unprocessable Entity",
            content_type: "application/json",
            headers: "",
            body: r#"{"error":{"message":"reasoning_effort high is invalid for this model"}}"#
                .into(),
        },
    });
    let mut member = Member::from_spec("groq:openai/gpt-oss-20b").with_price(None, None, true);
    member.reasoning_effort = Some(ReasoningEffort::High);
    let generator =
        ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    assert_eq!(
        generator.rewrite("plain", 0.8, |_| {}).unwrap().text,
        "préface\nline"
    );
    let rejection = generator.rewrite("plain", 0.8, |_| {}).unwrap_err();
    assert_eq!(rejection.status_code, Some(422));
    assert!(rejection.message.contains("reasoning_effort high"));
    let requests = worker.join().unwrap();
    for (index, request) in requests.iter().enumerate() {
        let sent: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(sent["reasoning_effort"], "high");
        assert_eq!(sent["max_tokens"], 16384);
        assert_eq!(sent.get("response_format").is_some(), index == 0);
    }
}

#[test]
fn provider_specific_reasoning_fields_share_the_writer_entry_point() {
    let (url, worker) = fixture(4, |_, _| writer_reply());
    let mut toggle = Member::from_spec("zai-coding:glm-4.7");
    toggle.reasoning_effort = Some(ReasoningEffort::Off);
    let mut named = Member::from_spec("zai-coding:glm-5.4");
    named.reasoning_effort = Some(ReasoningEffort::High);
    let mut router_toggle = Member::from_spec("openrouter:qwen/qwen3.7-flash");
    router_toggle.reasoning_effort = Some(ReasoningEffort::On);
    let mut groq = Member::from_spec("groq:qwen/qwen3.8-27b").with_price(None, None, true);
    groq.reasoning_effort = Some(ReasoningEffort::Medium);
    for member in [toggle, named, router_toggle, groq] {
        let generator =
            ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
        assert_eq!(
            generator.rewrite("plain", 0.3, |_| {}).unwrap().text,
            "préface\nline"
        );
    }
    let requests = worker.join().unwrap();
    let bodies: Vec<Value> = requests
        .iter()
        .map(|request| serde_json::from_str(&request.body).unwrap())
        .collect();
    assert_eq!(bodies[0]["thinking"], json!({"type":"disabled"}));
    assert!(bodies[0].get("reasoning_effort").is_none());
    assert_eq!(bodies[1]["thinking"], json!({"type":"enabled"}));
    assert_eq!(bodies[1]["reasoning_effort"], "high");
    assert_eq!(bodies[2]["reasoning"], json!({"enabled":true}));
    assert_eq!(bodies[2]["max_tokens"], 8192);
    assert_eq!(bodies[3]["reasoning_effort"], "medium");
    assert_eq!(bodies[3]["reasoning_format"], "parsed");
}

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

#[test]
fn plan_catalogs_supply_context_and_list_prices_that_never_price_the_writer() {
    let go = parse_models(
        provider("opencode-go").unwrap(),
        &json!({"data": [{
            "id": "glm-5.4", "name": "GLM-5.4", "limit": {"context": 1000000, "output": 131072},
            "cost": {"text": {"input": {"price": 1.4, "cache": {"read": 0.26}}, "output": {"price": 4.4}}}
        }]}),
    );
    assert_eq!(
        (
            go[0].name.as_str(),
            go[0].context,
            go[0].price_in,
            go[0].price_out
        ),
        ("GLM-5.4", Some(1_000_000), Some(1.4), Some(4.4))
    );
    let member = Member::from_model(&go[0]);
    assert_eq!(
        (member.billing(), member.price_in, member.price_out),
        ("flat", None, None)
    );

    let cloud = parse_models(
        provider("ollama").unwrap(),
        &json!({
            "data": [{"id": "glm-5.4"}, {"id": "ergo"}],
            "models": [{"slug": "glm-5.4", "context_window": 1048576, "max_context_window": 1048576}]
        }),
    );
    assert_eq!(
        cloud
            .iter()
            .map(|m| (m.id.as_str(), m.context))
            .collect::<Vec<_>>(),
        [("ergo", None), ("glm-5.4", Some(1_048_576))]
    );
}

#[test]
fn local_ollama_reads_each_context_window_from_model_details() {
    let (url, worker) = fixture(2, |_, request| {
        assert_eq!(request.line.trim(), "POST /api/show HTTP/1.1");
        assert!(!request.headers.contains_key("authorization"));
        let model = serde_json::from_str::<Value>(&request.body).unwrap()["model"].clone();
        if model == "qwen3:0.6b" {
            json_response(json!({"model_info": {
                "general.architecture": "qwen3", "qwen3.context_length": 40960, "qwen3.block_count": 28
            }}))
        } else {
            json_response(json!({"model_info": {}}))
        }
    });
    let local = provider("ollama-local").unwrap();
    let mut models = vec![
        ModelInfo::new("ollama-local", "qwen3:0.6b".into()),
        ModelInfo::new("ollama-local", "gemma4:26b".into()),
    ];
    add_local_contexts(local, &format!("{url}/v1/models"), &mut models);
    worker.join().unwrap();
    assert_eq!((models[0].context, models[1].context), (Some(40960), None));
    // Ollama Cloud's details use an empty architecture prefix.
    assert_eq!(
        show_context(&json!({"model_info": {".context_length": 1048576}})),
        Some(1_048_576)
    );
}

#[test]
fn model_listings_keep_every_served_model_and_apply_published_prices() {
    let (url, worker) = fixture(1, |_, _| {
        json_response(json!({"data": [
            {"id":"openai/gpt-oss-20b","name":"GPT OSS","context_window":131072,"pricing":{"prompt":"0.000000075","completion":"0.00000030"}},
            {"id":"whisper-large-v3","output_modalities":["text"]},
            {"id":"speak-example","output_modalities":["audio","text"]},
            {"id":"qwen/qwen3-32b","context_length":65536}
        ]}))
    });
    let groq = provider("groq").unwrap();
    let models = list_models_at(groq, &format!("{url}/v1/models"), "synthetic").unwrap();
    let requests = worker.join().unwrap();
    assert_eq!(requests[0].line, "GET /v1/models HTTP/1.1");
    assert_eq!(requests[0].headers["user-agent"], "deslopify-me");
    assert_eq!(
        models.iter().map(|model| model.spec()).collect::<Vec<_>>(),
        [
            "groq:openai/gpt-oss-20b",
            "groq:qwen/qwen3-32b",
            "groq:speak-example",
            "groq:whisper-large-v3"
        ]
    );
    assert_eq!(
        (models[0].price_in, models[0].price_out, models[0].context),
        (Some(0.075), Some(0.30), Some(131072))
    );
    assert_eq!(Member::from_model(&models[0]).billing(), "tokens");
    let unpriced = Member::from_model(&models[1]);
    assert_eq!(unpriced.billing(), "unpriced");
    assert_eq!(unpriced.call_problem(), None, "Test team can still call it");
    assert!(unpriced.problem().unwrap().contains("no known price"));

    assert_eq!(parse_spec("ollama:gpt-oss:20b"), ("ollama", "gpt-oss:20b"));
    assert_eq!(
        parse_spec("google/gemini:free"),
        ("openrouter", "google/gemini:free")
    );
    assert_eq!(
        parse_price("$1 / 4").unwrap(),
        (Some(1.0), Some(4.0), false)
    );
    assert_eq!(parse_price("skip").unwrap(), (None, None, true));
    assert_eq!(
        parse_price("nan,1").unwrap_err(),
        "prices must be zero or more"
    );
}

#[test]
fn metered_writer_uses_tokens_and_reported_writer_rejects_missing_cost() {
    let (url, worker) = fixture(2, |index, _| {
        let mut reply = writer_reply();
        if index == 1 {
            reply.body = reply.body.replace(",\"cost\":\"0.00003\"", "");
        }
        reply
    });
    let member =
        Member::from_spec("groq:openai/gpt-oss-20b").with_price(Some(0.1), Some(0.5), false);
    let metered =
        ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    let reported = fixture_writer(&url);
    assert_eq!(
        metered.rewrite("example", 0.5, |_| {}).unwrap().cost,
        (15.0 * 0.1 + 12.0 * 0.5) / 1e6
    );
    assert_eq!(
        reported.rewrite("example", 0.5, |_| {}).unwrap_err().name,
        "CostUnavailable"
    );
    worker.join().unwrap();
}

async fn fixture_listener() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    (listener, url)
}

async fn read_local_request(stream: &mut tokio::net::TcpStream) -> Request {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).await.unwrap();
        if header.trim().is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').unwrap();
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let size = headers
        .get("content-length")
        .map_or(0, |value| value.parse().unwrap());
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await.unwrap();
    Request {
        line: line.trim().to_owned(),
        headers,
        body: String::from_utf8(body).unwrap(),
    }
}

async fn stalled_response(
    content_type: &'static str,
    encoding: Option<&'static str>,
    parts: Vec<Vec<u8>>,
) -> (
    String,
    tokio::sync::oneshot::Receiver<()>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (listener, url) = fixture_listener().await;
    let (sent, ready) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_local_request(&mut stream).await;
        stream.write_all(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Encoding: {}\r\nContent-Length: 1048576\r\n\r\n",
            encoding.unwrap_or("identity")
        ).as_bytes()).await.unwrap();
        for part in parts {
            stream.write_all(&part).await.unwrap();
            tokio::task::yield_now().await;
        }
        sent.send(()).unwrap();
        let mut byte = [0];
        match stream.read(&mut byte).await {
            Ok(0) => {}
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("expected canceled connection to close, got {other:?}"),
        }
    });
    (url, ready, worker)
}

async fn assert_stalled_writer_cancels(encoding: Option<&'static str>, parts: Vec<Vec<u8>>) {
    let (url, sent, cleanup) = stalled_response("text/event-stream", encoding, parts).await;
    let writer = fixture_writer(&url);
    let seen = tokio::sync::Notify::new();
    tokio::select! {
        _ = async { sent.await.unwrap(); seen.notified().await; } => {}
        reply = writer.rewrite_async("sample", 0.2, |fragment| {
            assert_eq!(fragment, "préface");
            seen.notify_one();
        }) => panic!("writer completed before cancellation: {reply:?}"),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("writer did not deliver the first fragment"),
    }
    tokio::time::timeout(Duration::from_secs(1), cleanup)
        .await
        .expect("canceling the writer did not close the HTTP connection")
        .unwrap();
}

#[tokio::test]
async fn canceling_live_writer_closes_a_stalled_sse_response() {
    let first = format!(
        "data: {}\r\n\r\n",
        json!({"choices":[{"delta":{"content":"préface"}}]})
    );
    let bytes = first.as_bytes();
    let accent_start = first.find('é').unwrap() + 1;
    let carriage_return = first.find('\r').unwrap();
    assert_stalled_writer_cancels(
        None,
        vec![
            bytes[..accent_start].to_vec(),
            bytes[accent_start..=carriage_return].to_vec(),
            bytes[carriage_return + 1..].to_vec(),
        ],
    )
    .await;
}

#[tokio::test]
async fn canceling_live_judge_closes_response_and_leaves_request_receipt() {
    let (url, ready, cleanup) =
        stalled_response("application/json", None, vec![b"{\"model\":".to_vec()]).await;
    let scratch = crate::test_support::Scratch::new("jev-cancel");
    let dir = scratch.0.join("requests");
    let client = fixture_judge(&url, Some(dir.clone()));
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    let state = json!("sample");
    tokio::select! {
        result = client.ask_async(&state, &questions) => panic!("judge completed before cancellation: {result:?}"),
        result = ready => result.unwrap(),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("judge never started reading the response"),
    }
    tokio::time::timeout(Duration::from_secs(1), cleanup)
        .await
        .expect("canceling the judge did not close the HTTP connection")
        .unwrap();
    assert!(dir.join("00001-request.json").exists());
    assert!(!dir.join("00001-response.json").exists());
}

#[tokio::test]
async fn canceling_judge_during_backoff_prevents_retry() {
    use tokio::io::AsyncWriteExt;
    let (listener, url) = fixture_listener().await;
    let client = fixture_judge(&url, None);
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    let state = json!("sample");
    let server = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_local_request(&mut stream).await;
        stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After-Ms: 500\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await.unwrap();
        drop(stream);
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    tokio::select! {
        _ = server => {}
        result = client.ask_async(&state, &questions) => panic!("judge completed before cancellation: {result:?}"),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("judge did not reach retryable response"),
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(700), listener.accept())
            .await
            .is_err()
    );
}

#[test]
fn writer_errors_follow_openai_status_and_usage_contracts() {
    let (url, worker) = fixture(4, |index, _| {
        if index >= 2 {
            return Response {
                status: if index == 2 {
                    "422 Unprocessable Content"
                } else {
                    "502 Bad Gateway"
                },
                content_type: "application/json",
                headers: "",
                body: if index == 2 {
                    r#"{"detail":[{"loc":["body","questions","q"],"msg":"bad question"}]}"#.into()
                } else {
                    String::new()
                },
            };
        }
        let mut response = writer_reply();
        response.body = if index == 0 {
            response
                .body
                .replace("\"completion_tokens\":12", "\"completion_tokens\":\"12\"")
        } else {
            response
                .body
                .replace("\"completion_tokens\":12", "\"completion_tokens\":12.0")
        };
        response
    });
    let direct =
        Member::from_spec("groq:openai/gpt-oss-20b").with_price(Some(0.1), Some(0.5), false);
    let metered =
        ChatGenerator::for_member_at(&direct, "synthetic", None, "general", &url).unwrap();
    for _ in 0..2 {
        let error = metered.rewrite("example", 0.5, |_| {}).unwrap_err();
        assert_eq!(error.name, "CostUnavailable");
        assert_eq!(
            error.message,
            "The provider did not report token usage for a priced model; stopping rather than assuming a free request"
        );
    }
    let member = Member::from_spec("deepseek/deepseek-v4-flash");
    let writer = ChatGenerator::for_member_at(&member, "synthetic", None, "general", &url).unwrap();
    let bad = writer.rewrite("example", 0.5, |_| {}).unwrap_err();
    assert_eq!(bad.name, "UnprocessableEntityError");
    assert_eq!(bad.status_code, Some(422));
    assert_eq!(
        bad.message,
        "Error code: 422 - {'detail': [{'loc': ['body', 'questions', 'q'], 'msg': 'bad question'}]}"
    );
    let unavailable = writer.rewrite("example", 0.5, |_| {}).unwrap_err();
    assert_eq!(unavailable.name, "InternalServerError");
    assert_eq!(unavailable.message, "Error code: 502");
    assert_eq!(unavailable.breaker_kind(), "transient");
    worker.join().unwrap();
}

#[test]
fn judge_errors_follow_typesafe_status_and_validation_contracts() {
    let (url, worker) = fixture(3, |index, _| {
        let (status, body) = match index {
            0 => ("200 OK", "malformed JSON".into()),
            1 => ("200 OK", json!({"model":DEFAULT_JUDGE, "usage": {}, "answers":{"q":{"type":"noul","noul":true}}}).to_string()),
            _ => ("422 Unprocessable Content", r#"{"detail":[{"loc":["body","questions","q"],"msg":"bad question"}]}"#.into()),
        };
        Response {
            status,
            content_type: "application/json",
            headers: "x-typesafe-request-id: fixed\r\n",
            body,
        }
    });
    let client = fixture_judge(&url, None);
    let question = Map::from_iter([("q".into(), noul(json!("read"), Value::Null))]);
    for (name, message) in [
        (
            "TypeSafeAPIResponseValidationError",
            "200 Invalid response data at ''.",
        ),
        (
            "TypeSafeAPIResponseValidationError",
            "200 Invalid response data at 'answers.q.noul'.",
        ),
        (
            "TypeSafeUnprocessableEntityError",
            "422 questions.q: bad question",
        ),
    ] {
        let error = client.ask_lab(&json!("sample"), &question).unwrap_err();
        assert_eq!(error.name, name);
        assert_eq!(
            error.message,
            format!("POST {url}/v1/systemone: {message} (request_id=fixed)")
        );
    }
    assert_eq!(worker.join().unwrap().len(), 3);
}

#[test]
fn judge_request_float_encoding_matches_typesafe_wire() {
    let (url, worker) = fixture(1, |_, _| {
        json_response(
            json!({"model":DEFAULT_JUDGE,"usage":{"cost":0},"answers":{"q":{"type":"noul","noul":0.95}}}),
        )
    });
    let client = fixture_judge(&url, None);
    let question = Map::from_iter([("q".into(), noul(json!("read"), Value::Null))]);
    client
        .ask_lab(
            &json!([1e-3, 1e-4, 1e-5, 1e-6, 1e15, 1e16, 1.0, -0.0, 1e99]),
            &question,
        )
        .unwrap();
    assert_eq!(
        worker.join().unwrap()[0].body,
        concat!(
            r#"{"state":[0.001,0.0001,0.00001,1e-6,1000000000000000.0,1e+16,1.0,-0.0,1e+99],"model":"typesafe/jev-1.14-20261014","#,
            r#""questions":{"q":{"type":"noul","instructions":"read"}}}"#
        )
    );
}

#[test]
fn writer_rejects_nonfinite_temperature_before_sending() {
    let writer = ChatGenerator::for_member_at(
        &Member::from_spec("deepseek/deepseek-v4-flash"),
        "synthetic",
        None,
        "general",
        "http://127.0.0.1:0",
    )
    .unwrap();
    for temperature in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = writer.rewrite("example", temperature, |_| {}).unwrap_err();
        assert_eq!(error.name, "ValueError");
        assert_eq!(
            error.message,
            "Out of range float values are not JSON compliant"
        );
    }
}

async fn encode_response(encoding: &str, body: &[u8]) -> Vec<u8> {
    use async_compression::tokio::write::{DeflateEncoder, GzipEncoder, ZlibEncoder, ZstdEncoder};
    use tokio::io::AsyncWriteExt;
    macro_rules! compress {
        ($encoder:ident) => {{
            let mut encoder = $encoder::new(Vec::new());
            encoder.write_all(body).await.unwrap();
            encoder.shutdown().await.unwrap();
            encoder.into_inner()
        }};
    }
    match encoding {
        "deflate-raw" => compress!(DeflateEncoder),
        "deflate" => compress!(ZlibEncoder),
        "gzip" => compress!(GzipEncoder),
        "zstd" => compress!(ZstdEncoder),
        other => panic!("unknown fixture encoder {other}"),
    }
}

async fn send_encoded(
    stream: &mut tokio::net::TcpStream,
    content_type: &str,
    encoding: &str,
    body: &[u8],
) {
    use tokio::io::AsyncWriteExt;
    stream.write_all(format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Encoding: {encoding}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        body.len()
    ).as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
}

#[tokio::test]
async fn writer_reads_compressed_sse_and_reuses_the_connection() {
    let (listener, url) = fixture_listener().await;
    let compressed = encode_response("gzip", writer_reply().body.as_bytes()).await;
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        // Both requests must arrive on this first connection.
        for _ in 0..2 {
            let request = read_local_request(&mut stream).await;
            assert_eq!(request.line, "POST /chat/completions HTTP/1.1");
            assert_eq!(request.headers["connection"], "keep-alive");
            assert_eq!(request.headers["accept-encoding"], "gzip, deflate, zstd");
            send_encoded(&mut stream, "text/event-stream", "gzip", &compressed).await;
        }
    });
    let writer = fixture_writer(&url);
    tokio::time::timeout(Duration::from_secs(3), async {
        for _ in 0..2 {
            let mut raw = String::new();
            let reply = writer
                .rewrite_async("example", 0.5, |fragment| raw.push_str(fragment))
                .await
                .unwrap();
            assert!(raw.starts_with("{\"text\":\"préface"));
            assert_eq!(reply.text, "préface\nline");
            assert_eq!(reply.cost, 0.00003);
        }
        fixture.await.unwrap();
    })
    .await
    .expect("writer could not decode gzip and reuse its connection");
}

#[tokio::test]
async fn judge_reads_wrapped_raw_and_stacked_compression_on_one_connection() {
    let (listener, url) = fixture_listener().await;
    let raw = json!({"model": DEFAULT_JUDGE, "usage":{"cost": 0}, "answers":{"q":{"type":"noul","noul":0.99}}}).to_string();
    let raw = raw.as_bytes();
    let wrapped_deflate = encode_response("deflate", raw).await;
    let raw_deflate = encode_response("deflate-raw", raw).await;
    let gzip = encode_response("gzip", raw).await;
    let stack = encode_response("zstd", &gzip).await;
    let mut zstd_members = encode_response("zstd", &raw[..30]).await;
    zstd_members.extend(encode_response("zstd", &raw[30..]).await);
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        for (encoding, body) in [
            ("deflate", wrapped_deflate),
            ("deflate", raw_deflate),
            ("gZIP, ZsTd", stack),
            ("zstd", zstd_members),
        ] {
            let request = read_local_request(&mut stream).await;
            assert_eq!(request.line, "POST /v1/systemone HTTP/1.1");
            assert_eq!(request.headers["connection"], "keep-alive");
            assert_eq!(request.headers["accept-encoding"], "gzip, deflate, zstd");
            send_encoded(&mut stream, "application/json", encoding, &body).await;
        }
    });
    let client = fixture_judge(&url, None);
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    tokio::time::timeout(Duration::from_secs(3), async {
        for _ in 0..4 {
            let result = client
                .ask_async(&json!("sample"), &questions)
                .await
                .unwrap();
            assert_eq!(result.answers()["q"]["noul"], 0.99);
        }
        fixture.await.unwrap();
    })
    .await
    .expect("judge could not decode compressed responses and reuse its connection");
}

#[tokio::test]
async fn catalog_requests_identity_and_closes_connection() {
    let (listener, url) = fixture_listener().await;
    let compressed = encode_response("gzip", br#"{"data":[{"id":"glm-5.3-flash"}]}"#).await;
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = read_local_request(&mut stream).await;
        assert_eq!(request.line, "GET /v1/models HTTP/1.1");
        assert_eq!(request.headers["connection"], "close");
        assert_eq!(request.headers["accept-encoding"], "identity");
        send_encoded(&mut stream, "application/json", "gzip", &compressed).await;
        use tokio::io::AsyncReadExt;
        assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        let result = tokio::task::spawn_blocking(move || {
            list_models_at(
                provider("zai-coding").unwrap(),
                &format!("{url}/v1/models"),
                "synthetic",
            )
        })
        .await
        .unwrap();
        assert!(
            result
                .unwrap_err()
                .message
                .ends_with(" did not return JSON")
        );
        fixture.await.unwrap();
    })
    .await
    .expect("catalog request stalled");
}

#[tokio::test]
async fn writer_delivers_flushed_compressed_fragment_before_end_and_cancels() {
    use async_compression::tokio::write::GzipEncoder;
    use tokio::io::AsyncWriteExt;
    let first = format!(
        "data: {}\n\n",
        json!({"choices":[{"delta":{"content":"préface"}}]})
    );
    let mut encoder = GzipEncoder::new(Vec::new());
    encoder.write_all(first.as_bytes()).await.unwrap();
    encoder.flush().await.unwrap();
    let compressed = encoder.get_ref().clone();
    assert_stalled_writer_cancels(Some("gzip"), vec![compressed]).await;
}

/// The environment probes run in child processes so other test threads
/// cannot observe a temporary override. Constructors make no network call.
#[test]
fn endpoint_resolution_cannot_promote_injected_provenance() {
    const CHILD_CASE: &str = "DESLOP_NATIVE_PROVENANCE_TEST_CASE";
    const OVERRIDE: &str = "DESLOP_TEST_OPENROUTER_BASE";
    if let Ok(which) = std::env::var(CHILD_CASE) {
        match which.as_str() {
            "production" => {
                let scorer = JevScorer::new("synthetic", DEFAULT_JUDGE, None).unwrap();
                assert_eq!(scorer.evidence_origin(), TRUSTED_JEV_ORIGIN);
                assert_eq!(scorer.evaluator_endpoint(), PRODUCTION_JEV_ENDPOINT);
                assert_eq!(
                    scorer.with_request_dir(None).evidence_origin(),
                    TRUSTED_JEV_ORIGIN
                );
                let alias = JevScorer::new("synthetic", "typesafe/jev-latest", None).unwrap();
                assert_eq!(alias.evidence_origin(), DIAGNOSTIC_JEV_ORIGIN);
                let clean =
                    JevScorer::with_framing("synthetic", DEFAULT_JUDGE, None, "clean").unwrap();
                assert_eq!(clean.evidence_origin(), DIAGNOSTIC_JEV_ORIGIN);
                let explicit = JevClient::at(
                    "synthetic",
                    DEFAULT_JUDGE,
                    None,
                    "https://openrouter.ai/api",
                )
                .unwrap();
                assert_eq!(explicit.endpoint(), PRODUCTION_JEV_ENDPOINT);
                assert_eq!(explicit.evidence_origin(), FIXTURE_JEV_ORIGIN);
                let scorer = JevScorer::from_client(explicit, "defect").unwrap();
                assert_eq!(scorer.evidence_origin(), FIXTURE_JEV_ORIGIN);
            }
            "loopback_override" => {
                let result = JevScorer::new("synthetic", DEFAULT_JUDGE, None);
                #[cfg(feature = "parity-fixtures")]
                {
                    let scorer = result.unwrap();
                    assert_eq!(
                        scorer.evaluator_endpoint(),
                        "http://127.0.0.1:8123/v1/systemone"
                    );
                    assert_eq!(scorer.evidence_origin(), FIXTURE_JEV_ORIGIN);
                    assert_eq!(
                        scorer.with_request_dir(None).evidence_origin(),
                        FIXTURE_JEV_ORIGIN
                    );
                }
                #[cfg(not(feature = "parity-fixtures"))]
                {
                    let Err(error) = result else {
                        panic!("a regular build accepted the endpoint override");
                    };
                    assert_eq!(
                        error.message,
                        format!("{OVERRIDE} requires the parity-fixtures build")
                    );
                }
            }
            "external_override" => {
                let result = JevScorer::new("synthetic", DEFAULT_JUDGE, None);
                let Err(error) = result else {
                    panic!("an override selected a non-loopback endpoint");
                };
                #[cfg(feature = "parity-fixtures")]
                assert_eq!(
                    error.message,
                    format!("{OVERRIDE} must be a loopback HTTP or HTTPS URL")
                );
                #[cfg(not(feature = "parity-fixtures"))]
                assert_eq!(
                    error.message,
                    format!("{OVERRIDE} requires the parity-fixtures build")
                );
            }
            _ => panic!("unknown child case {which}"),
        }
        return;
    }
    for (which, value) in [
        ("production", None),
        ("loopback_override", Some("http://127.0.0.1:8123")),
        ("external_override", Some("https://openrouter.ai/api")),
    ] {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "providers::tests::endpoint_resolution_cannot_promote_injected_provenance",
            ])
            .env(CHILD_CASE, which)
            .env_remove(OVERRIDE)
            .env_remove("SSL_CERT_FILE")
            .env_remove("SSL_CERT_DIR");
        if let Some(value) = value {
            command.env(OVERRIDE, value);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{which} failed: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "child did not run the requested check"
        );
    }
}

#[test]
fn local_writer_uses_openai_compatible_transport_without_credentials() {
    let (url, worker) = fixture(1, |_, _| writer_reply());
    let member = Member::from_spec("ollama-local:gemma4:26b");
    assert_eq!(member.billing(), "local");
    let writer = ChatGenerator::for_member_at(&member, "", None, "general", &url).unwrap();
    assert_eq!(writer.rewrite("Draft", 0.2, |_| {}).unwrap().cost, 0.0);
    let requests = worker.join().unwrap();
    assert!(!requests[0].headers.contains_key("authorization"));
    assert_eq!(
        serde_json::from_str::<Value>(&requests[0].body).unwrap()["model"],
        "gemma4:26b"
    );
    assert_eq!(canonical("ollama-cloud:gemma4:26b"), "ollama:gemma4:26b");
}
