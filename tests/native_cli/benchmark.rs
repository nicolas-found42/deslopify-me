use super::*;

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
    fs::write(&progress, serde_json::to_vec(&checkpoint).unwrap()).unwrap();

    let report = case.join("observe.txt");
    fs::remove_file(&report).unwrap();
    fs::create_dir(&report).unwrap();
    assert_ne!(wait(bench().arg("--resume").arg(&root), &scratch.0), 0);
    assert_eq!(read_json(progress), checkpoint);
    fs::remove_dir(&report).unwrap();

    assert_eq!(
        wait(bench().arg("--resume").arg(&root), &scratch.0),
        0,
        "{}",
        fs::read_to_string(scratch.0.join("stderr")).unwrap()
    );
    assert!(report.is_file());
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
