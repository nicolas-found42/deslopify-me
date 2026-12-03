//! Lossless transport for POSIX arguments and Python's UTF-8 surrogateescape.
//!
//! Rust strings cannot hold unpaired surrogates. An invalid byte is carried
//! internally as U+FFFF followed by a private-use tag. Text codecs also use
//! tags for isolated UTF-16 surrogates. A literal U+FFFF is doubled so a tag
//! on its own or in escaped text remains ordinary Unicode.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fmt::{Arguments, Write as _};
use std::io::{self, IsTerminal, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

mod stdio;

const ESCAPE: char = '\u{ffff}';
const TAG_BASE: u32 = 0xe000;
const SURROGATE_TAG: u32 = 0xe100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Character {
    Text(char),
    Surrogate(u16),
}

pub fn characters(input: &str) -> impl Iterator<Item = Character> + '_ {
    parse_characters(input, true)
}

fn parse_characters(input: &str, text_surrogates: bool) -> impl Iterator<Item = Character> + '_ {
    let mut input = input.chars().peekable();
    std::iter::from_fn(move || {
        let ch = input.next()?;
        if ch == ESCAPE {
            match input.peek().copied() {
                Some(ESCAPE) => {
                    input.next();
                }
                Some(tag) if (TAG_BASE + 0x80..=TAG_BASE + 0xff).contains(&(tag as u32)) => {
                    input.next();
                    return Some(Character::Surrogate(
                        0xdc00 + (tag as u32 - TAG_BASE) as u16,
                    ));
                }
                Some(tag)
                    if text_surrogates
                        && (SURROGATE_TAG..SURROGATE_TAG + 0x800).contains(&(tag as u32)) =>
                {
                    input.next();
                    return Some(Character::Surrogate(
                        0xd800 + (tag as u32 - SURROGATE_TAG) as u16,
                    ));
                }
                _ => {}
            }
        }
        Some(Character::Text(ch))
    })
}

pub(crate) fn append_text(output: &mut String, text: &str) {
    for ch in text.chars() {
        output.push(ch);
        if ch == ESCAPE {
            output.push(ch);
        }
    }
}

pub(crate) fn surrogate_byte(unit: u16) -> Option<u8> {
    (0xdc80..=0xdcff).contains(&unit).then_some(unit as u8)
}

pub(crate) fn append_surrogate(output: &mut String, unit: u16) {
    debug_assert!((0xd800..=0xdfff).contains(&unit));
    let tag = surrogate_byte(unit).map_or(SURROGATE_TAG + u32::from(unit - 0xd800), |byte| {
        TAG_BASE + u32::from(byte)
    });
    output.push(ESCAPE);
    output.push(char::from_u32(tag).expect("surrogate tag"));
}

pub fn decode(mut bytes: &[u8]) -> String {
    let mut output = String::new();
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                append_text(&mut output, text);
                return output;
            }
            Err(error) => {
                let (valid, invalid) = bytes.split_at(error.valid_up_to());
                append_text(
                    &mut output,
                    std::str::from_utf8(valid).expect("validated UTF-8 prefix"),
                );
                let (escaped, rest) = invalid.split_at(error.error_len().unwrap_or(invalid.len()));
                for byte in escaped {
                    append_surrogate(&mut output, 0xdc00 + u16::from(*byte));
                }
                bytes = rest;
            }
        }
    }
}

/// Restore bytes in strings created by the POSIX argument and path adapters.
pub fn encode(input: &str) -> Cow<'_, [u8]> {
    if !input.contains(ESCAPE) {
        return Cow::Borrowed(input.as_bytes());
    }
    let mut bytes = Vec::with_capacity(input.len());
    for ch in parse_characters(input, false) {
        match ch {
            Character::Text(ch) => {
                bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Character::Surrogate(unit) => bytes.push(unit as u8),
        }
    }
    Cow::Owned(bytes)
}

pub fn os_string(input: &str) -> OsString {
    OsString::from_vec(encode(input).into_owned())
}

pub fn path(input: &str) -> PathBuf {
    PathBuf::from(os_string(input))
}

pub fn from_os(input: &OsStr) -> String {
    decode(input.as_bytes())
}

pub fn display(path: &Path) -> String {
    from_os(path.as_os_str())
}

/// Python stderr uses backslashreplace for surrogate code units.
pub fn backslash_replace(input: &str) -> Cow<'_, str> {
    if !input.contains(ESCAPE) {
        return Cow::Borrowed(input);
    }
    let mut result = String::with_capacity(input.len());
    for ch in characters(input) {
        match ch {
            Character::Text(ch) => result.push(ch),
            Character::Surrogate(unit) => {
                write!(result, "\\u{unit:04x}").expect("write to String");
            }
        }
    }
    Cow::Owned(result)
}

/// Explain where a surrogate prevents strict UTF-8 persistence.
pub fn utf8_encode_error(input: &str) -> Option<String> {
    let mut chars = characters(input).enumerate();
    let (start, unit) = chars.find_map(|(index, ch)| match ch {
        Character::Surrogate(unit) => Some((index, unit)),
        Character::Text(_) => None,
    })?;
    let count = chars
        .take_while(|(_, ch)| matches!(ch, Character::Surrogate(_)))
        .count();
    let location = if count == 0 {
        format!("character '\\u{unit:04x}' in position {start}")
    } else {
        format!("characters in position {start}-{}", start + count)
    };
    Some(format!(
        "UnicodeEncodeError: 'utf-8' codec can't encode {location}: surrogates not allowed"
    ))
}

pub(crate) struct InputText {
    pub(crate) value: String,
    pub(crate) has_surrogates: bool,
}

static STREAM_STYLE: LazyLock<stdio::Stdio> = LazyLock::new(stdio::Stdio::current);
static STDOUT_STARTED: Mutex<bool> = Mutex::new(false);
static STDERR_STARTED: Mutex<bool> = Mutex::new(false);

pub(crate) fn decode_stdin(bytes: &[u8], offline: bool) -> Result<InputText, ()> {
    STREAM_STYLE.decode(bytes, offline)
}

fn with_stdout_encoding(
    text: &str,
    argument_text: bool,
    write: impl FnOnce(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if STREAM_STYLE.plain_utf8() && !argument_text {
        return write(text.as_bytes());
    }
    let mut started = STDOUT_STARTED.lock().unwrap();
    let bytes = STREAM_STYLE
        .stdout_bytes(text, !*started, argument_text)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Cannot write standard output with the configured encoding.",
            )
        })?;
    if !bytes.is_empty() {
        *started = true;
    }
    write(&bytes)
}

pub fn print_stdout(args: Arguments<'_>) -> io::Result<()> {
    let text = args.to_string();
    if crate::is_checkout() {
        with_stdout_encoding(&text, true, write_command_bytes)
    } else {
        write_command_bytes(&encode(&text))
    }
}

pub(crate) fn write_report_stdout(text: &str) -> io::Result<()> {
    if crate::is_checkout() {
        with_stdout_encoding(text, true, |bytes| io::stdout().lock().write_all(bytes))
    } else {
        io::stdout().lock().write_all(&encode(text))
    }
}

pub(crate) fn write_stdio_stdout(text: &str) -> io::Result<()> {
    with_stdout_encoding(text, false, |bytes| io::stdout().lock().write_all(bytes))
}

pub(crate) fn print_flushed_line(args: Arguments<'_>) {
    if !crate::is_checkout() {
        println!("{args}");
        let _ = io::stdout().flush();
        return;
    }
    let _ = with_stdout_encoding(&format!("{args}\n"), false, |bytes| {
        let mut out = io::stdout().lock();
        out.write_all(bytes).and_then(|_| out.flush())
    });
}

pub(crate) fn print_stderr(args: Arguments<'_>) {
    if crate::is_checkout() {
        let line = format!("{args}\n");
        write_stdio_stderr(&line, false);
    } else {
        let _ = writeln!(io::stderr().lock(), "{args}");
    }
}

pub(crate) fn print_argument_stderr(args: Arguments<'_>) {
    let text = args.to_string();
    if crate::is_checkout() {
        print_stdio_stderr(&text);
    } else {
        print_stderr(format_args!("{}", backslash_replace(&text)));
    }
}

pub(crate) fn python_color_enabled(stream: &impl IsTerminal) -> bool {
    let setting = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    // The standalone launcher used Python -E, which ignored PYTHON_COLORS.
    if crate::is_checkout() {
        match std::env::var("PYTHON_COLORS").as_deref() {
            Ok("0") => return false,
            Ok("1") => return true,
            _ => {}
        }
    }
    !setting("NO_COLOR")
        && (setting("FORCE_COLOR")
            || (!std::env::var("TERM").is_ok_and(|value| value == "dumb") && stream.is_terminal()))
}

pub(crate) fn print_stdio_stderr(text: &str) {
    write_stdio_stderr(&format!("{text}\n"), true);
}

fn write_stdio_stderr(line: &str, argument_text: bool) {
    let mut started = STDERR_STARTED.lock().unwrap();
    let bytes = STREAM_STYLE
        .stderr_bytes(line, !*started, argument_text)
        .unwrap_or_else(|| {
            if argument_text {
                backslash_replace(line).as_bytes().to_vec()
            } else {
                line.as_bytes().to_vec()
            }
        });
    let _ = io::stderr().lock().write_all(&bytes);
    if !bytes.is_empty() {
        *started = true;
    }
}

fn write_command_bytes(bytes: &[u8]) -> io::Result<()> {
    if io::IsTerminal::is_terminal(&io::stdout()) {
        io::stdout().lock().write_all(bytes)
    } else {
        COMMAND_OUTPUT.with_borrow_mut(|out| out.write_all(bytes))
    }
}

thread_local! {
    static COMMAND_OUTPUT: std::cell::RefCell<io::BufWriter<io::Stdout>> =
        std::cell::RefCell::new(io::BufWriter::with_capacity(128 * 1024, io::stdout()));
}

pub(crate) fn print_line(args: Arguments<'_>) -> Result<(), String> {
    let mut line = args.to_string();
    line.push('\n');
    let result = if crate::is_checkout() {
        with_stdout_encoding(&line, false, write_command_bytes)
    } else {
        write_command_bytes(line.as_bytes())
    };
    result.map_err(|error| error.to_string())
}

pub(crate) fn flush_command_output(status: i32) -> i32 {
    flush_result(COMMAND_OUTPUT.with_borrow_mut(Write::flush), status)
}

/// The reference buffers ordinary command output and reports a failed final
/// stdout flush with exit status 120. A pipe reader can exit before we write.
pub(crate) fn finish_stdout(bytes: &[u8], status: i32) -> i32 {
    let mut out = io::stdout().lock();
    flush_result(out.write_all(bytes).and_then(|_| out.flush()), status)
}

pub(crate) fn finish_help_stdout(help: &str) -> i32 {
    if crate::is_checkout() {
        finish_stdio_stdout(help, 0)
    } else {
        finish_stdout(help.as_bytes(), 0)
    }
}

pub(crate) fn finish_stdio_stdout(text: &str, status: i32) -> i32 {
    let result = with_stdout_encoding(text, false, |bytes| {
        let mut out = io::stdout().lock();
        out.write_all(bytes).and_then(|_| out.flush())
    });
    if let Err(error) = &result
        && error.kind() == io::ErrorKind::InvalidData
    {
        print_stdio_stderr(&error.to_string());
        return 1;
    }
    flush_result(result, status)
}

fn flush_result(result: io::Result<()>, status: i32) -> i32 {
    if let Err(error) = result {
        let class = match error.kind() {
            io::ErrorKind::BrokenPipe => "BrokenPipeError",
            _ => "OSError",
        };
        let number = error
            .raw_os_error()
            .map_or(String::new(), |n| format!("[Errno {n}] "));
        print_stderr(format_args!(
            "Exception ignored while flushing sys.stdout:\n{class}: {number}{}",
            crate::os_reason(&error)
        ));
        return 120;
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_bytes_survive_without_reinterpreting_literal_unicode() {
        let bytes = b"x\xff\xc2x\xed\xa0\x80\xf0\x9f";
        assert_eq!(encode(&decode(bytes)).as_ref(), bytes);
        assert_eq!(
            backslash_replace(&decode(bytes)),
            r"x\udcff\udcc2x\udced\udca0\udc80\udcf0\udc9f"
        );
        let literal = "José \u{ffff}\u{e0ff} \u{f0080} \u{ffff}";
        assert_eq!(backslash_replace(&decode(literal.as_bytes())), literal);
        assert_eq!(
            encode(&decode(literal.as_bytes())).as_ref(),
            literal.as_bytes()
        );
    }

    #[test]
    fn unicode_surrogates_and_literal_private_use_tags_stay_distinct() {
        let literal = "\u{ffff}\u{e100}\u{ffff}\u{e500}\u{ffff}\u{e0ff}";
        let escaped = decode(literal.as_bytes());
        assert_eq!(encode(&escaped).as_ref(), literal.as_bytes());
        assert_eq!(backslash_replace(&escaped), literal);
        assert!(utf8_encode_error(&escaped).is_none());
        assert_eq!(
            encode("\u{ffff}\u{e100}").as_ref(),
            "\u{ffff}\u{e100}".as_bytes()
        );
        let mut units = escaped;
        for unit in [0xd800, 0xdc00, 0xdcff] {
            append_surrogate(&mut units, unit);
        }
        assert_eq!(
            backslash_replace(&units),
            format!(r"{literal}\ud800\udc00\udcff")
        );
        assert_eq!(
            utf8_encode_error(&units).as_deref(),
            Some(
                "UnicodeEncodeError: 'utf-8' codec can't encode characters in position 6-8: surrogates not allowed"
            )
        );
    }
}
