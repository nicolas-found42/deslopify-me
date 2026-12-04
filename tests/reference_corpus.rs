use std::collections::{BTreeMap, BTreeSet};

use deslopify_me::{battery::text_hash, spec};
use serde::Deserialize;

#[derive(Deserialize)]
struct Corpus {
    schema_version: u32,
    reference_pins: BTreeMap<String, String>,
    families: Vec<Family>,
}

#[derive(Deserialize)]
struct Family {
    id: String,
    split: String,
    genre: String,
    intent: String,
    target_parameter: String,
    native_locator: bool,
    #[serde(default)]
    allowed_terms: Vec<String>,
    references: Vec<String>,
    protected_facts: Vec<String>,
    selection_reason: String,
    seed: Seed,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Seed {
    algorithm: String,
    start: usize,
    end: usize,
    expected_source: String,
    replacement: String,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    role: String,
    text: String,
    expected: String,
    rationale: String,
    source_spans: Vec<LabeledSpan>,
    locator_spans: Vec<Span>,
    input_hash: String,
    normalizer_version: String,
}

#[derive(Deserialize)]
struct LabeledSpan {
    id: String,
    label: String,
    #[serde(flatten)]
    span: Span,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct Span {
    start: usize,
    end: usize,
    text: String,
}

fn corpus() -> Corpus {
    serde_json::from_str(include_str!("../rust/bench/reference_corpus.json")).unwrap()
}

fn substring(text: &str, start: usize, end: usize) -> String {
    assert!(start <= end && end <= text.chars().count());
    text.chars().skip(start).take(end - start).collect()
}

#[test]
fn corpus_replays_seeds_and_preserves_family_boundaries() {
    let corpus = corpus();
    assert_eq!(corpus.schema_version, 1);
    let mut family_ids = BTreeSet::new();
    let mut case_ids = BTreeSet::new();
    let mut references = BTreeSet::new();
    let mut input_splits = BTreeMap::new();
    for family in &corpus.families {
        assert!(family_ids.insert(&family.id), "duplicate {}", family.id);
        assert!(matches!(
            family.split.as_str(),
            "development" | "calibration" | "frozen_test"
        ));
        assert!(!family.genre.is_empty());
        assert!(!family.intent.is_empty());
        assert!(!family.protected_facts.is_empty());
        assert!(!family.selection_reason.is_empty());
        assert!(!family.references.is_empty());
        references.extend(family.references.iter());
        let by_role: BTreeMap<_, _> = family
            .cases
            .iter()
            .map(|case| (case.role.as_str(), case))
            .collect();
        assert_eq!(by_role.len(), 5, "missing role in {}", family.id);
        assert_eq!(by_role.len(), family.cases.len());
        assert_eq!(family.seed.algorithm, "replace_unicode_span_v1");
        let clean = &by_role["clean"].text;
        let seed = &family.seed;
        assert_eq!(substring(clean, seed.start, seed.end), seed.expected_source);
        assert_ne!(seed.expected_source, seed.replacement);
        let seeded = format!(
            "{}{}{}",
            substring(clean, 0, seed.start),
            seed.replacement,
            substring(clean, seed.end, clean.chars().count())
        );
        assert_eq!(seeded, by_role["seeded"].text, "{}", family.id);
        for (role, expected) in [
            ("clean", "retain"),
            ("seeded", "repair"),
            ("faithful_repair", "accept"),
            ("meaning_change", "reject"),
            ("near_miss", "retain"),
        ] {
            let case = by_role[role];
            assert!(case_ids.insert(&case.id), "duplicate {}", case.id);
            assert_eq!(case.expected, expected, "{}", case.id);
            assert!(!case.rationale.is_empty());
            assert_eq!(case.input_hash, text_hash(&case.text));
            // The version is frozen with these bytes. Update the corpus
            // version and measure membership when rerunning preprocessing.
            assert_eq!(case.normalizer_version, "2.0");
            if let Some(prior) = input_splits.insert(&case.input_hash, &family.split) {
                assert_eq!(prior, &family.split, "cross-split input {}", case.id);
            }
            let mut span_ids = BTreeSet::new();
            for item in &case.source_spans {
                assert!(span_ids.insert(&item.id));
                assert!(!item.label.is_empty());
                let span = &item.span;
                assert!(span.start < span.end);
                assert_eq!(substring(&case.text, span.start, span.end), span.text);
            }
            assert_eq!(
                case.source_spans.iter().any(|span| span.label == "target"),
                role == "seeded",
                "{}",
                case.id,
            );
            for span in &case.locator_spans {
                assert_eq!(substring(&case.text, span.start, span.end), span.text);
            }
        }
    }
    assert_eq!(references, corpus.reference_pins.keys().collect());
    assert_eq!(references.len(), 14);
    for commit in corpus.reference_pins.values() {
        assert_eq!(commit.len(), 40);
        assert!(commit.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}

#[test]
fn every_active_locator_has_an_exact_positive_and_a_near_miss() {
    // The corpus also has semantic near misses whose legitimate uses still
    // produce candidates. This matrix checks near misses of the locator itself.
    let controls = [
        (
            "stock",
            "Éloïse used a robust seal.",
            "robust",
            "Éloïse used a rubber seal.",
        ),
        (
            "chatbot",
            "Hope that helps.",
            "Hope that helps",
            "Hope kept the team going.",
        ),
        (
            "meta",
            "Without further ado, close the gate.",
            "Without further ado",
            "Close the gate without opening the vent.",
        ),
        (
            "transition_overuse",
            "Moreover, the gate must close.",
            "Moreover",
            "The gate must close.",
        ),
        (
            "copula_avoid",
            "The company boasts nine trucks.",
            "boasts",
            "The company owns nine trucks.",
        ),
        (
            "ai_disclosure",
            "As an AI assistant, I can help.",
            "As an AI assistant",
            "An AI assistant may assist.",
        ),
        (
            "section_summary",
            "In summary, leave it shut.",
            "In summary",
            "The one-page summary says to leave it shut.",
        ),
        (
            "urgency_frame",
            "Now more than ever, leave a note.",
            "Now more than ever",
            "Leave a note before noon.",
        ),
        (
            "reader_address",
            "You might wonder why it broke.",
            "You might wonder",
            "Ask why it broke.",
        ),
        (
            "challenges_formula",
            "Despite these challenges, we reopened.",
            "Despite these challenges",
            "The ice delayed reopening.",
        ),
        (
            "enumeration_scaffold",
            "Firstly, the tank is red.",
            "Firstly",
            "The first tank is red.",
        ),
        (
            "opener_repetition",
            "Crews called. Crews filed. Crews left.",
            "Crews called. Crews filed. Crews left.",
            "Crews called. Crews filed. Ivo left.",
        ),
        (
            "bold_leadin",
            "**Storage:** Keep it upright.",
            "**Storage:**",
            "Storage: Keep it upright.",
        ),
        (
            "bold_emphasis",
            "Keep the **lid** shut.",
            "**lid**",
            "Keep the lid shut.",
        ),
        (
            "heading_style",
            "## Checking the Water Level",
            "Checking the Water Level",
            "## Checking the water level",
        ),
    ];
    let expected_ids: BTreeSet<_> = spec::HYBRID_IDS.into_iter().collect();
    assert_eq!(expected_ids, controls.iter().map(|row| row.0).collect());
    for profile in ["general", "academic"] {
        for (id, positive, fragment, near_miss) in controls {
            let start_byte = positive.find(fragment).unwrap();
            let start = positive[..start_byte].chars().count();
            let end = start + fragment.chars().count();
            let actual: Vec<_> = spec::findings(positive, &[], profile)
                .into_iter()
                .filter(|finding| finding["parameter_id"] == id)
                .collect();
            assert_eq!(actual.len(), 1, "{id} {profile}: {actual:?}");
            assert_eq!(actual[0]["start"], start, "{id} {profile}");
            assert_eq!(actual[0]["end"], end, "{id} {profile}");
            assert_eq!(actual[0]["text"], fragment, "{id} {profile}");
            assert!(!actual[0]["reason"].as_str().unwrap().is_empty());
            assert!(
                spec::findings(near_miss, &[], profile)
                    .iter()
                    .all(|finding| finding["parameter_id"] != id),
                "{id} {profile}: {near_miss}"
            );
        }
    }
}

#[test]
fn seeded_corpus_controls_fire_the_named_locator() {
    let mut missing = Vec::new();
    for family in corpus()
        .families
        .into_iter()
        .filter(|family| family.native_locator)
    {
        let seeded = family
            .cases
            .iter()
            .find(|case| case.role == "seeded")
            .unwrap();
        let findings = spec::findings(&seeded.text, &family.allowed_terms, "general");
        for expected in &seeded.locator_spans {
            let match_range = |finding: &serde_json::Value| {
                finding["parameter_id"] == family.target_parameter
                    && finding["start"] == expected.start
                    && finding["end"] == expected.end
                    && finding["text"] == expected.text
            };
            // The case at offset zero has its own phrase-exception regression.
            // Here we confirm the unrelated promotional occurrence fires.
            if !findings.iter().any(match_range) {
                missing.push((family.id.clone(), expected.text.clone(), findings.clone()));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn report_corpus_locator_diagnostics() {
    let mut targets = 0;
    let mut matched_targets = 0;
    let mut wrong_rule_flags = 0;
    let mut near_misses_with_candidate = 0;
    let mut near_misses = 0;
    let mut deferred_diagnostic_cases = 0;
    for family in corpus().families {
        if !family.native_locator {
            deferred_diagnostic_cases += family.cases.len();
            continue;
        }
        for case in family.cases {
            if case.role != "seeded" && case.role != "near_miss" {
                continue;
            }
            let findings = spec::findings(&case.text, &family.allowed_terms, "general");
            if case.role == "near_miss" {
                near_misses += 1;
                if findings
                    .iter()
                    .any(|finding| finding["parameter_id"] == family.target_parameter)
                {
                    near_misses_with_candidate += 1;
                }
                continue;
            }
            let wrong: Vec<_> = findings
                .iter()
                .filter(|finding| finding["parameter_id"] != family.target_parameter)
                .map(|finding| &finding["parameter_id"])
                .collect();
            wrong_rule_flags += wrong.len();
            if !wrong.is_empty() {
                println!("{} also triggered {wrong:?}", case.id);
            }
            for item in case
                .source_spans
                .iter()
                .filter(|item| item.label == "target")
            {
                targets += 1;
                let expected = &item.span;
                matched_targets += usize::from(findings.iter().any(|finding| {
                    finding["parameter_id"] == family.target_parameter
                        && finding["start"] == expected.start
                        && finding["end"] == expected.end
                        && finding["text"] == expected.text
                }));
            }
        }
    }
    println!(
        "{matched_targets}/{targets} exact target hits, {wrong_rule_flags} other-rule flags, \
        {near_misses_with_candidate}/{near_misses} contextual near misses with a target candidate, \
        {deferred_diagnostic_cases} variants for optional grammar diagnostics, \
        judge answers unavailable (offline)"
    );
    assert_eq!(matched_targets, targets);
}

#[test]
fn harper_character_offsets_replay_as_original_utf8_byte_ranges() {
    let corpus = corpus();
    let evidence: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/harper-reference-diagnostics.json")).unwrap();
    assert_eq!(
        evidence["reference_commit"],
        corpus.reference_pins["harper"]
    );
    let subset: BTreeSet<_> = evidence["reference_families"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    let cases: BTreeMap<_, _> = corpus
        .families
        .iter()
        .filter(|family| subset.contains(family.id.as_str()))
        .flat_map(|family| family.cases.iter())
        .map(|case| (case.id.as_str(), case.text.as_str()))
        .chain(
            evidence["additional_probes"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(id, text)| (id.as_str(), text.as_str().unwrap())),
        )
        .collect();
    let mut checked = BTreeSet::new();
    let mut offsets_differ = false;
    for row in evidence["rows"].as_array().unwrap() {
        let id = row["case_id"].as_str().unwrap();
        assert!(checked.insert(id));
        let text = cases[id];
        for finding in row["findings"].as_array().unwrap() {
            let position = |key| finding[key].as_u64().unwrap() as usize;
            let start = position("start");
            let end = position("end");
            let start_byte = position("start_byte");
            let end_byte = position("end_byte");
            let expected = finding["text"].as_str().unwrap();
            assert_eq!(substring(text, start, end), expected);
            assert_eq!(substring(text, 0, start).len(), start_byte);
            assert_eq!(substring(text, 0, end).len(), end_byte);
            assert_eq!(&text[start_byte..end_byte], expected);
            offsets_differ |= start > 0 && start != start_byte;
        }
    }
    assert_eq!(checked, cases.keys().copied().collect());
    assert!(offsets_differ);
}

#[test]
fn reference_markdown_events_map_back_to_the_original_source() {
    use pulldown_cmark::{Event, Options, Parser, Tag};

    let corpus = corpus();
    let family = corpus
        .families
        .iter()
        .find(|family| family.id == "ref-coordinates")
        .unwrap();
    let case = |role| family.cases.iter().find(|case| case.role == role).unwrap();
    let source = &case("clean").text;
    let events = |text| {
        Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_MATH).into_offset_iter()
    };
    let found: Vec<_> = events(source)
        .filter_map(|(event, range)| {
            let kind = match event {
                Event::Start(Tag::Link { .. }) => "link",
                Event::Start(Tag::Image { .. }) => "image",
                Event::InlineMath(_) => "math",
                _ => return None,
            };
            let start = source[..range.start].chars().count();
            let end = source[..range.end].chars().count();
            assert_eq!(substring(source, start, end), source[range.clone()]);
            Some((kind, &source[range]))
        })
        .collect();
    assert_eq!(
        found,
        [
            ("link", "[the ![bolt](bolt.png) guide\\]](guide.md)"),
            ("image", "![bolt](bolt.png)"),
            ("math", "$x+y$"),
        ]
    );
    let near_miss = &case("near_miss").text;
    let mut paragraphs = 0;
    let mut code_ranges = Vec::new();
    for (event, range) in events(near_miss) {
        match event {
            Event::Start(Tag::Paragraph) => paragraphs += 1,
            Event::Code(_) => code_ranges.push(&near_miss[range]),
            _ => {}
        }
    }
    assert_eq!(paragraphs, 3);
    assert_eq!(code_ranges, ["`sensor`"]);
}
