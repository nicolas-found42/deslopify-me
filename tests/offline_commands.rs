//! Public command contracts exercised from a working directory outside the checkout.
use serde_json::{Value, json};
use std::{fs, io, path::PathBuf, process::Command};
use uuid::Uuid;

struct WorkingDir(PathBuf);

impl WorkingDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("deslop-commands-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn command(&self, binary: &str, args: &[&str]) -> Command {
        let mut command = Command::new(binary);
        command
            .args(args)
            .current_dir(&self.0)
            .env_clear()
            .env("HOME", &self.0)
            .env("NO_COLOR", "1");
        command
    }

    fn run(&self, binary: &str, args: &[&str], code: i32) -> String {
        let output = self.command(binary, args).output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{binary} {args:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.0.join(name)).unwrap()).unwrap()
    }
}

impl Drop for WorkingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn help_advertises_each_installed_command() {
    let dir = WorkingDir::new();
    for (name, binary) in [
        ("deslop", env!("CARGO_BIN_EXE_deslop")),
        ("deslop-observe", env!("CARGO_BIN_EXE_deslop-observe")),
        ("deslop-bench", env!("CARGO_BIN_EXE_deslop-bench")),
        ("deslop-calibrate", env!("CARGO_BIN_EXE_deslop-calibrate")),
        (
            "deslop-make-battery",
            env!("CARGO_BIN_EXE_deslop-make-battery"),
        ),
        (
            "deslop-corpus-floors",
            env!("CARGO_BIN_EXE_deslop-corpus-floors"),
        ),
    ] {
        let help = dir.run(binary, &["--help"], 0);
        assert!(help.starts_with(&format!("usage: {name} ")), "{help}");
    }
}

#[test]
fn offline_preservation_identifies_changed_numbers() {
    let dir = WorkingDir::new();
    fs::write(dir.0.join("source.txt"), "The study enrolled 42 students.").unwrap();
    fs::write(dir.0.join("edited.txt"), "The study enrolled 43 students.").unwrap();
    for (candidate, code, passed) in [("source.txt", 0, true), ("edited.txt", 1, false)] {
        let output = dir.run(
            env!("CARGO_BIN_EXE_deslop"),
            &[candidate, "--check-against", "source.txt"],
            code,
        );
        let result: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(result["deterministic_checks_passed"], passed);
        assert_eq!(result["problems"].as_array().unwrap().is_empty(), passed);
    }
}

#[test]
fn closed_stdout_preserves_command_exit_and_diagnostic() {
    let dir = WorkingDir::new();
    fs::write(dir.0.join("events.jsonl"), "").unwrap();
    fs::write(dir.0.join("source.txt"), "The study enrolled 42 students.").unwrap();
    let observe = env!("CARGO_BIN_EXE_deslop-observe");
    let diagnostic = "Cannot flush standard output: Broken pipe\n";
    for (binary, args, status, stderr) in [
        (observe, &["--help"][..], 120, diagnostic),
        (observe, &["report", "."][..], 1, ""),
        (observe, &["report", "--json", "."][..], 120, diagnostic),
        (
            env!("CARGO_BIN_EXE_deslop"),
            &["source.txt", "--check-against", "source.txt"][..],
            120,
            diagnostic,
        ),
    ] {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let output = dir.command(binary, args).stdout(writer).output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{binary} {args:?}");
        assert_eq!(output.stderr, stderr.as_bytes(), "{binary} {args:?}");
    }
}

#[test]
fn diagnostic_evidence_cannot_promote_policy() {
    let dir = WorkingDir::new();
    fs::write(
        dir.0.join("cases.jsonl"),
        include_bytes!("fixtures/calibration-diagnostic.jsonl"),
    )
    .unwrap();
    dir.run(
        env!("CARGO_BIN_EXE_deslop-calibrate"),
        &[
            "cases.jsonl",
            "--out",
            "report.json",
            "--diagnostic",
            "--max-false-accept",
            "0.05",
            "--max-false-reject",
            "0.10",
        ],
        0,
    );
    let report = dir.json("report.json");
    assert_eq!(report["status"], "diagnostic_only");

    let battery = env!("CARGO_BIN_EXE_deslop-make-battery");
    dir.run(battery, &["--out", "battery.json"], 0);
    let original = dir.json("battery.json");
    assert_eq!(original["parameters"].as_array().unwrap().len(), 31);
    dir.run(
        battery,
        &["--calibration", "report.json", "--out", "battery.json"],
        1,
    );
    assert_eq!(dir.json("battery.json"), original);
}

#[test]
fn floors_read_saved_corpus_scores() {
    let dir = WorkingDir::new();
    let mut rows = String::new();
    for i in 0..10 {
        for (kind, base) in [("human", 0.5), ("ai", 0.1), ("edited", 0.2)] {
            rows.push_str(
                &json!({
                    "key": format!("{kind}:{i:016x}"), "kind": kind, "group": "sample",
                    "pair": i.to_string(), "scores": {"voice": base + f64::from(i) / 30.0}
                })
                .to_string(),
            );
            rows.push('\n');
        }
    }
    fs::write(dir.0.join("scores.jsonl"), rows).unwrap();
    dir.run(
        env!("CARGO_BIN_EXE_deslop-corpus-floors"),
        &["floors", "--scores", "scores.jsonl", "--out", "floors.json"],
        0,
    );
    let result = dir.json("floors.json");
    assert_eq!(result["counts"]["human"], 10);
    assert_eq!(result["counts"]["ai"], 10);
    assert!(result["parameters"]["voice"]["floor"].as_f64().unwrap() > 0.0);
}
