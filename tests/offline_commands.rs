//! Public command contracts exercised from a working directory outside the checkout.
use serde_json::{Value, json};
use std::{fs, io, process::Command};

mod support;
use support::Scratch;

impl Scratch {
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

#[test]
fn help_advertises_each_installed_command() {
    let dir = Scratch::new("commands");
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
    let dir = Scratch::new("commands");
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
fn offline_preservation_checks_indented_code_and_underlined_headings() {
    let dir = Scratch::new("markdown-blocks");
    let deslop = env!("CARGO_BIN_EXE_deslop");
    for (source, changed, kind) in [
        (
            "notes\n=====\n\nA paragraph.\n",
            "guide\n=====\n\nA paragraph.\n",
            "heading",
        ),
        (
            "Intro.\n\n    printf x\n",
            "Intro.\n\n    printf y\n",
            "code",
        ),
        ("Intro.\n\n\tprintf x\n", "Intro.\n\n\tprintf y\n", "code"),
        ("Intro.\n\n    printf x\n", "Intro.\n\n\tprintf x\n", "code"),
    ] {
        fs::write(dir.0.join("source.md"), source).unwrap();
        fs::write(dir.0.join("edited.md"), changed).unwrap();
        let args = ["edited.md", "--check-against", "source.md"];
        assert!(dir.run(deslop, &args, 1).contains(&format!("({kind})")));
        dir.run(deslop, &["source.md", "--check-against", "source.md"], 0);
    }
}

#[test]
fn offline_markdown_protection_follows_source_boundaries() {
    let dir = Scratch::new("markdown-boundaries");
    let deslop = env!("CARGO_BIN_EXE_deslop");
    for (source, before, after, kind) in [
        (r"é \\`fixed` here. More prose.", "fixed", "changed", "code"),
        (
            "é `fixed\r\n   bytes` here. More prose.",
            "fixed",
            "changed",
            "code",
        ),
        (
            "é [the [full] doc](https://example.org). More prose.",
            "full",
            "brief",
            "link",
        ),
        (
            r"é [the \] doc](https://example.org). More prose.",
            "doc",
            "guide",
            "link",
        ),
        (
            "é [![alt](x.png)](/path). More prose.",
            "alt",
            "caption",
            "link",
        ),
        (
            "é [a `fixed` label](/path). More prose.",
            "label",
            "caption",
            "link",
        ),
        (
            "See [the source][ref]. More prose.\n\n[ref]: /fixed \"source\"\n",
            "/fixed",
            "/changed",
            "link",
        ),
        (
            "See https://example.org/fixed alongside more prose.",
            "/fixed",
            "/changed",
            "url",
        ),
        (
            "| key | value |\n| --- | --- |\n| a | fixed |\n\nMore prose.",
            "fixed",
            "changed",
            "table",
        ),
        (
            "He said “use the fixed key.” More prose.",
            "fixed",
            "changed",
            "quotation",
        ),
        ("Title\n=====\n\nMore prose.", "Title", "Guide", "heading"),
        (
            "More prose.\r\n\r\n```text\r\nfixed\r\n```\r\n",
            "text\r\nfixed",
            "text\nfixed",
            "code",
        ),
        (
            "- item\n\n  ```text\n  fixed\n\nMore prose.\n",
            "fixed",
            "changed",
            "code",
        ),
        (
            "> ```text\n> fixed\n\nMore prose.\n",
            "fixed",
            "changed",
            "quotation",
        ),
        (
            "More prose.\n\n```text\nfixed\n",
            "fixed",
            "changed",
            "code",
        ),
    ] {
        fs::write(dir.0.join("source.md"), source).unwrap();
        fs::write(dir.0.join("edited.md"), source.replace(before, after)).unwrap();
        let args = ["edited.md", "--check-against", "source.md"];
        assert!(
            dir.run(deslop, &args, 1).contains(&format!("({kind})")),
            "{source:?}"
        );
        fs::write(dir.0.join("edited.md"), source.replace("prose", "writing")).unwrap();
        dir.run(deslop, &args, 0);
        let units = deslopify_me::units::split_units(source, 3).unwrap();
        let parts: Vec<_> = units.iter().map(|unit| unit.text.clone()).collect();
        assert_eq!(
            deslopify_me::units::join_units(&parts, &units).unwrap(),
            source
        );
    }
    for source in [
        "A stray ` opens.\n\nMore prose.\n\nAnother stray `.",
        r"A literal \`More prose` only.",
    ] {
        fs::write(dir.0.join("source.md"), source).unwrap();
        fs::write(dir.0.join("edited.md"), source.replace("prose", "writing")).unwrap();
        dir.run(deslop, &["edited.md", "--check-against", "source.md"], 0);
    }
}

#[test]
fn offline_explicit_markup_and_quantities_are_exact() {
    let dir = Scratch::new("exact-markup");
    let deslop = env!("CARGO_BIN_EXE_deslop");
    let scenarios = [
        (
            "---\r\ntitle: draft\r\n\r\n---\r\n\r\nMore prose.\r\n",
            "draft",
            "revision",
            "frontmatter",
        ),
        (
            "Note <!-- sample --> here. More prose.",
            "sample",
            "replacement",
            "html_comment",
        ),
        (
            "<!-- sample\r\ncontent -->\r\n\r\nMore prose.\r\n",
            "sample",
            "replacement",
            "html_comment",
        ),
        (
            "Note <code class='test'>sample</code> here. More prose.",
            "sample",
            "replacement",
            "code",
        ),
        (
            "<pre>\n<code>sample</code>\n</pre>\n\nMore prose.\n",
            "sample",
            "replacement",
            "code",
        ),
        ("Use $x+y$ here. More prose.", "x+y", "x-y", "math"),
        ("$$x+y$$\n\nMore prose.\n", "x+y", "x-y", "math"),
        (
            "The witness [REDACTED] spoke. More prose.",
            "[REDACTED]",
            "[removed]",
            "redaction",
        ),
        (
            "The witness [NAME WITHHELD] spoke. More prose.",
            "[NAME WITHHELD]",
            "[removed]",
            "redaction",
        ),
        (
            "The dose is 8 mg and 8 mg. More prose.",
            "8 mg and",
            "8 g and",
            "8 mg",
        ),
        (
            "The dose is 8 grams. More prose.",
            "8 grams",
            "8 milligrams",
            "8 grams",
        ),
        (
            "The dose is 8\r\nmg. More prose.",
            "8\r\nmg",
            "8\r\ng",
            "8\r\nmg",
        ),
        (
            "The bound is &lt;5%. More prose.",
            "&lt;5%",
            "&gt;5%",
            "&lt;5%",
        ),
        ("The risk is <5%. More prose.", "<5%", ">5%", "<5%"),
        ("The limit is 1 g. More prose.", "1 g", "1000 mg", "1 g"),
        (
            "The tolerance is -0.5e-3 mm. More prose.",
            "-0.5e-3 mm",
            "-0.5e-4 mm",
            "-0.5e-3 mm",
        ),
        (
            "The range is 1–3 kg. More prose.",
            "1–3 kg",
            "1 or 3 kg",
            "1–3 kg",
        ),
    ];
    for profile in ["general", "academic"] {
        for (source, before, after, diagnostic) in scenarios {
            fs::write(dir.0.join("source.md"), source).unwrap();
            fs::write(dir.0.join("edited.md"), source.replacen(before, after, 1)).unwrap();
            let args = [
                "edited.md",
                "--check-against",
                "source.md",
                "--profile",
                profile,
            ];
            let output = dir.run(deslop, &args, 1);
            let result: Value = serde_json::from_str(&output).unwrap();
            assert!(
                result["problems"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|problem| { problem.as_str().unwrap().contains(diagnostic) }),
                "{source:?}: {output}"
            );
            fs::write(dir.0.join("edited.md"), source.replace("prose", "writing")).unwrap();
            dir.run(deslop, &args, 0);
        }
        for (source, before, after) in [
            ("---\r\n\r\nMore prose.\r\n", "prose", "writing"),
            ("A title\r\n---\r\n\r\nMore prose.\r\n", "prose", "writing"),
            (
                "The fee is $5 for a form and $10 for both.\n",
                "form",
                "copy",
            ),
            (r"Use \$x+y\$ in the example.", "x+y", "x-y"),
            ("See [ordinary brackets] in this note.", "ordinary", "plain"),
            (r"See \[REDACTED] in this note.", "in this note", "below"),
            (
                "The dose is 8 across examples.\n\nmg denotes a unit.",
                "mg denotes",
                "g denotes",
            ),
            ("The log records 8 `fixed` mg here.", "mg here", "g here"),
            ("Use a digital&#32;landscape reference.", "&#32;", " "),
            ("Use 8 grams of powder.", "powder", "material"),
        ] {
            fs::write(dir.0.join("source.md"), source).unwrap();
            fs::write(dir.0.join("edited.md"), source.replace(before, after)).unwrap();
            dir.run(
                deslop,
                &[
                    "edited.md",
                    "--check-against",
                    "source.md",
                    "--profile",
                    profile,
                ],
                0,
            );
        }
    }
}

#[test]
fn output_cannot_overwrite_run_records() {
    let dir = Scratch::new("output-collision");
    let deslop = env!("CARGO_BIN_EXE_deslop");
    let source = "```text\r\nprotected only\r\n```\r\n";
    fs::write(dir.0.join("source.md"), source).unwrap();
    let run = |folder: &str, output: &str| {
        dir.command(
            deslop,
            &[
                "source.md",
                "--writers",
                "openrouter:fixture",
                "--profile",
                "academic",
                "--out-dir",
                folder,
                "--output",
                output,
            ],
        )
        .env("OPENROUTER_API_KEY", "fixture-only")
        .output()
        .unwrap()
    };
    run("ordinary", "draft.md");
    assert_eq!(fs::read_to_string(dir.0.join("draft.md")).unwrap(), source);
    let events = fs::read_to_string(dir.0.join("ordinary/events.jsonl")).unwrap();
    let first: Value = serde_json::from_str(events.lines().next().unwrap()).unwrap();
    assert_eq!(first["profile"], "academic");
    let result = run("collision", "collision/./evaluation.json");
    assert!(String::from_utf8_lossy(&result.stderr).contains("reserved run record"));
    assert!(dir.json("collision/evaluation.json").is_object());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("alias/events.jsonl", dir.0.join("event-link")).unwrap();
        let result = run("alias", "event-link");
        assert!(String::from_utf8_lossy(&result.stderr).contains("reserved run record"));
        assert!(
            fs::read_to_string(dir.0.join("alias/events.jsonl"))
                .unwrap()
                .lines()
                .all(|line| serde_json::from_str::<Value>(line).is_ok())
        );
    }
}

#[test]
fn observer_counts_writer_work_separately_from_edit_attempts() {
    let dir = Scratch::new("observer-writer-count");
    let path = dir.0.join("events.jsonl");
    let records = [
        json!({"kind":"run_start", "t":0, "ts":100, "schema_version":1}),
        json!({"kind":"try", "t":1, "ts":101, "iteration":1, "k":1, "outcome":"no_variant", "model":"fixture"}),
        json!({"kind":"try", "t":2, "ts":102, "iteration":1, "k":2, "outcome":"duplicate", "model":"fixture", "stages":{"checks":0.1}}),
        json!({"kind":"try", "t":3, "ts":103, "iteration":1, "k":3, "outcome":"scored", "model":"fixture", "stages":{"writer":0.0}}),
        json!({"kind":"try", "t":4, "ts":104, "iteration":1, "k":4, "outcome":"writer_other", "model":"fixture", "stages":{"writer":0.1}}),
        json!({"kind":"try", "t":5, "ts":105, "iteration":1, "k":5, "outcome":"scored", "model":"fixture", "writer_calls":2, "writer_ok":2}),
    ];
    fs::write(
        path,
        records.map(|record| record.to_string()).join("\n") + "\n",
    )
    .unwrap();
    let report = dir.run(
        env!("CARGO_BIN_EXE_deslop-observe"),
        &["report", "events.jsonl", "--json"],
        0,
    );
    let report: Value = serde_json::from_str(&report).unwrap();
    let run = report.as_object().unwrap().values().next().unwrap();
    assert_eq!(run["tries"], 5);
    assert_eq!(run["writer_calls"], 4);
    assert_eq!(run["writer_ok"], 3);
    assert_eq!(run["writers"]["fixture"]["calls"], 4);
}

#[test]
fn closed_stdout_preserves_command_exit_and_diagnostic() {
    let dir = Scratch::new("commands");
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
fn observer_reports_only_the_current_event_format() {
    let dir = Scratch::new("observe");
    let observe = env!("CARGO_BIN_EXE_deslop-observe");
    let path = dir.0.join("events.jsonl");
    for header in [
        json!({"kind": "log", "t": 0, "ts": 100, "msg": "PASS: old log"}),
        json!({"kind": "run_start", "t": 0, "ts": 100}),
        json!({"kind": "run_start", "t": 0, "ts": 100, "schema_version": 2}),
    ] {
        fs::write(&path, format!("{header}\n")).unwrap();
        let result = dir
            .command(observe, &["report", "events.jsonl", "--json"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("schema_version"));
    }

    let header = json!({"kind": "run_start", "t": 0, "ts": 100, "schema_version": 1});
    fs::write(&path, format!("{header}\n{{")).unwrap();
    let result = dir
        .command(observe, &["report", "events.jsonl", "--json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("invalid run event on line 2"));
}

#[test]
fn observer_uses_structured_writer_failures_and_keeps_the_terminal_round() {
    let dir = Scratch::new("observe");
    let observe = env!("CARGO_BIN_EXE_deslop-observe");
    let path = dir.0.join("events.jsonl");
    let start = json!({"kind": "run_start", "t": 0, "ts": 100, "schema_version": 1});
    let cancelled = json!({"kind": "round", "t": 1, "ts": 101, "iteration": 1, "tries": 1,
        "cut": true, "outcomes": {"cancelled": 1}});
    let log = json!({"kind": "log", "t": 2, "ts": 102,
        "msg": "no writer call got through in round 1"});
    let end = json!({"kind": "run_end", "t": 3, "ts": 103, "status": "stopped",
        "outcome_code": "INCOMPLETE", "success": false, "outcome": "Stopped."});
    let read = |events: &[&Value]| {
        let mut records = String::new();
        for event in events {
            records.push_str(&format!("{event}\n"));
        }
        fs::write(&path, records).unwrap();
        let output = dir.run(observe, &["report", "events.jsonl", "--json"], 0);
        let runs: Value = serde_json::from_str(&output).unwrap();
        runs.as_object().unwrap().values().next().unwrap().clone()
    };
    let cut = read(&[&start, &cancelled, &log, &end]);
    assert_eq!(cut["verdict"], "valid");
    assert_eq!(cut["reasons"], json!([]));

    let unreachable = json!({"kind": "writers_unreachable", "t": 2, "ts": 102,
        "iteration": 2, "terminal": true, "tries": 1});
    let unavailable = read(&[&start, &cancelled, &unreachable, &end]);
    assert_eq!(unavailable["verdict"], "invalid");
    assert_eq!(unavailable["rounds"], 2);
    assert_eq!(unavailable["round_table"][1]["iteration"], 2);
    assert_eq!(unavailable["round_table"][1]["writers_unreachable"], true);
    assert!(
        unavailable["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("rounds with no writer call through: [2]"))
    );

    let exhausted = json!({"kind": "writers_exhausted", "t": 2, "ts": 102, "iteration": 1});
    let unavailable = read(&[&start, &exhausted, &end]);
    assert_eq!(unavailable["verdict"], "invalid");
}

#[test]
fn diagnostic_evidence_cannot_promote_policy() {
    let dir = Scratch::new("commands");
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

const CORPUS_FLOORS: &str = env!("CARGO_BIN_EXE_deslop-corpus-floors");
const DERIVE_FLOORS: &[&str] = &["floors", "--scores", "scores.jsonl", "--out", "floors.json"];
const SCORE_CORPUS: &[&str] = &["score", "--out", "scores.jsonl"];

fn passage(label: &str, second_half: bool) -> String {
    use deslopify_me::battery::text_hash;

    (0..)
        .map(|salt| format!("{label} {salt} {}", "word ".repeat(150)))
        .find(|text| {
            let parity = u8::from_str_radix(&text_hash(text)[14..16], 16).unwrap() % 2;
            parity == u8::from(second_half)
        })
        .unwrap()
}

fn corpus_fixture(dir: &Scratch) -> Vec<Value> {
    use deslopify_me::battery::{canonical_digest, installed, text_hash};
    use parquet::data_type::{ByteArray, ByteArrayType};
    use parquet::file::writer::SerializedFileWriter;
    use parquet::schema::parser::parse_message_type;
    use std::sync::Arc;

    let root = dir.0.join("data/external");
    fs::create_dir_all(root.join("mage")).unwrap();
    fs::create_dir_all(root.join("beemo")).unwrap();
    let human_a = passage("human a", false);
    let human_b = passage("human b", true);
    let ai_a = passage("model a", false);
    let ai_b = passage("model b", true);
    // The same edited text is evaluated twice against different original texts.
    let edit = passage("edited", true);
    fs::write(
        root.join("mage/train.csv"),
        format!("label,text,src\n1,{human_a},sample_one\n1,{human_b},sample_two\n"),
    )
    .unwrap();
    for split in ["valid", "test"] {
        fs::write(root.join(format!("mage/{split}.csv")), "label,text,src\n").unwrap();
    }

    let schema = Arc::new(
        parse_message_type(
            "message test {
                REQUIRED BYTE_ARRAY model_output (UTF8);
                REQUIRED BYTE_ARRAY human_edits (UTF8);
                REQUIRED BYTE_ARRAY id (UTF8);
                REQUIRED BYTE_ARRAY category (UTF8);
            }",
        )
        .unwrap(),
    );
    let file = fs::File::create(root.join("beemo/train-00000-of-00001.parquet")).unwrap();
    let mut writer = SerializedFileWriter::new(file, schema, Default::default()).unwrap();
    let mut group = writer.next_row_group().unwrap();
    for values in [
        [&*ai_a, &*ai_b, &*ai_a],
        [&*edit, &*edit, &*edit],
        ["first", "second", "first"],
        ["sample", "sample", "sample"],
    ] {
        let mut column = group.next_column().unwrap().unwrap();
        column
            .typed::<ByteArrayType>()
            .write_batch(&values.map(ByteArray::from), None, None)
            .unwrap();
        column.close().unwrap();
    }
    group.close().unwrap();
    writer.close().unwrap();

    let missing_key = dir.command(CORPUS_FLOORS, SCORE_CORPUS).output().unwrap();
    assert_eq!(missing_key.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_key.stderr).contains("OPENROUTER_API_KEY"));
    let header = dir.json("scores.jsonl");
    let study_hash = canonical_digest(&header["corpus_score_manifest"]);
    let score = |kind: &str, text: &str, source: &str, pair: Option<&str>, probability: f64| {
        let scores: serde_json::Map<String, Value> = installed()
            .iter()
            .filter(|param| matches!(param.kind.as_str(), "jev" | "score" | "hybrid"))
            .map(|param| (param.id.clone(), json!(probability)))
            .collect();
        json!({
            "study_hash": study_hash,
            "sample": {
                "kind": kind, "group": "sample", "pair": pair,
                "split": (kind == "human").then_some("train"),
                "text_hash": text_hash(text), "source_hash": text_hash(source),
                "words": text.split_whitespace().count()
            },
            "scores": scores, "cost": 0.0
        })
    };
    vec![
        header,
        score("human", &human_a, &human_a, None, 0.50),
        score("human", &human_b, &human_b, None, 0.40),
        score("ai", &ai_a, &ai_a, Some("first"), 0.20),
        score("ai", &ai_b, &ai_b, Some("second"), 0.20),
        score("edited", &edit, &ai_a, Some("first"), 0.70),
        score("edited", &edit, &ai_b, Some("second"), 0.70),
    ]
}

fn write_scores(dir: &Scratch, rows: &[Value]) -> String {
    let contents = rows
        .iter()
        .map(|row| format!("{row}\n"))
        .collect::<String>();
    fs::write(dir.0.join("scores.jsonl"), &contents).unwrap();
    contents
}

#[test]
fn floors_read_saved_corpus_scores() {
    let dir = Scratch::new("commands");
    let rows = corpus_fixture(&dir);
    let saved = write_scores(&dir, &rows);
    dir.run(CORPUS_FLOORS, SCORE_CORPUS, 0);
    assert_eq!(
        fs::read_to_string(dir.0.join("scores.jsonl")).unwrap(),
        saved
    );
    dir.run(CORPUS_FLOORS, DERIVE_FLOORS, 0);
    let result = dir.json("floors.json");
    assert_eq!(
        result["counts"],
        json!({"human": 2, "human_A": 1, "human_B": 1, "ai": 2, "pairs": 2})
    );
    let voice = &result["parameters"]["voice"];
    assert_eq!(voice["floor"], 0.50);
    assert_eq!(voice["human_false_reject_B"], 1.0);
    assert_eq!(voice["expert_edit_mean_delta"], 0.50);
    assert_eq!(
        result["held_out_pass_all_B"],
        json!({"human": 0.0, "ai": 0.0, "edited": 1.0})
    );
    assert_eq!(
        result["study_coverage"],
        json!({"selected": 6, "scored": 6})
    );

    write_scores(&dir, &rows[..rows.len() - 1]);
    dir.run(CORPUS_FLOORS, DERIVE_FLOORS, 0);
    let result = dir.json("floors.json");
    assert_eq!(result["counts"]["pairs"], 1);
    assert_eq!(
        result["study_coverage"],
        json!({"selected": 6, "scored": 5})
    );
}

fn reject_scores(dir: &Scratch, args: &[&str], diagnostic: &str) {
    let output = dir.command(CORPUS_FLOORS, args).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(diagnostic), "{args:?}\n{stderr}");
    assert!(!stderr.contains("OPENROUTER_API_KEY"));
    assert!(!dir.0.join("floors.json").exists());
}

#[test]
fn floors_and_resume_reject_unbound_or_stale_scores() {
    use deslopify_me::battery::text_hash;

    let dir = Scratch::new("commands");
    reject_scores(
        &dir,
        &["score", "--out", "scores.jsonl", "--concurrency", "0"],
        "Corpus scoring concurrency must be positive",
    );
    assert!(!dir.0.join("scores.jsonl").exists());
    let rows = corpus_fixture(&dir);
    let reject_both = |expected| {
        let path = dir.0.join("scores.jsonl");
        let saved = fs::read(&path).unwrap();
        reject_scores(&dir, DERIVE_FLOORS, expected);
        reject_scores(&dir, SCORE_CORPUS, expected);
        assert_eq!(fs::read(path).unwrap(), saved);
    };

    write_scores(
        &dir,
        &[json!({"key": "human:001", "scores": {"voice": 0.5}})],
    );
    reject_both("Missing or invalid corpus score manifest");
    for field in ["judge_model", "rubric_hash"] {
        let mut changed = rows.clone();
        changed[0]["corpus_score_manifest"][field] = json!("stale");
        write_scores(&dir, &changed);
        reject_both("does not match the current judge, rubric, corpus files, or sampling settings");
    }
    let mut mixed = rows.clone();
    mixed[1]["study_hash"] = json!(text_hash("other study"));
    write_scores(&dir, &mixed);
    reject_both("belongs to a different study");

    let mut swapped = rows.clone();
    swapped[5]["sample"]["source_hash"] = rows[4]["sample"]["text_hash"].clone();
    write_scores(&dir, &swapped);
    reject_both("does not match a selected passage and original source");

    write_scores(&dir, &rows);
    reject_scores(
        &dir,
        &["score", "--out", "scores.jsonl", "--per-domain", "1"],
        "does not match the current judge, rubric, corpus files, or sampling settings",
    );
    let input = dir.0.join("data/external/mage/train.csv");
    fs::write(&input, "label,text,src\n").unwrap();
    reject_both("does not match the current judge, rubric, corpus files, or sampling settings");
    fs::remove_file(input).unwrap();
    reject_both("mage/train.csv");
}

#[test]
fn corpus_selection_ledger_compares_exact_membership_offline() {
    let dir = Scratch::new("corpus-selection");
    corpus_fixture(&dir);
    let mage = dir.0.join("data/external/mage");
    let valid = mage.join("valid.csv");
    let repeated = passage("human a", false);
    fs::write(
        &valid,
        format!(
            "label,text,src\n1,{repeated},sample_duplicate\n0,synthetic,sample_two\n1,short,sample_three\n"
        ),
    )
    .unwrap();
    let record = |name, count, previous: Option<&str>| {
        let mut args = vec!["select", "--out", name, "--per-domain", count];
        if let Some(previous) = previous {
            args.extend(["--previous", previous]);
        }
        dir.run(CORPUS_FLOORS, &args, 0);
        fs::read_to_string(dir.0.join(name))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let full = record("full.jsonl", "2", None);
    assert_eq!(full[0]["selection_header"]["schema_version"], 1);
    let decisions = |rows: &[Value]| {
        rows.iter()
            .filter_map(|row| row.get("decision"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let rows = decisions(&full);
    assert_eq!(rows.len(), 11);
    let decision = |id| rows.iter().find(|row| row["id"] == id).unwrap();
    assert_eq!(decision("mage/train/0")["reason"], "duplicate");
    assert_eq!(decision("mage/valid/1")["reason"], "non_human_label");
    assert_eq!(decision("mage/valid/2")["reason"], "word_count");
    let repeated_hash = deslopify_me::battery::text_hash(&repeated);
    assert_eq!(decision("mage/valid/0")["input_hash"], repeated_hash);
    assert_eq!(decision("mage/valid/0")["normalized_hash"], repeated_hash);
    let output = decision("beemo/0/output");
    let edit = decision("beemo/0/edit");
    assert_eq!(output["pair"], edit["pair"]);
    assert_eq!(output["input_hash"], edit["source_hash"]);
    assert_ne!(edit["input_hash"], edit["source_hash"]);
    for (first, duplicate) in [(output, "beemo/2/output"), (edit, "beemo/2/edit")] {
        let duplicate = decision(duplicate);
        assert_eq!(duplicate["reason"], "duplicate_sample");
        assert_eq!(duplicate["pair"], first["pair"]);
        assert_eq!(duplicate["input_hash"], first["input_hash"]);
        assert!(duplicate.get("normalized_hash").is_none());
    }

    let limited = record("limited.jsonl", "1", Some("full.jsonl"));
    let result = &limited.last().unwrap()["comparison"];
    assert_eq!(result["unchanged"], 5);
    let changes = result["changes"].as_object().unwrap();
    assert_eq!(changes.len(), 1);
    let (id, left) = changes.iter().next().unwrap();
    assert_eq!(left["status"], "left");
    assert_eq!(left["current"]["reason"], "domain_cap");
    assert_eq!(
        left["previous"]["input_hash"],
        left["current"]["input_hash"]
    );

    let restored = record("restored.jsonl", "2", Some("limited.jsonl"));
    assert_eq!(
        restored.last().unwrap()["comparison"]["changes"][id]["status"],
        "entered"
    );
    assert_eq!(decisions(&restored), decisions(&full));

    let mut earlier = full;
    earlier[0]["selection_header"]["normalizer_version"] = json!("1.9");
    let edited = earlier
        .iter_mut()
        .find(|row| row["decision"]["id"] == "beemo/0/edit")
        .unwrap();
    edited["decision"]["normalized_hash"] = json!("0".repeat(64));
    fs::write(
        dir.0.join("older-normalizer.jsonl"),
        earlier
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let reprocessed = record("reprocessed.jsonl", "2", Some("older-normalizer.jsonl"));
    let changed = &reprocessed.last().unwrap()["comparison"];
    assert_eq!(changed["unchanged"], 5);
    assert_eq!(changed["previous_normalizer_version"], "1.9");
    assert_eq!(changed["changes"]["beemo/0/edit"]["status"], "changed");
    assert_eq!(
        changed["changes"]["beemo/0/edit"]["current"]["normalized_hash"],
        edit["normalized_hash"],
    );

    fs::write(valid, "label,text,src\n").unwrap();
    let output = dir
        .command(
            CORPUS_FLOORS,
            &[
                "select",
                "--out",
                "mismatched.jsonl",
                "--previous",
                "full.jsonl",
            ],
        )
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("identical source corpus bytes"));
    assert!(!dir.0.join("mismatched.jsonl").exists());
}
