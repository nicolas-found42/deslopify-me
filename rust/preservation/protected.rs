//! Protected Markdown ranges and the offset-preserving views derived from them.

use super::{
    IndexedText, Span, compile, is_blank, is_line_break, is_space, kind_of, lines, matches, trim,
};
use fancy_regex::Regex;
use pulldown_cmark::{Event, MetadataBlockKind, Options, Parser, Tag, TagEnd};
use serde_json::Value;
use std::sync::LazyLock;

mod legacy;

patterns! {
    FENCE_OPEN = r"^ {0,3}(`{3,}|~{3,})([^\n]*)";
    HEADING = r"(?m)^ {0,3}(#{1,6})\s+(.+?)\s*$";
    SETEXT_UNDERLINE = r"\A {0,3}(?:=+|-+)[ \t]*\z";
    REFERENCES = r"(?i)\A(?:\d+[.)]?\s+)?(?:references|sources|b[iİı]bl[iİı]ography|works c[iİı]ted)\s*\z";
    TABLE_DELIMITER = r"\A {0,3}\|?[ \t]*:?-{3,}:?[ \t]*(?:\|[ \t]*:?-{3,}:?[ \t]*)+\|?[ \t]*\z";
    QUOTE_MARKER = r"^ {0,3}>";
    EXPLICIT_BLOCK = r"^ {0,3}(?:#{1,6}\s|[-*+]\s|`{3,}|~{3,})";
    PIPE_TABLE = r"(?m)^[ \t]*\|[^\n]*\|[ \t]*$";
    FRONTMATTER_KEY = r"^[A-Za-z_][A-Za-z0-9_.-]*:[ \t]|^[A-Za-z_][A-Za-z0-9_.-]*:$";
    HTML_PROTECTED = r#"(?is)<!--.*?-->|<(/?)(code|pre)(?=[\s/>])(?:[^>'"]|"[^"]*"|'[^']*')*>"#;
    REDACTION = r"\[(?:REDACTED|NAME WITHHELD)\]";
    FOOTNOTE = r"(?m)^ {0,3}\[\^[^\]\n]+\]:[^\n]*(?:\n(?:[ \t]{4}|\t)[^\n]*)*";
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

fn line_indent_start(text: &str, start: usize) -> usize {
    let prefix = &text[..start];
    let indent = prefix
        .rsplit_once(is_line_break)
        .map_or(prefix, |(_, line)| line);
    if indent.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
        start - indent.len()
    } else {
        start
    }
}

fn markdown_options(text: &str) -> Options {
    let mut options = Options::ENABLE_TABLES | Options::ENABLE_MATH;
    let mut lines = text.lines();
    if lines.next() == Some("---")
        && lines
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .is_some_and(|line| matches(&FRONTMATTER_KEY, line))
    {
        options |= Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    }
    options
}

fn add_html<'a>(
    text: &'a str,
    range: std::ops::Range<usize>,
    open: &mut Vec<(&'a str, usize)>,
    candidates: &mut Vec<Span<'a>>,
) {
    for captures in HTML_PROTECTED.captures_iter(&text[range.clone()]) {
        let captures = captures.expect("HTML token regex");
        let token = captures.get(0).unwrap();
        let start = range.start + token.start();
        let end = range.start + token.end();
        if let Some(tag) = captures.get(2) {
            if captures.get(1).unwrap().as_str() == "/" {
                if text[range.start + tag.end()..end - 1].trim().is_empty()
                    && open
                        .last()
                        .is_some_and(|(name, _)| name.eq_ignore_ascii_case(tag.as_str()))
                {
                    let (_, start) = open.pop().unwrap();
                    candidates.push(Span::new(text, "code", start, end));
                }
            } else if !token.as_str().ends_with("/>") {
                open.push((tag.as_str(), start));
            }
        } else {
            candidates.push(Span::new(text, "html_comment", start, end));
        }
    }
}

fn is_escaped(text: &str, start: usize) -> bool {
    text.as_bytes()[..start]
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count()
        % 2
        != 0
}

fn redaction_spans(text: &str) -> impl Iterator<Item = Span<'_>> {
    REDACTION
        .find_iter(text)
        .map(Result::unwrap)
        .filter(|marker| !is_escaped(text, marker.start()))
        .map(|marker| Span::new(text, "redaction", marker.start(), marker.end()))
}

fn markdown_spans(text: &str) -> Vec<Span<'_>> {
    let parser = Parser::new_ext(text, markdown_options(text));
    let mut candidates: Vec<_> = parser
        .reference_definitions()
        .iter()
        .map(|(_, definition)| Span::new(text, "link", definition.span.start, definition.span.end))
        .collect();
    let mut headings = Vec::new();
    let mut html_open = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        let kind = match event {
            Event::Start(Tag::CodeBlock(_)) => {
                candidates.push(Span::new(
                    text,
                    "code",
                    line_indent_start(text, range.start),
                    range.end,
                ));
                continue;
            }
            Event::Code(_) => "code",
            Event::InlineMath(_) | Event::DisplayMath(_) => "math",
            Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)) => "frontmatter",
            Event::Start(Tag::HtmlBlock) => {
                add_html(text, range, &mut Vec::new(), &mut candidates);
                continue;
            }
            Event::InlineHtml(_) => {
                add_html(text, range, &mut html_open, &mut candidates);
                continue;
            }
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableCell,
            ) => {
                html_open.clear();
                continue;
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => "link",
            Event::Start(Tag::Table(_)) => "table",
            Event::Start(Tag::BlockQuote(_)) => "quotation",
            Event::Start(Tag::Heading { level, .. }) => {
                let start = line_indent_start(text, range.start);
                let source = text[start..range.end].trim_end_matches(is_line_break);
                let title = if let Some(captures) = HEADING.captures(source).expect("heading regex")
                {
                    captures.get(2).unwrap().as_str()
                } else if let Some((title, underline)) = source.rsplit_once(is_line_break)
                    && matches(&SETEXT_UNDERLINE, underline)
                {
                    title
                } else {
                    continue;
                };
                headings.push((start..start + source.len(), level as usize, title));
                continue;
            }
            _ => continue,
        };
        candidates.push(Span::new(text, kind, range.start, range.end));
    }
    // Preserve the existing loose pipe-table and block-quote conventions.
    add_table_and_quote_blocks(text, &mut candidates);
    headings.retain(|(range, _, _)| {
        !candidates
            .iter()
            .any(|span| span.start <= range.start && range.end <= span.end)
    });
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
    candidates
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
    let mut candidates = markdown_spans(text);
    for (kind, pattern) in [
        ("table", &*PIPE_TABLE),
        ("footnote", &*FOOTNOTE),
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
    candidates.extend(redaction_spans(text));
    // Discard nested ranges before resolving partial overlaps. At equal bounds
    // the existing kind precedence still decides which diagnostic to report.
    candidates.sort_unstable_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
    let mut outer = None;
    candidates.retain(|span| {
        if outer
            .is_some_and(|(start, end)| span.end <= end && (start, end) != (span.start, span.end))
        {
            return false;
        }
        outer = Some((span.start, span.end));
        true
    });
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
        Self::for_payload(text, crate::payload::Version::Current)
    }

    pub(crate) fn for_payload(text: &'a str, version: crate::payload::Version) -> Self {
        let source = IndexedText::new(text);
        let spans = match version {
            crate::payload::Version::Legacy => legacy::detect(&source),
            crate::payload::Version::Current => detect(&source),
        };
        Self { source, spans }
    }

    pub(crate) fn source(&self) -> &IndexedText<'a> {
        &self.source
    }

    pub(crate) fn spans(&self) -> &[Span<'a>] {
        &self.spans
    }

    pub(crate) fn redactions(&self) -> impl Iterator<Item = Span<'a>> + '_ {
        // Quoted or linked markers retain their referent even when the outer
        // construct supplies the exact-preservation range.
        redaction_spans(self.source.text).filter(|marker| {
            !self.spans.iter().any(|span| {
                matches!(
                    span.kind,
                    "code" | "math" | "frontmatter" | "html_comment" | "url"
                ) && span.start <= marker.start
                    && marker.end <= span.end
            })
        })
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
                || matches!(
                    span.kind,
                    "references"
                        | "heading"
                        | "table"
                        | "footnote"
                        | "frontmatter"
                        | "html_comment"
                )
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
                matches!(
                    span.kind,
                    "code"
                        | "table"
                        | "quotation"
                        | "footnote"
                        | "frontmatter"
                        | "html_comment"
                        | "math"
                )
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
