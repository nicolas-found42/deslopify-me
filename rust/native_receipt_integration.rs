//! Receipt replay from unmodified artifacts saved by the native editing runtime.

use std::{fs, path::Path};

use serde_json::{Value, json};

use crate::calibration::replay_fixture_receipt;

use crate::test_support::Scratch;

impl Scratch {
    fn copy(source: &Path) -> Self {
        let scratch = Scratch::new("receipt-tamper");
        let requests = scratch.0.join("requests");
        fs::create_dir(&requests).unwrap();
        for name in [
            "input.txt",
            "best.txt",
            "history.json",
            "evaluation.json",
            "events.jsonl",
        ] {
            fs::copy(source.join(name), scratch.0.join(name)).unwrap();
        }
        for entry in fs::read_dir(source.join("requests")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), requests.join(entry.file_name())).unwrap();
        }
        scratch
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn rejects(source: &Path, path: &Path, change: impl FnOnce(&mut Value)) {
    let scratch = Scratch::copy(source);
    replay_fixture_receipt(&scratch.0).expect("unmodified receipt copy must pass");
    let file = scratch.0.join(path);
    let mut receipt = read(&file);
    change(&mut receipt);
    fs::write(file, serde_json::to_vec(&receipt).unwrap()).unwrap();
    assert!(
        replay_fixture_receipt(&scratch.0).is_err(),
        "accepted tampered {}",
        path.display()
    );
}

fn rejects_event_versions(source: &Path) {
    let scratch = Scratch::copy(source);
    replay_fixture_receipt(&scratch.0).expect("unmodified receipt copy must pass");
    let file = scratch.0.join("events.jsonl");
    let original = fs::read_to_string(&file).unwrap();
    let mut events: Vec<Value> = original
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let start = events
        .iter()
        .position(|event| event["kind"] == "run_start")
        .expect("CLI fixture has a run_start event");
    let unsupported = crate::json::RUN_EVENT_SCHEMA_VERSION + 1;
    for version in [None, Some(json!(unsupported))] {
        let event = events[start].as_object_mut().unwrap();
        if let Some(version) = version {
            event.insert("schema_version".into(), version);
        } else {
            event.remove("schema_version");
        }
        let body = events.iter().map(Value::to_string).collect::<Vec<_>>();
        fs::write(&file, body.join("\n") + "\n").unwrap();
        let error = replay_fixture_receipt(&scratch.0).unwrap_err();
        assert!(error.contains("schema_version"), "{error}");
    }
}

#[test]
#[ignore = "requires saved loopback CLI fixtures in DESLOP_NATIVE_RECEIPT_TEST_DIR"]
fn real_native_cli_receipts() {
    let root = std::path::PathBuf::from(
        std::env::var_os("DESLOP_NATIVE_RECEIPT_TEST_DIR").expect("fixture directory"),
    );
    verify_native_receipts(|name| root.join(name).join("run"));
}

/// Replay the loopback scenarios and reject altered copies of their receipts.
pub fn verify_native_receipts(run_for: impl Fn(&str) -> std::path::PathBuf) {
    for (name, expected_status, expected_scope, edited) in [
        ("clean-source", "PASS", "full", false),
        ("writer-edit", "PASS", "full", true),
        ("fresh-style-rejection", "PASS", "full", true),
        ("large-integer-counts", "PASS", "full", false),
        ("mixed-markdown-edit", "PASS", "document", true),
    ] {
        let run = run_for(name);
        let eval = read(&run.join("evaluation.json"));
        assert_eq!(eval["returned_text"]["status"], expected_status, "{name}");
        let binding = &eval["metadata"]["native_final_score_receipt"];
        assert_eq!(binding["audit_scope"], expected_scope, "{name}");
        assert_eq!(
            binding["evidence_origin"], "typesafe_rust_fixture",
            "{name}"
        );
        assert_eq!(
            binding["source_hash"] != binding["candidate_hash"],
            edited,
            "{name}"
        );
        replay_fixture_receipt(&run).unwrap_or_else(|error| panic!("{name}: {error}"));
        println!(
            "{name}: replayed diagnostic {expected_scope} binding and typed scores ({expected_status})"
        );
    }

    rejects_event_versions(&run_for("clean-source"));
    let multi = run_for("mixed-markdown-edit");
    rejects(&multi, Path::new("evaluation.json"), |eval| {
        eval["metadata"]["native_final_score_receipt"]["local_scores"]["voice"] = json!(0.032);
    });
    rejects(&multi, Path::new("evaluation.json"), |eval| {
        eval["metadata"]["native_final_score_receipt"]["candidate_hash"] = json!("0".repeat(64));
    });
    rejects(&multi, Path::new("evaluation.json"), |eval| {
        eval["metadata"]["scoring_context"]["semantic_audit_version"] = json!("unknown");
    });
    rejects(&multi, Path::new("evaluation.json"), |eval| {
        eval["metadata"]["native_final_score_receipt"]["payload_version"] = json!(99);
    });
    rejects(&multi, Path::new("history.json"), |history| {
        history["units"][0]["scores"]["voice"] = json!(0.031);
    });
    let request_folder = multi.join("requests");
    let (request, _) = fs::read_dir(request_folder)
        .unwrap()
        .filter_map(|entry| {
            let filename = entry.unwrap().file_name();
            let path = Path::new("requests").join(filename);
            (path.to_string_lossy().ends_with("-request.json")).then(|| {
                let request = read(&multi.join(&path));
                (path, request)
            })
        })
        .find(|(_, value)| value["score_binding"]["stage"] == "final_verification")
        .expect("fresh style request");
    rejects(&multi, &request, |packet| {
        packet["state"]["text"] = json!("Unrelated candidate prose.");
    });
    rejects(&multi, &request, |packet| {
        packet["payload_version"] = json!(99);
    });
}
