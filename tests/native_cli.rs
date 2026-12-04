#![cfg(feature = "parity-fixtures")]

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Map, Value, json};

const KEY: &str = "synthetic-loopback-token";
const WRITER: &str = "parity/writer";
const JUDGE: &str = "typesafe/jev-1.14-20261014";
const CLEAN: &str = "The study included 24 participants.\n";
const DIRTY: &str = "The study included 24 participants in total.\n";
const MARKDOWN: &str = "## Water samples\n\nThe cooler held 12 water samples at 4 °C. The team recorded each temperature before removing the bottles from the cooler for processing.\n\n## Soil samples\n\nThe cabinet held 18 soil samples. The team measured the water content before storing each bag in the second cabinet overnight.\n";
const WATER: &str = "The cooler held 12 water samples at 4 °C.";
const ORIGIN: &str = "typesafe_rust_fixture";

mod support;
use support::Scratch;

#[derive(Clone)]
struct Case {
    name: &'static str,
    source: String,
    output: &'static str,
    writer: &'static str,
    final_defect: bool,
    edit: bool,
}

impl Case {
    fn clean(name: &'static str) -> Self {
        Self {
            name,
            source: CLEAN.into(),
            output: CLEAN,
            writer: CLEAN,
            final_defect: false,
            edit: false,
        }
    }
}

#[derive(Default)]
struct Requests {
    judge: Vec<Value>,
    writer: Vec<Value>,
    catalog: usize,
}

#[derive(Deserialize)]
struct Event {
    kind: String,
    outcome: Option<String>,
    outcome_code: Option<String>,
}

struct Server {
    base: String,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<Requests>>>,
}

impl Server {
    fn start(case: Case) -> Self {
        Self::start_with_probe(case, None)
    }

    fn start_with_probe(case: Case, probe: Option<Arc<AtomicU8>>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        let worker = thread::spawn(move || {
            let requests = Mutex::new(Requests::default());
            thread::scope(|scope| {
                let mut connections = Vec::new();
                while !running.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, addr)) => {
                            assert!(addr.ip().is_loopback());
                            let (case, requests, probe) = (&case, &requests, probe.as_deref());
                            connections.push(
                                scope.spawn(move || serve(case, requests, probe, &mut stream)),
                            );
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => return Err(error),
                    }
                }
                for connection in connections {
                    connection.join().expect("loopback connection")?;
                }
                Ok(())
            })?;
            Ok(requests.into_inner().unwrap())
        });
        Self {
            base,
            stop,
            worker: Some(worker),
        }
    }

    fn finish(&mut self) -> io::Result<Requests> {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.take().unwrap().join().expect("loopback worker")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.finish();
        }
    }
}

fn invalid(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.into())
}

fn serve(
    case: &Case,
    requests: &Mutex<Requests>,
    probe: Option<&AtomicU8>,
    stream: &mut TcpStream,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(4)))?;
    stream.set_write_timeout(Some(Duration::from_secs(4)))?;
    let mut reader = BufReader::new(&mut *stream);
    let mut line = String::new();
    match reader.read_line(&mut line) {
        Ok(0) => return Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) && line.is_empty() =>
        {
            return Ok(());
        }
        result => {
            result?;
        }
    }
    let mut initial = line.split_whitespace();
    let method = initial.next().unwrap_or_default().to_owned();
    let path = initial.next().unwrap_or_default().to_owned();
    let mut authorized = false;
    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(invalid("incomplete HTTP headers"));
        }
        if line == "\r\n" {
            break;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| invalid("invalid header"))?;
        if key.eq_ignore_ascii_case("authorization") {
            authorized = value.trim() == format!("Bearer {KEY}");
        }
        if key.eq_ignore_ascii_case("content-length") {
            length = value
                .trim()
                .parse()
                .map_err(|_| invalid("invalid body length"))?;
        }
    }
    if !authorized || length > 2_000_000 {
        return Err(invalid(format!(
            "unexpected loopback authorization or length for {method} {path}"
        )));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let (content_type, response) = match (method.as_str(), path.as_str()) {
        ("GET", "/v1/models") => {
            requests.lock().unwrap().catalog += 1;
            (
                "application/json",
                serde_json::to_vec(&json!({"data": [{
                    "id": WRITER,
                    "name": "Parity writer",
                    "context_length": 65536,
                    "pricing": {"prompt": "0.000001", "completion": "0.000002"},
                    "supported_parameters": ["reasoning", "reasoning_effort", "temperature", "max_tokens", "response_format"],
                    "reasoning": {
                        "mandatory": false,
                        "default_enabled": true,
                        "supported_efforts": ["low", "medium", "high"],
                        "supports_max_tokens": true
                    }
                }]}))?,
            )
        }
        ("POST", "/v1/systemone") => {
            let request: Value = serde_json::from_slice(&body)?;
            let (mut response, block) = {
                let mut requests = requests.lock().unwrap();
                let mut response = judge(case, &request, requests.judge.len() + 1)?;
                let target = request["state"].to_string().contains("CI pipeline");
                let holdout = request["questions"].get("f0").is_some();
                if probe.is_some() && target && response["answers"].get("voice").is_some() {
                    response["answers"]["voice"] = json!({"type": "noul", "noul": 0.99});
                }
                let block = match (target, holdout) {
                    (true, false) => Some(1),
                    (true, true) => Some(3),
                    _ => None,
                };
                if holdout && probe.is_some_and(|probe| probe.load(Ordering::SeqCst) == 6) {
                    response["model"] = json!("fixture-wrong-model");
                }
                requests.judge.push(request);
                (response, block)
            };
            if let Some(probe) = probe {
                if let Some(block) = block
                    && probe
                        .compare_exchange(block, block + 1, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                {
                    let limit = Instant::now() + Duration::from_secs(20);
                    while probe.load(Ordering::SeqCst) == block + 1 && Instant::now() < limit {
                        thread::sleep(Duration::from_millis(2));
                    }
                    // The client initiating this call has been killed.
                    return Ok(());
                }
                if block == Some(3) {
                    response["usage"].as_object_mut().unwrap().remove("cost");
                }
            }
            ("application/json", serde_json::to_vec(&response)?)
        }
        ("POST", "/v1/chat/completions") => {
            let request: Value = serde_json::from_slice(&body)?;
            if probe.is_some() {
                requests.lock().unwrap().writer.push(request);
                return stream.write_all(
                    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
            if request["model"] != WRITER || request["stream"] != true || !case.edit {
                return Err(invalid("unexpected writer request"));
            }
            let user = request["messages"][1]["content"]
                .as_str()
                .unwrap_or_default();
            let reply = if case.name == "writer-local" && !user.starts_with("Rewrite ONE sentence")
            {
                &case.source
            } else {
                case.writer
            };
            requests.lock().unwrap().writer.push(request);
            ("text/event-stream", writer_reply(reply))
        }
        _ => {
            return Err(invalid(format!(
                "unexpected fixture request {method} {path}"
            )));
        }
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    )?;
    stream.write_all(&response)
}

fn writer_reply(text: &str) -> Vec<u8> {
    let content = json!({"text":text.trim(),"change":"Removed redundant wording."}).to_string();
    let mut events = Vec::new();
    for event in [
        json!({"choices":[{"index":0,"delta":{"content":content}}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
        json!({"choices":[],"usage":{"prompt_tokens":175,"completion_tokens":20,"total_tokens":195,"cost":0.00001035}}),
    ] {
        write!(events, "data: {event}\n\n").unwrap();
    }
    events.extend_from_slice(b"data: [DONE]\n\n");
    events
}

fn judge(case: &Case, request: &Value, ordinal: usize) -> io::Result<Value> {
    if request["model"] != JUDGE {
        return Err(invalid("unexpected judge model"));
    }
    let state = &request["state"];
    let questions = request["questions"]
        .as_object()
        .ok_or_else(|| invalid("invalid questions"))?;
    let mut answers = Map::new();
    for (id, question) in questions {
        let criteria = &question["criteria"];
        let answer = match question["type"].as_str() {
            Some("noul") => {
                json!({"type":"noul","noul":noul(case, id, state, &question["instructions"])})
            }
            Some("score") => {
                let levels = criteria
                    .as_array()
                    .ok_or_else(|| invalid("invalid score levels"))?;
                let top = levels
                    .len()
                    .checked_sub(1)
                    .ok_or_else(|| invalid("no score levels"))?;
                let legend: Map<String, Value> = levels
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(i, level)| (i.to_string(), level))
                    .collect();
                let probabilities: Map<String, Value> = (0..levels.len())
                    .map(|i| (i.to_string(), json!(f64::from(i == top))))
                    .collect();
                json!({"type":"score","score":top as f64,"confidence":1.0,"legend":legend,"probabilities":probabilities})
            }
            Some("choice") => {
                let keys: Vec<String> = match criteria {
                    Value::Object(options) => options.keys().cloned().collect(),
                    Value::Array(options) => (0..options.len()).map(|i| i.to_string()).collect(),
                    _ => return Err(invalid("invalid choice options")),
                };
                let selected = keys
                    .iter()
                    .find(|key| key.as_str() == "none")
                    .or(keys.first())
                    .ok_or_else(|| invalid("no choice options"))?;
                let probabilities: Map<String, Value> = keys
                    .iter()
                    .map(|key| (key.clone(), json!(f64::from(key == selected))))
                    .collect();
                json!({"type":"choice","choice":selected,"confidence":1.0,"probabilities":probabilities})
            }
            _ => return Err(invalid("unsupported fixture question type")),
        };
        answers.insert(id.clone(), answer);
    }
    Ok(json!({
        "id":format!("fixture-judge-{ordinal:04}"),"model":JUDGE,"answers":answers,
        "usage":{"input_tokens":123,"output_tokens":11,"cost":0.000125}
    }))
}

fn noul(case: &Case, id: &str, state: &Value, instructions: &Value) -> f64 {
    if case.name == "writer-local" && id == "claims_kept" {
        return 0.99;
    }
    if state.get("rewrite").is_some() || state.get("rewrite_hash").is_some() {
        if matches!(case.name, "writer-edit" | "fresh-style-rejection")
            && (id.starts_with("content_free_") || id.starts_with("deletable_"))
        {
            return 0.03;
        }
        return 0.99;
    }
    if instructions.get("scope").is_some() && instructions.get("data_boundary").is_some() {
        let baseline_defect = case.edit
            && !case.final_defect
            && state["text"]
                .as_str()
                .is_some_and(|text| text.contains("in total"));
        let fresh_defect = case.final_defect
            && state["text"]
                .as_str()
                .is_some_and(|s| s.contains("in total"))
            && (instructions.get("review").is_some() || state["context"]["scope"] == "document");
        return if id == "voice" && (baseline_defect || fresh_defect) {
            0.80
        } else {
            0.01
        };
    }
    if id.contains("__sentence_")
        || instructions["question"]
            .as_str()
            .is_some_and(|question| question.contains("Could a small edit"))
    {
        0.99
    } else {
        0.01
    }
}

fn wait(command: &mut Command, cwd: &Path) -> i32 {
    let mut child = command
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(File::create(cwd.join("stdout")).unwrap())
        .stderr(File::create(cwd.join("stderr")).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code().expect("CLI exited normally");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let _ = child.kill();
    child.wait().unwrap();
    panic!("CLI timed out in {}", cwd.display());
}

fn isolated(command: &mut Command, home: &Path, base: &str) {
    command
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("LANG", "C.UTF-8")
        .env("TZ", "UTC")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("HTTP_PROXY", base)
        .env("HTTPS_PROXY", base)
        .env("ALL_PROXY", base)
        .env("NO_PROXY", "127.0.0.1,localhost");
}

fn read_json(path: PathBuf) -> Value {
    serde_json::from_slice(
        &fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())),
    )
    .unwrap()
}

fn assert_receipts(run: &Path, base: &str, mut sent: Vec<Value>) {
    let endpoint = format!("{base}/v1/systemone");
    let eval = read_json(run.join("evaluation.json"));
    for context in [&eval["metadata"], &eval["metadata"]["scoring_context"]] {
        assert_eq!(context["evidence_origin"], ORIGIN);
        assert_eq!(context["evaluator_adapter"], "typesafe_rust");
    }
    assert_eq!(eval["metadata"]["evaluator_endpoint"], endpoint);
    assert_eq!(eval["metadata"]["payload_version"], 2);
    assert_eq!(
        eval["metadata"]["native_final_score_receipt"]["payload_version"],
        2
    );
    assert!(
        !sent.is_empty(),
        "the real CLI must contact the synthetic judge"
    );
    for item in fs::read_dir(run.join("requests")).unwrap() {
        let path = item.unwrap().path();
        if !path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("-request.json")
        {
            continue;
        }
        let packet = read_json(path);
        assert_eq!(packet["evidence_origin"], ORIGIN);
        assert_eq!(packet["evaluator_adapter"], "typesafe_rust");
        assert_eq!(packet["evaluator_endpoint"], endpoint);
        assert_eq!(packet["payload_version"], 2);
        let match_index = sent
            .iter()
            .position(|wire| {
                ["model", "state", "questions"]
                    .iter()
                    .all(|key| wire[key] == packet[key])
            })
            .expect("persisted packet absent from the HTTP requests");
        sent.swap_remove(match_index);
    }
    assert!(sent.is_empty(), "not every HTTP request was persisted");
}

fn capture(root: &Path, case: Case) {
    let cwd = root.join(case.name);
    let home = cwd.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(cwd.join("input.txt"), &case.source).unwrap();
    let mut server = Server::start(case.clone());
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop"));
    isolated(&mut command, &home, &server.base);
    let two_slots = format!("{WRITER},{WRITER}");
    let writers = if case.name == "writer-local" {
        &two_slots
    } else {
        WRITER
    };
    command
        .env("OPENROUTER_API_KEY", KEY)
        .env("DESLOP_TEST_OPENROUTER_BASE", &server.base)
        .args([
            "input.txt",
            "--out-dir",
            "run",
            "--writers",
            writers,
            "--price",
            "parity/writer=0.05,0.08",
        ]);
    if case.name == "large-integer-counts" {
        let config = home.join("deslopify-me");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            format!(
                r#"{{"k":1{},"max_iters":1,"judge":"legacy-judge"}}"#,
                "0".repeat(350)
            ),
        )
        .unwrap();
    }
    let status = wait(&mut command, &cwd);
    let requests = server
        .finish()
        .unwrap_or_else(|error| panic!("{}: {error}", case.name));
    assert_eq!(
        status,
        0,
        "{}: {}",
        case.name,
        fs::read_to_string(cwd.join("stderr")).unwrap()
    );
    assert_eq!(
        fs::read(cwd.join("stdout")).unwrap(),
        case.output.as_bytes()
    );
    assert_writer_prompts(&case, &requests.writer);
    if case.name == "writer-local" {
        assert!(
            requests.writer.iter().any(|request| {
                request["messages"][1]["content"]
                    .as_str()
                    .is_some_and(|prompt| !prompt.starts_with("Rewrite ONE sentence"))
            }),
            "the full rewrite was never requested"
        );
        // The prompt snapshot above requires a local request. Either scope
        // can be retried after a transient transport close in the fixture.
        assert!(requests.writer.len() >= 2);
    } else {
        assert_eq!(
            requests.writer.len(),
            usize::from(case.edit),
            "{}",
            fs::read_to_string(cwd.join("stderr")).unwrap()
        );
    }
    let run = cwd.join("run");
    assert_eq!(
        fs::read(run.join("input.txt")).unwrap(),
        case.source.as_bytes()
    );
    assert_eq!(
        fs::read(run.join("best.txt")).unwrap(),
        case.output.as_bytes()
    );
    assert!(run.join("report.md").is_file());
    if case.name == "crlf-redaction-edit" {
        let request = requests
            .judge
            .iter()
            .find(|request| request["questions"].get("redaction_0").is_some())
            .expect("the native audit asked about the redaction referent");
        let marker = &request["state"]["original_redactions"][0];
        assert_eq!(marker["text"], "[NAME WITHHELD]");
        let start = marker["start"].as_u64().unwrap() as usize;
        let end = marker["end"].as_u64().unwrap() as usize;
        assert_eq!(
            case.source
                .chars()
                .skip(start)
                .take(end - start)
                .collect::<String>(),
            "[NAME WITHHELD]"
        );
    }
    assert_receipts(&run, &server.base, requests.judge);
    let outcome = "PASS";
    let events: Vec<Event> = fs::read_to_string(run.join("events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let ends: Vec<&Event> = events
        .iter()
        .filter(|event| event.kind == "run_end")
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome_code.as_deref(), Some(outcome));
    let tries = events
        .iter()
        .filter(|event| event.kind == "try")
        .map(|event| event.outcome.as_deref().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        tries.iter().filter(|&&outcome| outcome == "scored").count(),
        usize::from(case.edit)
    );
    assert!(
        tries
            .iter()
            .all(|&outcome| matches!(outcome, "scored" | "writer_transient" | "duplicate_parent"))
    );
    if case.final_defect {
        assert!(
            events
                .iter()
                .filter(|event| event.kind == "final_validation")
                .count()
                >= 2
        );
    }

    let prepare = cwd.join("prepare");
    fs::create_dir(&prepare).unwrap();
    let manifest = cwd.join("cases.jsonl");
    fs::write(&manifest, format!("{}\n", json!({
        "id":case.name,"family_id":case.name,"split":"calibration","genre":"news","run_dir":"run"
    }))).unwrap();
    let mut calibrate = Command::new(env!("CARGO_BIN_EXE_deslop-calibrate"));
    isolated(&mut calibrate, &home, &server.base);
    let dataset = prepare.join("dataset.jsonl");
    assert_ne!(
        wait(
            calibrate
                .arg("prepare")
                .arg(&manifest)
                .args(["--name", "synthetic loopback", "--out"])
                .arg(&dataset),
            &prepare
        ),
        0
    );
    assert!(!dataset.exists());
    let diagnostic_error = fs::read_to_string(prepare.join("stderr")).unwrap();
    assert!(
        diagnostic_error.contains("diagnostic only"),
        "{diagnostic_error}"
    );
    println!(
        "{}: synthetic {outcome} and diagnostic artifacts verified",
        case.name
    );
}

fn assert_writer_prompts(case: &Case, requests: &[Value]) {
    use deslopify_me::battery::text_hash;
    let (local, expected_digest) = match case.name {
        "writer-edit" => (
            false,
            "8ffb86815a72f89fe4592f45428740c6f64d0b8546c5890151cc4180e6b018f1",
        ),
        "writer-local" => (
            true,
            "9b94dda58c733084a4e9cf5664d7889aba34b191a8470b97c4a3d16313a1ba27",
        ),
        _ => return,
    };
    let messages = requests
        .iter()
        .map(|request| &request["messages"])
        .find(|messages| {
            messages[1]["content"]
                .as_str()
                .unwrap_or_default()
                .starts_with("Rewrite ONE sentence")
                == local
        })
        .expect("expected writer prompt scope");
    let system = messages[0]["content"].as_str().unwrap();
    let user = messages[1]["content"].as_str().unwrap();
    assert!(!system.contains("SENTENCE CHECK"));
    assert_eq!(
        text_hash(system),
        "06cd982f3b17b9190c27b7f394aad5376dff3275e805c5faf22410e9687827f1"
    );
    assert_eq!(text_hash(user), expected_digest, "{user}");
}

#[test]
fn native_cli_loopback() {
    let scratch = Scratch::new("native-cli");
    for case in [
        Case::clean("clean-source"),
        Case {
            name: "writer-edit",
            source: DIRTY.into(),
            edit: true,
            ..Case::clean("writer-edit")
        },
        Case {
            source: DIRTY.into(),
            edit: true,
            final_defect: true,
            ..Case::clean("fresh-style-rejection")
        },
        Case::clean("large-integer-counts"),
        Case {
            source: MARKDOWN.replace(WATER, "The cooler held 12 water samples at 4 °C in total."),
            output: MARKDOWN,
            writer: "The cooler held 12 water samples at 4 °C. The team recorded each temperature before removing the bottles from the cooler for processing.",
            edit: true,
            ..Case::clean("mixed-markdown-edit")
        },
    ] {
        capture(&scratch.0, case);
    }
    deslopify_me::native_receipt_integration::verify_native_cli_receipts(&scratch.0);
}

#[test]
fn native_audit_keeps_redaction_referents_and_replays_crlf_input() {
    const OUTPUT: &str = "The register includes 8 witness statements.\r\nThe witness [NAME WITHHELD] signed the form.\r\n";
    let scratch = Scratch::new("native-crlf");
    capture(
        &scratch.0,
        Case {
            source: OUTPUT.replacen("statements.", "statements in total.", 1),
            output: OUTPUT,
            writer: OUTPUT,
            edit: true,
            ..Case::clean("crlf-redaction-edit")
        },
    );
}

#[test]
fn native_local_writer_loopback() {
    let scratch = Scratch::new("native-local");
    capture(
        &scratch.0,
        Case {
            name: "writer-local",
            source: DIRTY.into(),
            edit: true,
            ..Case::clean("writer-local")
        },
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "support/terminal.rs"]
mod terminal;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn saved_team_delivers_the_pasted_edit_after_start_run() {
    let work = Scratch::new("paste-run");
    let config = work.0.join("deslopify-me");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.json"),
        json!({
            "team": [{"provider":"openrouter","model":WRITER,"price_in":0.05,"price_out":0.08}],
            "judge":"obsolete", "k":500, "profile":"academic"
        })
        .to_string(),
    )
    .unwrap();
    let mut server = Server::start(Case {
        source: DIRTY.into(),
        edit: true,
        ..Case::clean("writer-edit")
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop"));
    isolated(&mut command, &work.0, &server.base);
    command
        .current_dir(&work.0)
        .env("TERM", "xterm-256color")
        .env("OPENROUTER_API_KEY", KEY)
        .env("DESLOP_TEST_OPENROUTER_BASE", &server.base)
        .args(["--no-hold", "--out-dir", "run", "-o", "result.txt"]);
    let (mut terminal, original) = terminal::Terminal::launch(&mut command).unwrap();
    terminal.read_until("Text to edit", true);
    terminal.send(format!("\x1b[200~{DIRTY}\x1b[201~").as_bytes());
    terminal.read_until(DIRTY.trim(), true);
    assert!(!work.0.join("run").exists());
    // Cross the desk-to-stack breakpoint with a prepared draft, then start from the keyboard.
    terminal.resize(72, 18);
    terminal.send(b"\t\t\r");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
    assert_eq!(terminal::terminal_flags(&terminal.slave).unwrap(), original);
    assert_eq!(server.finish().unwrap().writer.len(), 1);
    assert_eq!(
        fs::read_to_string(work.0.join("result.txt")).unwrap(),
        CLEAN
    );
    assert_eq!(
        read_json(work.0.join("run/evaluation.json"))["returned_text"]["status"],
        "PASS"
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn team_and_reasoning_effort_survive_resizing_and_relaunch() {
    let work = Scratch::new("team-and-effort");
    let settings = work.0.join("deslopify-me/settings.json");
    let mut server = Server::start(Case {
        source: DIRTY.into(),
        edit: true,
        ..Case::clean("team-and-effort")
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop"));
    isolated(&mut command, &work.0, &server.base);
    command
        .current_dir(&work.0)
        .env("TERM", "xterm-256color")
        .env("DESLOP_REDUCED_MOTION", "1")
        .env("OPENROUTER_API_KEY", KEY)
        .env("DESLOP_TEST_OPENROUTER_BASE", &server.base)
        .args(["--no-hold", "--out-dir", "run", "-o", "result.txt"]);

    let (mut term, _) = terminal::Terminal::launch(&mut command).unwrap();
    term.read_until("Text to edit", true);
    assert!(!settings.exists());
    term.send(b"\x0e"); // Ctrl+N opens the catalog.
    term.read_until(WRITER, true);
    term.resize(44, 12);
    term.read_until("Model ID", true);
    term.send(b"\r\x13"); // Focus the result, then add it with Ctrl+S.
    term.read_until("›1  writer", true);
    let added = read_json(settings.clone());
    assert_eq!(added["team"].as_array().unwrap().len(), 1);
    let writer = &added["team"][0];
    assert_eq!(writer["provider"], "openrouter");
    assert_eq!(writer["model"], WRITER);
    assert_eq!(writer["price_in"], 1.0);
    assert_eq!(writer["price_out"], 2.0);
    assert!(writer.get("reasoning_effort").is_none());

    term.send(b"e");
    term.read_until("Reasoning effort", true);
    term.resize(31, 7);
    term.send(b"\x1b[F");
    term.read_until("› High", true);
    term.send(b"\r");
    term.read_until_absent("Reasoning effort");
    let saved = read_json(settings.clone());
    assert_eq!(saved["team"][0]["reasoning_effort"], "high");

    term.resize(120, 40);
    term.read_until("openrouter:parity/writer", true);
    term.send(b"e");
    term.read_until("› High · current", true);
    term.send(b"\x1b[H");
    term.read_until("› Default", true);
    term.send(b"\x1b");
    term.read_until_absent("Reasoning effort");
    assert_eq!(read_json(settings.clone()), saved);
    term.send(b"\x11");
    term.wait_for_exit();

    let (mut restarted, _) = terminal::Terminal::launch(&mut command).unwrap();
    restarted.read_until("Text to edit", true);
    restarted.send(b"\t\r");
    restarted.read_until("openrouter:parity/writer", true);
    restarted.send(b"\t");
    restarted.read_until("›1  writer", true);
    restarted.send(b"e");
    restarted.read_until("› High · current", true);
    restarted.send(b"\x1b");
    restarted.read_until_absent("Reasoning effort");
    restarted.send(format!("\x1b[200~{DIRTY}\x1b[201~").as_bytes());
    restarted.read_until(DIRTY.trim(), true);
    restarted.send(b"\x12");
    restarted.read_until("\x1b[?1049l", false);
    restarted.wait_for_exit();

    let requests = server.finish().unwrap();
    assert_eq!(requests.catalog, 1);
    assert_eq!(requests.writer.len(), 1);
    assert_eq!(requests.writer[0]["reasoning"]["effort"], "high");
    assert_eq!(requests.writer[0]["provider"]["require_parameters"], true);
    let events = fs::read_to_string(work.0.join("run/events.jsonl")).unwrap();
    let start: Value = serde_json::from_str(events.lines().next().unwrap()).unwrap();
    assert_eq!(start["kind"], "run_start");
    assert_eq!(
        start["writer_reasoning_effort"][format!("openrouter:{WRITER}")],
        "high"
    );
    assert_eq!(
        fs::read_to_string(work.0.join("result.txt")).unwrap(),
        CLEAN
    );
}

fn await_benchmark(label: &str, mut ready: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < limit, "timed out waiting for {label}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn benchmark_recovers_after_editing_and_holdout_interruptions() {
    let scratch = Scratch::new("benchmark-interrupted");
    let probe = Arc::new(AtomicU8::new(1));
    let mut server = Server::start_with_probe(Case::clean("benchmark"), Some(probe.clone()));
    let binary = scratch.0.join("deslop-bench");
    fs::copy(env!("CARGO_BIN_EXE_deslop-bench"), &binary).unwrap();
    let bench = || {
        let mut command = Command::new(&binary);
        command
            .env("OPENROUTER_API_KEY", KEY)
            .env("DESLOP_TEST_OPENROUTER_BASE", &server.base);
        command
    };
    let mut initial = bench();
    initial.args([
        "--set",
        "heldout",
        "--ids",
        "h-clean-note,h-bullets,h-formal-notice,h-clean-note",
        "--parallel",
        "3",
        "--writers",
        WRITER,
        "--k",
        "1",
        "--patience",
        "1",
        "--tag",
        "resume",
    ]);
    let launch = |command: &mut Command, label: &str| {
        command
            .current_dir(&scratch.0)
            .stdin(Stdio::null())
            .stdout(File::create(scratch.0.join(format!("{label}.out"))).unwrap())
            .stderr(File::create(scratch.0.join(format!("{label}.err"))).unwrap())
            .spawn()
            .unwrap()
    };
    let mut process = launch(&mut initial, "initial");
    let root = || {
        fs::read_dir(scratch.0.join("bench"))
            .ok()?
            .next()?
            .ok()
            .map(|entry| entry.path())
    };
    let progress = |id: &str| -> Option<Value> {
        let bytes = fs::read(root()?.join(id).join("progress.json")).ok()?;
        Some(serde_json::from_slice(&bytes).expect("strict progress JSON"))
    };
    let read_completed_edits = || {
        ["h-clean-note", "h-formal-notice"].map(|id| {
            progress(id).and_then(|case| case["edit"]["attempts"][0].get("result").cloned())
        })
    };
    await_benchmark("two completed edits and one blocked editing call", || {
        probe.load(Ordering::SeqCst) == 2 && read_completed_edits().iter().all(Option::is_some)
    });
    let saved_edits = read_completed_edits();
    process.kill().unwrap();
    assert!(!process.wait().unwrap().success());
    let root = root().unwrap();
    let observe = || {
        let output = Command::new(env!("CARGO_BIN_EXE_deslop-observe"))
            .args(["report", "--json"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let interrupted = observe();
    assert_eq!(interrupted.as_object().unwrap().len(), 3);
    assert_eq!(
        interrupted["h-bullets"]["benchmark"]["edit_status"],
        "uncertain"
    );

    probe.store(3, Ordering::SeqCst);
    let mut process = launch(bench().arg("--resume").arg(&root), "resumed-editing");
    await_benchmark("completed edits and one blocked holdout call", || {
        probe.load(Ordering::SeqCst) == 4
            && ["h-clean-note", "h-formal-notice"].iter().all(|id| {
                progress(id).is_some_and(|case| {
                    case["holdout"]["holdout_faith/0"]["attempts"][0]["status"] == "recorded"
                })
            })
    });
    let before_holdout: Value =
        serde_json::from_slice(&fs::read(root.join("results.json")).unwrap()).unwrap();
    assert_eq!(before_holdout["rows"].as_array().unwrap().len(), 3);
    assert!(
        before_holdout["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["text_out"].is_string())
    );
    assert_eq!(read_completed_edits(), saved_edits);
    process.kill().unwrap();
    assert!(!process.wait().unwrap().success());
    let interrupted = observe();
    assert_eq!(
        interrupted["h-bullets"]["benchmark"]["holdout_status"],
        "uncertain"
    );
    assert_eq!(
        interrupted["h-bullets"]["benchmark"]["uncertain_edit_attempts"],
        1
    );

    probe.store(5, Ordering::SeqCst);
    let mut process = launch(bench().arg("--resume").arg(&root), "resumed-holdout");
    await_benchmark("completed benchmark", || {
        process.try_wait().unwrap().is_some()
    });
    assert!(
        process.wait().unwrap().success(),
        "{}",
        fs::read_to_string(scratch.0.join("resumed-holdout.err")).unwrap()
    );
    let results: Value =
        serde_json::from_slice(&fs::read(root.join("results.json")).unwrap()).unwrap();
    assert_eq!(results["meta"]["counts"]["planned"], 3);
    assert_eq!(results["meta"]["counts"]["attempted"], 3);
    assert_eq!(results["meta"]["counts"]["answered"], 3);
    assert_eq!(results["meta"]["calls"]["uncertain_edit_attempts"], 1);
    assert_eq!(results["meta"]["calls"]["uncertain_holdout_attempts"], 1);
    assert_eq!(results["meta"]["calls"]["holdout"], 3);
    assert_eq!(results["meta"]["calls"]["holdout_missing_usage"], 1);
    assert_eq!(results["meta"]["questions"]["holdout_answered"], 6);
    assert_eq!(results["meta"]["questions"]["holdout_valid"], 6);
    for row in results["rows"].as_array().unwrap() {
        assert!(row["holdout_slop_out"].is_null());
        assert_eq!(
            row["measurements"]["holdout_slop_out"],
            json!({
                "value":null, "reason":"no_alternate_questions", "question_count":0,
                "answered_questions":0, "valid_questions":0,
            })
        );
        assert_eq!(row["measurements"]["holdout_faith"]["valid_questions"], 2);
    }
    assert_eq!(read_completed_edits(), saved_edits);
    let clean = observe();
    assert_eq!(clean["h-clean-note"]["benchmark"]["exact_unchanged"], true);
    assert_eq!(clean["h-clean-note"]["benchmark"]["source_fallback"], false);
    assert_eq!(clean["h-bullets"]["benchmark"]["source_fallback"], true);
    assert_eq!(clean["h-bullets"]["verdict"], "invalid");
    assert_eq!(
        clean["h-bullets"]["benchmark"]["interrupted_edit_usage"][0]["edit_judge_calls"],
        1
    );
    assert_eq!(
        clean["h-bullets"]["benchmark"]["interrupted_edit_usage"][0]["edit_judge_missing_usage_calls"],
        1
    );
    assert!(clean["h-bullets"]["writer_calls"].as_u64().unwrap() > 0);
    let requests = server.finish().unwrap();
    assert_eq!(
        requests
            .judge
            .iter()
            .filter(|request| request["questions"].get("f0").is_some())
            .count(),
        4
    );
}

#[test]
fn benchmark_keeps_other_holdout_measurements_when_fidelity_fails() {
    let scratch = Scratch::new("benchmark-holdout-error");
    let probe = Arc::new(AtomicU8::new(6));
    let mut server = Server::start_with_probe(Case::clean("benchmark"), Some(probe));
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-bench"));
    command
        .env("OPENROUTER_API_KEY", KEY)
        .env("DESLOP_TEST_OPENROUTER_BASE", &server.base)
        .args([
            "--set",
            "heldout",
            "--ids",
            "h-clean-note",
            "--writers",
            WRITER,
            "--alternate-style",
        ]);
    assert_eq!(
        wait(&mut command, &scratch.0),
        0,
        "{}",
        fs::read_to_string(scratch.0.join("stderr")).unwrap()
    );
    let path = fs::read_dir(scratch.0.join("bench"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let results: Value =
        serde_json::from_slice(&fs::read(path.join("results.json")).unwrap()).unwrap();
    assert_eq!(
        results["meta"]["counts"],
        json!({"planned":1,"attempted":1,"answered":1,"valid":1,"comparable":0})
    );
    assert_eq!(results["meta"]["calls"]["holdout"], 3);
    let row = &results["rows"][0];
    assert!(row["text_out"].is_string());
    assert_eq!(row["holdout_status"], "failed");
    assert_eq!(row["measurements"]["holdout_slop_in"]["valid_questions"], 5);
    assert_eq!(
        row["measurements"]["holdout_slop_out"]["valid_questions"],
        5
    );
    assert_eq!(
        row["measurements"]["holdout_faith"],
        json!({
            "value": null, "reason": "holdout_call_failed", "question_count": 2,
            "answered_questions": 2, "valid_questions": 0
        })
    );
    assert!(row["holdout_cost"].as_f64().unwrap() > 0.0);
    assert!(
        row["holdout_errors"][0]
            .as_str()
            .unwrap()
            .contains("pinned request")
    );
    server.finish().unwrap();
}

#[test]
fn benchmark_adopts_native_result_when_edit_checkpoint_was_not_committed() {
    let scratch = Scratch::new("benchmark-native-result");
    let mut server =
        Server::start_with_probe(Case::clean("benchmark"), Some(Arc::new(AtomicU8::new(5))));
    let binary = scratch.0.join("deslop-bench");
    fs::copy(env!("CARGO_BIN_EXE_deslop-bench"), &binary).unwrap();
    let bench = || {
        let mut command = Command::new(&binary);
        command
            .env("OPENROUTER_API_KEY", KEY)
            .env("DESLOP_TEST_OPENROUTER_BASE", &server.base);
        command
    };
    let mut first = bench();
    first.args([
        "--set",
        "heldout",
        "--ids",
        "h-clean-note",
        "--writers",
        WRITER,
    ]);
    assert_eq!(
        wait(&mut first, &scratch.0),
        0,
        "{}",
        fs::read_to_string(scratch.0.join("stderr")).unwrap()
    );
    let root = fs::read_dir(scratch.0.join("bench"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let case = root.join("h-clean-note");
    let results = || -> Value {
        serde_json::from_slice(&fs::read(root.join("results.json")).unwrap()).unwrap()
    };
    let original = results();
    let progress = case.join("progress.json");
    let mut checkpoint: Value = serde_json::from_slice(&fs::read(&progress).unwrap()).unwrap();
    // Preserve the terminal native artifacts and recreate the state before the edit checkpoint write.
    checkpoint["edit"]["attempts"][0] = json!({"status":"running"});
    fs::write(progress, serde_json::to_vec(&checkpoint).unwrap()).unwrap();

    assert_eq!(
        wait(bench().arg("--resume").arg(&root), &scratch.0),
        0,
        "{}",
        fs::read_to_string(scratch.0.join("stderr")).unwrap()
    );
    let restored = results();
    let row = &restored["rows"][0];
    assert_eq!(row["edit_attempts"], 1);
    assert_eq!(row["uncertain_edit_attempts"], 0);
    for field in [
        "text_out",
        "verdict",
        "mean_in",
        "mean_out",
        "outcome_code",
        "evaluation",
        "final_validation",
    ] {
        assert_eq!(row[field], original["rows"][0][field], "{field}");
    }
    assert!(!case.join("edit-attempt-2").exists());
    let calls = &original["meta"]["calls"];
    let expected = calls["editing_judge"].as_u64().unwrap() + calls["holdout"].as_u64().unwrap();
    assert_eq!(server.finish().unwrap().judge.len() as u64, expected);
}
