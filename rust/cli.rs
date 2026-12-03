//! The six original commands share one small argparse grammar. Its data lives
//! in commands.json, including option order and permitted help-text breaks.
use crate::arguments::{self, Character};
use indexmap::IndexMap;
use std::{
    collections::{HashSet, VecDeque},
    io::{self, IsTerminal},
    sync::LazyLock,
};
#[path = "resources/character_ranges.rs"]
mod characters;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize)]
struct Entry {
    label: String,
    colored_label: String,
    words: Vec<String>,
    indent: usize,
}
#[derive(Deserialize)]
struct Action {
    dest: String,
    error_name: Option<String>,
    options: Vec<String>,
    kind: String,
    #[serde(rename = "type")]
    ty: String,
    choices: Vec<String>,
    required: bool,
    nargs: Value,
    default: Value,
}
#[derive(Deserialize)]
struct Parser {
    prog: String,
    description: Value,
    epilog: Option<String>,
    usage: Vec<String>,
    colored_usage: Vec<String>,
    pos_start: usize,
    groups: IndexMap<String, Vec<Entry>>,
    actions: Vec<Action>,
    children: IndexMap<String, Parser>,
}
static PARSERS: LazyLock<IndexMap<String, Parser>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("resources/commands.json")).expect("valid command grammar")
});

fn width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| number_text(&value)?.parse::<usize>().ok())
        .filter(|&width| width > 0)
        .or_else(|| {
            io::stdout()
                .is_terminal()
                .then(crossterm::terminal::size)?
                .ok()
                .map(|(width, _)| usize::from(width))
                .filter(|&width| width > 0)
        })
        .unwrap_or(80)
        .saturating_sub(2)
        .max(1)
}

fn color_enabled() -> bool {
    let setting = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    // The original installed launchers ran Python with -E, which ignores
    // PYTHON_COLORS. Checkout scripts ran without that flag.
    if crate::is_checkout() {
        match std::env::var("PYTHON_COLORS").as_deref() {
            Ok("0") => return false,
            Ok("1") => return true,
            _ => {}
        }
    }
    !setting("NO_COLOR")
        && (setting("FORCE_COLOR")
            || (!std::env::var("TERM").is_ok_and(|value| value == "dumb")
                && io::stdout().is_terminal()))
}

fn paint(text: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{style}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

fn usage_lines(
    parts: &[(&str, usize)],
    indent: usize,
    prefix: Option<usize>,
    width: usize,
) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    let mut line_len = prefix.unwrap_or(indent);
    for &(part, length) in parts {
        if !line.is_empty() && line_len + 1 + length > width {
            let pad = if lines.is_empty() && prefix.is_some() {
                0
            } else {
                indent
            };
            lines.push(format!("{}{line}", " ".repeat(pad)));
            line.clear();
            line_len = indent;
        }
        if !line.is_empty() {
            line.push(' ');
            line_len += 1;
        }
        line.push_str(part);
        line_len += length;
    }
    if !line.is_empty() {
        let pad = if lines.is_empty() && prefix.is_some() {
            0
        } else {
            indent
        };
        lines.push(format!("{}{line}", " ".repeat(pad)));
    }
    lines
}

impl Parser {
    fn usage(&self, width: usize, color: bool) -> String {
        let prefix = paint("usage: ", "1;34", color);
        let prog = paint(&self.prog, "1;35", color);
        let prog_len = self.prog.chars().count();
        let head = 7 + prog_len;
        let colored = if color {
            &self.colored_usage
        } else {
            &self.usage
        };
        let parts: Vec<_> = colored
            .iter()
            .zip(&self.usage)
            .map(|(styled, plain)| (styled.as_str(), plain.chars().count()))
            .collect();
        if parts.is_empty() {
            return format!("{prefix}{prog}");
        }
        let entire_width = head.saturating_add(parts.iter().map(|part| part.1 + 1).sum::<usize>());
        if entire_width <= width {
            return format!("{prefix}{prog} {}", colored.join(" "));
        }
        let (opts, pos) = parts.split_at(self.pos_start);
        let lines = if head * 4 <= width * 3 {
            let mut first = vec![(prog.as_str(), prog_len)];
            if opts.is_empty() {
                first.extend_from_slice(pos);
                usage_lines(&first, head + 1, Some(7), width)
            } else {
                first.extend_from_slice(opts);
                let mut lines = usage_lines(&first, head + 1, Some(7), width);
                lines.extend(usage_lines(pos, head + 1, None, width));
                lines
            }
        } else {
            let mut lines = vec![prog];
            let rest = usage_lines(&parts, 7, None, width);
            if rest.len() <= 1 {
                lines.extend(rest);
            } else {
                lines.extend(usage_lines(opts, 7, None, width));
                lines.extend(usage_lines(pos, 7, None, width));
            }
            lines
        };
        format!("{prefix}{}", lines.join("\n"))
    }

    fn help(&self, width: usize, color: bool) -> String {
        let mut sections = vec![self.usage(width, color)];
        if let Some(raw) = self.description.as_str() {
            sections.push(raw.trim_end_matches('\n').to_owned());
        } else if let Some(chunks) = self.description.as_array() {
            let words: Vec<_> = chunks
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect();
            sections.push(wrap(&words, width.max(11)).join("\n"));
        }
        let max_label = self
            .groups
            .values()
            .flatten()
            .map(|e| e.label.chars().count() + e.indent)
            .max()
            .unwrap_or(0);
        let position = (max_label + 2).min(width.saturating_sub(20).clamp(4, 24));
        for (group, entries) in &self.groups {
            let mut lines = vec![paint(&format!("{group}:"), "1;34", color)];
            for e in entries {
                let label = if color { &e.colored_label } else { &e.label };
                let header = format!("{}{label}", " ".repeat(e.indent));
                let plain_length = e.indent + e.label.chars().count();
                let mut body = wrap(&e.words, width.saturating_sub(position).max(11)).into_iter();
                if let Some(first) = body.next() {
                    if plain_length + 2 <= position {
                        lines.push(format!(
                            "{header}{}{first}",
                            " ".repeat(position - plain_length)
                        ));
                    } else {
                        lines.push(header);
                        lines.push(format!("{}{first}", " ".repeat(position)));
                    }
                    for more in body {
                        lines.push(format!("{}{more}", " ".repeat(position)));
                    }
                } else {
                    lines.push(header);
                }
            }
            sections.push(lines.join("\n"));
        }
        if let Some(epilog) = &self.epilog {
            sections.push(epilog.clone());
        }
        format!("{}\n", sections.join("\n\n"))
    }

    fn error(&self, message: &str) -> i32 {
        let message = arguments::backslash_replace(message);
        eprintln!(
            "{}\n{}: error: {message}",
            self.usage(width(), color_enabled()),
            self.prog
        );
        2
    }
}

fn wrap(words: &[String], width: usize) -> Vec<String> {
    let mut chunks = VecDeque::from(words.to_owned());
    let mut lines = vec![];
    while !chunks.is_empty() {
        while chunks.front().is_some_and(|s| s.trim().is_empty()) {
            chunks.pop_front();
        }
        let mut line = String::new();
        let mut len = 0;
        while let Some(chunk) = chunks.front() {
            let size = chunk.chars().count();
            if len + size <= width {
                line.push_str(&chunks.pop_front().unwrap());
                len += size;
            } else {
                if size > width && len < width {
                    let left = width - len;
                    let mut end = chunk
                        .char_indices()
                        .nth(left)
                        .map(|x| x.0)
                        .unwrap_or(chunk.len());
                    if let Some(hyphen) = chunk[..end].rfind('-')
                        && chunk[..hyphen].contains(|c| c != '-')
                    {
                        end = hyphen + 1;
                    }
                    line.push_str(&chunk[..end]);
                    chunks.front_mut().unwrap().drain(..end);
                }
                break;
            }
        }
        if !line.trim_end().is_empty() {
            lines.push(line.trim_end().to_owned());
        }
    }
    lines
}

fn parser(name: &str, args: &[String]) -> &'static Parser {
    let key = match (name, args.first().map(String::as_str)) {
        ("calibration", Some("prepare" | "freeze")) => "calibration_prepare",
        ("calibration", Some("plan" | "template" | "compare-framing")) => "calibration_plan",
        ("deslop", _) if crate::is_checkout() => "deslop_checkout",
        _ => name,
    };
    &PARSERS[key]
}

fn defaults(p: &Parser) -> Map<String, Value> {
    p.actions
        .iter()
        .filter(|a| a.kind != "Help")
        .map(|a| {
            let d = match a.default.as_str() {
                Some("@battery") => json!(arguments::display(&crate::battery_path())),
                Some(s) if s.starts_with("@workspace/") => {
                    json!(arguments::display(&crate::workspace().join(&s[11..])))
                }
                _ => a.default.clone(),
            };
            (a.dest.clone(), d)
        })
        .collect()
}

pub fn error(name: &str, message: &str) -> i32 {
    parser(name, &[]).error(message)
}

fn printable(c: char) -> bool {
    let code = c as u32;
    let pos = characters::NONPRINTABLE.partition_point(|&(_, end)| end < code);
    !characters::NONPRINTABLE
        .get(pos)
        .is_some_and(|&(start, _)| start <= code)
}

pub(crate) fn decimal(c: char) -> Option<char> {
    let code = c as u32;
    let pos = characters::DECIMAL_ZERO
        .partition_point(|&n| n <= code)
        .checked_sub(1)?;
    char::from_digit(code - characters::DECIMAL_ZERO[pos], 10)
}

fn number_text(raw: &str) -> Option<String> {
    // Python converts decimal Unicode digits to ASCII before parsing. Numeric
    // underscores must each sit between two digits.
    let text = raw
        .trim()
        .chars()
        .map(|c| decimal(c).unwrap_or(c))
        .collect::<String>();
    if text.match_indices('_').any(|(i, _)| {
        i == 0
            || i + 1 >= text.len()
            || !text.as_bytes()[i - 1].is_ascii_digit()
            || !text.as_bytes()[i + 1].is_ascii_digit()
    }) {
        return None;
    }
    Some(text.replace('_', ""))
}

pub fn python_float(raw: &str) -> Option<f64> {
    number_text(raw)?.parse().ok()
}

pub(crate) fn python_int(raw: &str) -> Option<Value> {
    let number = number_text(raw)?;
    let digits = number.strip_prefix(['+', '-']).unwrap_or(&number);
    if digits.is_empty() || digits.len() > 4300 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(json!(0));
    }
    let canonical = if number.starts_with('-') {
        format!("-{digits}")
    } else {
        digits.to_owned()
    };
    Some(if let Ok(value) = canonical.parse::<i64>() {
        json!(value)
    } else if let Ok(value) = canonical.parse::<u64>() {
        json!(value)
    } else {
        json!(canonical)
    })
}

pub fn repr(s: &str) -> String {
    repr_characters(s, s.chars().map(Character::Text))
}

pub(crate) fn repr_arg(s: &str) -> String {
    repr_characters(s, arguments::characters(s))
}

fn repr_characters(s: &str, characters: impl Iterator<Item = Character>) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for character in characters {
        let c = match character {
            Character::Text(c) => c,
            Character::Surrogate(byte) => {
                out.push_str(&format!("\\u{:04x}", 0xdc00 + u32::from(byte)));
                continue;
            }
        };
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if c == '\\' || c == quote => {
                out.push('\\');
                out.push(c);
            }
            _ if !printable(c) => {
                let n = c as u32;
                if n <= 255 {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n <= 65535 {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

impl Action {
    fn name(&self) -> &str {
        self.error_name.as_deref().unwrap_or(&self.dest)
    }
    fn value(&self, raw: &str) -> Result<Value, String> {
        let fail = || {
            format!(
                "argument {}: invalid {} value: {}",
                self.name(),
                self.ty,
                repr_arg(raw)
            )
        };
        let value = match self.ty.as_str() {
            "int" => python_int(raw).ok_or_else(fail)?,
            "float" => {
                let f = python_float(raw).ok_or_else(fail)?;
                if f.is_finite() {
                    json!(f)
                } else {
                    json!(raw.trim().to_lowercase())
                }
            }
            "Path" => json!(crate::path_string(raw)),
            _ => json!(raw),
        };
        if !self.choices.is_empty() && !self.choices.iter().any(|s| s == raw) {
            return Err(format!(
                "argument {}: invalid choice: {} (choose from {})",
                self.name(),
                repr_arg(raw),
                self.choices
                    .iter()
                    .map(|s| repr(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(value)
    }
}

enum Outcome {
    Help,
    Error(String),
    ChildError(i32),
}

#[derive(Clone, Copy)]
struct MatchedOption<'a> {
    action: &'a Action,
    spelling: &'a str,
    equals: bool,
    attached: Option<&'a str>,
}

enum Token<'a> {
    Argument,
    Delimiter,
    Option(Vec<MatchedOption<'a>>),
    UnknownOption,
}

impl Parser {
    fn exact_option(&self, spelling: &str) -> Option<(&Action, &str)> {
        self.actions.iter().find_map(|action| {
            action
                .options
                .iter()
                .find(|option| *option == spelling)
                .map(|option| (action, option.as_str()))
        })
    }

    fn find_option<'a>(&'a self, argument: &'a str) -> Token<'a> {
        if !argument.starts_with('-') || argument == "-" {
            return Token::Argument;
        }
        let (prefix, attached) = argument
            .split_once('=')
            .map_or((argument, None), |(name, value)| (name, Some(value)));
        if let Some((action, spelling)) = self.exact_option(prefix) {
            return Token::Option(vec![MatchedOption {
                action,
                spelling,
                equals: attached.is_some(),
                attached,
            }]);
        }

        let short_end = if argument.starts_with("--") {
            None
        } else {
            Some(
                argument
                    .char_indices()
                    .nth(2)
                    .map_or(argument.len(), |(index, _)| index),
            )
        };
        let mut matches = Vec::new();
        for action in &self.actions {
            for spelling in &action.options {
                if let Some(end) = short_end
                    && spelling == &argument[..end]
                {
                    matches.push(MatchedOption {
                        action,
                        spelling,
                        equals: false,
                        attached: Some(&argument[end..]),
                    });
                } else if spelling.starts_with(prefix) {
                    matches.push(MatchedOption {
                        action,
                        spelling,
                        equals: attached.is_some(),
                        attached,
                    });
                }
            }
        }
        if !matches.is_empty() {
            return Token::Option(matches);
        }

        static NEGATIVE: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"^-\.?\d").unwrap());
        if argument.contains(' ') || NEGATIVE.is_match(argument) {
            Token::Argument
        } else {
            Token::UnknownOption
        }
    }
}

fn tokenize<'a>(parser: &'a Parser, args: &'a [String]) -> Vec<Token<'a>> {
    let mut at_operands = false;
    args.iter()
        .map(|arg| {
            if at_operands {
                Token::Argument
            } else if arg == "--" {
                at_operands = true;
                Token::Delimiter
            } else {
                parser.find_option(arg)
            }
        })
        .collect()
}

struct OptionGroup<'a> {
    next: usize,
    items: Vec<(&'a Action, Option<&'a str>)>,
}

fn consume_option<'a>(
    parser: &'a Parser,
    args: &'a [String],
    tokens: &[Token<'a>],
    index: usize,
    mut found: MatchedOption<'a>,
    extras: &mut Vec<String>,
) -> Result<OptionGroup<'a>, Outcome> {
    let mut next = index + 1;
    let mut group = Vec::new();
    loop {
        let action = found.action;
        if action.nargs != 0 {
            let value = if let Some(value) = found.attached {
                value
            } else if matches!(tokens.get(next), Some(Token::Argument)) {
                let value = args[next].as_str();
                next += 1;
                value
            } else {
                return Err(Outcome::Error(format!(
                    "argument {}: expected one argument",
                    action.name()
                )));
            };
            group.push((action, Some(value)));
            break;
        }

        let Some(tail) = found.attached else {
            group.push((action, None));
            break;
        };
        if found.spelling.chars().count() != 2
            || found.equals
            || tail.is_empty()
            || tail.starts_with('-')
        {
            return Err(Outcome::Error(format!(
                "argument {}: ignored explicit argument {}",
                action.name(),
                repr_arg(tail),
            )));
        }

        // Resolve the whole short-option cluster before invoking its actions.
        // An invalid attached argument therefore takes precedence over -h.
        group.push((action, None));
        let end = tail
            .chars()
            .next()
            .expect("nonempty option tail")
            .len_utf8();
        let spelling = format!("-{}", &tail[..end]);
        let Some((next_action, next_spelling)) = parser.exact_option(&spelling) else {
            extras.push(format!("-{tail}"));
            break;
        };
        let rest = &tail[end..];
        let (rest, equals) = rest
            .strip_prefix('=')
            .map_or((rest, false), |value| (value, true));
        found = MatchedOption {
            action: next_action,
            spelling: next_spelling,
            equals,
            attached: (equals || !rest.is_empty()).then_some(rest),
        };
    }
    Ok(OptionGroup { next, items: group })
}

fn store(
    parser: &Parser,
    action: &Action,
    argument: Option<&str>,
    attrs: &mut Map<String, Value>,
) -> Result<(), Outcome> {
    if action.kind == "Help" {
        print!("{}", parser.help(width(), color_enabled()));
        return Err(Outcome::Help);
    }
    let value = if let Some(text) = argument {
        action.value(text).map_err(Outcome::Error)?
    } else {
        Value::Bool(true)
    };
    if action.kind == "Append" {
        attrs
            .get_mut(&action.dest)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(value);
    } else {
        attrs.insert(action.dest.clone(), value);
    }
    Ok(())
}

fn consume(
    parser: &Parser,
    args: &[String],
    attrs: &mut Map<String, Value>,
    extras: &mut Vec<String>,
) -> Result<(), i32> {
    let mut used = HashSet::new();
    let mut positional = parser
        .actions
        .iter()
        .filter(|action| action.options.is_empty());
    let mut pending = positional.next();
    let tokens = tokenize(parser, args);
    let result: Result<(), Outcome> = (|| {
        let mut index = 0;
        while let Some(token) = tokens.get(index) {
            match token {
                Token::UnknownOption => {
                    extras.push(args[index].clone());
                    index += 1;
                }
                Token::Option(matches) => {
                    let [found] = matches.as_slice() else {
                        let names = matches
                            .iter()
                            .map(|candidate| candidate.spelling)
                            .collect::<Vec<_>>();
                        return Err(Outcome::Error(format!(
                            "ambiguous option: {} could match {}",
                            args[index],
                            names.join(", "),
                        )));
                    };
                    let group = consume_option(parser, args, &tokens, index, *found, extras)?;
                    for (action, value) in group.items {
                        store(parser, action, value, attrs)?;
                        used.insert(&action.dest);
                    }
                    index = group.next;
                }
                Token::Argument | Token::Delimiter => {
                    let Some(action) = pending else {
                        extras.push(args[index].clone());
                        index += 1;
                        continue;
                    };
                    let start = index + usize::from(matches!(token, Token::Delimiter));
                    let Some(value) = args.get(start) else {
                        break;
                    };
                    store(parser, action, Some(value), attrs)?;
                    used.insert(&action.dest);
                    index = start + 1;
                    if let Some(child) = parser.children.get(value) {
                        attrs.extend(defaults(child));
                        consume(child, &args[index..], attrs, extras)
                            .map_err(Outcome::ChildError)?;
                        break;
                    }
                    if matches!(tokens.get(index), Some(Token::Delimiter)) {
                        index += 1;
                    }
                    pending = positional.next();
                }
            }
        }

        let missing: Vec<_> = parser
            .actions
            .iter()
            .filter(|action| action.required && !used.contains(&action.dest))
            .map(Action::name)
            .collect();
        if !missing.is_empty() {
            return Err(Outcome::Error(format!(
                "the following arguments are required: {}",
                missing.join(", ")
            )));
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(Outcome::Help) => Err(0),
        Err(Outcome::Error(message)) => Err(parser.error(&message)),
        Err(Outcome::ChildError(code)) => Err(code),
    }
}

pub fn parse(name: &str, args: &[String]) -> Result<Value, i32> {
    let p = parser(name, args);
    let mut attrs = defaults(p);
    let mut extras = vec![];
    consume(p, args, &mut attrs, &mut extras)?;
    if !extras.is_empty() {
        return Err(p.error(&format!("unrecognized arguments: {}", extras.join(" "))));
    }
    Ok(Value::Object(attrs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_styles_do_not_add_to_the_usage_width() {
        let parser = parser("observe", &[]);
        assert_eq!(
            parser.usage(36, true),
            "\x1b[1;34musage: \x1b[0m\x1b[1;35mobserve.py\x1b[0m [\x1b[32m-h\x1b[0m]\n                  \x1b[32m{report,watch} ...\x1b[0m",
        );
        assert!(
            parser.help(78, true).contains(
                "\x1b[1;34moptions:\x1b[0m\n  \x1b[1;32m-h\x1b[0m, \x1b[1;36m--help\x1b[0m"
            )
        );
    }

    #[test]
    fn subcommands_reinterpret_the_parent_delimiter() {
        let args = ["--", "report", "--json", "--", "--"].map(str::to_owned);
        let parsed = parse("observe", &args).unwrap();
        assert_eq!(parsed["command"], "report");
        assert_eq!(parsed["path"], "--");
        assert_eq!(parsed["json"], true);
    }

    #[test]
    fn short_options_resolve_missing_values_before_help() {
        let args = ["-ho", "--"].map(str::to_owned);
        let parser = parser("deslop", &args);
        let tokens = tokenize(parser, &args);
        let Token::Option(options) = &tokens[0] else {
            panic!("expected an option cluster")
        };
        let result = consume_option(parser, &args, &tokens, 0, options[0], &mut Vec::new());
        assert!(
            matches!(result, Err(Outcome::Error(message)) if message == "argument -o/--output: expected one argument")
        );
    }
}
