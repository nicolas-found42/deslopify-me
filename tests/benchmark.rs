use std::{fs, process::Command};

use serde_json::Value;

mod support;
use support::Scratch;

#[test]
fn rejects_invalid_case_selections_before_creating_a_run() {
    let dir = Scratch::new("benchmark-selection");
    for (extra, diagnostic) in [
        (&["--ids", "no-such-case"][..], "no-such-case"),
        (&["--ids", "h-bullets,no-such-case"][..], "no-such-case"),
        (&["--ids", ""][..], "--ids"),
        (&["--parallel", "0"][..], "--parallel"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_deslop-bench"))
            .current_dir(&dir.0)
            .env_remove("OPENROUTER_API_KEY")
            .args(["--set", "heldout"])
            .args(extra)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(diagnostic), "{stderr}");
        assert!(!dir.0.join("bench").exists());
    }
}

#[test]
fn observer_reads_legacy_benchmark_with_nonfinite_values() {
    let dir = Scratch::new("benchmark-legacy");
    fs::create_dir(dir.0.join("h-bullets")).unwrap();
    fs::write(dir.0.join("h-bullets/events.jsonl"), "").unwrap();
    fs::write(
        dir.0.join("results.json"),
        include_str!("fixtures/benchmark-results-legacy.json"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_deslop-observe"))
        .current_dir(&dir.0)
        .args(["report", "--json", "."])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let cases: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cases["h-bullets"]["outcome"], "A quoted \"NaN\" is text.");
}
