use deslopify_me::{
    api::{StartRun, StopMode},
    providers::Member,
};
use std::fs;

#[path = "support/editing_api.rs"]
mod service;
mod support;
use service::EditingApi;
use support::Scratch;

#[test]
fn studio_launcher_rejects_the_old_terminal_editing_commands() {
    for args in [
        &["draft.md"][..],
        &["draft.md", "--app"][..],
        &["draft.md", "--check-against", "source.md"][..],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_deslop"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Deslop API"));
    }
}

#[test]
fn standalone_api_authenticates_and_runs_a_protected_draft() {
    let directory = Scratch::new("http-editor");
    let editor = EditingApi::start(&directory.0, |_| {});
    let http = reqwest::blocking::Client::new();
    let endpoint = format!("{}/v1/runs", editor.client.address());
    assert_eq!(
        http.post(endpoint)
            .json(&serde_json::json!({"text": "Draft."}))
            .send()
            .unwrap()
            .status()
            .as_u16(),
        401
    );

    let invalid = StartRun {
        text: "Draft.".into(),
        team: Some(vec![]),
        backup: None,
    };
    assert!(
        editor
            .client
            .start(&invalid)
            .unwrap_err()
            .to_string()
            .contains("Add a writer")
    );
    assert!(!directory.0.join("runs").exists());

    let text = "```text\r\nprotected only\r\n```\r\n";
    let writer = Member::from_spec("openrouter:fixture").with_price(Some(1.), Some(2.), false);
    let (status, result) = editor.run(&StartRun {
        text: text.into(),
        team: Some(vec![writer]),
        backup: None,
    });
    assert_eq!(result.error, None);
    assert_eq!(result.text, text);
    assert_eq!(
        fs::read_to_string(status.run_folder.join("input.txt")).unwrap(),
        text
    );
    let ledger = fs::read_to_string(status.run_folder.join("events.jsonl")).unwrap();
    let first: serde_json::Value = serde_json::from_str(ledger.lines().next().unwrap()).unwrap();
    assert_eq!(first["profile"], "academic");
    assert!(status.run_folder.join("report.md").is_file());

    let missing = uuid::Uuid::new_v4().to_string();
    assert!(
        editor
            .client
            .stop(&missing, StopMode::Now)
            .unwrap_err()
            .to_string()
            .contains("Run not found")
    );
    assert!(
        editor
            .client
            .result(&missing)
            .unwrap_err()
            .to_string()
            .contains("Run not found")
    );
}

#[test]
fn standalone_restart_returns_typed_not_found_for_the_old_run() {
    let work = Scratch::new("service-restart");
    let editor = EditingApi::start(&work.0, |_| {});
    let original = editor
        .client
        .start(&StartRun {
            text: "```text\nprotected only\n```\n".into(),
            team: Some(vec![Member::from_spec("openrouter:fixture").with_price(
                Some(0.),
                Some(0.),
                false,
            )]),
            backup: None,
        })
        .unwrap();
    let port = editor
        .client
        .address()
        .rsplit_once(':')
        .unwrap()
        .1
        .to_owned();
    assert!(editor.client.status(&original.id).is_ok());
    drop(editor);
    let restarted = EditingApi::start(&work.0, |command| {
        command.env("DESLOP_API_PORT", &port);
    });
    let client = &restarted.client;
    for error in [
        client.status(&original.id).unwrap_err(),
        client.stop(&original.id, StopMode::Now).unwrap_err(),
        client.result(&original.id).unwrap_err(),
    ] {
        assert_eq!(error.status(), Some(reqwest::StatusCode::NOT_FOUND));
    }
}
