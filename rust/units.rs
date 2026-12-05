//! Lossless paragraph and sentence grouping with original separators.

use crate::payload::Version;
use crate::preservation::{
    IndexedText, ProtectedText, is_blank, is_space, lines, trim, word_count,
};

pub(crate) const DEFAULT_UNIT_WORDS: usize = 220;

pub const SEGMENTER_VERSION: &str = "3.0";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Unit {
    pub text: String,
    pub sep: String,
    pub frozen: bool,
    pub start: usize,
    pub end: usize,
    pub section: String,
}

impl Unit {
    fn new(text: String, sep: String, frozen: bool, start: usize, end: usize) -> Self {
        Self {
            text,
            sep,
            frozen,
            start,
            end,
            section: String::new(),
        }
    }
}

pub fn split_units(text: &str, max_words: usize) -> Result<Vec<Unit>, &'static str> {
    split_for_payload(text, max_words, Version::Current)
}

pub(crate) fn split_for_payload(
    text: &str,
    max_words: usize,
    version: Version,
) -> Result<Vec<Unit>, &'static str> {
    if max_words == 0 {
        return Err("max_words must be positive");
    }
    let parsed = ProtectedText::for_payload(text, version);
    let indexed = parsed.source();
    let protected = parsed.spans();
    let span_ranges: Vec<_> = protected
        .iter()
        .map(|span| {
            (
                indexed.offset(span.start),
                indexed.offset(span.end),
                span.kind,
            )
        })
        .collect();
    let view = parsed.analysis_view(false);
    let view = IndexedText::new(&view);
    let mut blocks = Vec::new();
    let mut separator = String::new();
    let mut body: Option<usize> = None;

    for (offset, line) in lines(text) {
        let offset = indexed.offset(offset);
        let line_end = offset + line.chars().count();
        let inside = span_ranges
            .iter()
            .any(|&(start, end, _)| start < offset && offset < end);
        let line_frozen = is_blank(view.slice(offset..line_end));
        let section_start = span_ranges
            .iter()
            .any(|&(start, _, kind)| start == offset && matches!(kind, "heading" | "references"));
        if let Some(start) = body
            && !inside
        {
            let frozen = is_blank(view.slice(start..offset));
            if section_start || frozen != line_frozen || is_blank(line) {
                blocks.push(Unit::new(
                    indexed.slice(start..offset).to_owned(),
                    std::mem::take(&mut separator),
                    frozen,
                    start,
                    offset,
                ));
                body = None;
            }
        }
        if !inside && is_blank(line) {
            separator.push_str(line);
        } else if body.is_none() {
            body = Some(offset);
        }
    }
    let end = indexed.len();
    if let Some(start) = body {
        blocks.push(Unit::new(
            indexed.slice(start..end).to_owned(),
            separator,
            is_blank(view.slice(start..end)),
            start,
            end,
        ));
    } else if !separator.is_empty() {
        blocks.push(Unit::new(String::new(), separator, true, end, end));
    }

    let headings: Vec<_> = protected
        .iter()
        .filter(|span| span.kind == "heading")
        .map(|span| (indexed.offset(span.start), trim(span.text)))
        .collect();
    let mut expanded = Vec::new();
    for mut unit in blocks {
        unit.section = headings
            .iter()
            .rev()
            .find(|&&(start, _)| start <= unit.start)
            .map_or("", |&(_, text)| text)
            .to_owned();
        if unit.frozen || word_count(&unit.text) <= max_words {
            expanded.push(unit);
            continue;
        }
        let boundaries = ProtectedText::for_payload(&unit.text, version)
            .analyze_sentences(true)
            .1
            .into_iter()
            .map(|sentence| sentence.end)
            .filter(|&end| {
                !span_ranges
                    .iter()
                    .any(|&(start, stop, _)| start < unit.start + end && unit.start + end < stop)
            });
        let content = IndexedText::new(&unit.text);
        let (mut begin, mut previous, mut separator) = (0, 0, unit.sep);
        for boundary in boundaries {
            if previous > begin && word_count(content.slice(begin..boundary)) > max_words {
                expanded.push(Unit {
                    text: content.slice(begin..previous).to_owned(),
                    sep: std::mem::take(&mut separator),
                    frozen: false,
                    start: unit.start + begin,
                    end: unit.start + previous,
                    section: unit.section.clone(),
                });
                let spaces = content
                    .slice(previous..content.len())
                    .chars()
                    .take_while(|c| is_space(*c))
                    .count();
                begin = previous + spaces;
                separator = content.slice(previous..begin).to_owned();
            }
            previous = boundary;
        }
        if begin < content.len() || !separator.is_empty() {
            expanded.push(Unit {
                text: content.slice(begin..content.len()).to_owned(),
                sep: separator,
                frozen: begin == content.len(),
                start: unit.start + begin,
                end: unit.end,
                section: unit.section,
            });
        }
    }

    let mut groups: Vec<Unit> = Vec::new();
    for unit in expanded {
        if !unit.frozen
            && let Some(last) = groups.last_mut()
            && !last.frozen
            && last.section == unit.section
        {
            let combined = format!("{}{}{}", last.text, unit.sep, unit.text);
            if word_count(&combined) <= max_words {
                last.text = combined;
                last.end = unit.end;
                continue;
            }
        }
        groups.push(unit);
    }
    Ok(groups)
}

pub fn join_units(texts: &[String], units: &[Unit]) -> Result<String, &'static str> {
    if texts.len() != units.len() {
        return Err("Each unit needs exactly one result");
    }
    let mut output = String::new();
    for (text, unit) in texts.iter().zip(units) {
        output.push_str(&unit.sep);
        output.push_str(text);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_offsets_and_separators_round_trip() {
        let text =
            "\n# Título\n\nUne lettre: Café. Puis un test. Une autre idée.\n\n> Citation figée.\n";
        let units = split_units(text, 4).unwrap();
        let source = IndexedText::new(text);
        assert_eq!(
            units
                .iter()
                .map(|u| (u.start, u.end, u.frozen))
                .collect::<Vec<_>>(),
            [
                (1, 10, true),
                (11, 28, false),
                (29, 42, false),
                (43, 59, false),
                (60, 78, true)
            ]
        );
        assert!(units.iter().all(|u| source.slice(u.start..u.end) == u.text));
        assert!(units.iter().all(|u| u.section == "# Título"));
        let texts: Vec<_> = units.iter().map(|u| u.text.clone()).collect();
        assert_eq!(join_units(&texts, &units).unwrap(), text);
    }
}
