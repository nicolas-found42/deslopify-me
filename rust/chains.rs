//! Sentence-level candidates, questions and checks used by the search engine.
use crate::{
    battery::{Param, evaluation::probability},
    engine::{EngineError, opcodes},
    preservation::{self, IndexedText},
};
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, sync::LazyLock};

pub const LOCAL: &str = "one sentence";
pub const SELECT: &str = "pick variant";
pub const RECOMBINE: &str = "recombine";
pub const DELETE: &str = "DELETE";
pub const KEEPS_CLAIMS_MIN: f64 = 0.70;
pub const SCREEN_DEFECT_MAX: f64 = 0.70;
pub const SCREEN_CLAIM_MIN: f64 = 0.30;
pub const RECOMBINE_GAIN: f64 = 0.30;
pub const MISSING_MIN: f64 = 0.50;
pub const MAX_LOST_CLAUSES: usize = 3;

static DATA: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("resources/chains.json")).unwrap());
fn pattern(name: &str) -> Regex {
    Regex::new(&format!("(?i){}", DATA[name].as_str().unwrap())).unwrap()
}
static LEAD: LazyLock<Regex> = LazyLock::new(|| pattern("LEAD_RX"));
static CONCESSION: LazyLock<Regex> = LazyLock::new(|| pattern("CONCESSION_RX"));
static PARTICIPLE: LazyLock<Regex> = LazyLock::new(|| pattern("PARTICIPLE_RX"));
static INTENSIFIER: LazyLock<Regex> = LazyLock::new(|| pattern("INTENSIFIER_RX"));
static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
    let mut phrases: Vec<_> = DATA["plain_words"].as_object().unwrap().keys().collect();
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.len()));
    let alternatives = phrases
        .into_iter()
        .map(|phrase| regex::escape(phrase))
        .collect::<Vec<_>>()
        .join("|");
    Regex::new(&format!(r"(?i)\b(?:{alternatives})\b")).unwrap()
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s\x1c-\x1f]{2,}").unwrap());

fn capitalize(s: &str) -> String {
    let mut chars = s.trim_start_matches(preservation::is_space).chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    })
}

fn plain_words(s: &str, allow: &BTreeSet<String>) -> String {
    PLAIN
        .replace_all(s, |m: &regex::Captures<'_>| {
            let matched = &m[0];
            let lower = matched.to_lowercase();
            if allow.contains(&lower) {
                return matched.to_owned();
            }
            let replacement = DATA["plain_words"][&lower].as_str().unwrap_or(matched);
            if matched.chars().next().is_some_and(char::is_uppercase) {
                capitalize(replacement)
            } else {
                replacement.into()
            }
        })
        .into_owned()
}

pub fn variants(sentence: &str, allow: &BTreeSet<String>) -> IndexMap<String, String> {
    let s = preservation::trim(sentence);
    let opening = capitalize(&LEAD.replace(s, ""));
    let combined = capitalize(&CONCESSION.replace(&opening, ""));
    let combined = PARTICIPLE.replace(&combined, "");
    let combined = capitalize(&plain_words(&INTENSIFIER.replace_all(&combined, ""), allow));
    let options = [
        ("without_opening_transition", opening),
        (
            "without_concession_clause",
            capitalize(&CONCESSION.replace(s, "")),
        ),
        (
            "without_trailing_commentary",
            PARTICIPLE.replace(s, "").into_owned(),
        ),
        (
            "without_intensifiers",
            INTENSIFIER.replace_all(s, "").into_owned(),
        ),
        ("plain_words", plain_words(s, allow)),
        ("deleted", String::new()),
        ("all_padding_removed", combined),
    ];
    let mut seen = BTreeSet::from([s.to_owned()]);
    options
        .into_iter()
        .filter_map(|(name, text)| {
            let value = preservation::trim(&SPACES.replace_all(&text, " ")).to_owned();
            if !seen.insert(value.clone())
                || (!value.is_empty() && preservation::word_count(&value) < 2)
            {
                None
            } else {
                Some((name.into(), value))
            }
        })
        .collect()
}

pub fn splice(text: &str, start: usize, end: usize, replacement: &str) -> String {
    let indexed = IndexedText::new(text);
    let head = indexed.slice(0..start.min(indexed.len()));
    let tail = indexed.slice(end.min(indexed.len())..indexed.len());
    let edit = preservation::trim(replacement);
    if !edit.is_empty() {
        format!("{head}{edit}{tail}")
    } else if tail.starts_with(' ') {
        format!("{head}{}", tail.trim_start_matches(' '))
    } else {
        format!("{}{tail}", head.trim_end_matches(' '))
    }
}

pub fn clauses(passage: &str) -> Vec<String> {
    static BREAKS: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        preservation::compile(
            r"(?<=[,;:])\s+|\s+(?=(?:and|but|because|so|while|which|who|whereas|although)\b)",
        )
    });
    let mut parts: Vec<String> = vec![];
    for part in BREAKS
        .split(passage)
        .map(|p| p.unwrap().trim_matches([' ', ',', ';']))
        .filter(|s| !s.is_empty())
    {
        if let Some(last) = parts.last_mut()
            && preservation::word_count(part) < 3
        {
            last.push(' ');
            last.push_str(part);
        } else {
            parts.push(part.into());
        }
    }
    parts
}

pub fn slug(text: &str, taken: &mut BTreeSet<String>) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z0-9]+").unwrap());
    let lowered = text.to_lowercase();
    let mut base = WORD
        .find_iter(&lowered)
        .take(6)
        .map(|m| m.as_str())
        .collect::<Vec<_>>()
        .join("_");
    if base.is_empty() {
        base.push_str("clause");
    }
    let mut name = base.clone();
    let mut n = 2;
    while !taken.insert(name.clone()) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

pub struct Alternative {
    pub index: usize,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

pub fn alternatives(best: &str, others: &[String], _profile: &str) -> Vec<Alternative> {
    let spans = preservation::sentence_spans(best, true);
    let best = IndexedText::new(best);
    let mine: Vec<_> = spans
        .iter()
        .map(|s| preservation::edit_key(best.slice(s.start..s.end)))
        .collect();
    let mut found = IndexMap::new();
    for other in others {
        let offsets = IndexedText::new(other);
        let spans_other = preservation::sentence_spans(other, true);
        let theirs: Vec<_> = spans_other
            .iter()
            .map(|s| offsets.slice(s.start..s.end))
            .collect();
        let keys: Vec<_> = theirs.iter().map(|s| preservation::edit_key(s)).collect();
        for (op, a0, a1, b0, b1) in opcodes(&mine, &keys) {
            if op == "replace" && a1 - a0 == b1 - b0 {
                for (i, j) in (a0..a1).zip(b0..b1) {
                    found
                        .entry((i, theirs[j].to_owned()))
                        .or_insert_with(|| Alternative {
                            index: i,
                            start: spans[i].start,
                            end: spans[i].end,
                            text: theirs[j].into(),
                        });
                }
            }
        }
    }
    found.into_values().collect()
}

pub fn defect_of(p: &Param) -> String {
    let description = if p.id == "faithful" || p.id == "plain" {
        &p.q
    } else {
        p.criteria["true"].as_str().unwrap_or("")
    };
    format!("{}: {description}", p.label)
}

type Questions = (Value, Map<String, Value>);
pub fn select_questions(sentence: &str, options: &IndexMap<String, String>) -> Questions {
    let data = &DATA["select"];
    let state = json!({"sentence":sentence,"variants":options,"policy":data["policy"]});
    let template = &data["questions"]["keeps___variant"];
    let mut questions = Map::new();
    for name in options.keys() {
        let mut q = template.clone();
        q["instructions"] = json!(format!(
            "Does `variants.{name}` keep every claim of `sentence`?"
        ));
        questions.insert(format!("keeps__{name}"), q);
    }
    let mut plainest = data["questions"]["plainest"].clone();
    plainest["criteria"] = Value::Object(
        options
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    json!(if v.is_empty() {
                        "(the sentence removed)"
                    } else {
                        v
                    }),
                )
            })
            .collect(),
    );
    questions.insert("plainest".into(), plainest);
    (state, questions)
}

pub fn screen_questions(before: &str, after: &str, defect: &str) -> Questions {
    let data = &DATA["screen"];
    let state = json!({"before":before,"after":after,"defect":defect,"policy":data["policy"]});
    let mut questions = data["questions"].as_object().unwrap().clone();
    if preservation::is_blank(after) {
        questions.remove("claims_kept");
    }
    (state, questions)
}

pub fn sentence_defect_questions(
    sentences: &IndexMap<String, String>,
    defects: &IndexMap<String, String>,
) -> Questions {
    let data = &DATA["sentence"];
    let state = json!({"sentences":sentences,"defects":defects,"policy":data["policy"]});
    let mut questions = Map::new();
    for name in sentences.keys() {
        for pid in defects.keys() {
            let mut q = data["questions"]["_name___pid"].clone();
            q["instructions"] = json!(format!(
                "Does `sentences.{name}` show the defect described in `defects.{pid}`?"
            ));
            questions.insert(format!("{name}__{pid}"), q);
        }
    }
    (state, questions)
}

pub fn lost_clause_questions(
    passage: &str,
    rewrite: &str,
    remaining: &IndexMap<String, String>,
) -> Questions {
    let data = &DATA["lost"];
    let state = json!({"passage":passage,"rewrite":rewrite,"remaining_clauses":remaining,"policy":data["policy"]});
    let mut questions = data["questions"].as_object().unwrap().clone();
    questions["which_missing"]["criteria"] = json!(remaining);
    (state, questions)
}

pub fn noul(answers: &Map<String, Value>, key: &str) -> Result<f64, EngineError> {
    let answer = answers.get(key).unwrap_or(&Value::Null);
    if answer["type"] != "noul" {
        return Err(EngineError::evaluation(format!(
            "{key}: expected a noul answer"
        )));
    }
    probability(&answer["noul"], key).map_err(EngineError::evaluation)
}

pub fn choice(
    answers: &Map<String, Value>,
    key: &str,
    options: &[String],
) -> Result<IndexMap<String, f64>, EngineError> {
    let answer = answers.get(key).unwrap_or(&Value::Null);
    let Some(probs) = answer["probabilities"]
        .as_object()
        .filter(|_| answer["type"] == "choice")
    else {
        return Err(EngineError::evaluation(format!(
            "{key}: expected a choice answer"
        )));
    };
    let result: IndexMap<_, _> = probs
        .iter()
        .map(|(name, value)| {
            Ok((
                name.clone(),
                probability(value, &format!("{key}.{name}")).map_err(EngineError::evaluation)?,
            ))
        })
        .collect::<Result<_, EngineError>>()?;
    if result.len() != options.len() || options.iter().any(|key| !result.contains_key(key)) {
        return Err(EngineError::evaluation(format!(
            "{key}: choice options do not match the question"
        )));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_replace_whole_phrases_and_respect_allowed_terms() {
        let options = variants(
            "Moreover, Delve into cutting-edge robust prototypes, very robustly.",
            &BTreeSet::from(["robust".to_owned()]),
        );
        assert_eq!(
            options["plain_words"],
            "Moreover, Look at new robust prototypes, very robustly."
        );
        assert_eq!(
            options["all_padding_removed"],
            "Look at new robust prototypes, robustly."
        );
    }
}
