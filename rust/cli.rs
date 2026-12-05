//! All six commands share one argument grammar. Its data lives
//! in commands.json, including option order and permitted help-text breaks.
mod help;

use crate::arguments::{self, Character};
use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    io::{self, IsTerminal},
    sync::LazyLock,
};

#[derive(Default, Deserialize, PartialEq)]
enum ActionKind {
    #[default]
    Store,
    Append,
    StoreTrue,
    Help,
    SubParsers,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Action {
    dest: String,
    help: Vec<String>,
    metavar: Option<String>,
    options: Vec<String>,
    kind: ActionKind,
    #[serde(rename = "type")]
    ty: Option<String>,
    choices: Vec<String>,
    required: bool,
    default: Value,
}
#[derive(Deserialize)]
struct Parser {
    prog: String,
    description: Option<help::Description>,
    summary: Option<Vec<String>>,
    epilog: Option<String>,
    #[serde(default)]
    groups: IndexMap<String, Vec<String>>,
    #[serde(default)]
    actions: Vec<Action>,
    #[serde(default)]
    children: IndexMap<String, Parser>,
}
static PARSERS: LazyLock<IndexMap<String, Parser>> = LazyLock::new(|| {
    let mut parsers: IndexMap<String, Parser> =
        serde_json::from_str(include_str!("resources/commands.json"))
            .expect("valid command grammar");
    for parser in parsers.values_mut() {
        parser.complete_grammar();
    }
    parsers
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
    arguments::color_enabled(&io::stdout())
}

impl Parser {
    fn complete_grammar(&mut self) {
        for action in &mut self.actions {
            if action.dest.is_empty() {
                let name = action
                    .options
                    .iter()
                    .find_map(|option| option.strip_prefix("--"))
                    .expect("a positional or short-only argument needs a destination");
                action.dest = name.replace('-', "_");
            }
        }
        if !self.children.is_empty() {
            self.actions.push(Action {
                dest: "command".into(),
                kind: ActionKind::SubParsers,
                choices: self.children.keys().cloned().collect(),
                required: true,
                ..Action::default()
            });
        }
        self.actions.insert(
            0,
            Action {
                dest: "help".into(),
                help: vec!["show this help message and exit".into()],
                options: vec!["-h".into(), "--help".into()],
                kind: ActionKind::Help,
                ..Action::default()
            },
        );
        for child in self.children.values_mut() {
            child.complete_grammar();
        }
    }

    fn error(&self, message: &str) -> i32 {
        crate::output::print_argument_stderr(format_args!(
            "{}\n{}: error: {message}",
            self.usage(width(), color_enabled()),
            self.prog
        ));
        2
    }
}

fn parser(name: &str, args: &[String]) -> &'static Parser {
    let key = match (name, args.first().map(String::as_str)) {
        ("calibration", Some("prepare" | "freeze")) => "calibration_prepare",
        ("calibration", Some("plan" | "template" | "compare-framing")) => "calibration_plan",
        _ => name,
    };
    &PARSERS[key]
}

fn defaults(p: &Parser) -> Map<String, Value> {
    p.actions
        .iter()
        .filter(|a| a.kind != ActionKind::Help)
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
    if c.is_ascii() {
        return !c.is_ascii_control();
    }
    // The CLI representation escapes Unicode separators and all Other categories.
    crate::regexes! { NONPRINTABLE = r"[\p{Z}\p{C}]"; }
    !NONPRINTABLE.is_match(c.encode_utf8(&mut [0; 4]))
}

const DECIMAL_ZERO: &[u32] = &[
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x10d40, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0,
    0x11650, 0x116c0, 0x116d0, 0x116da, 0x11730, 0x118e0, 0x11950, 0x11bf0, 0x11c50, 0x11d50,
    0x11da0, 0x11f50, 0x16130, 0x16a60, 0x16ac0, 0x16b50, 0x16d70, 0x1ccf0, 0x1d7ce, 0x1d7d8,
    0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e5f1, 0x1e950, 0x1fbf0,
];

pub(crate) fn decimal(c: char) -> Option<char> {
    let code = c as u32;
    let pos = DECIMAL_ZERO
        .partition_point(|&n| n <= code)
        .checked_sub(1)?;
    char::from_digit(code - DECIMAL_ZERO[pos], 10)
}

fn number_text(raw: &str) -> Option<String> {
    // Normalize decimal Unicode digits for parsing. Each numeric underscore
    // must sit between two digits.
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

pub fn parse_float(raw: &str) -> Option<f64> {
    number_text(raw)?.parse().ok()
}

pub(crate) fn parse_int(raw: &str) -> Option<Value> {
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
    repr_with(s, printable)
}

pub(crate) fn repr_with(s: &str, printable: impl Fn(char) -> bool) -> String {
    repr_characters(s, s.chars().map(Character::Text), printable)
}

pub(crate) fn repr_arg(s: &str) -> String {
    repr_characters(s, arguments::characters(s), printable)
}

fn repr_characters(
    s: &str,
    characters: impl Iterator<Item = Character>,
    printable: impl Fn(char) -> bool,
) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for character in characters {
        let c = match character {
            Character::Text(c) => c,
            Character::Surrogate(unit) => {
                out.push_str(&format!("\\u{unit:04x}"));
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
    fn takes_value(&self) -> bool {
        !matches!(self.kind, ActionKind::Help | ActionKind::StoreTrue)
    }

    fn name(&self) -> String {
        if self.options.is_empty() {
            self.dest.clone()
        } else {
            self.options.join("/")
        }
    }
    fn value(&self, raw: &str) -> Result<Value, String> {
        let ty = self.ty.as_deref().unwrap_or("str");
        let fail = || {
            format!(
                "argument {}: invalid {} value: {}",
                self.name(),
                ty,
                repr_arg(raw)
            )
        };
        let value = match ty {
            "int" => parse_int(raw).ok_or_else(fail)?,
            "float" => {
                let f = parse_float(raw).ok_or_else(fail)?;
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
    Error(String),
    Exit(i32),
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

        crate::regexes! { NEGATIVE = r"^-\.?\d"; }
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
        if action.takes_value() {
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
    if action.kind == ActionKind::Help {
        let help = parser.help(width(), color_enabled());
        return Err(Outcome::Exit(crate::output::finish_help(&help)));
    }
    let value = if let Some(text) = argument {
        action.value(text).map_err(Outcome::Error)?
    } else {
        Value::Bool(true)
    };
    if action.kind == ActionKind::Append {
        attrs
            .entry(action.dest.clone())
            .or_insert_with(|| action.default.clone())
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
    include_defaults: bool,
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
                        if include_defaults {
                            attrs.extend(defaults(child));
                        }
                        consume(child, &args[index..], attrs, extras, include_defaults)
                            .map_err(Outcome::Exit)?;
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
        Err(Outcome::Error(message)) => Err(parser.error(&message)),
        Err(Outcome::Exit(code)) => Err(code),
    }
}

pub fn parse(name: &str, args: &[String]) -> Result<Value, i32> {
    parse_arguments(name, args, true)
}

/// Run a batch command, preserving the parser's help and usage exit codes.
pub(crate) fn run_command(
    name: &str,
    args: &[String],
    execute: impl FnOnce(&Value) -> Result<(), String>,
) -> i32 {
    let values = match parse(name, args) {
        Ok(values) => values,
        Err(status) => return status,
    };
    match execute(&values) {
        Ok(()) => 0,
        Err(error) => {
            crate::output::print_stderr(format_args!("{error}"));
            1
        }
    }
}

pub(crate) fn parse_explicit(name: &str, args: &[String]) -> Result<Value, i32> {
    parse_arguments(name, args, false)
}

fn parse_arguments(name: &str, args: &[String], include_defaults: bool) -> Result<Value, i32> {
    let p = parser(name, args);
    let mut attrs = if include_defaults {
        defaults(p)
    } else {
        Map::new()
    };
    let mut extras = vec![];
    consume(p, args, &mut attrs, &mut extras, include_defaults)?;
    if !extras.is_empty() {
        return Err(p.error(&format!("unrecognized arguments: {}", extras.join(" "))));
    }
    Ok(Value::Object(attrs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_characters_match_the_cli_contract() {
        use sha2::{Digest, Sha256};
        // SHA-256 of one printability byte per Unicode scalar in code point order.
        // Captured from the original CLI table to detect Unicode dependency drift.
        let flags: Vec<_> = (0..=0x10ffff)
            .filter_map(char::from_u32)
            .map(|c| u8::from(printable(c)))
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(flags)),
            "80ea579b5ad899e9c1d18c88611616452e274d88481e2bb814caf6d6d72f0338"
        );
    }

    #[test]
    fn ansi_styles_do_not_add_to_the_usage_width() {
        let parser = parser("observe", &[]);
        assert_eq!(
            parser.usage(36, true),
            "\x1b[1;34musage: \x1b[0m\x1b[1;35mdeslop-observe\x1b[0m [\x1b[32m-h\x1b[0m]\n                      \x1b[32m{report,watch} ...\x1b[0m",
        );
        assert!(
            parser.help(78, true).contains(
                "\x1b[1;34moptions:\x1b[0m\n  \x1b[1;32m-h\x1b[0m, \x1b[1;36m--help\x1b[0m"
            )
        );
    }

    fn example_parser() -> Parser {
        let mut parser: Parser = serde_json::from_value(json!({
            "prog": "example",
            "actions": [
                {"options": ["-o", "--output"], "type": "Path", "help": ["write the result here instead of stdout"]},
                {"options": ["--price"], "metavar": "SPEC=IN,OUT"}
            ],
        })).unwrap();
        parser.complete_grammar();
        parser
    }

    #[test]
    fn help_preserves_aliases_custom_value_names_and_child_summaries() {
        let help = example_parser().help(1000, false);
        assert!(help.lines().next().unwrap().contains("[-o OUTPUT]"));
        assert!(
            help.lines()
                .any(|line| line.starts_with("  -o, --output OUTPUT")
                    && line.ends_with("write the result here instead of stdout"))
        );
        assert!(help.contains("[--price SPEC=IN,OUT]"));

        let family = parser("calibration", &["plan".into()]);
        let help = family.help(1000, false);
        let summary = help
            .lines()
            .find(|line| line.starts_with("    compare-framing "))
            .unwrap();
        assert!(summary.ends_with("live: defect vs clean question framing against labels"));
        assert_eq!(
            family.children["template"].usage(1000, false),
            "usage: deslop-calibrate template [-h] --out OUT [--per-genre PER_GENRE]"
        );
    }

    #[test]
    fn custom_help_groups_follow_their_declared_member_order() {
        let mut parser: Parser = serde_json::from_value(json!({
            "prog": "example",
            "actions": [{"options": ["--alpha"]}, {"options": ["--beta"]}],
            "groups": {"Custom": ["beta", "alpha"]}
        }))
        .unwrap();
        parser.complete_grammar();
        assert!(
            parser
                .help(80, false)
                .ends_with("Custom:\n  --beta BETA\n  --alpha ALPHA\n")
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
        let parser = example_parser();
        let tokens = tokenize(&parser, &args);
        let Token::Option(options) = &tokens[0] else {
            panic!("expected an option cluster")
        };
        let result = consume_option(&parser, &args, &tokens, 0, options[0], &mut Vec::new());
        assert!(
            matches!(result, Err(Outcome::Error(message)) if message == "argument -o/--output: expected one argument")
        );
    }
}
