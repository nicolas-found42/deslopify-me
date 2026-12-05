//! Deterministic checks for protected Markdown, names, figures, and structure.

use crate::payload::Version;
use fancy_regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::LazyLock;

const PY_WORD: &str = r"[\p{L}\p{N}_]";
const PY_SPACE: &str = r"[\s\x1c-\x1f]";

pub(crate) fn compile(pattern: &str) -> Regex {
    let mut translated = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            translated.push(character);
            continue;
        }
        match chars
            .next()
            .expect("literal regex cannot end with a backslash")
        {
            'w' => translated.push_str(PY_WORD),
            'W' => translated.push_str(r"[^\p{L}\p{N}_]"),
            's' => translated.push_str(PY_SPACE),
            'S' => translated.push_str(r"[^\s\x1c-\x1f]"),
            'b' => {
                translated.push_str(&format!(
                    r"(?:(?<!{PY_WORD})(?={PY_WORD})|(?<={PY_WORD})(?!{PY_WORD}))"
                ));
            }
            other => {
                translated.push('\\');
                translated.push(other);
            }
        }
    }
    RegexBuilder::new(&translated)
        .backtrack_limit(100_000_000)
        .build()
        .unwrap_or_else(|error| panic!("invalid preservation regex {pattern:?}: {error}"))
}

macro_rules! patterns {
    ($($name:ident = $pattern:literal;)*) => {
        patterns! { @compiled $($name = compile($pattern);)* }
    };
    (@compiled $($name:ident = $regex:expr;)*) => {$(
        static $name: LazyLock<Regex> = LazyLock::new(|| $regex);
    )*};
}

pub(crate) use patterns;

mod protected;
pub(crate) use protected::ProtectedText;
pub use protected::{analysis_view, editable_view, protected_spans, structure};

patterns! {
    STRUCTURE_HEADING = r"^\s{0,3}#{1,6}\s";
    LIST_ITEM = r"^\s*(?:[-*+•]|\d+[.)])\s+";
    STRUCTURE_TABLE = r"^\s*\|.*\|\s*$";
    STRUCTURE_QUOTE = r"^\s*>";
    BOLD = r"\*\*[^*\n]+\*\*|__[^_\n]+__";
    STRIP_LINK = r"\[([^\]]+)\]\([^)]*\)";
    STRIP_ASTERISKS = r"(?<!\w)(\*{1,3})(?=\S)(.+?)(?<=\S)\1";
    STRIP_UNDERSCORES = r"(?<!\w)(_{1,3})(?=\S)([^_\n]+?)(?<=\S)\1(?!\w)";
    WORD = r"\d+(?:[,.]\d+)*(?:[eE][+−-]?\d+)?|[^\W_]+(?:'[^\W_]+)*(?:-[^\W_]+(?:'[^\W_]+)*)*";
    ABBREVIATION = r"(?i)(?:\b(?:Dr|Mr|Mrs|Ms|Prof|Sr|Jr|St|[iİı]nc|Corp|Ltd|vs|etc|F[iİı]g|F[iİı]gs|Eq|Eqs|No|Nos|Vol|pp|p)|\bet al|\bU\.S|\bU\.K|\be\.g|\b[iİı]\.e)\.\z";
    INITIAL = r"\b[A-Z]\.\z";
    TERMINAL = r"[.!?]+(?=\s|\z)";
    LEGACY_NUMBER = r"(?<![\w.])(?:[-+−]\s*)?[$€£¥]?(?:[-+−]\s*)?(?:\d[\d,]*(?:\.\d+)?|\.\d+)(?:[eE][-+−]?\d+)?(?:\s*%)?";
    ALL_CAPS = r"\A[A-Z][A-Z0-9_]{2,}\z";
    NAME_TOKENS = r"[A-Za-z][A-Za-z0-9_']*|[.!?:]";
    ASCII_WORD = r"[A-Za-z][A-Za-z0-9_']*";
    CLAUSE_END = r"[.!?:]";

}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    let digit = r"(?:\d|(?i:&#(?:4[89]|5[0-7]|x3[0-9]);))";
    let amount = format!(
        r"(?:[-+−][ \t]*)?[$€£¥]?(?:[-+−][ \t]*)?(?:{digit}+(?:,{digit}+)*(?:\.{digit}+)?|\.{digit}+)(?:[eE][-+−]?{digit}+)?"
    );
    let horizontal = r"(?:[ \t\u{a0}\u{202f}]|&nbsp;|&#(?:32|160|8239);|(?i:&#x(?:20|a0|202f);))";
    let separator = format!(r"{horizontal}*(?:\r?\n{horizontal}*)?");
    let comparison = r"(?i:<=|>=|<|>|≤|≥|&(?:lt|gt|le|ge|leq|geq|#60|#62|#8804|#8805|#x3c|#x3e|#x2264|#x2265);=?)";
    let symbol = r"(?:mg|µg|μg|mcg|kg|g|ng|mg/mL|g/L|ug|mm|cm|km|µm|μm|nm|m|mL|ml|L|l|ms|s|min|h|Hz|kHz|MHz|GHz|Pa|kPa|MPa|bar|psi|W|kW|MW|V|mV|mA|°C|°F|K|kB|MB|GB|TB|KiB|MiB|GiB|m/s|km/h|mg/kg|mmol/L)";
    let named_unit = r"(?i:(?:(?:micro|milli|kilo)?grams?|(?:milli|centi|kilo)?met(?:er|re)s?|(?:milli|micro)?lit(?:er|re)s?|hours?|minutes?|seconds?|days?|weeks?|months?|years?))";
    let unit = format!(r"(?:{separator}(?:%|(?:{symbol}|{named_unit})(?![\w/])))?");
    // Read Markdown's numeric entities at their complete source ranges so a
    // character reference like &#32; cannot introduce a spurious quantity.
    compile(&format!(
        r"(?P<quantity>(?:{comparison}{separator}|(?<![\w.])){amount}{unit}(?:[ \t]*(?:[-–—]|[ \t]to[ \t])[ \t]*{amount}{unit})?)|(?i:&#(?:[0-9]+|x[0-9a-f]+);)"
    ))
});

pub(crate) fn headings_unchanged(original: &str, candidate: &str) -> bool {
    headings_unchanged_for_payload(original, candidate, Version::Current)
}

pub(crate) fn headings_unchanged_for_payload(
    original: &str,
    candidate: &str,
    version: Version,
) -> bool {
    fn headings(text: &str, version: Version) -> Vec<&str> {
        ProtectedText::for_payload(text, version)
            .spans()
            .iter()
            .filter(|span| span.kind == "heading")
            .map(|span| span.text.trim())
            .collect()
    }
    !original.is_empty() && headings(original, version) == headings(candidate, version)
}

pub(crate) fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

pub(crate) fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    })
}

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub(crate) fn is_blank(text: &str) -> bool {
    trim(text).is_empty()
}

pub(crate) fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\r' | '\n'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Lines with their original endings, including Unicode line separators.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == text.len() {
            return None;
        }
        let line_start = start;
        start = text[start..]
            .char_indices()
            .find_map(|(offset, character)| {
                let at = line_start + offset;
                match character {
                    '\r' if text.as_bytes().get(at + 1) == Some(&b'\n') => Some(at + 2),
                    c if is_line_break(c) => Some(at + character.len_utf8()),
                    _ => None,
                }
            })
            .unwrap_or(text.len());
        Some((line_start, &text[line_start..start]))
    })
}

pub(crate) struct IndexedText<'a> {
    pub text: &'a str,
    offsets: Vec<usize>,
}

impl<'a> IndexedText<'a> {
    pub fn new(text: &'a str) -> Self {
        let offsets = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        Self { text, offsets }
    }

    pub fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    pub fn offset(&self, byte: usize) -> usize {
        self.offsets
            .binary_search(&byte)
            .expect("offset at a character boundary")
    }

    pub fn slice(&self, range: Range<usize>) -> &'a str {
        &self.text[self.offsets[range.start]..self.offsets[range.end]]
    }
}

/// Offsets are UTF-8 byte indexes suitable for slicing the original Rust string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span<'a> {
    pub start: usize,
    pub end: usize,
    pub kind: &'static str,
    pub text: &'a str,
}

impl<'a> Span<'a> {
    fn new(text: &'a str, kind: &'static str, start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            kind,
            text: &text[start..end],
        }
    }
}

fn matches(regex: &Regex, text: &str) -> bool {
    regex.is_match(text).expect("preservation regex match")
}

pub fn mask(text: &str) -> String {
    analysis_view(text, false)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Sentence {
    /// Unicode scalar offset into the source.
    pub start: usize,
    /// Exclusive Unicode scalar offset into the source.
    pub end: usize,
    pub text: String,
    pub block: usize,
}

impl Sentence {
    pub fn words(&self) -> Vec<String> {
        tokenize(&self.text)
    }
}

fn tokenize(text: &str) -> Vec<String> {
    WORD.find_iter(text)
        .map(|found| found.unwrap().as_str().to_owned())
        .collect()
}

pub fn words(text: &str) -> Vec<String> {
    tokenize(&mask(text))
}

pub(crate) fn whitespace_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

pub fn word_count(text: &str) -> usize {
    whitespace_words(text).count()
}

pub fn sentence_spans(text: &str, semantic: bool) -> Vec<Sentence> {
    let (_, sentences) = ProtectedText::new(text).analyze_sentences(semantic);
    sentences
}

impl ProtectedText<'_> {
    pub(crate) fn analyze_sentences(&self, semantic: bool) -> (String, Vec<Sentence>) {
        let source = self.source();
        let masked = self.analysis_view(semantic);
        let view = IndexedText::new(&masked);
        let mut blocks = Vec::new();
        let mut start = None;
        for (offset, original_line) in lines(source.text) {
            let line_start = source.offset(offset);
            let line_end = source.offset(offset + original_line.len());
            let blank = is_blank(view.slice(line_start..line_end));
            if (blank || matches(&LIST_ITEM, original_line))
                && let Some(begin) = start.take()
            {
                blocks.push(begin..line_start);
            }
            if !blank && start.is_none() {
                start = Some(line_start);
            }
        }
        if let Some(start) = start {
            blocks.push(start..source.len());
        }
        let mut out = Vec::new();
        for (block, range) in blocks.into_iter().enumerate() {
            let passage = view.slice(range.clone());
            let passage_index = IndexedText::new(passage);
            let mut begin = range.start;
            for matched in TERMINAL.find_iter(passage).map(Result::unwrap) {
                let end = range.start + passage_index.offset(matched.end());
                let punctuation =
                    source.offsets[range.start + passage_index.offset(matched.start())];
                if semantic
                    && self
                        .spans()
                        .iter()
                        .any(|span| span.start <= punctuation && punctuation < span.end)
                {
                    continue;
                }
                let prefix = view.slice(begin..end);
                if matched.as_str() == "."
                    && (matches(&ABBREVIATION, prefix) || matches(&INITIAL, prefix))
                {
                    continue;
                }
                append_sentence(&mut out, &view, begin, end, block);
                begin = end;
            }
            append_sentence(&mut out, &view, begin, range.end, block);
        }
        (masked, out)
    }
}

fn append_sentence(
    out: &mut Vec<Sentence>,
    view: &IndexedText<'_>,
    begin: usize,
    end: usize,
    block: usize,
) {
    let fragment = view.slice(begin..end);
    let interior = fragment.trim_start_matches(is_space);
    let text = interior.trim_end_matches(is_space);
    if matches(&WORD, text) {
        let start = begin + fragment[..fragment.len() - interior.len()].chars().count();
        out.push(Sentence {
            start,
            end: start + text.chars().count(),
            text: text.to_owned(),
            block,
        });
    }
}

pub fn assertions(text: &str) -> Vec<String> {
    let source = IndexedText::new(text);
    sentence_spans(text, true)
        .iter()
        .map(|sentence| trim(source.slice(sentence.start..sentence.end)).to_owned())
        .collect()
}

pub fn kind_of(line: &str) -> &'static str {
    if is_blank(line) {
        "blank"
    } else if matches(&STRUCTURE_HEADING, line) {
        "heading"
    } else if matches(&LIST_ITEM, line) {
        "list"
    } else if matches(&STRUCTURE_TABLE, line) {
        "table"
    } else if matches(&STRUCTURE_QUOTE, line) {
        "quote"
    } else {
        "prose"
    }
}

fn counts<T, I>(values: I) -> HashMap<T, usize>
where
    I: IntoIterator<Item = T>,
    T: Eq + std::hash::Hash,
{
    let mut counts = HashMap::new();
    for key in values {
        *counts.entry(key).or_default() += 1;
    }
    counts
}

pub fn exact_problems(original: &str, rewrite: &str) -> Vec<String> {
    compare_protected(&protected_spans(original), &protected_spans(rewrite))
}

fn compare_protected(before: &[Span<'_>], after: &[Span<'_>]) -> Vec<String> {
    let before: Vec<_> = before.iter().map(|s| (s.kind, s.text)).collect();
    let after: Vec<_> = after.iter().map(|s| (s.kind, s.text)).collect();
    let a = counts(before.iter().copied());
    let b = counts(after.iter().copied());
    let mut problems = Vec::new();
    for (label, old, new) in [
        ("missing or changed", &a, &b),
        ("added or duplicated", &b, &a),
    ] {
        let kinds: BTreeSet<_> = old
            .iter()
            .filter(|(key, count)| **count > new.get(key).copied().unwrap_or_default())
            .map(|((kind, _), _)| *kind)
            .collect();
        if !kinds.is_empty() {
            let kinds = kinds.into_iter().collect::<Vec<_>>().join(", ");
            problems.push(format!("{label} protected material ({kinds}). Preserve it character for character and keep every occurrence"));
        }
    }
    if a == b && before != after {
        problems.push("protected material reordered. Keep quotations, citations, and tables in their original order".into());
    }
    problems
}

pub fn numbers(text: &str) -> Vec<String> {
    let parsed = ProtectedText::new(text);
    protected_numbers(&parsed, &parsed.analysis_view(false), Version::Current)
}

fn numeric_occurrences(view: &str) -> impl Iterator<Item = &str> {
    NUMBER.captures_iter(view).filter_map(|matched| {
        matched
            .expect("quantity regex")
            .name("quantity")
            .map(|quantity| quantity.as_str())
    })
}

fn protected_numbers(parsed: &ProtectedText<'_>, view: &str, version: Version) -> Vec<String> {
    if version == Version::Legacy {
        return LEGACY_NUMBER
            .find_iter(view)
            .map(|found| {
                found
                    .unwrap()
                    .as_str()
                    .trim_end_matches(['.', ','])
                    .to_owned()
            })
            .collect();
    }
    if parsed.spans().is_empty() {
        return numeric_occurrences(view).map(str::to_owned).collect();
    }
    // The prose view blanks protected source characters for style analysis.
    // Quantities must not bridge that gap to acquire a unit from nearby prose.
    let mut view: Vec<_> = view.chars().collect();
    let source = parsed.source();
    for span in parsed.spans() {
        view[source.offset(span.start)..source.offset(span.end)].fill('\0');
    }
    let view: String = view.into_iter().collect();
    numeric_occurrences(&view).map(str::to_owned).collect()
}

pub fn spans(text: &str) -> Vec<String> {
    code_and_links(&protected_spans(text))
}

fn code_and_links(protected: &[Span<'_>]) -> Vec<String> {
    let mut spans: Vec<_> = protected
        .iter()
        .filter(|span| matches!(span.kind, "code" | "link" | "url"))
        .map(|span| span.text.to_owned())
        .collect();
    spans.sort_unstable();
    spans
}

static FUNCTION_WORDS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    "the a an and or but if so we you they he she it this that these those there here when \
     while as at in on of to for with from by our my your their his her its i is are was be \
     can will not no yes please thanks thank hi hello dear best regards what why how who \
     which then also now just let let's get don't i'm i've i'd i'll it's we're we've monday \
     tuesday wednesday thursday friday saturday sunday january february march april may june \
     july august september october november december mr mrs ms dr"
        .split_ascii_whitespace()
        .collect()
});

pub fn names(text: &str) -> BTreeSet<String> {
    names_in_view(&mask(text))
}

fn names_in_view(view: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in view.split('\n') {
        if matches!(kind_of(line), "heading" | "table" | "blank") {
            continue;
        }
        let stripped = STRIP_LINK.replace_all(line, "$1");
        let stripped = STRIP_ASTERISKS.replace_all(&stripped, "$2");
        let stripped = STRIP_UNDERSCORES.replace_all(&stripped, "$2");
        let tokens: Vec<_> = NAME_TOKENS
            .find_iter(stripped.as_ref())
            .map(|matched| matched.unwrap().as_str())
            .collect();
        let token_count = tokens
            .iter()
            .filter(|token| !".!?:".contains(**token))
            .count();
        let short_line = (1..=3).contains(&token_count) && !matches(&CLAUSE_END, trim(line));
        for (index, token) in tokens.iter().enumerate() {
            let upper = token.as_bytes()[0].is_ascii_uppercase();
            if (upper
                && (short_line || (index > 0 && !".!?:".contains(tokens[index - 1])))
                && !FUNCTION_WORDS.contains(token.to_ascii_lowercase().as_str()))
                || matches(&ALL_CAPS, token)
            {
                names.insert((*token).to_owned());
            }
        }
    }
    names
}

crate::struct_defaults! {
    #[derive(Clone, Debug)]
    pub struct Source {
        text: String = String::new();
        numbers: Vec<String> = Vec::new();
        spans: Vec<String> = Vec::new();
        names: BTreeSet<String> = BTreeSet::new();
        structure: serde_json::Map<String, Value> = serde_json::Map::new();
        words: usize = 0;
        profile: String = "general".into();
        elsewhere: BTreeSet<String> = BTreeSet::new();
    }
}

impl Source {
    pub fn of(text: &str, profile: &str) -> Self {
        Self::for_payload(text, profile, Version::Current)
    }

    pub(crate) fn for_payload(text: &str, profile: &str, version: Version) -> Self {
        let parsed = ProtectedText::for_payload(text, version);
        let view = parsed.analysis_view(false);
        Self {
            text: text.to_owned(),
            numbers: protected_numbers(&parsed, &view, version),
            spans: code_and_links(parsed.spans()),
            names: names_in_view(&view),
            structure: parsed.structure(),
            words: word_count(text),
            profile: profile.to_owned(),
            elsewhere: BTreeSet::new(),
        }
    }

    pub fn allow(&self) -> BTreeSet<String> {
        self.names
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect()
    }
}

fn count_difference<'a>(before: &'a [String], after: &[String]) -> Vec<&'a str> {
    let original = counts(before.iter().map(String::as_str));
    let other = counts(after.iter().map(String::as_str));
    let mut seen = BTreeSet::new();
    let mut differences = Vec::new();
    for item in before
        .iter()
        .map(String::as_str)
        .filter(|item| seen.insert(*item))
    {
        let missing = original[item].saturating_sub(other.get(item).copied().unwrap_or_default());
        differences.extend(std::iter::repeat_n(item, missing));
    }
    differences
}

fn all_present(regex: &Regex, word: &str) -> Vec<String> {
    regex
        .find_iter(word)
        .map(|matched| matched.unwrap().as_str().to_ascii_lowercase())
        .collect()
}

fn is_word_character(character: char) -> bool {
    if character.is_ascii() {
        return character.is_ascii_alphanumeric() || character == '_';
    }
    static WORD_CHARACTER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(PY_WORD).expect("word character regex"));
    WORD_CHARACTER.is_match(character.encode_utf8(&mut [0; 4]))
}

fn contains_whole_name(text: &str, name: &str) -> bool {
    let name_prefix = name.chars().next().is_some_and(is_word_character);
    let name_suffix = name.chars().next_back().is_some_and(is_word_character);
    let mut start = 0;
    while let Some(offset) = text[start..].find(name) {
        let begin = start + offset;
        let end = begin + name.len();
        let before = text[..begin]
            .chars()
            .next_back()
            .is_some_and(is_word_character);
        let after = text[end..].chars().next().is_some_and(is_word_character);
        if before != name_prefix && after != name_suffix {
            return true;
        }
        let Some(character) = text[begin..].chars().next() else {
            break;
        };
        start = begin + character.len_utf8();
    }
    false
}

fn missing_spans(before: &[String], after: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    before
        .iter()
        .filter(|span| seen.insert(*span) && !after.contains(span))
        .take(3)
        .map(|span| span.chars().take(40).collect())
        .collect()
}

pub fn check(candidate: &str, source: &Source) -> Vec<String> {
    check_for_payload(candidate, source, Version::Current)
}

pub(crate) fn check_for_payload(candidate: &str, source: &Source, version: Version) -> Vec<String> {
    let parsed_candidate = ProtectedText::for_payload(candidate, version);
    let view = parsed_candidate.analysis_view(false);
    let parsed_source = ProtectedText::for_payload(&source.text, version);
    let mut problems = compare_protected(parsed_source.spans(), parsed_candidate.spans());
    let words = word_count(candidate);
    if !is_blank(&source.text) && is_blank(candidate) {
        problems.push("empty output: retain the source content".into());
    }
    if words > 6000.max(source.words.saturating_mul(4)) {
        problems.push(format!(
            "output resource limit exceeded: {words} words for a {}-word source",
            source.words
        ));
    }
    let parsed = protected_numbers(&parsed_candidate, &view, version);
    let lost = count_difference(&source.numbers, &parsed);
    let new = count_difference(&parsed, &source.numbers);
    if !lost.is_empty() {
        problems.push(format!(
            "missing numbers from the original: {}. Keep every number",
            lost[..lost.len().min(5)].join(", ")
        ));
    }
    if !new.is_empty() {
        problems.push(format!(
            "numbers that are not in the original: {}. Add no numbers",
            new[..new.len().min(5)].join(", ")
        ));
    }
    if lost.is_empty() && new.is_empty() && source.numbers != parsed {
        problems.push("numeric occurrences reordered. Keep figures attached to the same claims and in the same order".into());
    }
    let found_spans = code_and_links(parsed_candidate.spans());
    let missing = missing_spans(&source.spans, &found_spans);
    let extra = missing_spans(&found_spans, &source.spans);
    if !missing.is_empty() {
        problems.push(format!(
            "code or links changed or missing (they must stay character for character): {}",
            missing.join(", ")
        ));
    }
    if !extra.is_empty() {
        problems.push(format!(
            "code or links that are not in the original: {}",
            extra.join(", ")
        ));
    }
    let lost_names: Vec<_> = source
        .names
        .difference(&source.elsewhere)
        .filter(|name| !contains_whole_name(candidate, name))
        .take(5)
        .cloned()
        .collect();
    if !lost_names.is_empty() {
        problems.push(format!(
            "names missing from the original: {}. Keep every name",
            lost_names.join(", ")
        ));
    }
    let original_words: BTreeSet<_> = all_present(&ASCII_WORD, &source.text).into_iter().collect();
    let added_names: Vec<_> = names_in_view(&view)
        .into_iter()
        .filter(|name| !original_words.contains(&name.to_ascii_lowercase()))
        .take(5)
        .collect();
    if !added_names.is_empty() {
        problems.push(format!(
            "new detected names: {}. Add no names",
            added_names.join(", ")
        ));
    }
    let candidate_structure = parsed_candidate.structure();
    for (kind, count) in &source.structure {
        let found = candidate_structure
            .get(kind)
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if count.as_u64() != Some(found) {
            problems.push(format!(
                "the original has {count} {kind}, the rewrite has {found}. Keep the structure"
            ));
        }
    }
    if BOLD.find_iter(candidate).count() > BOLD.find_iter(&source.text).count() {
        problems.push("bold text added: keep the original's formatting".into());
    }
    problems
}

pub fn report(original: &str, candidate: &str, profile: &str) -> Value {
    let problems = check(candidate, &Source::of(original, profile));
    json!({
        "deterministic_checks_passed": problems.is_empty(),
        "problems": problems,
        "semantic_review_required": candidate != original,
        "scope": "Exact protected material, numeric occurrences, detected names, and structure; not proof of factual equivalence.",
    })
}

pub fn restore_edges(text: &str, original: &str) -> String {
    let trimmed = trim(text);
    if trimmed.is_empty() {
        return text.to_owned();
    }
    let prefix = &original[..original.len() - original.trim_start_matches(is_space).len()];
    let suffix = &original[original.trim_end_matches(is_space).len()..];
    format!("{prefix}{trimmed}{suffix}")
}

/// Capitalizes a sentence a writer left starting in lowercase, as after deleting its opener
/// ("In summary, please confirm" to "please confirm"). Applies only when the original capitalizes
/// every sentence that starts with a letter, and only to an all-lowercase word that directly
/// follows the start of the text or a sentence terminator, outside protected text.
pub fn restore_sentence_case(text: &str, original: &str) -> String {
    let source_starts = sentence_starts(original);
    if source_starts.is_empty() || source_starts.iter().any(|start| start.lowercase) {
        return text.to_owned();
    }
    let fixes: BTreeSet<_> = sentence_starts(text)
        .into_iter()
        .filter(|start| start.lowercase && start.plain_word)
        .map(|start| start.offset)
        .collect();
    let mut restored = String::with_capacity(text.len());
    for (offset, character) in text.chars().enumerate() {
        if fixes.contains(&offset) {
            restored.extend(character.to_uppercase());
        } else {
            restored.push(character);
        }
    }
    restored
}

struct SentenceStart {
    offset: usize,
    lowercase: bool,
    plain_word: bool,
}

fn sentence_starts(text: &str) -> Vec<SentenceStart> {
    let chars: Vec<char> = text.chars().collect();
    let view: Vec<char> = mask(text).chars().collect();
    if view.len() != chars.len() {
        return Vec::new();
    }
    sentence_spans(text, false)
        .iter()
        .filter_map(|sentence| {
            let offset = sentence.start;
            let first = *chars.get(offset)?;
            if !first.is_alphabetic() || view[offset] != first {
                return None;
            }
            let before = chars[..offset]
                .iter()
                .rev()
                .find(|c| !is_space(**c) && !"\"'’”)]".contains(**c));
            if before.is_some_and(|c| !".!?".contains(*c)) {
                return None;
            }
            let length = chars[offset..]
                .iter()
                .take_while(|c| c.is_alphabetic() || matches!(c, '\'' | '’'))
                .count();
            let plain_word = chars[offset..offset + length]
                .iter()
                .all(|c| !c.is_uppercase())
                && chars
                    .get(offset + length)
                    .is_none_or(|c| is_space(*c) || ",;:.!?)\"'’”-".contains(*c));
            Some(SentenceStart {
                offset,
                lowercase: first.is_lowercase(),
                plain_word,
            })
        })
        .collect()
}

pub fn edit_key(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{2010}' | '\u{2011}' => '-',
            '\u{00a0}' | '\u{202f}' => ' ',
            '‘' | '’' => '\'',
            '“' | '”' => '"',
            _ => c,
        })
        .collect()
}

mod audit;

pub use audit::{
    ACADEMIC_ADVISORY, ACADEMIC_INSTRUCTIONS, AUTO_ACCEPT, Audit, AuditRequest, DELETABLE_MIN,
    DOCUMENT_ONLY, EMPHASIS_ALLOWANCE, FRAMING_ALLOWANCE, GENERIC_WAIVE, MEANING_CHANGE,
    PASSAGE_CHECKS, QuestionMap, REJECT_BELOW, WAIVERS, audit_request, audit_requests,
    preservation_criteria,
};
pub(crate) use audit::{audit_manifest_for_payload, audit_request_for_payload};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_case_is_restored_only_where_the_source_uses_it() {
        let source =
            "It should be noted that the tank is full. In summary, please confirm receipt.";
        for (candidate, wanted) in [
            (
                "the tank is full. please confirm receipt.",
                "The tank is full. Please confirm receipt.",
            ),
            (
                "the tank is full. Please confirm receipt.",
                "The tank is full. Please confirm receipt.",
            ),
            (
                "the tank, e.g. the main one, is full.",
                "The tank, e.g. the main one, is full.",
            ),
            (
                "iPhone sales are full. please confirm.",
                "iPhone sales are full. Please confirm.",
            ),
            (
                "`npm` is full. please confirm.",
                "`npm` is full. Please confirm.",
            ),
            ("npm_cache is full.", "npm_cache is full."),
        ] {
            assert_eq!(
                restore_sentence_case(candidate, source),
                wanted,
                "{candidate:?}"
            );
        }
        for lowercase_source in ["it is full. please confirm.", "`npm` is fast.", "42 tanks."] {
            assert_eq!(
                restore_sentence_case("npm is full. please confirm.", lowercase_source),
                "npm is full. please confirm."
            );
        }
    }

    #[test]
    fn citation_and_numeric_failures_keep_reference_order() {
        let original = "Élodie paid £10 and €2 (Smith, 2026). Oracle's total was £10.";
        let rewrite = "Élodie paid €2 and £20 (Smith, 2025). Contoso's total was £10.";
        assert_eq!(
            check(rewrite, &Source::of(original, "academic")),
            [
                "missing or changed protected material (citation). Preserve it character for character and keep every occurrence",
                "added or duplicated protected material (citation). Preserve it character for character and keep every occurrence",
                "missing numbers from the original: £10. Keep every number",
                "numbers that are not in the original: £20. Add no numbers",
            ]
        );
    }

    #[test]
    fn references_fold_labels_and_keep_original_bytes() {
        let source = "[Straße]: https://example.test/ref\n\nUne réponse [la source][STRASSE].";
        let spans = protected_spans(source);
        assert_eq!(
            spans
                .into_iter()
                .map(|span| (span.kind, span.text))
                .collect::<Vec<_>>(),
            [
                ("link", "[Straße]: https://example.test/ref"),
                ("link", "[la source][STRASSE]"),
            ]
        );
    }

    #[test]
    fn scoped_audit_keeps_order_offsets_and_binding() {
        let text = "According to Ada, measurements may vary. Data fell 4% (Smith, 2026).";
        let requests = audit_requests(text, text, "full").unwrap();
        let ids: Vec<Vec<_>> = requests
            .iter()
            .map(|(_, questions)| questions.keys().map(String::as_str).collect())
            .collect();
        assert_eq!(
            ids,
            [
                vec![
                    "preserved_0",
                    "modality_0",
                    "attribution_0",
                    "preserved_1",
                    "quantity_1"
                ],
                vec!["supported_0", "supported_1"],
                vec!["content_free_0", "deletable_0"],
                vec!["document_relationships", "document_scope"],
                vec!["citation_0"],
            ]
        );
        assert_eq!(
            requests[4].0["original_hash"],
            "70a30e7b0d392b7cac4cd3984ad2992e2a091f0224abaf1435e587b43c9bddd3"
        );
        assert_eq!(
            requests[4].0["original_citations"],
            json!([{
                "text": "(Smith, 2026)",
                "occurrence": 1,
                "start": 54,
                "end": 67,
                "context": text,
            }])
        );
    }

    #[test]
    fn waivers_require_both_judgments() {
        let mut audit = Audit {
            probabilities: [
                ("preserved_0".into(), json!(0.29)),
                ("content_free_0".into(), json!(0.70)),
                ("deletable_0".into(), json!(0.50)),
                ("supported_0".into(), json!(0.55)),
            ]
            .into_iter()
            .collect(),
            expected: [
                "preserved_0",
                "content_free_0",
                "deletable_0",
                "supported_0",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        };
        assert!(audit.accepted());
        assert_eq!(audit.waived(), [0]);
        audit
            .probabilities
            .insert("deletable_0".into(), json!(0.49));
        assert_eq!(audit.problems(), ["preserved_0: not preserved (0.290)"]);
        audit
            .probabilities
            .insert("deletable_0".into(), json!(true));
        assert_eq!(
            audit.problems(),
            [
                "preserved_0: not preserved (0.290)",
                "deletable_0: missing or invalid semantic answer; review required",
            ]
        );
    }
}
