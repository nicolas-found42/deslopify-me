//! Serialize the stable on-disk report formats.
use serde::de::IgnoredAny;
use serde_json::Value;
use std::fmt::Write;

pub(crate) fn str_field<'a>(row: &'a Value, field: &str) -> &'a str {
    row[field].as_str().unwrap_or_default()
}

pub(crate) fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// Compare an object with the unique keys of another map or set.
pub(crate) fn matches_keys<K: AsRef<str>>(
    object: &serde_json::Map<String, Value>,
    mut keys: impl ExactSizeIterator<Item = K>,
) -> bool {
    object.len() == keys.len() && keys.all(|key| object.contains_key(key.as_ref()))
}

pub(crate) const COUNT_FIELDS: &[&str] = &["k", "patience", "polish", "max_iters", "unit_words"];
pub(crate) const RUN_EVENT_SCHEMA_VERSION: u64 = 1;

pub(crate) fn validate_run_event_version(events: &[Value]) -> Result<(), String> {
    let Some((start, rest)) = events.split_first() else {
        return Ok(());
    };
    if start["kind"] != "run_start"
        || start["schema_version"].as_u64() != Some(RUN_EVENT_SCHEMA_VERSION)
        || rest.iter().any(|event| event["kind"] == "run_start")
    {
        return Err(format!(
            "expected the log to begin with its only run_start event with schema_version {RUN_EVENT_SCHEMA_VERSION}"
        ));
    }
    Ok(())
}

/// Only these settings use decimal strings internally when they exceed the
/// JSON library's native integer range. The strings are always canonical ASCII.
pub(crate) fn wide_count(value: &Value) -> Option<&str> {
    let text = value.as_str()?;
    positive_decimal(text).filter(|digits| digits.len() >= 20 && digits.parse::<u64>().is_err())
}

fn positive_decimal(token: &str) -> Option<&str> {
    (!token.is_empty()
        && token.len() <= 4300
        && (token == "0" || !token.starts_with('0'))
        && token.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some(token)
}

pub(crate) fn count_from_token(token: &str) -> Option<Value> {
    let token = positive_decimal(if token == "-0" { "0" } else { token })?;
    Some(
        token
            .parse::<u64>()
            .map_or_else(|_| token.into(), Value::from),
    )
}

pub(crate) fn parse_event(line: &str) -> Option<Value> {
    let ordinary: Option<Value> = serde_json::from_str(line).ok();
    if ordinary
        .as_ref()
        .is_some_and(|event| event["kind"] != "run_start")
    {
        return ordinary;
    }
    let Some(members) = object_members(line) else {
        return ordinary;
    };
    let is_start = members
        .iter()
        .rev()
        .find(|(key, _)| key == "kind")
        .is_some_and(|(_, token)| {
            serde_json::from_str::<String>(token).is_ok_and(|kind| kind == "run_start")
        });
    if !is_start {
        return ordinary;
    }
    members
        .into_iter()
        .map(|(key, token)| {
            let value = if COUNT_FIELDS.contains(&key.as_str()) {
                observed_count(token)
            } else {
                serde_json::from_str(token).ok()
            }?;
            Some((key, value))
        })
        .collect::<Option<serde_json::Map<String, Value>>>()
        .map(Value::Object)
}

// Keep exact integers distinguishable from quoted fields in older event logs.
const OBSERVED_COUNT: &str = "\0deslop-count:";

fn observed_count(token: &str) -> Option<Value> {
    if let Some(value) = count_from_token(token) {
        if let Some(digits) = wide_count(&value) {
            return Some(format!("{OBSERVED_COUNT}{digits}").into());
        }
        return Some(value);
    }
    let value: Value = serde_json::from_str(token).ok()?;
    if let Some(text) = value
        .as_str()
        .filter(|text| text.starts_with(OBSERVED_COUNT))
    {
        return Some(format!("{OBSERVED_COUNT}{text}").into());
    }
    Some(value)
}

/// Return each member's original JSON token, without narrowing its numbers.
/// The serde parser skips and validates each value, including nested objects.
pub(crate) fn object_members(input: &str) -> Option<Vec<(String, &str)>> {
    fn skip_space(input: &str) -> &str {
        input.trim_start_matches([' ', '\t', '\n', '\r'])
    }
    let mut rest = skip_space(skip_space(input).strip_prefix('{')?);
    let mut members = Vec::new();
    if let Some(after) = rest.strip_prefix('}') {
        return skip_space(after).is_empty().then_some(members);
    }
    loop {
        let mut key = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let name = key.next()?.ok()?;
        rest = skip_space(skip_space(&rest[key.byte_offset()..]).strip_prefix(':')?);
        let mut value = serde_json::Deserializer::from_str(rest).into_iter::<IgnoredAny>();
        value.next()?.ok()?;
        let end = value.byte_offset();
        members.push((name, &rest[..end]));
        rest = skip_space(&rest[end..]);
        if let Some(after) = rest.strip_prefix('}') {
            return skip_space(after).is_empty().then_some(members);
        }
        rest = skip_space(rest.strip_prefix(',')?);
    }
}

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
    // cases to even to preserve the existing report format.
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
                Character::Surrogate(unit) => write!(output, "\\u{unit:04x}").unwrap(),
            }
        }
    } else {
        for ch in value.chars() {
            quote_character(output, ch, ascii);
        }
    }
    output.push('"');
}

pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(yes) => *yes,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub(crate) fn display(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| repr(value, crate::cli::repr), str::to_owned)
}

pub(crate) fn repr(value: &Value, quote: fn(&str) -> String) -> String {
    match value {
        Value::String(s) => quote(s),
        Value::Array(array) => format!(
            "[{}]",
            array
                .iter()
                .map(|value| repr(value, quote))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!("{}: {}", quote(key), repr(value, quote)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(_) => dumps(value, None, false),
    }
}

pub fn dumps(value: &Value, indent: Option<usize>, ensure_ascii: bool) -> String {
    Format::Standard.render(value, indent, ensure_ascii)
}

/// Serialize a value containing surrogateescaped strings, using ASCII-only JSON.
pub fn dumps_escaped(value: &Value, indent: Option<usize>) -> String {
    Format::SurrogateEscapes.render(value, indent, true)
}

/// The observer derives its outer object keys from native folder names.
pub fn dumps_path_keys(value: &Value, indent: Option<usize>) -> String {
    Format::Observer.render(value, indent, true)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Format {
    Standard,
    Compact,
    SurrogateEscapes,
    Observer,
    Counts,
}

impl Format {
    fn render(self, value: &Value, indent: Option<usize>, ascii: bool) -> String {
        let mut output = String::new();
        encode(value, indent, ascii, self, 0, &mut output);
        output
    }

    fn write_count(
        self,
        depth: usize,
        key: Option<&str>,
        value: &Value,
        ascii: bool,
        out: &mut String,
    ) -> bool {
        if !key.is_some_and(|name| COUNT_FIELDS.contains(&name)) {
            return false;
        }
        match (self, depth) {
            (Self::Counts, 0) => {
                let Some(digits) = wide_count(value) else {
                    return false;
                };
                out.push_str(digits);
            }
            (Self::Observer, 2) => {
                let Some(text) = value
                    .as_str()
                    .and_then(|text| text.strip_prefix(OBSERVED_COUNT))
                else {
                    return false;
                };
                if text.starts_with(OBSERVED_COUNT) {
                    quoted(out, text, ascii, false);
                } else if let Some(digits) = positive_decimal(text) {
                    out.push_str(digits);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
}

/// Serialize compactly with separators (",", ":").
pub fn compact(value: &Value, ensure_ascii: bool) -> String {
    Format::Compact.render(value, None, ensure_ascii)
}

/// Preserve oversized settings in the root fields of preferences and run-start events.
pub(crate) fn dumps_counts(value: &Value, indent: Option<usize>, ensure_ascii: bool) -> String {
    Format::Counts.render(value, indent, ensure_ascii)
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
    format: Format,
    depth: usize,
    out: &mut String,
) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) if n.is_f64() => out.push_str(&float(n.as_f64().unwrap())),
        Value::Number(n) => write!(out, "{n}").unwrap(),
        Value::String(s) => quoted(out, s, ascii, format == Format::SurrogateEscapes),
        Value::Array(_) | Value::Object(_) => {
            let array = value.is_array();
            out.push(if array { '[' } else { '{' });
            let mut count = 0;
            let mut entry = |key: Option<&str>, item: &Value| {
                if count > 0 {
                    out.push(',');
                    if indent.is_none() && format != Format::Compact {
                        out.push(' ');
                    }
                }
                line(out, indent, depth + 1);
                if let Some(k) = key {
                    quoted(
                        out,
                        k,
                        ascii,
                        format == Format::SurrogateEscapes
                            || (format == Format::Observer && depth == 0),
                    );
                    out.push(':');
                    if format != Format::Compact {
                        out.push(' ');
                    }
                }
                if !format.write_count(depth, key, item, ascii, out) {
                    encode(item, indent, ascii, format, depth + 1, out);
                }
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
    fn shortest_decimal_preserves_exponents_and_halfway_cases() {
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
