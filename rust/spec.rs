//! Prose diagnostics and candidate spans shared by editing, calibration, and judging.

use crate::preservation::{IndexedText, ProtectedText, compile, trim};
use fancy_regex::{Match, Regex};
use focaccia::CaseFold;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

pub use crate::preservation::{
    Sentence, Source, check, edit_key, kind_of, mask, names, numbers, restore_edges,
    sentence_spans, spans, structure, word_count, words,
};

pub const NORMALIZER_VERSION: &str = "2.0";
pub const SEGMENTER_VERSION: &str = crate::units::SEGMENTER_VERSION;
pub const OPENER_RUN_MIN: usize = 3;

macro_rules! patterns {
    ($($name:ident = $pattern:literal;)*) => {$(
        static $name: LazyLock<Regex> = LazyLock::new(|| compile($pattern));
    )*};
}

pub fn normalize(text: &str, _profile: &str) -> String {
    text.to_owned()
}

fn word_pattern(alternatives: &[&str]) -> String {
    format!(r"\b(?:{})\b", alternatives.join("|"))
}

fn prose_pattern(body: &str, multiline: bool) -> Regex {
    let mut pattern = if multiline { "(?im)" } else { "(?i)" }.to_owned();
    // Unicode ignore-case matching here treats dotted and dotless I
    // as equivalent to ASCII i. The ordinary regex case fold has two classes.
    for character in body.chars() {
        if matches!(character, 'i' | 'I') {
            pattern.push_str("[iİı]");
        } else {
            pattern.push(character);
        }
    }
    compile(&pattern)
}

const STOCK_WORDS: &[&str] = &[
    r#"delv(?:e|es|ed|ing)"#,
    r#"tapestry"#,
    r#"(?:evolving|digital|business|competitive|ever-changing|modern)\s+landscape"#,
    r#"realm"#,
    r#"leverag(?:e|es|ed|ing)"#,
    r#"seamless(?:ly)?"#,
    r#"robust"#,
    r#"unlock(?:s|ed|ing)?"#,
    r#"unleash(?:es|ed|ing)?"#,
    r#"streamlin(?:e|es|ed|ing)"#,
    r#"empower(?:s|ed|ing|ment)?"#,
    r#"elevat(?:e|es|ed|ing)"#,
    r#"foster(?:s|ed|ing)?"#,
    r#"harness(?:es|ed|ing)?"#,
    r#"pivotal"#,
    r#"crucial"#,
    r#"testament"#,
    r#"cornerstone"#,
    r#"multifaceted"#,
    r#"intricate"#,
    r#"vibrant"#,
    r#"bustling"#,
    r#"meticulous(?:ly)?"#,
    r#"commendable"#,
    r#"game-?chang(?:er|ing)"#,
    r#"cutting-edge"#,
    r#"state-of-the-art"#,
    r#"groundbreaking"#,
    r#"transformative"#,
    r#"revolutioni[sz](?:e|es|ed|ing)"#,
    r#"holistic"#,
    r#"synerg(?:y|ies)"#,
    r#"paradigm"#,
    r#"dive into"#,
    r#"deep dive"#,
    r#"navigate the (?:complexit\w+|landscape)"#,
    r#"ever-evolving"#,
    r#"fast-paced"#,
    r#"underscor(?:e|es|ed|ing)"#,
    r#"showcas(?:e|es|ed|ing)"#,
    r#"myriad"#,
    r#"plethora"#,
    r#"treasure trove"#,
    r#"embark(?:s|ed|ing)?"#,
    r#"supercharg(?:e|es|ed|ing)"#,
    r#"world-class"#,
    r#"best-in-class"#,
    r#"next-level"#,
    r#"unparalleled"#,
    r#"unwavering"#,
    r#"profound(?:ly)?"#,
    r#"ultimate"#,
    r#"endless possibilities"#,
    r#"brighter tomorrow"#,
    r#"beacon"#,
];

static STOCK_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(STOCK_WORDS), false));

const CHATBOT_WORDS: &[&str] = &[
    r#"i hope this (?:email |message |helps|finds)[^.!?\n]*"#,
    r#"hope that helps"#,
    r#"let me know if"#,
    r#"feel free to"#,
    r#"don't hesitate to"#,
    r#"do not hesitate to"#,
    r#"happy to help"#,
    r#"(?:more than )?happy to assist"#,
    r#"great question"#,
    r#"you've got this"#,
    r#"thank you so much for reaching out"#,
    r#"sincerely apologi[sz]e"#,
    r#"any inconvenience"#,
    r#"we truly value"#,
    r#"(?:i'm|i am|we're|we are) (?:thrilled|excited|delighted|pleased|happy) to(?: (?:say|share|report|announce)(?: that)?)?"#,
    r#"i am writing to express"#,
    r#"what a (?:great|wonderful|fantastic) (?:question|idea)"#,
    r#"you're absolutely right"#,
];

static CHATBOT_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(CHATBOT_WORDS), false));

const META_WORDS: &[&str] = &[
    r#"let me break (?:this|it) down"#,
    r#"in this (?:article|post|guide|essay|section),? (?:we|i)(?:'ll| will)?"#,
    r#"without further ado"#,
    r#"it(?:'s| is) (?:important|worth|crucial|essential) (?:to )?(?:note|noting|remember|mention|highlight)\w*"#,
    r#"it should be noted"#,
    r#"(?:as )?(?:mentioned|noted|discussed) (?:above|earlier|previously)"#,
    r#"this (?:article|post|guide|section) (?:will )?(?:explore|discuss|examine|cover)s?"#,
    r#"here(?:'s| is) (?:a |an |the |my )?(?:quick |brief |short )?(?:summary|overview|breakdown|rundown|recap)(?: of (?:what i (?:found|learned)|the \w+))?"#,
];

static META_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(&word_pattern(META_WORDS), false));

const AI_WORDS: &[&str] = &[
    r#"as an ai(?: language model| assistant)?"#,
    r#"as of my (?:last|latest) (?:update|training)"#,
    r#"my (?:knowledge|training) (?:cutoff|data)"#,
    r#"i (?:don't|do not|cannot|can't) (?:browse|access) (?:the internet|real-time)"#,
    r#"i'm (?:just )?an ai"#,
    r#"i am (?:just )?an ai"#,
];

static AI_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(&word_pattern(AI_WORDS), false));

const CLICHE_WORDS: &[&str] = &[
    r#"at the end of the day"#,
    r#"move the needle"#,
    r#"low-hanging fruit"#,
    r#"circle back"#,
    r#"touch base"#,
    r#"think outside the box"#,
    r#"take it to the next level"#,
    r#"hit the ground running"#,
    r#"on the same page"#,
    r#"a perfect storm"#,
    r#"the elephant in the room"#,
    r#"tip of the iceberg"#,
    r#"double-edged sword"#,
    r#"win-win"#,
    r#"moving forward"#,
    r#"going forward"#,
    r#"reach out"#,
    r#"push the envelope"#,
    r#"level the playing field"#,
    r#"a no-brainer"#,
    r#"bang for (?:your|the) buck"#,
    r#"when all is said and done"#,
];

const URGENCY_WORDS: &[&str] = &[
    r#"now more than ever"#,
    r#"more (?:important|crucial|critical|essential) than ever"#,
    r#"in (?:today's|this) (?:fast-paced|digital|modern|ever-changing|rapidly (?:changing|evolving))[^,.\n]*"#,
    r#"in an (?:era|age|world) (?:of|where|when)"#,
    r#"in (?:the|this) (?:modern|digital) (?:era|age|world)"#,
    r#"as (?:technology|the world) (?:continues to )?evolv\w*"#,
    r#"of our (?:time|times|era|age|generation)"#,
];

static URGENCY_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(URGENCY_WORDS), false));

const READER_WORDS: &[&str] = &[
    r#"you might (?:be )?(?:wonder|ask)\w*"#,
    r#"you may (?:be )?wonder\w*"#,
    r#"let's (?:explore|dive|delve|take a (?:closer )?look|break (?:it|this) down|unpack)\w*"#,
    r#"let us explore"#,
    r#"imagine (?:a world|this|if)"#,
    r#"picture this"#,
    r#"have you ever wondered"#,
];

static READER_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(READER_WORDS), false));

const COPULA_WORDS: &[&str] = &[
    r#"serv(?:es|ed|ing|e) as"#,
    r#"st(?:ands|ood|anding) as"#,
    r#"acts? as"#,
    r#"acted as"#,
    r#"functions? as"#,
    r#"boast(?:s|ed|ing)?"#,
];

static COPULA_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(COPULA_WORDS), false));

const FILLER_WORDS: &[&str] = &[
    r#"really"#,
    r#"very"#,
    r#"truly"#,
    r#"incredibly"#,
    r#"extremely"#,
    r#"absolutely"#,
    r#"literally"#,
    r#"totally"#,
    r#"highly"#,
    r#"deeply"#,
    r#"genuinely"#,
    r#"fundamentally"#,
    r#"remarkably"#,
    r#"exceptionally"#,
    r#"effortless(?:ly)?"#,
    r#"truly"#,
    r#"profoundly"#,
    r#"significantly"#,
];

static FILLER_RX: LazyLock<Regex> =
    LazyLock::new(|| prose_pattern(&word_pattern(FILLER_WORDS), false));

const SUMMARY_RX_BODY: &str = r#"(?:^|(?<=[.!?]\s))(?:in summary|in conclusion|to sum (?:it )?up|to summari[sz]e|in short|in a nutshell|the key takeaway(?: here)? is|overall)\b"#;

static SUMMARY_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(SUMMARY_RX_BODY, true));

const CHALLENGE_RX_BODY: &str = r#"\bdespite (?:its|these|the|their|some|many|all)\b[^.!?\n]{0,50}\bchallenges\b|\bcontinues? to (?:thrive|flourish|evolve|grow|shape|inspire)\b|\bfuture (?:looks|remains|is) (?:bright|promising)\b|\bpoised (?:to|for) (?:growth|success|continued)\b"#;

static CHALLENGE_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(CHALLENGE_RX_BODY, false));

const ENUM_RX_BODY: &str = r#"(?:^|(?<=[.!?]\s))(?:first(?:ly)?|second(?:ly)?|third(?:ly)?|fourth(?:ly)?|lastly|last but not least|to begin with)\b,?"#;

static ENUM_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(ENUM_RX_BODY, true));

const NEGPAR_RX_BODY: &str = r#"\b(?:it(?:'s| is| isn't| is not)|this(?:'s| is| isn't| is not)|that(?:'s| is| isn't| is not)|(?:isn't|is not|wasn't|was not|aren't|are not))\s+(?:just|only|merely|simply)?\s*[^.!?\n]{0,60}?(?:,|—|;)?\s*(?:but|it's|it is|rather)\b|\bnot (?:just|only|merely)\b[^.!?\n]{0,70}\b(?:but|it's|also)\b"#;

static NEGPAR_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(NEGPAR_RX_BODY, false));

const TRANSITION_RX_BODY: &str = r#"(?:^|(?<=[.!?]\s))(?:moreover|furthermore|additionally|in addition|notably|importantly|ultimately|overall|indeed|essentially|interestingly),"#;

static TRANSITION_RX: LazyLock<Regex> = LazyLock::new(|| prose_pattern(TRANSITION_RX_BODY, true));

const NEGPAR_HEAD_BODY: &str = r#"^.*?\b(?:just|only|merely|simply)\b|^.*?(?:n't|\bnot)\b"#;

static NEGPAR_HEAD: LazyLock<Regex> = LazyLock::new(|| prose_pattern(NEGPAR_HEAD_BODY, false));

const NEGPAR_TAIL_BODY: &str = r#"\b(?:but|it's|it is|rather|also)$"#;

static NEGPAR_TAIL: LazyLock<Regex> = LazyLock::new(|| prose_pattern(NEGPAR_TAIL_BODY, false));

static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r#"(?:[\U0001F1E6-\U0001F1FF]{2}|[0-9#*]\ufe0f?\u20e3|(?:[\U0001F300-\U0001FAFF]|[⌚⌛⏩⏪⏫⏬⏰⏳☔☕♈-♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛎⛔⛪⛲⛳⛵⛺⛽✅✊✋✨❌❎❓❔❕❗➰➿⬛⬜⭐⭕]|[☀☁☂☃☄☎☑☘☝☠☢☣☦☪☮☯☸☹☺♀♂♟♠♣♥♦♨♻⚒⚔⚕⚖⚗⚙⚛⚜⚠⚰⚱⛏⛑⛓⛩⛰⛱⛴⛷⛸⛹✂✈✉✌✍✏✒✔✖✝✡✳✴❄❇❣❤➡]\ufe0f)(?:\ufe0f|[\U0001F3FB-\U0001F3FF])*(?:\u200d(?:[\U0001F300-\U0001FAFF]|[⌚⌛⏩⏪⏫⏬⏰⏳☔☕♈-♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛎⛔⛪⛲⛳⛵⛺⛽✅✊✋✨❌❎❓❔❕❗➰➿⬛⬜⭐⭕]|[☀☁☂☃☄☎☑☘☝☠☢☣☦☪☮☯☸☹☺♀♂♟♠♣♥♦♨♻⚒⚔⚕⚖⚗⚙⚛⚜⚠⚰⚱⛏⛑⛓⛩⛰⛱⛴⛷⛸⛹✂✈✉✌✍✏✒✔✖✝✡✳✴❄❇❣❤➡]\ufe0f)(?:\ufe0f|[\U0001F3FB-\U0001F3FF])*)*)"#,
    )
});

static DASH: LazyLock<Regex> = LazyLock::new(|| compile(r#"[–—]|\s-{1,2}\s|--"#));

static BOLD_LEADIN: LazyLock<Regex> = LazyLock::new(|| {
    compile(r#"(?m)^[ \t]*(?:[-*+•][ \t]+|\d+[.)][ \t]+)?(\*\*|__)[^*_\n]{1,60}?:?\1:?"#)
});

static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| {
    compile(r#"(?<![\w*_])(\*\*|__|\*|_)(?=\S)([^*_\n]{1,80}?)(?<=\S)\1(?![\w*_])"#)
});

static PHRASE_RX: LazyLock<Regex> = LazyLock::new(|| {
    prose_pattern(
        &[
            word_pattern(CHATBOT_WORDS),
            word_pattern(META_WORDS),
            SUMMARY_RX_BODY.to_owned(),
            word_pattern(CLICHE_WORDS),
            word_pattern(URGENCY_WORDS),
            word_pattern(READER_WORDS),
        ]
        .join("|"),
        true,
    )
});

patterns! {
    HEADING_TITLE = r"(?m)^ {0,3}#{1,6}[ \t]+(.+?)[ \t#]*$";
    TITLE_WORD = r"[A-Za-z][\w'’-]*";
    EXCLAMATION = r"!(?!=)";
    CONTENT_WORD = r"[a-z][a-z'-]{3,}";
    PY_PRINTABLE = r"[^\p{C}\p{Z}]| ";
}

static STOP_WORDS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    "about above after again against all also although always among and another any are around because been before being below between both but
by can could did does doing done down during each either else even ever every few for from further had has have having her here hers him his how however
into its itself just least less like made make many may might more most much must myself neither never nor not now off often once only other our ours
out over own same shall she should since some such than that the their theirs them then there these they this those though through thus too under until
upon very was were what when where whether which while who whom whose why will with within without would yet you your yours"
        .split_ascii_whitespace()
        .collect()
});

static TITLE_MINOR: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    "a an and as at but by for from in into nor of on onto or over per so than the to up via vs with yet"
        .split_ascii_whitespace()
        .collect()
});

fn found<'a>(regex: &'a Regex, text: &'a str) -> impl Iterator<Item = Match<'a>> {
    regex
        .find_iter(text)
        .map(|matched| matched.expect("prose regex match"))
}

fn curly(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '‘' | '’' => '\'',
            '“' | '”' => '"',
            _ => c,
        })
        .collect()
}

pub fn stock_hits(text: &str, allow: &[String]) -> Vec<String> {
    let allowed: Vec<_> = allow.iter().map(|word| curly(word)).collect();
    found(&STOCK_RX, &mask(text))
        .map(|m| m.as_str())
        .filter(|hit| !allowed.iter().any(|word| CaseFold::Full.case_eq(hit, word)))
        .map(str::to_owned)
        .collect()
}

pub fn phrase_hits(text: &str) -> Vec<String> {
    let text = mask(text);
    found(&PHRASE_RX, &text)
        .map(|matched| trim(matched.as_str()).to_owned())
        .chain(
            found(&TRANSITION_RX, &text)
                .map(|matched| matched.as_str().trim_matches([' ', ',']).to_owned()),
        )
        .collect()
}

pub fn negpar_hits(text: &str) -> Vec<String> {
    found(&NEGPAR_RX, &mask(text))
        .map(|matched| matched.as_str().to_owned())
        .collect()
}

pub fn negpar_frame(frame: &str) -> String {
    let frame = frame.trim_matches([' ', ',']);
    if let (Some(head), Some(tail)) = (
        found(&NEGPAR_HEAD, frame).next(),
        found(&NEGPAR_TAIL, frame).next(),
    ) && tail.start() > head.end()
    {
        return format!("{} … {}", head.as_str(), tail.as_str());
    }
    frame.to_owned()
}

pub fn without_filler(text: &str) -> String {
    let mut text = mask(text);
    for pattern in [
        &*STOCK_RX,
        &*PHRASE_RX,
        &*NEGPAR_RX,
        &*TRANSITION_RX,
        &*FILLER_RX,
    ] {
        text = pattern
            .replace_all(&text, |captures: &fancy_regex::Captures<'_, str>| {
                " ".repeat(captures[0].chars().count())
            })
            .into_owned();
    }
    text
}

pub fn filler_hits(text: &str) -> Vec<String> {
    let view = mask(text);
    let mut hits = BTreeSet::new();
    for pattern in [&*STOCK_RX, &*PHRASE_RX, &*TRANSITION_RX, &*FILLER_RX] {
        hits.extend(found(pattern, &view).map(|matched| {
            (
                matched.start(),
                matched.as_str().trim_matches([' ', ',']).to_owned(),
            )
        }));
    }
    hits.extend(
        found(&NEGPAR_RX, &view).map(|matched| (matched.start(), negpar_frame(matched.as_str()))),
    );
    let mut seen = BTreeSet::new();
    hits.into_iter()
        .filter_map(|(_, phrase)| seen.insert(phrase.clone()).then_some(phrase))
        .collect()
}

pub fn n_dashes(text: &str) -> usize {
    let view = mask(text);
    found(&DASH, &view)
        .filter(|matched| {
            let before = trim(&view[..matched.start()]).chars().next_back();
            let after = trim(&view[matched.end()..]).chars().next();
            !before
                .zip(after)
                .is_some_and(|(before, after)| is_digit(before) && is_digit(after))
        })
        .count()
}

fn is_digit(c: char) -> bool {
    // Digit checks include decimal digits and compatibility digits.
    static DIGIT: LazyLock<Regex> = LazyLock::new(|| {
        compile(
            r"\p{Nd}|[\u{b2}-\u{b3}\u{b9}\u{1369}-\u{1371}\u{19da}\u{2070}\u{2074}-\u{2079}\u{2080}-\u{2089}\u{2460}-\u{2468}\u{2474}-\u{247c}\u{2488}-\u{2490}\u{24ea}\u{24f5}-\u{24fd}\u{24ff}\u{2776}-\u{277e}\u{2780}-\u{2788}\u{278a}-\u{2792}\u{10a40}-\u{10a43}\u{10e60}-\u{10e68}\u{11052}-\u{1105a}\u{1f100}-\u{1f10a}]",
        )
    });
    DIGIT.is_match(c.encode_utf8(&mut [0; 4])).unwrap()
}

pub fn n_exclaim_emoji(text: &str) -> usize {
    let view = mask(text);
    found(&EXCLAMATION, &view).count() + found(&EMOJI, &view).count()
}

pub fn prose_words(text: &str) -> Vec<String> {
    words(text)
}

const LOCATORS: &[(&str, &LazyLock<Regex>, &str)] = &[
    (
        "stock",
        &STOCK_RX,
        "Stock wording candidate; preserve allowed terminology and judge its actual use.",
    ),
    (
        "chatbot",
        &CHATBOT_RX,
        "Assistant phrase candidate; keep a real apology, thanks, greeting or request.",
    ),
    (
        "meta",
        &META_RX,
        "Announcing phrase candidate; keep signposting the reader needs.",
    ),
    (
        "transition_overuse",
        &TRANSITION_RX,
        "Sentence-opening transition candidate; assess whether it marks a real logical relation.",
    ),
    (
        "copula_avoid",
        &COPULA_RX,
        "Copula substitute candidate; a literal role or function is fine.",
    ),
    (
        "ai_disclosure",
        &AI_RX,
        "AI self-reference candidate; text about AI is fine.",
    ),
    (
        "section_summary",
        &SUMMARY_RX,
        "Recap candidate; a conclusion of a long document may be needed.",
    ),
    (
        "urgency_frame",
        &URGENCY_RX,
        "Urgency or era frame candidate; a specific time statement is fine.",
    ),
    (
        "reader_address",
        &READER_RX,
        "Scripted reader address candidate; direct instructions are fine.",
    ),
    (
        "challenges_formula",
        &CHALLENGE_RX,
        "Challenges-and-prospects formula candidate.",
    ),
    (
        "enumeration_scaffold",
        &ENUM_RX,
        "Ordinal scaffolding candidate; real ordered steps are fine.",
    ),
];

#[derive(serde::Serialize)]
struct Finding<'a> {
    parameter_id: &'static str,
    start: usize,
    end: usize,
    text: &'a str,
    reason: String,
    observed: usize,
    screening_limit: usize,
    scope: &'static str,
}

pub fn findings(text: &str, allow: &[String], _profile: &str) -> Vec<Value> {
    let parsed = ProtectedText::new(text);
    let source = parsed.source();
    let (view, sentences) = parsed.analyze_sentences(false);
    let indexed = IndexedText::new(&view);
    let allowed: Vec<_> = allow.iter().map(|word| curly(word)).collect();
    let mut findings: Vec<Finding> = Vec::new();
    for &(parameter, pattern, reason) in LOCATORS {
        for matched in found(pattern, &view) {
            if parameter == "stock"
                && allowed
                    .iter()
                    .any(|word| CaseFold::Full.case_eq(matched.as_str(), word))
            {
                continue;
            }
            let fragment = matched.as_str();
            let start = indexed.offset(
                matched.start() + fragment.len() - fragment.trim_start_matches([' ', ',']).len(),
            );
            let end = indexed.offset(matched.start() + fragment.trim_end_matches([' ', ',']).len());
            findings.push(Finding {
                parameter_id: parameter,
                start,
                end,
                text: source.slice(start..end),
                reason: reason.into(),
                observed: 1,
                screening_limit: 0,
                scope: "occurrence",
            });
        }
    }
    let openers: Vec<_> = sentences
        .iter()
        .map(|sentence| sentence.words().into_iter().next().unwrap_or_default())
        .collect();
    let mut start = 0;
    while start < openers.len() {
        let first = &openers[start];
        let end = start
            + 1
            + openers[start + 1..]
                .iter()
                .take_while(|word| CaseFold::Full.case_eq(word, first))
                .count();
        if end - start >= OPENER_RUN_MIN {
            let lo = sentences[start].start;
            let hi = sentences[end - 1].end;
            let count = end - start;
            findings.push(Finding {
                parameter_id: "opener_repetition",
                start: lo,
                end: hi,
                text: source.slice(lo..hi),
                reason: format!("{count} consecutive sentences open with \"{first}\"."),
                observed: count,
                screening_limit: OPENER_RUN_MIN - 1,
                scope: "paragraph",
            });
        }
        start = end;
    }
    add_format_findings(&parsed, &mut findings);
    findings.sort_by_key(|finding| (finding.start, finding.end, finding.parameter_id));
    findings
        .iter()
        .map(|finding| serde_json::to_value(finding).unwrap())
        .collect()
}

pub fn format_view(text: &str) -> String {
    format_view_of(&ProtectedText::new(text))
}

fn format_view_of(parsed: &ProtectedText<'_>) -> String {
    parsed
        .masked(false, |span| span.kind != "heading")
        .into_iter()
        .collect()
}

fn add_format_findings<'a>(parsed: &ProtectedText<'a>, output: &mut Vec<Finding<'a>>) {
    let source = parsed.source();
    let view = format_view_of(parsed);
    let indexed = IndexedText::new(&view);
    let mut add = |parameter, start, end, reason: &str| {
        let start = indexed.offset(start);
        let end = indexed.offset(end);
        output.push(Finding {
            parameter_id: parameter,
            start,
            end,
            text: source.slice(start..end),
            reason: reason.into(),
            observed: 1,
            screening_limit: 0,
            scope: "occurrence",
        });
    };

    let leadins: Vec<_> = BOLD_LEADIN
        .captures_iter(view.as_str())
        .map(|captures| {
            let captures = captures.unwrap();
            (
                captures.get(1).unwrap().start(),
                captures.get(0).unwrap().end(),
            )
        })
        .collect();
    for &(start, end) in &leadins {
        add(
            "bold_leadin",
            start,
            end,
            "Bold lead-in label candidate; keep labels the original had.",
        );
    }
    for matched in found(&EMPHASIS, &view) {
        let start = matched.start();
        let line_start = view[..start].rfind('\n').map_or(0, |at| at + 1);
        // The first byte of an emphasis delimiter is always ASCII.
        if !leadins.iter().any(|&(lo, hi)| lo <= start && start < hi)
            && kind_of(&view[line_start..start + 1]) != "heading"
        {
            add(
                "bold_emphasis",
                start,
                matched.end(),
                "Emphasis candidate; keep emphasis the original had.",
            );
        }
    }
    for captures in HEADING_TITLE
        .captures_iter(view.as_str())
        .map(Result::unwrap)
    {
        let title = captures.get(1).unwrap();
        let words: Vec<_> = found(&TITLE_WORD, title.as_str())
            .map(|word| word.as_str())
            .collect();
        let major: Vec<_> = words
            .iter()
            .skip(1)
            .filter(|word| {
                !TITLE_MINOR
                    .iter()
                    .any(|minor| CaseFold::Full.case_eq(word, minor))
            })
            .collect();
        if words.len() >= 3
            && major.len() >= 2
            && major
                .iter()
                .all(|word| word.as_bytes()[0].is_ascii_uppercase())
            && !major.iter().all(|word| is_uppercase(word))
        {
            add(
                "heading_style",
                title.start(),
                title.end(),
                "Title Case heading candidate; original headings are protected and only reported.",
            );
        }
    }
}

fn is_uppercase(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_uppercase() || (!c.is_lowercase() && c.to_lowercase().eq([c])))
}

pub fn capped(rows: &[Value], limit: usize) -> Vec<Value> {
    let mut seen = HashMap::new();
    rows.iter()
        .filter(|row| {
            let count = seen.entry(row["parameter_id"].as_str()).or_insert(0);
            *count += 1;
            *count <= limit
        })
        .cloned()
        .collect()
}

pub const HYBRID_IDS: [&str; 15] = [
    "ai_disclosure",
    "bold_emphasis",
    "bold_leadin",
    "challenges_formula",
    "chatbot",
    "copula_avoid",
    "enumeration_scaffold",
    "heading_style",
    "meta",
    "opener_repetition",
    "reader_address",
    "section_summary",
    "stock",
    "transition_overuse",
    "urgency_frame",
];

pub fn computed_scores(text: &str, allow: &[String], profile: &str) -> Map<String, Value> {
    let mut excesses: HashMap<&str, u64> = HashMap::new();
    let findings = findings(text, allow, profile);
    for row in &findings {
        let id = row["parameter_id"].as_str().unwrap();
        let excess = excesses.entry(id).or_default();
        if id == "opener_repetition" {
            let observed = row["observed"].as_u64().unwrap_or_default();
            let limit = row["screening_limit"].as_u64().unwrap_or_default();
            *excess = (*excess).max(observed - limit);
        } else {
            *excess += 1;
        }
    }
    HYBRID_IDS
        .into_iter()
        .map(|id| {
            let excess = excesses.get(id).copied().unwrap_or_default();
            let score = if excess == 0 {
                1.0
            } else {
                (0.79 - 0.2 * ((excess - 1) as f64)).max(0.0)
            };
            (id.into(), json!(score))
        })
        .collect()
}

pub fn sentence_report(text: &str, allow: &[String], profile: &str) -> String {
    findings(text, allow, profile)
        .iter()
        .map(|row| {
            let fragment: String = row["text"].as_str().unwrap().chars().take(180).collect();
            format!(
                "- {} [{}:{}]: {}. {} (observed {}; screening reference {})",
                row["parameter_id"].as_str().unwrap(),
                row["start"],
                row["end"],
                repr(&fragment),
                row["reason"].as_str().unwrap(),
                row["observed"],
                row["screening_limit"]
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut repr = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => repr.push_str("\\\\"),
            '\t' => repr.push_str("\\t"),
            '\n' => repr.push_str("\\n"),
            '\r' => repr.push_str("\\r"),
            c if c == quote => {
                repr.push('\\');
                repr.push(c);
            }
            c if PY_PRINTABLE.is_match(c.encode_utf8(&mut [0; 4])).unwrap() => repr.push(c),
            c if (c as u32) < 0x100 => repr.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => repr.push_str(&format!("\\u{:04x}", c as u32)),
            c => repr.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    repr.push(quote);
    repr
}

pub fn content_words(text: &str) -> BTreeSet<String> {
    let mut text = mask(text);
    for pattern in [&*STOCK_RX, &*PHRASE_RX, &*TRANSITION_RX, &*FILLER_RX] {
        text = pattern.replace_all(&text, " ").into_owned();
    }
    found(&CONTENT_WORD, &text.to_lowercase())
        .map(|matched| matched.as_str())
        .filter(|word| !STOP_WORDS.contains(*word))
        .map(|word| {
            ["ing", "ed", "es", "s", "ly"]
                .iter()
                .find_map(|suffix| word.strip_suffix(suffix).filter(|stem| stem.len() >= 4))
                .unwrap_or(word)
                .to_owned()
        })
        .collect()
}

pub fn content_recall(source: &str, candidate: &str) -> f64 {
    let source = content_words(source);
    if source.is_empty() {
        1.0
    } else {
        source.intersection(&content_words(candidate)).count() as f64 / source.len() as f64
    }
}

pub fn analysis_view(text: &str, _profile: &str, semantic: bool) -> String {
    crate::preservation::analysis_view(text, semantic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_locate_markup_in_the_original_unicode_text() {
        let source = "# Título\r\n\n\n1. **Label**: R&D’s trial.\n2. Second item.";
        let found = findings(source, &[], "general");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["parameter_id"], "bold_leadin");
        assert_eq!(
            (found[0]["start"].as_u64(), found[0]["end"].as_u64()),
            (Some(15), Some(25))
        );
        assert_eq!(found[0]["text"], "**Label**:");
    }
}
