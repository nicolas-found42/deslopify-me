//! Terminal text measurement, word breaks and clipping.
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

/// Word breaks by Rich's display-cell rules, keeping the spaces between words.
fn cuts(line: &str, columns: usize) -> Vec<usize> {
    crate::regexes! {
        WORD = r"\s*\S+\s*";
    }
    let columns = columns.max(1);
    let mut cuts = vec![0];
    let mut used = 0;
    for word in WORD.find_iter(line) {
        let body = word.as_str();
        let cells = cell_width(body.trim_end());
        if used + cells <= columns {
            used += cell_width(body);
        } else if cells <= columns {
            cuts.push(word.start());
            used = cell_width(body);
        } else {
            let mut start = word.start();
            used = 0;
            for (offset, cells) in cell_spans(body) {
                if used + cells > columns {
                    if start > 0 {
                        cuts.push(start);
                    }
                    start = word.start() + offset;
                    used = 0;
                }
                used += cells;
            }
            if start > 0 && used > 0 {
                cuts.push(start);
            }
        }
    }
    cuts.push(line.len());
    cuts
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
        for bounds in cuts(&line, width).windows(2) {
            rows.push(clip_to_width(&line[bounds[0]..bounds[1]], width));
        }
    }
    rows
}
