mod judging;
mod transport;

use super::{
    catalog::{add_local_contexts, catalog_json, show_context},
    *,
};
use crate::battery::text_hash;
use serde_json::{Map, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::Duration;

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
