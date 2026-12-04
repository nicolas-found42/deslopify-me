// Run as an integration test in the frozen checkout. The snapshot is printed on stdout.
use deslopify_me::{battery, engine::Config, preservation, spec};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn frozen_observations() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let mut checks = serde_json::Map::new();
    for (id, source, candidate) in [
        (
            "unmatched",
            "An open ` here.\n\nOld prose.\n\nAnother ` here.",
            "An open ` here.\n\nNew prose.\n\nAnother ` here.",
        ),
        (
            "list_fence",
            "- item\n\n  ```txt\n  fixed\n\nOld prose.\n",
            "- item\n\n  ```txt\n  fixed\n\nNew prose.\n",
        ),
        (
            "even_escape",
            r"Note \\`fixed` here.",
            r"Note \\`changed` here.",
        ),
        ("inline", "Note `fixed` here.", "Note `changed` here."),
        (
            "nested_link",
            "See [the [full] doc](https://example.org).",
            "See [the [short] doc](https://example.org).",
        ),
        (
            "escaped_label",
            r"See [the \] doc](https://example.org).",
            r"See [the \] guide](https://example.org).",
        ),
        (
            "frontmatter",
            "---\ntitle: earlier\n\n---\n\nBody.\n",
            "---\ntitle: later\n\n---\n\nBody.\n",
        ),
        (
            "html_comment",
            "Note <!-- fixed --> here.",
            "Note <!-- changed --> here.",
        ),
        (
            "html_code",
            "Note <code>fixed</code> here.",
            "Note <code>changed</code> here.",
        ),
        ("math", "Use $x+y$ here.", "Use $x-y$ here."),
        (
            "redaction",
            "Witness A [REDACTED] spoke.",
            "Witness A spoke.",
        ),
        (
            "unit",
            "The sample weighed 8 mg.",
            "The sample weighed 8 g.",
        ),
        ("comparison", "The risk was <5%.", "The risk was >5%."),
        ("decimal", "The offset was -0.07.", "The offset was -0.08."),
        (
            "exponent",
            "The coefficient was 3e-4.",
            "The coefficient was 3e-5.",
        ),
    ] {
        fs::write(directory.join("source.md"), source).unwrap();
        fs::write(directory.join("candidate.md"), candidate).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_deslop"))
            .env_clear()
            .env("HOME", directory)
            .current_dir(directory)
            .args(["candidate.md", "--check-against", "source.md"])
            .output()
            .unwrap();
        checks.insert(
            id.into(),
            json!({
                "exit": output.status.code(),
                "result": serde_json::from_slice::<Value>(&output.stdout).unwrap()
            }),
        );
    }
    let mut audits = serde_json::Map::new();
    for (id, source) in [
        ("contrast", "The file is not encrypted but compressed."),
        ("negation", "The file is compressed and is not encrypted."),
        (
            "condition",
            "The file opens only if verified but remains locked otherwise.",
        ),
        ("attribution", "Per the vendor, the file is compressed."),
        (
            "technical",
            "Robust regression reduced the effect of outliers.",
        ),
    ] {
        let (state, questions) =
            preservation::audit_request(source, "The file is compressed.", "full").unwrap();
        audits.insert(
            id.into(),
            json!({
                "ids": questions.keys().collect::<Vec<_>>(),
                "filler": state["original_passage_filler"]
            }),
        );
    }
    let mut findings = serde_json::Map::new();
    for (id, source, allow) in [
        (
            "code_gap",
            "In the digital `lookup()` landscape, we test.",
            "",
        ),
        ("paragraph_gap", "In the digital\n\nlandscape, we test.", ""),
        ("positive", "In the digital landscape, we test.", ""),
        (
            "allow_phrase",
            "Robust regression works. Our robust platform leads.",
            "robust regression",
        ),
    ] {
        findings.insert(
            id.into(),
            json!(spec::findings(source, &[allow.to_owned()], "general")),
        );
    }
    let mut bench = serde_json::Map::new();
    for (id, args) in [
        ("empty", vec!["--ids", "no-such-case"]),
        ("zero", vec!["--ids", "h-bullets", "--parallel", "0"]),
    ] {
        let work = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_deslop-bench"))
            .env_clear()
            .env("HOME", work.path())
            .env("OPENROUTER_API_KEY", "unused-loopback-fixture")
            .current_dir(work.path())
            .args(args)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let exit = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break json!(status.code());
            }
            if start.elapsed() > std::time::Duration::from_secs(2) {
                child.kill().unwrap();
                child.wait().unwrap();
                break json!("timed_out");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        bench.insert(
            id.into(),
            json!({"exit":exit,"created_run_root":work.path().join("bench").exists()}),
        );
    }
    let config = Config::default();
    println!(
        "BEGIN SNAPSHOT\n{}\nEND SNAPSHOT",
        serde_json::to_string_pretty(&json!({
            "config": config.state_metadata(),
            "temperatures": config.temp_range,
            "engine_seed": config.seed,
            "reasoning_effort_overrides": config.writer_reasoning_effort,
            "policy": {
                "bundled_manifest": battery::manifest_hash(battery::bundled()),
                "effective_manifest": battery::manifest_hash(battery::installed()),
                "bundled_rubric": battery::rubric_hash(battery::bundled()),
                "effective_rubric": battery::rubric_hash(battery::installed())
            },
            "offline_cli":checks,"audit":audits,"findings":findings,"benchmark_cli":bench
        }))
        .unwrap()
    );
}
