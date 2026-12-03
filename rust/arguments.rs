//! Lossless transport for POSIX arguments and Python's UTF-8 surrogateescape.
//!
//! Rust strings cannot hold unpaired surrogates. An invalid byte is carried
//! internally as U+FFFF followed by a private-use tag, and a literal U+FFFF
//! is doubled. The tag on its own remains ordinary Unicode.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fmt::{Arguments, Write as _};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

const ESCAPE: char = '\u{ffff}';
const TAG_BASE: u32 = 0xe000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Character {
    Text(char),
    Surrogate(u8),
}

pub fn characters(input: &str) -> impl Iterator<Item = Character> + '_ {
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
                    return Some(Character::Surrogate((tag as u32 - TAG_BASE) as u8));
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

pub(crate) fn append_surrogate(output: &mut String, byte: u8) {
    debug_assert!(byte >= 0x80);
    output.push(ESCAPE);
    output.push(char::from_u32(TAG_BASE + u32::from(byte)).expect("surrogate tag"));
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
                    append_surrogate(&mut output, *byte);
                }
                bytes = rest;
            }
        }
    }
}

pub fn encode(input: &str) -> Cow<'_, [u8]> {
    if !input.contains(ESCAPE) {
        return Cow::Borrowed(input.as_bytes());
    }
    let mut bytes = Vec::with_capacity(input.len());
    for ch in characters(input) {
        match ch {
            Character::Text(ch) => {
                bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Character::Surrogate(byte) => bytes.push(byte),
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

/// Python stderr uses backslashreplace for undecodable POSIX bytes.
pub fn backslash_replace(input: &str) -> Cow<'_, str> {
    if !input.contains(ESCAPE) {
        return Cow::Borrowed(input);
    }
    let mut result = String::with_capacity(input.len());
    for ch in characters(input) {
        match ch {
            Character::Text(ch) => result.push(ch),
            Character::Surrogate(byte) => {
                write!(result, "\\u{:04x}", 0xdc00 + byte as u32).expect("write to String");
            }
        }
    }
    Cow::Owned(result)
}

/// Explain where a surrogateescaped input fails strict UTF-8 persistence.
pub fn utf8_encode_error(input: &str) -> Option<String> {
    let mut chars = characters(input).enumerate();
    let (start, byte) = chars.find_map(|(index, ch)| match ch {
        Character::Surrogate(byte) => Some((index, byte)),
        Character::Text(_) => None,
    })?;
    let count = chars
        .take_while(|(_, ch)| matches!(ch, Character::Surrogate(_)))
        .count();
    let location = if count == 0 {
        format!(
            "character '\\u{:04x}' in position {start}",
            0xdc00 + byte as u32
        )
    } else {
        format!("characters in position {start}-{}", start + count)
    };
    Some(format!(
        "UnicodeEncodeError: 'utf-8' codec can't encode {location}: surrogates not allowed"
    ))
}

pub fn print_stdout(args: Arguments<'_>) -> io::Result<()> {
    let text = args.to_string();
    write_command_bytes(&encode(&text))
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
    write_command_bytes(line.as_bytes()).map_err(|error| error.to_string())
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

fn flush_result(result: io::Result<()>, status: i32) -> i32 {
    if let Err(error) = result {
        let class = match error.kind() {
            io::ErrorKind::BrokenPipe => "BrokenPipeError",
            _ => "OSError",
        };
        let mut err = io::stderr().lock();
        let _ = writeln!(err, "Exception ignored while flushing sys.stdout:");
        let number = error
            .raw_os_error()
            .map_or(String::new(), |n| format!("[Errno {n}] "));
        let _ = writeln!(err, "{class}: {number}{}", crate::os_reason(&error));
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
}
