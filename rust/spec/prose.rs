//! Editable prose regions with each rendered character mapped to its source bytes.

use super::{ProtectedText, curly};
use crate::preservation::is_space;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Prose {
    pub text: String,
    characters: Vec<(usize, Range<usize>)>,
}

impl Prose {
    pub fn regions(parsed: &ProtectedText<'_>) -> Vec<Self> {
        let source = parsed.source().text;
        let spans = parsed.spans();
        let mut regions = Vec::new();
        let mut region = Self::default();
        for (event, range) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
            match event {
                event @ (Event::Text(_) | Event::SoftBreak) => {
                    let overlapping =
                        &spans[spans.partition_point(|span| span.end <= range.start)..];
                    let raw = &source[range.clone()];
                    if let Event::Text(rendered) = event
                        && raw.starts_with('&')
                        && raw.ends_with(';')
                        && rendered.as_ref() != raw
                    {
                        // A decoded entity can produce several characters. Any match touching it
                        // must identify the whole, indivisible spelling in the source.
                        if overlapping
                            .first()
                            .is_some_and(|span| span.start < range.end)
                        {
                            region.flush(&mut regions);
                        } else {
                            for character in rendered.chars() {
                                region.push_character(character, range.clone());
                            }
                        }
                        continue;
                    }
                    let mut start = range.start;
                    for span in overlapping.iter().take_while(|span| span.start < range.end) {
                        if start < span.start {
                            region.push(source, start..span.start);
                        }
                        region.flush(&mut regions);
                        start = start.max(span.end);
                    }
                    if start < range.end {
                        region.push(source, start..range.end);
                    }
                }
                Event::Start(Tag::Emphasis | Tag::Strong)
                | Event::End(TagEnd::Emphasis | TagEnd::Strong) => {}
                _ => region.flush(&mut regions),
            }
        }
        region.flush(&mut regions);
        regions
    }

    fn flush(&mut self, regions: &mut Vec<Self>) {
        if !self.text.is_empty() {
            regions.push(std::mem::take(self));
        }
    }

    fn push(&mut self, source: &str, range: Range<usize>) {
        for (relative, original) in source[range.clone()].char_indices() {
            let start = range.start + relative;
            self.push_character(original, start..start + original.len_utf8());
        }
    }

    fn push_character(&mut self, original: char, range: Range<usize>) {
        let character = match original {
            '‘' | '’' => '\'',
            c if is_space(c) => ' ',
            c => c,
        };
        if character == ' ' && self.text.ends_with(' ') {
            self.characters.last_mut().unwrap().1.end = range.end;
        } else {
            self.characters.push((self.text.len(), range));
            self.text.push(character);
        }
    }

    pub fn source_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self
            .characters
            .partition_point(|(offset, _)| *offset < range.start);
        let end = self
            .characters
            .partition_point(|(offset, _)| *offset < range.end);
        self.characters[start].1.start..self.characters[end - 1].1.end
    }
}

pub(super) struct AllowedPhrases(Vec<regex::Regex>);

impl AllowedPhrases {
    pub fn new(allow: &[String]) -> Self {
        Self(
            allow
                .iter()
                .filter_map(|term| {
                    let term = term
                        .split(is_space)
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if term.is_empty() {
                        return None;
                    }
                    let word_edge = |character: Option<char>| {
                        if character.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            r"\b"
                        } else {
                            ""
                        }
                    };
                    let start = word_edge(term.chars().next());
                    let end = word_edge(term.chars().next_back());
                    let literal = regex::escape(&curly(&term));
                    regex::Regex::new(&format!("(?i){start}{literal}{end}")).ok()
                })
                .collect(),
        )
    }

    pub fn occurrences(&self, text: &str) -> Vec<Range<usize>> {
        self.0
            .iter()
            .flat_map(|pattern| pattern.find_iter(text).map(|hit| hit.range()))
            .collect()
    }
}

pub(super) fn permitted(matched: Range<usize>, allowed: &[Range<usize>]) -> bool {
    allowed
        .iter()
        .any(|range| range.start <= matched.start && matched.end <= range.end)
}
