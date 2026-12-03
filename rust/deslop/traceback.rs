//! Traceback presentation for historical Python CLI failure paths.

use crate::arguments;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, io};

#[derive(Clone, Copy)]
pub(super) enum File<'a> {
    Entrypoint,
    App(&'a str),
    Path(&'a Path),
}

pub(super) struct Frame<'a> {
    pub file: File<'a>,
    pub line: u16,
    pub function: &'a str,
    pub source: &'a str,
    pub focus: Option<(&'a str, &'a str)>,
}

pub(super) const MODULE: Frame<'static> = Frame {
    file: File::Entrypoint,
    line: 503,
    function: "<module>",
    source: "sys.exit(main())",
    focus: Some(("main", "()")),
};

pub(super) fn input_write(exception: &str) {
    write(
        &[
            MODULE,
            Frame {
                file: File::Entrypoint,
                line: 458,
                function: "main",
                source: "run = runner.start(text, settings, args.out_dir)",
                focus: None,
            },
            Frame {
                file: File::App("runner.py"),
                line: 414,
                function: "start",
                source: "_write_run_input(out_dir, text)",
                focus: Some(("_write_run_input", "(out_dir, text)")),
            },
            Frame {
                file: File::App("runner.py"),
                line: 390,
                function: "_write_run_input",
                source: "input_file.write(text)",
                focus: Some(("input_file.write", "(text)")),
            },
        ],
        exception,
    );
}

pub(super) fn root() -> PathBuf {
    if crate::is_checkout() {
        crate::workspace()
    } else {
        crate::installation_root()
    }
}

fn app_paths() -> (PathBuf, PathBuf) {
    if crate::is_checkout() {
        let script = env::args_os().next().map(PathBuf::from).unwrap_or_default();
        let script = std::path::absolute(&script).unwrap_or(script);
        (script, root().join("src"))
    } else {
        let root = root();
        let source = root.join("src");
        let imported = root
            .canonicalize()
            .map_or_else(|_| source.clone(), |root| root.join("src"));
        (source.join("deslop.py"), imported)
    }
}

pub(super) fn write(frames: &[Frame<'_>], exception: &str) {
    let (script, source) = app_paths();
    let color = arguments::python_color_enabled(&io::stderr());
    let paint = |text: &str, style: &str| {
        if color {
            format!("\x1b[{style}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    };
    let mut report = String::from("Traceback (most recent call last):\n");
    for frame in frames {
        let path = match frame.file {
            File::Entrypoint => script.clone(),
            File::App(name) => source.join(name),
            File::Path(path) => path.to_owned(),
        };
        writeln!(
            report,
            "  File {}, line {}, in {}",
            paint(&format!("\"{}\"", arguments::display(&path)), "35"),
            paint(&frame.line.to_string(), "35"),
            paint(frame.function, "35"),
        )
        .unwrap();
        if let Some((callee, call)) = frame.focus {
            let start = frame.source.find(callee).expect("traceback call site");
            let end = start + callee.len() + call.len();
            writeln!(
                report,
                "    {}{}{}{}\n    {}{}{}",
                &frame.source[..start],
                paint(callee, "31"),
                paint(call, "1;31"),
                &frame.source[end..],
                " ".repeat(start),
                paint(&"~".repeat(callee.len()), "31"),
                paint(&"^".repeat(call.len()), "1;31"),
            )
            .unwrap();
        } else {
            writeln!(report, "    {}", frame.source).unwrap();
        }
    }
    if let Some((name, message)) = exception.split_once(": ") {
        write!(report, "{}: {}", paint(name, "1;35"), paint(message, "35")).unwrap();
    } else {
        report.push_str(&paint(exception, "1;35"));
    }
    arguments::print_stdio_stderr(&report);
}
