//! Drive the watcher through its installed command and a real pseudo-terminal.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use regex::bytes::Regex;
use std::{fs, process::Command};

mod support;
#[path = "support/terminal.rs"]
mod terminal;

use support::Scratch;
use terminal::{Terminal, terminal_flags};

#[test]
fn watch_keeps_selection_and_reflows_at_measured_dimensions() {
    let work = Scratch::new("watch-terminal");
    let first = work.0.join("01 Cedar");
    fs::create_dir(&first).unwrap();
    fs::write(first.join("input.txt"), "Cedar notes from the footbridge.").unwrap();
    fs::create_dir(work.0.join("02 Bridge")).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        // Emulate inherited shell variables that do not track the window.
        .env("COLUMNS", "120")
        .env("LINES", "40");
    let (mut app, original) = Terminal::launch(&mut command).unwrap();
    let mounted = app.read_until("\x1b[?2026l", false);
    assert!(String::from_utf8_lossy(&mounted).contains("Cedar notes from the footbridge."));

    app.send(b"\x1b[B");
    let selected = app.read_until("\x1b[?2026l", false);
    let selected = String::from_utf8_lossy(&selected);
    assert!(selected.contains("Selected"));
    assert!(selected.contains("No draft text was saved with this run."));

    app.resize(34, 7);
    let frame = app.read_until("\x1b[?2026l", false);
    let position = Regex::new(r"\x1b\[(\d+);1H").unwrap();
    let rows: Vec<_> = position
        .captures_iter(&frame)
        .map(|capture| {
            std::str::from_utf8(&capture[1])
                .unwrap()
                .parse::<usize>()
                .unwrap()
        })
        .collect();
    assert_eq!(rows, [1, 2, 3, 4, 5, 6, 7]);

    app.send(b"q");
    app.read_until("\x1b[?1049l", false);
    app.wait_for_exit();
    assert_eq!(terminal_flags(&app.slave).unwrap(), original);
}

#[test]
fn watch_applies_pointer_coordinates_after_physical_resize_before_signal() {
    let work = Scratch::new("watch-pointer-resize");
    fs::create_dir(work.0.join("01 Cedar")).unwrap();
    fs::create_dir(work.0.join("02 Bridge")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color");
    let (mut app, _) = Terminal::launch(&mut command).unwrap();
    app.read_until("› 01 Cedar", true);

    // Row four is the first run in the wide layout and the second in the stack.
    app.set_size(34, 21);
    app.send(b"\x1b[<0;3;4M");
    app.read_until("› 02 Bridge", true);

    app.send(b"q");
    app.wait_for_exit();
}

#[test]
fn watch_wheel_scrolls_the_run_queue_without_changing_selection() {
    let work = Scratch::new("watch-wheel");
    for index in 1..=45 {
        fs::create_dir(work.0.join(format!("Draft {index:02}"))).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color");
    let (mut app, _) = Terminal::launch(&mut command).unwrap();
    app.read_until("› Draft 01", true);

    // Scroll down in the queue. The selected run moves offscreen, with its details still pinned.
    app.send(b"\x1b[<65;3;4M");
    let frame = app.read_until("Draft 39", true);
    assert!(String::from_utf8_lossy(&frame).contains("Draft 01"));

    app.send(b"\x1b[B");
    app.read_until("› Draft 02", true);
    app.send(b"q");
    app.wait_for_exit();
}

#[test]
fn watch_uses_the_resized_list_height_for_page_navigation() {
    let work = Scratch::new("watch-page-resize");
    for index in 1..=10 {
        fs::create_dir(work.0.join(format!("Draft {index:02}"))).unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color");
    let (mut app, _) = Terminal::launch(&mut command).unwrap();
    app.read_until("› Draft 01", true);

    // The wide rail shows all ten drafts. The compact list shows two at a time.
    app.set_size(34, 11);
    app.send(b"\x1b[6~");
    app.read_until("› Draft 03", true);

    app.send(b"q");
    app.wait_for_exit();
}

#[test]
fn watch_isolates_and_recovers_a_malformed_run_log() {
    let work = Scratch::new("watch-malformed-log");
    let good = work.0.join("01 Good");
    let bad = work.0.join("02 Needs repair");
    fs::create_dir(&good).unwrap();
    fs::create_dir(&bad).unwrap();
    fs::write(
        good.join("input.txt"),
        "The healthy draft is still available.",
    )
    .unwrap();
    let log = bad.join("events.jsonl");

    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0.05"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color");
    let (mut app, _) = Terminal::launch(&mut command).unwrap();
    app.read_until("› 01 Good", true);
    fs::write(&log, "broken record\n").unwrap();
    app.read_until("Log error", true);
    app.send(b"\x1b[B");
    app.read_until("invalid run event on line 1", true);
    app.send(b"\x1b[A");
    app.read_until("The healthy draft is still available.", true);

    // Repair the selected run while the watcher remains open.
    app.send(b"\x1b[B");
    app.read_until("invalid run event on line 1", true);
    fs::remove_file(&log).unwrap();
    app.read_until("Waiting to start", true);
    app.send(b"q");
    app.wait_for_exit();
}

#[test]
fn watch_manual_refresh_keeps_selection_in_a_colorless_terminal() {
    let work = Scratch::new("watch-manual-refresh");
    let active = work.0.join("01 Active");
    let selected = work.0.join("02 Selected");
    fs::create_dir(&active).unwrap();
    fs::create_dir(&selected).unwrap();
    fs::write(
        active.join("events.jsonl"),
        "{\"kind\":\"run_start\",\"t\":0,\"ts\":100,\"schema_version\":1}\n",
    )
    .unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-observe"));
    command
        .args(["watch", ".", "--every", "0"])
        .current_dir(&work.0)
        .env_clear()
        .env("TERM", "xterm-256color")
        .env("NO_COLOR", "1");
    let (mut app, _) = Terminal::launch(&mut command).unwrap();
    let initial = app.read_until("› 01 Active", true);
    let sgr = Regex::new(r"\x1b\[[0-9;]+m").unwrap();
    assert!(
        sgr.find_iter(&initial)
            .all(|code| { matches!(code.as_bytes(), b"\x1b[0m" | b"\x1b[1m") })
    );
    app.send(b"\x1b[B");
    app.read_until("› 02 Selected", true);
    fs::write(selected.join("events.jsonl"), "broken record\n").unwrap();
    app.send(b"r");
    app.read_until("invalid run event on line 1", true);
    app.send(b"f");
    app.read_until("› 01 Active", true);
    app.send(b"q");
    app.wait_for_exit();
}

#[test]
fn watch_explains_invalid_intervals_and_redirected_terminal_streams() {
    let work = Scratch::new("watch-command-errors");
    let watch = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_deslop-observe"))
            .args(["watch", "."])
            .args(args)
            .current_dir(&work.0)
            .env_clear()
            .env("TERM", "xterm-256color")
            .output()
            .unwrap()
    };
    for option in ["--every=-1", "--every=nan", "--every=inf", "--every=1e30"] {
        let output = watch(&[option]);
        assert_eq!(output.status.code(), Some(1), "{option}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("finite, nonnegative"));
    }
    let output = watch(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("interactive terminal"));
    assert!(error.contains("deslop-observe report PATH"));
    assert!(!error.contains('\x1b'));
}
