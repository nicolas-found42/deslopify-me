//! Delivery rules for command-line text, diagnostics and reports.
use crate::{arguments, stdio::STREAM_STYLE};
use std::borrow::Cow;
use std::fmt::Arguments;
use std::io::{self, IsTerminal, Write};

thread_local! {
    static COMMAND_OUTPUT: std::cell::RefCell<io::BufWriter<io::Stdout>> =
        std::cell::RefCell::new(io::BufWriter::with_capacity(128 * 1024, io::stdout()));
}

enum Delivery {
    Buffered,
    Immediate,
    Flush,
}

fn write_stdout(bytes: &[u8], delivery: Delivery) -> io::Result<()> {
    if matches!(delivery, Delivery::Buffered) && !io::stdout().is_terminal() {
        return COMMAND_OUTPUT.with_borrow_mut(|out| out.write_all(bytes));
    }
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    if matches!(delivery, Delivery::Flush) {
        out.flush()?;
    }
    Ok(())
}

fn locale_bytes(text: &str) -> io::Result<Cow<'_, [u8]>> {
    STREAM_STYLE.stdout_bytes(text).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Cannot write standard output with the locale encoding.",
        )
    })
}

/// Restore bytes in output carrying POSIX arguments or paths.
pub fn print_paths(args: Arguments<'_>) -> io::Result<()> {
    write_stdout(&arguments::encode(&args.to_string()), Delivery::Buffered)
}

pub(crate) fn print_line(args: Arguments<'_>) -> Result<(), String> {
    let mut line = args.to_string();
    line.push('\n');
    write_stdout(line.as_bytes(), Delivery::Buffered).map_err(|error| error.to_string())
}

pub(crate) fn write_report(text: &str) -> io::Result<()> {
    write_stdout(&arguments::encode(text), Delivery::Immediate)
}

pub(crate) fn write_edit(text: &str) -> io::Result<()> {
    write_stdout(&locale_bytes(text)?, Delivery::Immediate)
}

pub(crate) fn print_progress(args: Arguments<'_>) {
    println!("{args}");
    let _ = io::stdout().flush();
}

pub(crate) fn print_stderr(args: Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "{args}");
}

pub(crate) fn print_argument_stderr(args: Arguments<'_>) {
    print_stderr(format_args!(
        "{}",
        arguments::backslash_replace(&args.to_string())
    ));
}

pub(crate) fn print_stdio_stderr(text: &str) {
    let line = format!("{}\n", arguments::backslash_replace(text));
    let bytes = STREAM_STYLE
        .stderr_bytes(&line)
        .unwrap_or(Cow::Borrowed(line.as_bytes()));
    let _ = io::stderr().lock().write_all(&bytes);
}

pub(crate) fn finish_help(text: &str) -> i32 {
    flush_status(write_stdout(text.as_bytes(), Delivery::Flush), 0)
}

pub(crate) fn finish_check(text: &str, status: i32) -> i32 {
    match locale_bytes(text) {
        Ok(bytes) => flush_status(write_stdout(&bytes, Delivery::Flush), status),
        Err(error) => {
            print_stdio_stderr(&error.to_string());
            1
        }
    }
}

pub(crate) fn finish_command(status: i32) -> i32 {
    flush_status(COMMAND_OUTPUT.with_borrow_mut(Write::flush), status)
}

pub(crate) fn finish_observer(result: io::Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 1,
        Err(error) => {
            print_stderr(format_args!("deslop-observe: {error}"));
            1
        }
    }
}

fn flush_status(result: io::Result<()>, status: i32) -> i32 {
    match result {
        Ok(()) => status,
        Err(error) => {
            print_stderr(format_args!(
                "Cannot flush standard output: {}",
                crate::os_reason(&error)
            ));
            120
        }
    }
}
