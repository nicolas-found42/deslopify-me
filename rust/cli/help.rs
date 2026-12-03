use super::{Action, ActionKind, Parser};
use serde::Deserialize;
use std::{collections::VecDeque, sync::LazyLock};

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Description {
    Verbatim(String),
    Wrapped(Vec<String>),
}

impl Action {
    fn value_label(&self) -> String {
        if let Some(label) = &self.metavar {
            label.clone()
        } else if !self.choices.is_empty() {
            format!("{{{}}}", self.choices.join(","))
        } else if self.options.is_empty() {
            self.dest.clone()
        } else {
            self.dest.to_uppercase()
        }
    }

    fn usage(&self, color: bool) -> String {
        let optional = |text: String| {
            if self.required {
                text
            } else {
                format!("[{text}]")
            }
        };
        let Some(option) = self.options.first() else {
            let mut value = self.value_label();
            if self.kind == ActionKind::SubParsers {
                value.push_str(" ...");
            }
            return paint(&optional(value), "32", color);
        };
        let style = if option.starts_with("--") { "36" } else { "32" };
        let mut text = option.clone();
        if self.takes_value() {
            text.push(' ');
            if color {
                text.push_str("\x1b[33m");
            }
            text.push_str(&self.value_label());
        }
        optional(paint(&text, style, color))
    }

    fn label(&self, color: bool) -> String {
        if self.options.is_empty() {
            return paint(&self.value_label(), "1;32", color);
        }
        let mut label = self
            .options
            .iter()
            .map(|option| {
                let style = if option.starts_with("--") {
                    "1;36"
                } else {
                    "1;32"
                };
                paint(option, style, color)
            })
            .collect::<Vec<_>>()
            .join(", ");
        if self.takes_value() {
            label.push(' ');
            label.push_str(&paint(&self.value_label(), "1;33", color));
        }
        label
    }
}

#[derive(Clone)]
struct DisplayText {
    text: String,
    width: usize,
}

impl DisplayText {
    fn new(color: bool, render: impl Fn(bool) -> String) -> Self {
        let plain = render(false);
        Self {
            width: plain.chars().count(),
            text: if color { render(true) } else { plain },
        }
    }
}

struct Entry<'a> {
    label: DisplayText,
    indent: usize,
    words: &'a [String],
}

fn paint(text: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{style}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

fn usage_lines(
    parts: &[DisplayText],
    indent: usize,
    prefix: Option<usize>,
    width: usize,
) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    let mut line_len = prefix.unwrap_or(indent);
    for part in parts {
        let length = part.width;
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
        line.push_str(&part.text);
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
    pub(super) fn usage(&self, width: usize, color: bool) -> String {
        let prefix = paint("usage: ", "1;34", color);
        let prog = paint(&self.prog, "1;35", color);
        let prog_len = self.prog.chars().count();
        let head = 7 + prog_len;
        let (mut ordered, positionals): (Vec<&Action>, _) =
            self.actions.iter().partition(|a| !a.options.is_empty());
        let pos_start = ordered.len();
        ordered.extend(positionals);
        let parts: Vec<_> = ordered
            .into_iter()
            .map(|action| DisplayText::new(color, |color| action.usage(color)))
            .collect();
        if parts.is_empty() {
            return format!("{prefix}{prog}");
        }
        let entire_width =
            head.saturating_add(parts.iter().map(|part| part.width + 1).sum::<usize>());
        if entire_width <= width {
            return format!(
                "{prefix}{prog} {}",
                parts
                    .iter()
                    .map(|part| part.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
        let (opts, pos) = parts.split_at(pos_start);
        let lines = if head * 4 <= width * 3 {
            let mut first = vec![DisplayText {
                text: prog,
                width: prog_len,
            }];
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

    fn entries<'a>(&'a self, group: Vec<&'a Action>, color: bool) -> Vec<Entry<'a>> {
        let mut entries = Vec::new();
        for action in group {
            entries.push(Entry {
                label: DisplayText::new(color, |c| action.label(c)),
                indent: 2,
                words: &action.help,
            });
            if action.kind == ActionKind::SubParsers {
                for (name, child) in &self.children {
                    if let Some(words) = &child.summary {
                        entries.push(Entry {
                            label: DisplayText::new(color, |c| paint(name, "1;32", c)),
                            indent: 4,
                            words,
                        });
                    }
                }
            }
        }
        entries
    }

    pub(super) fn help(&self, width: usize, color: bool) -> String {
        let mut sections = vec![self.usage(width, color)];
        match &self.description {
            Some(Description::Verbatim(raw)) => {
                sections.push(raw.trim_end_matches('\n').to_owned())
            }
            Some(Description::Wrapped(fragments)) => {
                sections.push(wrap(fragments, width.max(11)).join("\n"))
            }
            None => {}
        }
        let custom = self.groups.iter().map(|(name, members)| {
            let actions = members
                .iter()
                .map(|dest| {
                    self.actions
                        .iter()
                        .find(|action| &action.dest == dest)
                        .expect("help group references a command action")
                })
                .collect();
            (name.as_str(), actions)
        });
        let (positional, options): (Vec<_>, Vec<_>) = self
            .actions
            .iter()
            .filter(|action| {
                !self
                    .groups
                    .values()
                    .flatten()
                    .any(|dest| dest == &action.dest)
            })
            .partition(|action| action.options.is_empty());
        let groups: Vec<_> = [("positional arguments", positional), ("options", options)]
            .into_iter()
            .chain(custom)
            .filter(|(_, actions)| !actions.is_empty())
            .map(|(name, actions)| (name, self.entries(actions, color)))
            .collect();
        let max_label = groups
            .iter()
            .flat_map(|(_, entries)| entries)
            .map(|e| e.label.width + e.indent)
            .max()
            .unwrap_or(0);
        let position = (max_label + 2).min(width.saturating_sub(20).clamp(4, 24));
        for (group, entries) in groups {
            let mut lines = vec![paint(&format!("{group}:"), "1;34", color)];
            for e in entries {
                let label = e.label.text;
                let header = format!("{}{label}", " ".repeat(e.indent));
                let plain_length = e.indent + e.label.width;
                let mut body = wrap(e.words, width.saturating_sub(position).max(11)).into_iter();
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
}

// Spaces and authored fragment boundaries are permitted wrapping points.
fn wrap(fragments: &[String], width: usize) -> Vec<String> {
    static CHUNK: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s+|\S+").unwrap());
    let mut chunks: VecDeque<_> = fragments
        .iter()
        .flat_map(|fragment| CHUNK.find_iter(fragment).map(|m| m.as_str()))
        .collect();
    let mut lines = vec![];
    while !chunks.is_empty() {
        while chunks.front().is_some_and(|s| s.trim().is_empty()) {
            chunks.pop_front();
        }
        let mut line = String::new();
        let mut len = 0;
        while let Some(&chunk) = chunks.front() {
            let size = chunk.chars().count();
            if len + size <= width {
                line.push_str(chunk);
                chunks.pop_front();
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
                    *chunks.front_mut().unwrap() = &chunk[end..];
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
