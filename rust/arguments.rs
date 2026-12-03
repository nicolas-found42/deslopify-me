//! Lossless transport for non-UTF-8 POSIX argument and path bytes.
//!
//! An invalid byte is carried as U+FFFF followed by a private-use tag. A
//! literal U+FFFF is doubled so it cannot be mistaken for a byte escape.

pub use crate::output::print_paths as print_stdout;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::IsTerminal;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

const ESCAPE: char = '\u{ffff}';
const TAG_BASE: u32 = 0xe000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Character {
    Text(char),
    Surrogate(u16),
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
                    return Some(Character::Surrogate(
                        0xdc00 + (tag as u32 - TAG_BASE) as u16,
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

fn append_byte(output: &mut String, byte: u8) {
    debug_assert!(byte >= 0x80);
    output.push(ESCAPE);
    output.push(char::from_u32(TAG_BASE + u32::from(byte)).expect("byte escape tag"));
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
                    append_byte(&mut output, *byte);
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
    for ch in characters(input) {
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

/// Render non-UTF-8 path bytes as Unicode escapes in diagnostics.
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

pub(crate) struct InputText {
    pub(crate) value: String,
    pub(crate) invalid_utf8_at: Option<usize>,
}

pub(crate) fn decode_stdin(bytes: &[u8], offline: bool) -> Result<InputText, ()> {
    crate::stdio::STREAM_STYLE.decode(bytes, offline)
}

pub(crate) fn color_enabled(stream: &impl IsTerminal) -> bool {
    let setting = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    !setting("NO_COLOR")
        && (setting("FORCE_COLOR")
            || (!std::env::var("TERM").is_ok_and(|value| value == "dumb") && stream.is_terminal()))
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
