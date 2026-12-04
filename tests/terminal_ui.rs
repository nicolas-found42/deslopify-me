//! Exercise the installed entry point through a pseudo-terminal with no provider settings.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use regex::bytes::Regex;
use std::{io, process::Command};
mod support;
#[path = "support/terminal.rs"]
mod terminal;
use support::Scratch;
use terminal::{Terminal, terminal_flags};

fn launch(work: &Scratch, args: &[&str]) -> io::Result<(Terminal, [libc::tcflag_t; 4])> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop"));
    command
        .args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", &work.0)
        .env("HOME", &work.0)
        .env("XDG_CONFIG_HOME", work.0.join("config"))
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "Apple_Terminal")
        .env("NO_COLOR", "1");
    Terminal::launch(&mut command)
}

#[test]
fn setup_edits_a_draft_and_restores_the_terminal_after_help() {
    let work = Scratch::new("terminal");
    let (mut terminal, original) = launch(&work, &[]).unwrap();
    let startup = terminal.read_until("Text to edit", true);
    let rgb = Regex::new(r"(?:38|48);2;([0-9]+);([0-9]+);([0-9]+)").unwrap();
    assert!(
        rgb.captures_iter(&startup)
            .any(|c| c[1] != c[2] || c[2] != c[3]),
        "setup should open in color even when the parent sets NO_COLOR"
    );
    assert!(!String::from_utf8_lossy(&startup).contains("Ghostty"));
    assert!(startup.windows(8).any(|bytes| bytes == b"\x1b[?1049h"));

    terminal.send(b"Offline draft?");
    terminal.read_until("Offline draft?", true);
    terminal.send(b"\x7f.");
    terminal.read_until("Offline draft.", true);

    terminal.send(b"\x1bOP");
    terminal.read_until("Connect a provider", true);
    terminal.send(b"\x1b");
    // The draft is also legible behind help. Wait for it to be repainted.
    terminal.read_until_absent("Connect a provider");

    terminal.send(b"\x11");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
    assert_eq!(terminal_flags(&terminal.slave).unwrap(), original);
}

#[test]
fn start_run_checks_team_readiness_after_paste() {
    let work = Scratch::new("terminal");
    let (mut terminal, _) = launch(&work, &[]).unwrap();
    terminal.read_until("Text to edit", true);
    terminal.send(b"\x1b[200~A pasted draft.\x1b[201~");
    terminal.read_until("A pasted draft.", true);
    terminal.send(b"\x12");
    terminal.read_until("Run did not start", true);
    assert!(!work.0.join("runs").exists());
    terminal.send(b"\x11");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
}

#[test]
fn prompt_uses_new_dimensions_even_if_input_arrives_before_resize_notification() {
    let work = Scratch::new("terminal-resize");
    let (mut terminal, _) = launch(&work, &[]).unwrap();
    terminal.read_until("Text to edit", true);

    terminal.set_size(44, 12);
    terminal.send(b"\x0f");
    terminal.read_until("File path", true);

    terminal.resize(120, 40);
    terminal.send(b"\x11");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
}

#[test]
fn prompt_help_keeps_the_same_backdrop_and_accepts_escape_immediately() {
    let work = Scratch::new("terminal-modal-help");
    let (mut terminal, _) = launch(&work, &[]).unwrap();
    let mut display = vt100::Parser::new(40, 120, 0);
    display.process(&terminal.read_until("Text to edit", true));
    let normal = display.screen().cell(0, 4).unwrap().fgcolor();

    terminal.send(b"\x0f");
    display.process(&terminal.read_until("File path", true));
    let backdrop = display.screen().cell(0, 4).unwrap().clone();
    assert_ne!(backdrop.fgcolor(), normal);

    terminal.send(b"\x1bOP");
    display.process(&terminal.read_until("Esc  Close", true));
    assert_eq!(display.screen().cell(0, 4), Some(&backdrop));
    assert!(!display.screen().contents().contains("File path"));
    assert!(!display.screen().contents().contains("↑↓ Scroll"));

    terminal.send(b"\x1b");
    display.process(&terminal.read_until("File path", true));
    assert_eq!(display.screen().cell(0, 4), Some(&backdrop));
    terminal.send(b"\x11");
    terminal.read_until("\x1b[?1049l", false);
    terminal.wait_for_exit();
}

#[test]
fn action_search_survives_an_empty_result_and_opens_the_writing_desk() {
    let work = Scratch::new("terminal-actions");
    let (mut term, _) = launch(&work, &[]).unwrap();
    term.read_until("Text to edit", true);
    term.send(b"Draft retained.\x1bOQ");
    term.read_until("Find an action", true);
    term.resize(27, 7);
    term.send(b"zzz\r");
    term.read_until("No matching actions", true);
    term.send(b"\x7f\x7f\x7f\x1b[200~writing desk\x1b[201~");
    term.read_until("Open writing desk", true);
    term.send(b"\r");
    term.read_until("F8 Back", true);
    term.resize(108, 31);
    term.send(b"\x1b");
    term.read_until("Prepare the run", true);
    term.send(b"\x1bOQfile\r");
    term.read_until("File path", true);
    term.send(b"\x1b");
    term.read_until_absent("File path");
    term.send(b"\x11");
    term.wait_for_exit();
}

#[test]
fn modified_delete_keeps_the_selected_writer_in_saved_settings() {
    let work = Scratch::new("terminal-writer-keys");
    let folder = work.0.join("config/deslopify-me");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("settings.json");
    let settings = serde_json::json!({"settings_version":3, "team":[{
        "provider":"openrouter","model":"parity/writer","price_in":0.05,"price_out":0.08
    }]});
    std::fs::write(&path, settings.to_string()).unwrap();
    let (mut term, _) = launch(&work, &[]).unwrap();
    term.read_until("Text to edit", true);
    term.send(b"\t\r");
    term.read_until("openrouter:parity/writer", true);
    term.send(b"\t");
    term.read_until("›1  writer", true);
    // Ctrl+D is followed by F2 as an input-processing barrier.
    term.send(b"\x04\x1bOQ");
    term.read_until("Find an action", true);
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["team"], settings["team"]);
    term.send(b"\x11");
    term.wait_for_exit();
}

#[test]
fn internal_clipboard_paste_uses_one_line_in_action_search() {
    let work = Scratch::new("terminal-action-paste");
    let (mut term, _) = launch(&work, &[]).unwrap();
    term.read_until("Text to edit", true);
    term.send(b"\x1b[200~help\nKeep this second line.\x1b[201~");
    term.read_until("Keep this second line.", true);
    term.send(b"\x1b[18~\x03\x1bOQ\x16");
    term.read_until("1 of 1", true);
    term.send(b"\r");
    term.read_until("Connect a provider", true);
    term.send(b"\x1b");
    term.read_until_absent("Connect a provider");
    term.send(b"\x11");
    term.wait_for_exit();
}

#[test]
fn effort_stays_in_session_when_settings_cannot_be_saved() {
    let work = Scratch::new("terminal-effort-write-failure");
    let folder = work.0.join("config/deslopify-me");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("settings.json");
    let saved = serde_json::json!({"settings_version":3,"team":[{
        "provider":"openrouter","model":"openai/gpt-oss-20b"
    }]});
    std::fs::write(&path, saved.to_string()).unwrap();
    let (mut term, _) = launch(&work, &[]).unwrap();
    term.read_until("Text to edit", true);
    // A directory at the destination makes the atomic rename fail even as root.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    term.send(b"\t\r\te");
    term.read_until("Reasoning effort", true);
    term.send(b"\x1b[F\r");
    term.read_until("writer settings.", true);
    term.send(b"e");
    term.read_until("High · current", true);
    assert!(path.is_dir());
    term.send(b"\x11");
    term.wait_for_exit();
}

#[test]
fn writer_removal_warns_when_settings_cannot_be_saved() {
    let work = Scratch::new("terminal-remove-write-failure");
    let folder = work.0.join("config/deslopify-me");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("settings.json");
    let saved = serde_json::json!({"settings_version":3,"team":[{
        "provider":"openrouter","model":"parity/writer","price_in":0.05,"price_out":0.08
    }]});
    std::fs::write(&path, saved.to_string()).unwrap();
    let (mut term, _) = launch(&work, &[]).unwrap();
    term.read_until("Text to edit", true);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    term.send(b"\t\r");
    term.read_until("openrouter:parity/writer", true);
    term.send(b"\t");
    term.read_until("›1  writer", true);
    term.send(b"d");
    term.read_until("Could not save writer settings", true);
    assert!(path.is_dir());
    term.send(b"\x11");
    term.wait_for_exit();
}
