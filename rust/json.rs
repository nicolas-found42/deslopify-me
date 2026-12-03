//! Serialize the report formats shared with existing Python installations.
use serde_json::Value;
use std::fmt::Write;

pub fn float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        }
        .into();
    }
    // The shortest decimal formatter used by serde_json resolves halfway
    // cases to even, like Python's float repr. Rust's Debug formatter differs.
    let shortest = serde_json::Number::from_f64(value).unwrap().to_string();
    if value == 0.0 || (!shortest.contains('e') && (1e-4..1e16).contains(&value.abs())) {
        return shortest;
    }
    let (sign, unsigned) = shortest
        .strip_prefix('-')
        .map_or(("", shortest.as_str()), |s| ("-", s));
    let (mantissa, scale) = unsigned.split_once('e').map_or((unsigned, 0), |(m, e)| {
        (m, e.parse::<i32>().expect("a decimal exponent"))
    });
    let decimal_index = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits: String = mantissa.chars().filter(|&ch| ch != '.').collect();
    let significant = digits.trim_start_matches('0');
    let exponent = scale + decimal_index - (digits.len() - significant.len()) as i32 - 1;
    let significant = significant.trim_end_matches('0');
    if !(-4..16).contains(&exponent) {
        let (first, rest) = significant.split_at(1);
        let separator = if rest.is_empty() { "" } else { "." };
        return format!("{sign}{first}{separator}{rest}e{exponent:+03}");
    }
    if exponent < 0 {
        let zeros = "0".repeat((-exponent - 1) as usize);
        return format!("{sign}0.{zeros}{significant}");
    }
    let decimal_index = (exponent + 1) as usize;
    if decimal_index >= significant.len() {
        let zeros = "0".repeat(decimal_index - significant.len());
        return format!("{sign}{significant}{zeros}.0");
    }
    let (integer, fraction) = significant.split_at(decimal_index);
    format!("{sign}{integer}.{fraction}")
}

fn quote_character(output: &mut String, ch: char, ascii: bool) {
    match ch {
        '"' => output.push_str("\\\""),
        '\\' => output.push_str("\\\\"),
        '\n' => output.push_str("\\n"),
        '\r' => output.push_str("\\r"),
        '\t' => output.push_str("\\t"),
        '\u{8}' => output.push_str("\\b"),
        '\u{c}' => output.push_str("\\f"),
        _ if ch < ' ' || (ascii && ch >= '\u{7f}') => {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                write!(output, "\\u{unit:04x}").unwrap();
            }
        }
        _ => output.push(ch),
    }
}

fn quoted(output: &mut String, value: &str, ascii: bool, escaped: bool) {
    output.push('"');
    if escaped {
        use crate::arguments::{Character, characters};
        for ch in characters(value) {
            match ch {
                Character::Text(ch) => quote_character(output, ch, ascii),
                Character::Surrogate(byte) => {
                    write!(output, "\\u{:04x}", 0xdc00 + byte as u32).unwrap()
                }
            }
        }
    } else {
        for ch in value.chars() {
            quote_character(output, ch, ascii);
        }
    }
    output.push('"');
}

pub fn dumps(value: &Value, indent: Option<usize>, ensure_ascii: bool) -> String {
    let mut output = String::new();
    encode(
        value,
        indent,
        ensure_ascii,
        false,
        Escapes::None,
        0,
        &mut output,
    );
    output
}

/// Serialize a value containing surrogateescaped strings, using Python's ASCII JSON.
pub fn dumps_escaped(value: &Value, indent: Option<usize>) -> String {
    let mut output = String::new();
    encode(value, indent, true, false, Escapes::All, 0, &mut output);
    output
}

/// The observer derives its outer object keys from native folder names.
pub fn dumps_path_keys(value: &Value, indent: Option<usize>) -> String {
    let mut output = String::new();
    encode(value, indent, true, false, Escapes::TopKeys, 0, &mut output);
    output
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Escapes {
    None,
    All,
    TopKeys,
}

/// Serialize with the explicit Python separators (",", ":").
pub fn compact(value: &Value, ensure_ascii: bool) -> String {
    let mut output = String::new();
    encode(
        value,
        None,
        ensure_ascii,
        true,
        Escapes::None,
        0,
        &mut output,
    );
    output
}

fn line(out: &mut String, indent: Option<usize>, depth: usize) {
    if let Some(width) = indent {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth * width));
    }
}

fn encode(
    value: &Value,
    indent: Option<usize>,
    ascii: bool,
    compact: bool,
    escaped: Escapes,
    depth: usize,
    out: &mut String,
) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) if n.is_f64() => out.push_str(&float(n.as_f64().unwrap())),
        Value::Number(n) => write!(out, "{n}").unwrap(),
        Value::String(s) => quoted(out, s, ascii, escaped == Escapes::All),
        Value::Array(_) | Value::Object(_) => {
            let array = value.is_array();
            out.push(if array { '[' } else { '{' });
            let mut count = 0;
            let mut entry = |key: Option<&str>, item: &Value| {
                if count > 0 {
                    out.push(',');
                    if indent.is_none() && !compact {
                        out.push(' ');
                    }
                }
                line(out, indent, depth + 1);
                if let Some(k) = key {
                    quoted(
                        out,
                        k,
                        ascii,
                        escaped == Escapes::All || (escaped == Escapes::TopKeys && depth == 0),
                    );
                    out.push(':');
                    if !compact {
                        out.push(' ');
                    }
                }
                encode(item, indent, ascii, compact, escaped, depth + 1, out);
                count += 1;
            };
            if let Some(items) = value.as_array() {
                for item in items {
                    entry(None, item);
                }
            } else if let Some(items) = value.as_object() {
                for (key, item) in items {
                    entry(Some(key), item);
                }
            }
            if count > 0 {
                line(out, indent, depth);
            }
            out.push(if array { ']' } else { '}' });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shortest_decimal_matches_python_exponents_and_halfway_cases() {
        for (bits, expected) in [
            (0x431f9ee5072de869, "2225107695794714.2"),
            (0xc313483ab7fceb49, "-1356860397402834.2"),
            (0xc289ef40ae889b40, "-3564421632275.4062"),
            (0x7ff3476a95e22681, "nan"),
            (0x0000000000000001, "5e-324"),
            (0x7fefffffffffffff, "1.7976931348623157e+308"),
            (0x8000000000000000, "-0.0"),
        ] {
            assert_eq!(float(f64::from_bits(bits)), expected);
        }
        assert_eq!(float(1e-5), "1e-05");
        assert_eq!(float(1e-4), "0.0001");
        assert_eq!(float(1e15), "1000000000000000.0");
        assert_eq!(float(1e16), "1e+16");
    }

    #[test]
    fn explicit_separators_have_no_extra_spaces() {
        let input = json!({"é": ["some spaces", {"🐉": 1e-7, "number": -0.0}]});
        assert_eq!(
            compact(&input, false),
            r#"{"é":["some spaces",{"🐉":1e-07,"number":-0.0}]}"#
        );
        assert_eq!(
            compact(&input, true),
            r#"{"\u00e9":["some spaces",{"\ud83d\udc09":1e-07,"number":-0.0}]}"#
        );
        assert_eq!(
            dumps(&input, None, false),
            r#"{"é": ["some spaces", {"🐉": 1e-07, "number": -0.0}]}"#
        );
    }
}
