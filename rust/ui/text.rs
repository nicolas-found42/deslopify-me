//! Terminal text measurement, word breaks and clipping.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

pub(crate) fn cell_prefix(s: &str, cells: usize) -> &str {
    let mut used = 0;
    for (at, g) in unicode_segmentation::UnicodeSegmentation::grapheme_indices(s, true) {
        used += width(g);
        if used > cells {
            return &s[..at];
        }
    }
    s
}

/// Break paragraphs on words and split a single long word by its display cells.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    if columns == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && width(&line) + 1 + width(word) > columns {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for character in word.chars() {
                let cells = UnicodeWidthChar::width(character).unwrap_or(0);
                if width(&line) + cells > columns && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(character);
            }
        }
        lines.push(line);
    }
    lines
}

/// Setup measures individual characters, styled spans use graphemes, and reports
/// use Rich's display-cell rules. All three preserve the spaces between words.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum LineBreaks {
    Characters,
    Graphemes,
    Report,
}

impl LineBreaks {
    pub(super) fn cuts(self, line: &str, columns: usize) -> Vec<usize> {
        crate::regexes! {
            WORD = r"\s*\S+\s*";
            SETUP_WORD = r"[\s\x1c-\x1f]*[^\s\x1c-\x1f]+[\s\x1c-\x1f]*";
        }
        let columns = columns.max(1);
        let words = if self == Self::Characters {
            &*SETUP_WORD
        } else {
            &*WORD
        };
        let measure = if self == Self::Report {
            cell_width
        } else {
            width
        };
        let mut cuts = vec![0];
        let mut used = 0;
        for word in words.find_iter(line) {
            let body = word.as_str();
            let trimmed = if self == Self::Characters {
                body.trim_end_matches(crate::preservation::is_space)
            } else {
                body.trim_end()
            };
            let cells = measure(trimmed);
            if used + cells <= columns || (self == Self::Characters && cells == 0) {
                used += measure(body);
            } else if cells <= columns {
                cuts.push(word.start());
                used = measure(body);
            } else {
                let mut start = word.start();
                used = 0;
                let mut fold = |offset: usize, cells: usize| {
                    let at = word.start() + offset;
                    let can_split = match self {
                        Self::Characters => at > start,
                        Self::Graphemes => used > 0,
                        Self::Report => true,
                    };
                    if used + cells > columns && can_split {
                        if start > 0 {
                            cuts.push(start);
                        }
                        start = at;
                        used = 0;
                    }
                    used += cells;
                };
                match self {
                    Self::Characters => body
                        .char_indices()
                        .for_each(|(at, ch)| fold(at, ch.width().unwrap_or(0))),
                    Self::Graphemes => body
                        .grapheme_indices(true)
                        .for_each(|(at, g)| fold(at, width(g))),
                    Self::Report => cell_spans(body)
                        .into_iter()
                        .for_each(|(at, cells)| fold(at, cells)),
                }
                if start > 0 && (self != Self::Report || used > 0) {
                    cuts.push(start);
                }
            }
        }
        cuts.push(line.len());
        cuts
    }
}
fn expand_tabs(line: &str) -> String {
    let mut expanded = String::new();
    for (index, part) in line.split('\t').enumerate() {
        if index > 0 {
            let spaces = 8 - cell_width(&expanded) % 8;
            expanded.extend(std::iter::repeat_n(' ', spaces));
        }
        expanded.push_str(part);
    }
    expanded
}

// Keep combining marks with the preceding character when measuring cells.
// Individual regional indicators are allowed split points.
fn cell_spans(value: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut chars = value.char_indices();
    let mut measured = None;
    while let Some((start, ch)) = chars.next() {
        match ch {
            '\u{200d}' => {
                if spans.is_empty() {
                    spans.push((start, 0));
                } else {
                    chars.next();
                }
            }
            '\u{fe0f}' => {
                if let Some((_, width)) = spans.last_mut() {
                    if let Some(previous) = measured
                        && *width == 1
                        && format!("{previous}\u{fe0f}").width() == 2
                    {
                        *width = 2;
                        measured = None;
                    }
                } else {
                    spans.push((start, 0));
                }
            }
            _ => {
                let width = match ch {
                    '\u{2028}' | '\u{2029}' | '\u{1f3fb}'..='\u{1f3ff}' => 0,
                    _ => ch.width().unwrap_or(0),
                };
                if width > 0 || spans.is_empty() {
                    spans.push((start, width));
                    if width > 0 {
                        measured = Some(ch);
                    }
                }
            }
        }
    }
    spans
}

fn cell_width(value: &str) -> usize {
    if value.bytes().all(|byte| (32..127).contains(&byte)) {
        value.len()
    } else {
        cell_spans(value).iter().map(|(_, width)| width).sum()
    }
}

fn clip_to_width(line: &str, width: usize) -> String {
    let cut = line.chars().count().saturating_sub(width);
    let trailing = line
        .chars()
        .rev()
        .take_while(|ch| ch.is_whitespace())
        .count();
    let trimmed = line
        .chars()
        .take(line.chars().count() - cut.min(trailing))
        .collect::<String>();
    if cell_width(&trimmed) <= width {
        return trimmed;
    }
    let mut remaining = width;
    for (index, cells) in cell_spans(&trimmed) {
        if cells > remaining {
            return trimmed[..index].to_owned() + &" ".repeat(remaining);
        }
        remaining -= cells;
    }
    trimmed
}

pub(crate) fn wrap_terminal(row: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let row = row.replace(['\x07', '\x08', '\x0b', '\x0c', '\r'], "");
    let mut rows = Vec::new();
    for line in row.split('\n') {
        let line = expand_tabs(line);
        for bounds in LineBreaks::Report.cuts(&line, width).windows(2) {
            rows.push(clip_to_width(&line[bounds[0]..bounds[1]], width));
        }
    }
    rows
}
