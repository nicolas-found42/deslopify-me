//! Command-line editing, offline preservation checks and interactive launch.
use crate::{arguments, cli, json, runner};
use std::{
    env, fs,
    io::{self, IsTerminal, Read, Write},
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

struct InputText {
    value: String,
    surrogateescaped: bool,
}

fn read(path: &str, offline: bool) -> Result<InputText, ReadError> {
    let stdin = path == "-";
    let bytes = if stdin {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).map_err(ReadError::Io)?;
        bytes
    } else {
        fs::read(arguments::path(&crate::path_string(path))).map_err(ReadError::Io)?
    };
    match std::str::from_utf8(&bytes) {
        Ok(text) => {
            let value = if stdin {
                text.to_owned()
            } else {
                text.replace("\r\n", "\n").replace('\r', "\n")
            };
            Ok(InputText {
                value: if offline {
                    arguments::decode(value.as_bytes())
                } else {
                    value
                },
                surrogateescaped: false,
            })
        }
        Err(_) if stdin && stdin_surrogateescape() => Ok(InputText {
            value: arguments::decode(&bytes),
            surrogateescaped: true,
        }),
        Err(_) => Err(ReadError::Encoding(format!(
            "Cannot read {} as UTF-8 text. Export your document as a UTF-8 plain-text file and try again.",
            if stdin { "standard input" } else { path },
        ))),
    }
}

fn stdin_surrogateescape() -> bool {
    // Installed Python launchers ran with -E, which ignores PYTHONIOENCODING.
    if !crate::is_checkout() {
        return true;
    }
    match env::var("PYTHONIOENCODING")
        .ok()
        .filter(|value| !value.is_empty())
    {
        Some(encoding) => encoding
            .split_once(':')
            .is_some_and(|(_, mode)| mode == "surrogateescape"),
        None => true,
    }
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
            arguments::finish_stdout(
                output.as_bytes(),
                i32::from(report["deterministic_checks_passed"] != true),
            )
        }
        Err(ReadError::Encoding(message)) => {
            eprintln!("{}", arguments::backslash_replace(&message));
            2
        }
        Err(ReadError::Io(e)) => {
            eprintln!("Cannot read check input: {}", crate::os_reason(&e));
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
                eprintln!("[{time:5.1}s] {msg}");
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
                eprintln!("stopping now: dropping the tries in flight");
                deadline = Some(Instant::now() + Duration::from_secs(60));
            } else {
                run.state.request_stop();
                eprintln!(
                    "stop requested: finishing this round, then writing the report (Ctrl-C again to stop now)"
                );
                deadline = Some(Instant::now() + Duration::from_secs(120));
                stopping = true;
            }
        }
    }
    for (time, msg, _) in run.state.snapshot().logq.iter().skip(shown) {
        eprintln!("[{time:5.1}s] {msg}");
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
            eprintln!("Opened in Ghostty.");
            return 0;
        }
        eprintln!("Ghostty was not found or would not open; using this terminal.");
    }
    if input == Some("-") && io::stdin().is_terminal() {
        eprintln!(
            "Give a file, or pipe text in: pbpaste | {} -   (or run with no input to open the app)",
            crate::command_name()
        );
        return 2;
    }
    if tui && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        eprintln!(
            "The app needs a terminal for its keyboard and screen, so it cannot read its text from a pipe or write to one. Give a file, or run it in a terminal."
        );
        return 2;
    }
    let input_text = if interactive {
        InputText {
            value: String::new(),
            surrogateescaped: false,
        }
    } else {
        match read(input.filter(|s| !s.is_empty()).unwrap_or("-"), false) {
            Ok(text) if crate::preservation::is_blank(&text.value) => {
                eprintln!("The input is empty.");
                return 2;
            }
            Ok(text) => text,
            Err(ReadError::Encoding(error)) => {
                eprintln!("{}", arguments::backslash_replace(&error));
                return 2;
            }
            Err(ReadError::Io(e)) => {
                eprintln!(
                    "Cannot read {}: {}. Give the path of a text file, or pipe text in with -",
                    arguments::backslash_replace(input.unwrap_or("None")),
                    crate::os_reason(&e)
                );
                return 2;
            }
        }
    };
    let settings = match runner::settings_from_args(&options, interactive) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}", arguments::backslash_replace(&e));
            return 2;
        }
    };
    let out_dir = options["out_dir"].as_str().map(arguments::path);
    if input_text.surrogateescaped {
        if let Err(error) =
            runner::reserve_unencodable_input(&settings, &input_text.value, out_dir.as_deref())
        {
            eprintln!("{}", arguments::backslash_replace(&error));
            return 2;
        }
        if let Some(error) = arguments::utf8_encode_error(&input_text.value) {
            eprintln!("{error}");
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
            eprintln!("{}", arguments::backslash_replace(&e));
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
        eprintln!("{error}");
        return 1;
    }
    match runner::deliver(&run, &options) {
        Ok(false) => {
            eprintln!(
                "no result: {}",
                if snap.outcome.is_empty() {
                    snap.status
                } else {
                    snap.outcome
                }
            );
            return 1;
        }
        Err(e) => {
            eprintln!("{}", arguments::backslash_replace(&e));
            return 1;
        }
        Ok(true) => {}
    }
    if options["output"].is_null() && options["copy"] != true {
        if let Err(e) = io::stdout().write_all(run.output().as_bytes()) {
            eprintln!("{e}");
            return 1;
        }
    }
    eprintln!(
        "{}\nreport: {}  cost: ${:.4}",
        snap.outcome,
        arguments::backslash_replace(&arguments::display(&run.out_dir.join("report.md"))),
        snap.cost_jev + snap.cost_gen
    );
    i32::from(!snap.success)
}
