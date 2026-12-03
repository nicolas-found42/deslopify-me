use super::Decoder;
use crate::arguments::Character;

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn direct(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | ' '..='[' | ']'..='}') && ch != '+'
}

fn sextet(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub(super) fn encode(text: &str) -> Vec<u8> {
    encode_characters(text.chars().map(Character::Text))
}

pub(super) fn encode_characters(characters: impl Iterator<Item = Character>) -> Vec<u8> {
    let mut output = Vec::new();
    let mut shifted = false;
    let mut bits = 0;
    let mut pending = 0;
    for character in characters.map(Some).chain(std::iter::once(None)) {
        let direct_character = match character {
            Some(Character::Text(ch)) if direct(ch) => Some(ch),
            _ => None,
        };
        // CPython omits the end marker before a direct character that cannot
        // be parsed as a base64 digit or end marker.
        if character.is_none() || direct_character.is_some() {
            if shifted {
                if pending != 0 {
                    output.push(BASE64[((bits << (6 - pending)) & 63) as usize]);
                }
                if direct_character.is_none_or(|ch| ch == '-' || sextet(ch as u8).is_some()) {
                    output.push(b'-');
                }
                bits = 0;
                pending = 0;
                shifted = false;
            }
            if let Some(ch) = direct_character {
                output.push(ch as u8);
            }
        } else if character == Some(Character::Text('+')) && !shifted {
            output.extend_from_slice(b"+-");
        } else if let Some(character) = character {
            if !shifted {
                output.push(b'+');
                shifted = true;
            }
            let mut buffer = [0; 2];
            let units = match character {
                Character::Text(ch) => ch.encode_utf16(&mut buffer),
                Character::Surrogate(unit) => {
                    buffer[0] = unit;
                    &mut buffer[..1]
                }
            };
            for unit in units {
                bits = (bits << 16) | u32::from(*unit);
                pending += 16;
                while pending >= 6 {
                    pending -= 6;
                    output.push(BASE64[((bits >> pending) & 63) as usize]);
                }
            }
        }
    }
    output
}

pub(super) fn decode(mut bytes: &[u8], output: &mut Decoder) -> Result<(), ()> {
    while let Some(&byte) = bytes.first() {
        if byte != b'+' {
            if byte.is_ascii() {
                output.character(char::from(byte));
                bytes = &bytes[1..];
            } else {
                bytes = &bytes[output.invalid(&bytes[..1])?..];
            }
            continue;
        }
        if bytes.starts_with(b"+-") {
            output.character('+');
            bytes = &bytes[2..];
            continue;
        }
        let mut size = 1;
        let mut pending = 0;
        let mut bits = 0;
        let mut units = Vec::new();
        while let Some(sextet) = bytes.get(size).copied().and_then(sextet) {
            size += 1;
            bits = (bits << 6) | sextet;
            pending += 6;
            if pending >= 16 {
                pending -= 16;
                units.push((bits >> pending) as u16);
            }
        }
        let residual = bits & ((1 << pending) - 1);
        let truncated = size == bytes.len();
        if truncated
            && units
                .last()
                .is_some_and(|unit| (0xd800..=0xdbff).contains(unit))
        {
            // A lone high surrogate leaves a shifted sequence open at EOF.
            units.pop();
            pending = 16;
        }
        for ch in char::decode_utf16(units) {
            match ch {
                Ok(ch) => output.character(ch),
                Err(error) => output.surrogate(error.unpaired_surrogate()),
            }
        }
        if pending >= 6 || residual != 0 || (size == 1 && !truncated) {
            bytes = &bytes[output.invalid(&bytes[..(size + 1).min(bytes.len())])?..];
        } else {
            bytes = &bytes[size + usize::from(bytes.get(size) == Some(&b'-'))..];
        }
    }
    Ok(())
}
