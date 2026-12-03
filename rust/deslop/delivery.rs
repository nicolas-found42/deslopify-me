use super::traceback::{self, File, Frame};
use crate::runner::DeliveryError;
use std::{
    fs,
    path::{Path, PathBuf},
};

const WRITE_ARGS: &str = "(mode='w', encoding=encoding, errors=errors, newline=newline)";
const OPEN_ARGS: &str = "(self, mode, buffering, encoding, errors, newline)";
const WRITE_SOURCE: &str =
    "with self.open(mode='w', encoding=encoding, errors=errors, newline=newline) as f:";
const OPEN_SOURCE: &str = "return io.open(self, mode, buffering, encoding, errors, newline)";

pub(super) fn traceback(error: &DeliveryError) {
    let stdlib = error
        .opening
        .then(|| pathlib_source(&traceback::root()))
        .flatten();
    let mut frames = vec![
        traceback::MODULE,
        Frame {
            file: File::Entrypoint,
            line: 490,
            function: "main",
            source: "if not deliver(run, args, delivered):",
            focus: Some(("deliver", "(run, args, delivered)")),
        },
        Frame {
            file: File::Entrypoint,
            line: 345,
            function: "deliver",
            source: "args.output.write_text(out)",
            focus: Some(("args.output.write_text", "(out)")),
        },
    ];
    if let Some((path, write_line, open_line)) = &stdlib {
        frames.extend([
            Frame {
                file: File::Path(path),
                line: *write_line,
                function: "write_text",
                source: WRITE_SOURCE,
                focus: Some(("self.open", WRITE_ARGS)),
            },
            Frame {
                file: File::Path(path),
                line: *open_line,
                function: "open",
                source: OPEN_SOURCE,
                focus: Some(("io.open", OPEN_ARGS)),
            },
        ]);
    }
    traceback::write(&frames, &error.cause.to_string());
}

fn pathlib_source(root: &Path) -> Option<(PathBuf, u16, u16)> {
    // The historical installer kept a CPython virtual environment beside src/.
    // Source and line numbers come from an actual matching environment, when present.
    let config = fs::read_to_string(root.join(".venv/pyvenv.cfg")).ok()?;
    let get = |key: &str| {
        config
            .lines()
            .filter_map(|line| line.split_once('='))
            .find_map(|(name, value)| (name.trim() == key).then_some(value.trim()))
    };
    if get("implementation").is_some_and(|name| name != "CPython") {
        return None;
    }
    let mut version = get("version_info").or_else(|| get("version"))?.split('.');
    if (version.next(), version.next()) != (Some("3"), Some("14")) {
        return None;
    }
    let home = Path::new(get("home")?);
    if !home.is_absolute() {
        return None;
    }
    let home = home.canonicalize().ok()?;
    let file = home.parent()?.join("lib/python3.14/pathlib/__init__.py");
    let source = fs::read_to_string(&file).ok()?;
    let method_line = |name, expected| {
        let signature = format!("    def {name}(");
        let mut lines = source
            .lines()
            .enumerate()
            .skip_while(|(_, line)| !line.starts_with(&signature));
        lines.next()?;
        let (number, _) = lines
            .take_while(|(_, line)| line.is_empty() || line.starts_with("        "))
            .find(|(_, line)| line.trim() == expected)?;
        u16::try_from(number + 1).ok()
    };
    Some((
        file,
        method_line("write_text", WRITE_SOURCE)?,
        method_line("open", OPEN_SOURCE)?,
    ))
}
