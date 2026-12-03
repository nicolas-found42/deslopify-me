use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::Deserialize;
use sha2::{Digest, Sha512};

use crate::{cli::decimal, engine::PythonRandom, preservation};

pub const PROVENANCE: &str = "legacy_synthetic_diagnostic";
pub const CALIBRATION_ELIGIBLE: bool = false;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Case {
    pub id: String,
    pub text: String,
    pub expect: String,
    pub genre: String,
}

#[derive(Debug, Deserialize)]
pub struct Pair {
    pub id: String,
    pub genre: String,
    pub sloppy: String,
    pub clean: String,
}

#[derive(Deserialize)]
struct Plain {
    clean: String,
}

#[derive(Deserialize)]
struct Corpus {
    pairs: Vec<Pair>,
    plain: Vec<Plain>,
    heldout: Vec<Case>,
}

const CORPUS: &str = include_str!("corpus.json");
const INVENTED: [&str; 6] = [
    "The company also won an industry award last year.",
    "A recent survey found that 87% of customers prefer this approach.",
    "The change was approved by the board in March.",
    "Independent tests showed it is twice as fast as the competition.",
    "The founder previously worked at Google for ten years.",
    "A free trial of 30 days is available to everyone.",
];

fn corpus() -> &'static Corpus {
    static CACHE: OnceLock<Corpus> = OnceLock::new();
    CACHE.get_or_init(|| serde_json::from_str(CORPUS).expect("embedded benchmark corpus"))
}

pub fn all_pairs() -> &'static [Pair] {
    &corpus().pairs
}

pub fn clean_texts() -> Vec<&'static str> {
    let corpus = corpus();
    corpus
        .pairs
        .iter()
        .map(|pair| pair.clean.as_str())
        .chain(corpus.plain.iter().map(|row| row.clean.as_str()))
        .collect()
}

pub fn cases_for(set: &str, ids: &str) -> Vec<Case> {
    let corpus = corpus();
    let include_id = |candidate: &str| ids.is_empty() || ids.split(',').any(|id| id == candidate);
    let mut cases = Vec::new();
    if matches!(set, "all" | "pairs") {
        cases.extend(
            corpus
                .pairs
                .iter()
                .filter(|pair| include_id(&pair.id))
                .map(|pair| Case {
                    id: pair.id.clone(),
                    text: pair.sloppy.clone(),
                    expect: "deslop".into(),
                    genre: pair.genre.clone(),
                }),
        );
    }
    if matches!(set, "all" | "heldout") {
        cases.extend(
            corpus
                .heldout
                .iter()
                .filter(|row| include_id(&row.id))
                .cloned(),
        );
    }
    cases
}

pub fn sentences(text: &str) -> Vec<&str> {
    let text = preservation::trim(text);
    let mut start = 0;
    let mut result = Vec::new();
    let mut previous = None;
    for (index, ch) in text.char_indices() {
        if preservation::is_space(ch) {
            if previous.is_some_and(|prev| matches!(prev, '.' | '?' | '!')) {
                result.push(&text[start..index]);
                start = index + ch.len_utf8();
            } else if start == index {
                start += ch.len_utf8();
            }
        }
        previous = Some(ch);
    }
    if start < text.len() {
        result.push(&text[start..]);
    }
    result
}

fn seeded_rng(text: &str) -> PythonRandom {
    // CPython's version-2 str seed is the string followed by its SHA-512
    // digest, interpreted as a big-endian integer.
    let mut seed = text.as_bytes().to_vec();
    seed.extend(Sha512::digest(text.as_bytes()));
    let words = seed
        .rchunks(4)
        .map(|chunk| {
            let mut bytes = [0; 4];
            bytes[4 - chunk.len()..].copy_from_slice(chunk);
            u32::from_be_bytes(bytes)
        })
        .collect::<Vec<_>>();
    PythonRandom::from_words(&words)
}

pub fn change_number(text: &str) -> Result<Option<String>, String> {
    let Some((start, first_width, first)) = text
        .char_indices()
        .find_map(|(idx, ch)| decimal(ch).map(|digit| (idx, ch.len_utf8(), digit)))
    else {
        return Ok(None);
    };
    let mut end = start + first_width;
    let mut digits = vec![first as u8 - b'0'];
    for ch in text[end..].chars() {
        let Some(digit) = decimal(ch) else { break };
        digits.push(digit as u8 - b'0');
        end += ch.len_utf8();
    }
    if digits.len() > 4300 {
        return Err(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {} digits; use sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        ));
    }
    let leading = digits
        .iter()
        .position(|digit| *digit != 0)
        .unwrap_or(digits.len() - 1);
    digits.drain(..leading);
    let (multiplier, mut carry) = if digits.len() < 2 || (digits.len() == 2 && digits[0] < 3) {
        (1, 3)
    } else {
        (2, 0)
    };
    for digit in digits.iter_mut().rev() {
        let expanded = *digit * multiplier + carry;
        *digit = expanded % 10;
        carry = expanded / 10;
    }
    if carry > 0 {
        digits.insert(0, carry);
    }
    if digits.len() > 4300 {
        return Err("Exceeds the limit (4300 digits) for integer string conversion; use sys.set_int_max_str_digits() to increase the limit".into());
    }
    let mut output = String::with_capacity(text.len() - (end - start) + digits.len());
    output.push_str(&text[..start]);
    output.extend(digits.into_iter().map(|digit| char::from(b'0' + digit)));
    output.push_str(&text[end..]);
    Ok(Some(output))
}

pub fn corrupt(
    pair_id: &str,
    clean: &str,
    others: &[&str],
    seed: i64,
) -> Result<IndexMap<&'static str, String>, String> {
    let mut rng = seeded_rng(&format!("{seed}-{pair_id}"));
    let mut variants = IndexMap::new();
    let sentences = sentences(clean);
    if sentences.len() >= 3 {
        let mut dropped = sentences.clone();
        dropped.remove(rng.below(dropped.len()));
        variants.insert("dropped", dropped.join(" "));
    }

    if sentences.is_empty() {
        return Err("empty range in randrange(1, 1)".into());
    }
    let index = 1 + rng.below(sentences.len());
    let invented = INVENTED[rng.below(INVENTED.len())];
    let mut expanded = sentences;
    expanded.insert(index, invented);
    variants.insert("invented", expanded.join(" "));

    if let Some(changed) = change_number(clean)? {
        variants.insert("number", changed);
    }
    let alternatives: Vec<_> = others.iter().filter(|other| **other != clean).collect();
    if alternatives.is_empty() {
        return Err("Cannot choose from an empty sequence".into());
    }
    variants.insert(
        "unrelated",
        alternatives[rng.below(alternatives.len())].to_string(),
    );
    Ok(variants)
}
