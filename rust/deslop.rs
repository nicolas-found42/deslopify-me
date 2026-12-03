//! Command-line editing, offline preservation checks and interactive launch.
use crate::{arguments, cli, json, runner};
use std::{
    env, fs,
    io::{self, IsTerminal, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c))
    {
        value.into()
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}

fn open_ghostty(args: &[String]) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let apps = [
        PathBuf::from("/Applications/Ghostty.app"),
        crate::home_dir()
            .unwrap_or_default()
            .join("Applications/Ghostty.app"),
    ];
    let Some(app) = apps.iter().find(|p| p.exists()) else {
        return false;
    };
    let (Ok(exe), Ok(cwd)) = (env::current_exe(), env::current_dir()) else {
        return false;
    };
    let argv0 = if crate::is_checkout() {
        let original = env::args_os().next().expect("checkout launcher name");
        format!("-a {} ", shell_quote(&arguments::from_os(&original)))
    } else {
        String::new()
    };
    let command = format!(
        "cd {} && exec {argv0}{}",
        shell_quote(&arguments::display(&cwd)),
        std::iter::once(shell_quote(&arguments::display(&exe)))
            .chain(args.iter().map(|s| shell_quote(s)))
            .collect::<Vec<_>>()
            .join(" ")
    );
    Command::new("open")
        .args(["-n", "-a"])
        .arg(app)
        .args([
            "--args",
            "--wait-after-command=true",
            "--window-width=170",
            "--window-height=50",
            "-e",
            "/bin/zsh",
            "-c",
        ])
        .arg(arguments::os_string(&command))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

enum ReadError {
    Encoding(String),
    Io(io::Error),
}

fn read(path: &str, offline: bool) -> Result<arguments::InputText, ReadError> {
    let encoding_error = |name: &str| {
        ReadError::Encoding(format!(
            "Cannot read {name} as UTF-8 text. Export your document as a UTF-8 plain-text file and try again."
        ))
    };
    if path == "-" {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).map_err(ReadError::Io)?;
        return arguments::decode_stdin(&bytes, offline)
            .map_err(|()| encoding_error("standard input"));
    }
    let bytes = fs::read(arguments::path(&crate::path_string(path))).map_err(ReadError::Io)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| encoding_error(path))?;
    let value = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok(arguments::InputText {
        value: if offline {
            arguments::decode(value.as_bytes())
        } else {
            value
        },
        has_surrogates: false,
    })
}

fn check_against(original: &str, input: &str, profile: &str) -> i32 {
    let checked = (|| {
        Ok::<_, ReadError>(crate::preservation::report(
            &read(original, true)?.value,
            &read(input, true)?.value,
            profile,
        ))
    })();
    match checked {
        Ok(report) => {
            let output = json::dumps_escaped(&report, Some(2)) + "\n";
            arguments::finish_stdio_stdout(
                &output,
                i32::from(report["deterministic_checks_passed"] != true),
            )
        }
        Err(ReadError::Encoding(message)) => {
            arguments::print_stdio_stderr(&message);
            2
        }
        Err(ReadError::Io(e)) => {
            arguments::print_stdio_stderr(&format!(
                "Cannot read check input: {}",
                crate::os_reason(&e)
            ));
            2
        }
    }
}

fn wait(run: &mut runner::Run) -> Result<String, String> {
    use signal_hook::{consts::SIGINT, iterator::Signals};
    let (sender, receiver) = mpsc::channel();
    let mut signals = Signals::new([SIGINT]).expect("install interrupt handler");
    let handler = signals.handle();
    let listener = thread::spawn(move || {
        for _ in signals.forever() {
            if sender.send(()).is_err() {
                break;
            }
        }
    });

    let mut shown = 0;
    let mut stopping = false;
    let mut deadline = None;
    while run.alive() {
        if !stopping {
            let snap = run.state.snapshot();
            for (time, msg, _) in snap.logq.iter().skip(shown) {
                arguments::print_stderr(format_args!("[{time:5.1}s] {msg}"));
            }
            shown = snap.logq.len();
        }
        if deadline.is_some_and(|until| Instant::now() >= until) {
            break;
        }
        let interval = Duration::from_millis(if stopping { 10 } else { 300 });
        if receiver.recv_timeout(interval).is_ok() {
            if stopping {
                run.state.request_abort();
                arguments::print_stderr(format_args!("stopping now: dropping the tries in flight"));
                deadline = Some(Instant::now() + Duration::from_secs(60));
            } else {
                run.state.request_stop();
                arguments::print_stderr(format_args!(
                    "stop requested: finishing this round, then writing the report (Ctrl-C again to stop now)"
                ));
                deadline = Some(Instant::now() + Duration::from_secs(120));
                stopping = true;
            }
        }
    }
    for (time, msg, _) in run.state.snapshot().logq.iter().skip(shown) {
        arguments::print_stderr(format_args!("[{time:5.1}s] {msg}"));
    }
    handler.close();
    let _ = listener.join();
    let final_deadline = Instant::now() + Duration::from_secs(5);
    while run.alive() && Instant::now() < final_deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if run.alive() {
        // The reference returns from a timed join even if the worker is still
        // waiting on a provider. Delivery then checks the live worker state.
        return Ok(run.output());
    }
    run.finish()
}

pub fn run(args: &[String]) -> i32 {
    let options = match cli::parse("deslop", args) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let input = options["input"].as_str();
    if let Some(path) = options["check_against"].as_str() {
        return check_against(
            path,
            input.filter(|s| !s.is_empty()).unwrap_or("-"),
            options["profile"].as_str().unwrap_or("general"),
        );
    }
    let interactive = input.is_none() && io::stdin().is_terminal();
    let tui = interactive || options["tui"] == true;
    if tui
        && input != Some("-")
        && options["here"] != true
        && env::var("TERM_PROGRAM").as_deref() != Ok("ghostty")
        && env::var_os("DESLOP_NO_GHOSTTY").is_none_or(|s| s.is_empty())
    {
        if open_ghostty(args) {
            arguments::print_stderr(format_args!("Opened in Ghostty."));
            return 0;
        }
        arguments::print_stderr(format_args!(
            "Ghostty was not found or would not open; using this terminal."
        ));
    }
    if input == Some("-") && io::stdin().is_terminal() {
        arguments::print_stderr(format_args!(
            "Give a file, or pipe text in: pbpaste | {} -   (or run with no input to open the app)",
            crate::command_name()
        ));
        return 2;
    }
    if tui && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        arguments::print_stderr(format_args!(
            "The app needs a terminal for its keyboard and screen, so it cannot read its text from a pipe or write to one. Give a file, or run it in a terminal."
        ));
        return 2;
    }
    let input_text = if interactive {
        arguments::InputText {
            value: String::new(),
            has_surrogates: false,
        }
    } else {
        match read(input.filter(|s| !s.is_empty()).unwrap_or("-"), false) {
            Ok(text) if crate::preservation::is_blank(&text.value) => {
                arguments::print_stdio_stderr("The input is empty.");
                return 2;
            }
            Ok(text) => text,
            Err(ReadError::Encoding(error)) => {
                arguments::print_stdio_stderr(&error);
                return 2;
            }
            Err(ReadError::Io(e)) => {
                arguments::print_stdio_stderr(&format!(
                    "Cannot read {}: {}. Give the path of a text file, or pipe text in with -",
                    arguments::backslash_replace(input.unwrap_or("None")),
                    crate::os_reason(&e)
                ));
                return 2;
            }
        }
    };
    let settings = match runner::settings_from_args(&options, interactive) {
        Ok(s) => s,
        Err(e) => {
            arguments::print_stdio_stderr(&e);
            return 2;
        }
    };
    let out_dir = options["out_dir"].as_str().map(arguments::path);
    if input_text.has_surrogates {
        if let Err(error) =
            runner::reserve_unencodable_input(&settings, &input_text.value, out_dir.as_deref())
        {
            arguments::print_stderr(format_args!("{}", arguments::backslash_replace(&error)));
            return 2;
        }
        if let Some(error) = arguments::utf8_encode_error(&input_text.value) {
            arguments::print_stderr(format_args!("{error}"));
        }
        return 1;
    }
    let text = input_text.value;
    if tui {
        return crate::ui::run(settings, &text, &options);
    }
    let mut run = match runner::start(&settings, &text, out_dir.as_deref()) {
        Ok(r) => r,
        Err(e) => {
            arguments::print_stdio_stderr(&e);
            return 2;
        }
    };
    let result = wait(&mut run);
    let snap = run.state.snapshot();
    if snap.status == "error" || result.is_err() {
        let error = if snap.outcome.is_empty() {
            result
                .err()
                .unwrap_or_else(|| "Editing failed; no output was written.".into())
        } else {
            snap.outcome
        };
        arguments::print_stderr(format_args!("{error}"));
        return 1;
    }
    match runner::deliver(&run, &options) {
        Ok(false) => {
            arguments::print_stderr(format_args!(
                "no result: {}",
                if snap.outcome.is_empty() {
                    snap.status
                } else {
                    snap.outcome
                }
            ));
            return 1;
        }
        Err(e) => {
            arguments::print_stderr(format_args!("{}", arguments::backslash_replace(&e)));
            return 1;
        }
        Ok(true) => {}
    }
    if options["output"].is_null() && options["copy"] != true {
        if let Err(e) = arguments::write_stdio_stdout(&run.output()) {
            arguments::print_stdio_stderr(&e.to_string());
            return 1;
        }
    }
    arguments::print_stderr(format_args!(
        "{}\nreport: {}  cost: ${:.4}",
        snap.outcome,
        arguments::backslash_replace(&arguments::display(&run.out_dir.join("report.md"))),
        snap.cost_jev + snap.cost_gen
    ));
    i32::from(!snap.success)
}
