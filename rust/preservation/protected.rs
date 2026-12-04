//! Protected Markdown ranges and the offset-preserving views derived from them.

use super::{
    IndexedText, Span, compile, is_blank, is_line_break, is_space, kind_of, lines, matches, trim,
};
use fancy_regex::Regex;
use focaccia::CaseFold;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

patterns! {
    FENCE_OPEN = r"^ {0,3}(`{3,}|~{3,})([^\n]*)";
    HEADING = r"(?m)^ {0,3}(#{1,6})\s+(.+?)\s*$";
    SETEXT_UNDERLINE = r"\A {0,3}(?:=+|-+)[ \t]*\z";
    REFERENCES = r"(?i)\A(?:\d+[.)]?\s+)?(?:references|sources|b[iİı]bl[iİı]ography|works c[iİı]ted)\s*\z";
    TABLE_DELIMITER = r"\A {0,3}\|?[ \t]*:?-{3,}:?[ \t]*(?:\|[ \t]*:?-{3,}:?[ \t]*)+\|?[ \t]*\z";
    QUOTE_MARKER = r"^ {0,3}>";
    EXPLICIT_BLOCK = r"^ {0,3}(?:#{1,6}\s|[-*+]\s|`{3,}|~{3,})";
    LINK_DEFINITION = r"(?m)^ {0,3}\[([^\]\n]+)\]:[^\n]+(?:\n[ \t]+[^\n]+)*";
    LINK_REFERENCE = r"!?\[([^\]\n]+)\](?:\[([^\]\n]*)\])?";
    PIPE_TABLE = r"(?m)^[ \t]*\|[^\n]*\|[ \t]*$";
    FOOTNOTE = r"(?m)^ {0,3}\[\^[^\]\n]+\]:[^\n]*(?:\n(?:[ \t]{4}|\t)[^\n]*)*";
    INLINE_LINK = r"!?\[[^\]\n]*\]\((?:[^()\n]|\([^()\n]*\))*\)";
    URL = r"https?://[^\s)>\]]+|www\.[^\s)>\]]+|[\w.+-]+@[\w-]+\.[\w.-]+";
    QUOTE = r#"“[^”]*”|(?<!\w)‘[^’\n]+’(?!\w)|"[^"\n]+"|(?<!\w)\x27[^\x27\n]+\x27(?!\w)"#;
    NUMERIC_CITATION = r"\[(?:\d+(?:\s*[-–,;]\s*\d+)*|\^[^\]\n]+)\]";
    LATEX_CITATION = r"\\cite[a-zA-Z]*\*?(?:\[[^\]\n]*\]){0,2}\{[^}\n]+\}";

    LIST_MARKER = r"(?m)^\s{0,3}(?:[-*+•]|\d+[.)])[^\S\n]+";
    HORIZONTAL_RULE = r"(?m)^[ \t]*(?:[-*_][ \t]*){3,}$";
    EMPHASIS = r"(?<!\w)(\*{1,3}|_{1,3})(?=\S)(.+?)(?<=\S)\1(?!\w)";
    PARAGRAPH_BREAK = r"\n[ \t]*\n";
}

static AUTHOR_CITATION: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"(?:[A-Z][\w'’\-]*\.?|van|von|de|der|den|da|del|di|la|le)";
    let authors = format!(
        r"{name}(?:\s+{name})*(?:\s+et\s+al\.?)?(?:\s*(?:,|&|\band\b)\s*{name}(?:\s+{name})*(?:\s+et\s+al\.?)?)*"
    );
    let year = r"(?:(?:18|19|20|21)\d{2}[a-z]?(?:\s*[-–/]\s*\d{2,4}[a-z]?)?|(?i:n\.d\.|[iİı]n\s+press|forthcom[iİı]ng))";
    let locator = r"(?:\s*,?\s*(?i:pp?\.|chap\.|ch\.|sec\.|§|para\.|f[iİı]g\.|table|vol\.|no\.)\s*[\w.]+(?:\s*[-–]\s*\w+)?)";
    let prefix = r"(?:(?i:e\.g\.|[iİı]\.e\.|see\s+also|see|cf\.|as\s+c[iİı]ted\s+[iİı]n)\s*,?\s*)";
    let item = format!(r"{prefix}?(?:{authors}\s*,?\s*)?{year}(?:\s*,\s*{year})*{locator}*");
    compile(&format!(r"\(\s*{item}(?:\s*;\s*{item})*\s*\)"))
});

fn covered(start: usize, end: usize, spans: &[Span<'_>]) -> bool {
    spans.iter().any(|s| start < s.end && s.start < end)
}

fn code_blocks(text: &str) -> Vec<Span<'_>> {
    let mut result = Vec::new();
    let mut opening = None;
    for (offset, line) in lines(text) {
        if let Some((start, character, length)) = opening {
            let closer = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            let indent = closer.bytes().take_while(|&c| c == b' ').count();
            let run = closer[indent..]
                .bytes()
                .take_while(|&c| c == character)
                .count();
            if indent <= 3
                && run >= length
                && closer[indent + run..]
                    .bytes()
                    .all(|c| matches!(c, b' ' | b'\t'))
            {
                result.push(Span::new(text, "code", start, offset + line.len()));
                opening = None;
            }
        } else if let Some(markers) = FENCE_OPEN.captures(line).expect("valid fence regex") {
            let run = markers[1].as_bytes();
            if run[0] != b'`' || !markers[2].contains('`') {
                opening = Some((offset, run[0], run.len()));
            }
        }
    }
    if let Some((start, _, _)) = opening {
        result.push(Span::new(text, "code", start, text.len()));
    }
    result
}

fn add_table_and_quote_blocks<'a>(text: &'a str, candidates: &mut Vec<Span<'a>>) {
    let mut offset = 0;
    let mut lines: Vec<Span<'_>> = text
        .split_inclusive('\n')
        .map(|line| {
            let start = offset;
            offset += line.len();
            Span::new(text, "", start, offset)
        })
        .collect();
    lines.push(Span::new(text, "", text.len(), text.len()));
    for (index, line) in lines.iter().enumerate().skip(1) {
        if matches(&TABLE_DELIMITER, line.text.trim_end_matches(['\r', '\n']))
            && lines[index - 1].text.contains('|')
            && !covered(line.start, line.end, candidates)
        {
            let continuation = lines[index + 1..]
                .iter()
                .take_while(|row| !is_blank(row.text) && row.text.contains('|'))
                .count();
            let start = lines[index - 1].start;
            let end = lines[index + continuation].end;
            candidates.push(Span::new(text, "table", start, end));
        }
    }
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        if matches(&QUOTE_MARKER, line.text) && !covered(line.start, line.end, candidates) {
            let continuation = lines[index + 1..]
                .iter()
                .take_while(|line| {
                    matches(&QUOTE_MARKER, line.text)
                        || (!is_blank(line.text) && !matches(&EXPLICIT_BLOCK, line.text))
                })
                .count();
            let end = lines[index + continuation].end;
            candidates.push(Span::new(text, "quotation", line.start, end));
            index += continuation + 1;
        } else {
            index += 1;
        }
    }
}

fn add_headings_and_indented_code<'a>(text: &'a str, candidates: &mut Vec<Span<'a>>) {
    let mut headings: Vec<_> = HEADING
        .captures_iter(text)
        .map(|capture| capture.expect("heading regex match"))
        .map(|captures| {
            let heading = captures.get(0).expect("whole heading");
            let title = captures.get(2).expect("heading title");
            (heading.range(), captures[1].len(), title.as_str())
        })
        .collect();
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if !matches!(
            event,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented) | Tag::Heading { .. })
        ) || covered(range.start, range.end, candidates)
        {
            continue;
        }
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => {
                let prefix = &text[..range.start];
                let indent = prefix
                    .rsplit_once(is_line_break)
                    .map_or(prefix, |(_, line)| line);
                let start = if indent.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
                    range.start - indent.len()
                } else {
                    range.start
                };
                candidates.push(Span::new(text, "code", start, range.end));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let source = text[range.clone()].trim_end_matches(is_line_break);
                if let Some((title, underline)) = source.rsplit_once(is_line_break)
                    && matches(&SETEXT_UNDERLINE, underline)
                {
                    headings.push((
                        range.start..range.start + source.len(),
                        level as usize,
                        title,
                    ));
                }
            }
            _ => {}
        }
    }
    headings.retain(|(range, _, _)| !covered(range.start, range.end, candidates));
    headings.sort_unstable_by_key(|(range, _, _)| range.start);
    for (index, (heading, level, title)) in headings.iter().enumerate() {
        if matches(&REFERENCES, trim(title).trim_matches(['*', '_'])) {
            let end = headings[index + 1..]
                .iter()
                .find(|(_, next_level, _)| next_level <= level)
                .map_or(text.len(), |(range, _, _)| range.start);
            candidates.push(Span::new(text, "references", heading.start, end));
        } else {
            candidates.push(Span::new(text, "heading", heading.start, heading.end));
        }
    }
}

fn add_inline_code<'a>(text: &'a str, candidates: &mut Vec<Span<'a>>) {
    let mut runs = Vec::new();
    let mut ends_by_length = HashMap::<usize, Vec<usize>>::new();
    let bytes = text.as_bytes();
    let mut end = 0;
    while let Some(offset) = bytes[end..].iter().position(|&byte| byte == b'`') {
        let start = end + offset;
        let length = bytes[start..]
            .iter()
            .take_while(|&&byte| byte == b'`')
            .count();
        end = start + length;
        runs.push(start..end);
        ends_by_length.entry(length).or_default().push(end);
    }
    for opening in runs {
        if opening.start > 0 && bytes[opening.start - 1] == b'\\'
            || covered(opening.start, opening.end, candidates)
        {
            continue;
        }
        let ends = &ends_by_length[&opening.len()];
        if let Some(&end) = ends.get(ends.partition_point(|&end| end <= opening.end)) {
            if !covered(opening.start, end, candidates) {
                candidates.push(Span::new(text, "code", opening.start, end));
            }
        }
    }
}

fn add_reference_links<'a>(text: &'a str, candidates: &mut Vec<Span<'a>>) {
    let mut definitions = Vec::new();
    for captures in LINK_DEFINITION.captures_iter(text) {
        let captures = captures.expect("link definition regex match");
        let definition = captures.get(0).unwrap();
        let key = captures.get(1).unwrap().as_str();
        if !key.starts_with('^') && !covered(definition.start(), definition.end(), candidates) {
            definitions.push(key);
            candidates.push(Span::new(
                text,
                "link",
                definition.start(),
                definition.end(),
            ));
        }
    }
    let fold = CaseFold::Full;
    definitions.sort_unstable_by(|a, b| fold.casecmp(a, b));
    for captures in LINK_REFERENCE.captures_iter(text) {
        let captures = captures.expect("link reference regex match");
        let reference = captures.get(0).unwrap();
        let label = captures
            .get(2)
            .filter(|label| !label.as_str().is_empty())
            .unwrap_or_else(|| captures.get(1).unwrap());
        if definitions
            .binary_search_by(|key| fold.casecmp(key, label.as_str()))
            .is_ok()
            && !covered(reference.start(), reference.end(), candidates)
        {
            candidates.push(Span::new(text, "link", reference.start(), reference.end()));
        }
    }
}

fn priority(kind: &str) -> u8 {
    match kind {
        "references" => 0,
        "code" => 1,
        "table" => 2,
        "footnote" => 3,
        "quotation" => 4,
        "heading" => 5,
        "link" => 6,
        "citation" => 7,
        "url" => 8,
        _ => 9,
    }
}

fn detect<'a>(indexed: &IndexedText<'a>) -> Vec<Span<'a>> {
    let text = indexed.text;
    let mut candidates = code_blocks(text);
    add_table_and_quote_blocks(text, &mut candidates);
    add_headings_and_indented_code(text, &mut candidates);
    add_inline_code(text, &mut candidates);
    add_reference_links(text, &mut candidates);
    for (kind, pattern) in [
        ("table", &*PIPE_TABLE),
        ("footnote", &*FOOTNOTE),
        ("link", &*INLINE_LINK),
        ("url", &*URL),
        ("quotation", &*QUOTE),
        ("citation", &*AUTHOR_CITATION),
        ("citation", &*NUMERIC_CITATION),
        ("citation", &*LATEX_CITATION),
    ] {
        candidates.extend(pattern.find_iter(text).map(|result| {
            let found = result.expect("protected span regex match");
            Span::new(text, kind, found.start(), found.end())
        }));
    }
    candidates.sort_by_cached_key(|span| {
        let characters = indexed.offset(span.end) - indexed.offset(span.start);
        (
            priority(span.kind),
            std::cmp::Reverse(characters),
            span.start,
        )
    });
    let mut chosen = Vec::new();
    for span in candidates {
        if !covered(span.start, span.end, &chosen) {
            chosen.push(span);
        }
    }
    chosen.sort_unstable_by_key(|span| span.start);
    chosen
}

/// A source and its resolved, non-overlapping protected ranges.
pub(crate) struct ProtectedText<'a> {
    source: IndexedText<'a>,
    spans: Vec<Span<'a>>,
}

impl<'a> ProtectedText<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let source = IndexedText::new(text);
        let spans = detect(&source);
        Self { source, spans }
    }

    pub(crate) fn source(&self) -> &IndexedText<'a> {
        &self.source
    }

    pub(crate) fn spans(&self) -> &[Span<'a>] {
        &self.spans
    }

    pub(crate) fn masked<F>(&self, retain_cr: bool, mask: F) -> Vec<char>
    where
        F: Fn(&Span<'_>) -> bool,
    {
        let indexed = &self.source;
        let mut chars: Vec<_> = indexed.text.chars().collect();
        for span in self.spans.iter().filter(|span| mask(span)) {
            for character in &mut chars[indexed.offset(span.start)..indexed.offset(span.end)] {
                if *character != '\n' && !(retain_cr && *character == '\r') {
                    *character = ' ';
                }
            }
        }
        chars
    }

    pub(crate) fn analysis_view(&self, semantic: bool) -> String {
        let mut chars = self.masked(true, |span| {
            !semantic
                || matches!(span.kind, "references" | "heading" | "table" | "footnote")
                || (span.kind == "code" && span.text.contains('\n'))
                || (span.kind == "quotation"
                    && span.text.trim_start_matches(is_space).starts_with('>'))
        });
        let view: String = chars.iter().collect();
        let indexed = IndexedText::new(&view);
        for matched in LIST_MARKER.find_iter(&view).map(Result::unwrap) {
            for character in
                &mut chars[indexed.offset(matched.start())..indexed.offset(matched.end())]
            {
                if *character != '\n' {
                    *character = ' ';
                }
            }
        }
        for matched in HORIZONTAL_RULE.find_iter(&view).map(Result::unwrap) {
            chars[indexed.offset(matched.start())..indexed.offset(matched.end())].fill(' ');
        }
        for captures in EMPHASIS.captures_iter(&view).map(Result::unwrap) {
            let matched = captures.get(0).unwrap();
            let start = indexed.offset(matched.start());
            let end = indexed.offset(matched.end());
            let length = captures.get(1).unwrap().as_str().len();
            chars[start..start + length].fill(' ');
            chars[end - length..end].fill(' ');
        }
        chars
            .into_iter()
            .map(|c| if matches!(c, '‘' | '’') { '\'' } else { c })
            .collect()
    }

    pub(super) fn structure(&self) -> serde_json::Map<String, Value> {
        let text = self.source.text;
        let masked: String = self
            .masked(false, |span| {
                matches!(span.kind, "code" | "table" | "quotation" | "footnote")
            })
            .into_iter()
            .collect();
        let kinds: Vec<_> = masked.split('\n').map(kind_of).collect();
        let count_kind = |kind| kinds.iter().filter(|&&value| value == kind).count();
        let table_rows: usize = self
            .spans
            .iter()
            .filter(|span| span.kind == "table")
            .map(|span| lines(trim(span.text)).count())
            .sum();
        let code_blocks = self
            .spans
            .iter()
            .filter(|span| span.kind == "code" && matches(&FENCE_OPEN, span.text))
            .count();
        let paragraphs = PARAGRAPH_BREAK
            .split(text)
            .filter(|part| !is_blank(part.as_ref().expect("paragraph regex match")))
            .count();
        [
            ("headings", count_kind("heading")),
            ("list items", count_kind("list")),
            ("table rows", table_rows),
            ("code blocks", code_blocks),
            ("paragraphs", paragraphs),
        ]
        .into_iter()
        .map(|(key, count)| (key.to_owned(), Value::from(count)))
        .collect()
    }
}

pub fn protected_spans(text: &str) -> Vec<Span<'_>> {
    ProtectedText::new(text).spans
}

pub fn editable_view(text: &str) -> String {
    ProtectedText::new(text)
        .masked(true, |_| true)
        .into_iter()
        .collect()
}

pub fn analysis_view(text: &str, semantic: bool) -> String {
    ProtectedText::new(text).analysis_view(semantic)
}

pub fn structure(text: &str) -> serde_json::Map<String, Value> {
    ProtectedText::new(text).structure()
}
