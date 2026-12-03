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
    terminal.read_until("Offline draft.", true);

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
