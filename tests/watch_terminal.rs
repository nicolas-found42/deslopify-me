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
