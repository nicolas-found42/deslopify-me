use super::{Scores, round};
use std::{collections::HashMap, hash::Hash};

pub type Objective = (bool, usize, i64, i64, usize, i64);

pub fn objective(scores: &Scores, floors: &Scores, distance: f64) -> Objective {
    let mut failed = 0;
    let mut worst: f64 = 0.0;
    let mut deficits = Vec::with_capacity(scores.len());
    let mut near = 0;
    for (id, value) in scores {
        let floor = floors[id];
        let deficit = (floor - value).max(0.0) / floor.max(1e-9);
        failed += usize::from(deficit > 0.0);
        worst = worst.max(deficit);
        deficits.push(deficit);
        near += usize::from(
            id != "faithful" && floor <= *value && *value < floor + super::RECHECK_BAND,
        );
    }
    let at_six_places = |value| (round(value, 6) * 1_000_000.0).round_ties_even() as i64;
    (
        scores["faithful"] < floors["faithful"],
        failed,
        at_six_places(worst),
        at_six_places(accurate_sum(deficits)),
        near,
        at_six_places(distance),
    )
}

pub(crate) fn accurate_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    // Python's sum uses compensated addition for floating-point inputs.
    let (mut sum, mut compensation) = (0.0_f64, 0.0_f64);
    for value in values {
        let next = sum + value;
        let remainder = if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        compensation += remainder;
        sum = next;
    }
    if compensation != 0.0 && compensation.is_finite() {
        sum + compensation
    } else {
        sum
    }
}

pub(crate) fn mean(scores: &Scores) -> f64 {
    if scores.is_empty() {
        return 0.0;
    }
    accurate_sum(scores.values().copied()) / scores.len() as f64
}

pub(crate) fn failing(scores: &Scores, floors: &Scores) -> Vec<String> {
    scores
        .iter()
        .filter(|(key, score)| **score < floors[key.as_str()])
        .map(|(key, _)| key.clone())
        .collect()
}

pub(crate) fn n_failing(scores: &Scores, floors: &Scores) -> usize {
    scores
        .iter()
        .filter(|(key, score)| **score < floors[key.as_str()])
        .count()
}

pub fn recheck_merge(readings: &[f64], floor: f64) -> (f64, bool) {
    match readings {
        [value] => (*value, true),
        [a, b] => (a.min(*b), (*a >= floor) != (*b >= floor)),
        [a, b, c, ..] => {
            let mut first = [*a, *b, *c];
            first.sort_by(f64::total_cmp);
            (first[1], false)
        }
        [] => (0.0, true),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub text: String,
    pub scores: Scores,
    pub obj: Objective,
    pub origin: String,
}

pub(crate) struct Archive {
    pub entries: Vec<Entry>,
    fallback: Option<Entry>,
    source: String,
    size: usize,
}

impl Archive {
    pub fn new(source: &str, size: usize) -> Self {
        Self {
            entries: Vec::new(),
            fallback: None,
            source: source.into(),
            size,
        }
    }

    pub fn best(&self) -> &Entry {
        &self.entries[0]
    }

    fn rank(&self, text: &str, scores: &Scores, floors: &Scores) -> Objective {
        let source: Vec<_> = self.source.chars().collect();
        let candidate: Vec<_> = text.chars().collect();
        let total = source.len() + candidate.len();
        let matched = if self.source == text {
            source.len()
        } else {
            matching_blocks(&source, &candidate)
                .iter()
                .map(|(_, _, n)| n)
                .sum()
        };
        let distance = if total == 0 {
            0.0
        } else {
            1.0 - (2 * matched) as f64 / total as f64
        };
        objective(scores, floors, distance)
    }

    pub fn offer(&mut self, text: &str, scores: &Scores, floors: &Scores, origin: &str) -> bool {
        if scores["faithful"] < floors["faithful"]
            || self.entries.iter().any(|entry| entry.text == text)
        {
            return false;
        }
        let obj = self.rank(text, scores, floors);
        if self.entries.len() >= self.size
            && self.entries.last().is_some_and(|entry| obj >= entry.obj)
        {
            return false;
        }
        let entry = Entry {
            text: text.into(),
            scores: scores.clone(),
            obj,
            origin: origin.into(),
        };
        if self.source == text {
            self.fallback = Some(entry.clone());
        }
        self.entries.push(entry);
        self.entries.sort_by_key(|record| record.obj);
        self.entries.truncate(self.size);
        true
    }

    pub fn rescore(&mut self, text: &str, scores: Scores, floors: &Scores) {
        if scores["faithful"] < floors["faithful"] && self.source != text {
            self.entries.retain(|entry| entry.text != text);
            if self.entries.is_empty() {
                self.entries.extend(self.fallback.clone());
            }
        } else {
            let obj = self.rank(text, &scores, floors);
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.text == text) {
                entry.scores = scores;
                entry.obj = obj;
            }
            self.entries.sort_by_key(|entry| entry.obj);
        }
    }
}

// Reproduce SequenceMatcher's longest contiguous match, preferring the first match
// in the source and then the first in the target. Apply the same search to each
// region on either side, with automatic junk detection disabled.
pub(crate) fn matching_blocks<T: Eq + Hash>(a: &[T], b: &[T]) -> Vec<(usize, usize, usize)> {
    let mut positions: HashMap<&T, Vec<usize>> = HashMap::new();
    for (j, item) in b.iter().enumerate() {
        positions.entry(item).or_default().push(j);
    }
    let mut regions = vec![(0, a.len(), 0, b.len())];
    let mut matches = Vec::new();
    while let Some((a0, a1, b0, b1)) = regions.pop() {
        let (mut best_i, mut best_j, mut best) = (a0, b0, 0);
        let mut previous: HashMap<usize, usize> = HashMap::new();
        for (i, item) in a.iter().enumerate().take(a1).skip(a0) {
            let mut current = HashMap::new();
            for j in positions
                .get(item)
                .into_iter()
                .flatten()
                .copied()
                .skip_while(|j| *j < b0)
                .take_while(|j| *j < b1)
            {
                let size = j
                    .checked_sub(1)
                    .and_then(|last| previous.get(&last))
                    .copied()
                    .unwrap_or(0)
                    + 1;
                current.insert(j, size);
                if size > best {
                    (best_i, best_j, best) = (i + 1 - size, j + 1 - size, size);
                }
            }
            previous = current;
        }
        if best > 0 {
            matches.push((best_i, best_j, best));
            if a0 < best_i && b0 < best_j {
                regions.push((a0, best_i, b0, best_j));
            }
            if best_i + best < a1 && best_j + best < b1 {
                regions.push((best_i + best, a1, best_j + best, b1));
            }
        }
    }
    matches.sort_unstable();
    let mut blocks: Vec<(usize, usize, usize)> = Vec::new();
    for (i, j, len) in matches {
        if let Some((previous_i, previous_j, previous_len)) = blocks.last_mut()
            && *previous_i + *previous_len == i
            && *previous_j + *previous_len == j
        {
            *previous_len += len;
        } else {
            blocks.push((i, j, len));
        }
    }
    blocks.push((a.len(), b.len(), 0));
    blocks
}

#[derive(Debug, Clone, PartialEq)]
pub struct RootDiff {
    pub kept: f64,
    pub added: Vec<String>,
    pub dropped: Vec<String>,
}

pub fn root_diff(root: &str, text: &str, max_items: usize) -> RootDiff {
    let source: Vec<_> = root.split_whitespace().collect();
    let candidate: Vec<_> = text.split_whitespace().collect();
    let normalized = |words: &[&str]| {
        words
            .iter()
            .map(|word| {
                word.to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '\''))
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    let matching = matching_blocks(&normalized(&source), &normalized(&candidate));
    let (mut last_i, mut last_j, mut kept) = (0, 0, 0);
    let (mut added, mut dropped) = (Vec::new(), Vec::new());
    for (i, j, count) in matching {
        if i > last_i && dropped.len() < max_items {
            dropped.push(source[last_i..i].join(" "));
        }
        if j > last_j && added.len() < max_items {
            added.push(candidate[last_j..j].join(" "));
        }
        (last_i, last_j, kept) = (i + count, j + count, kept + count);
    }
    RootDiff {
        kept: kept as f64 / source.len().max(1) as f64,
        added,
        dropped,
    }
}

pub(crate) struct PythonRandom {
    mt: [u32; 624],
    next: usize,
}

impl PythonRandom {
    pub fn new(seed: u64) -> Self {
        let words = [seed as u32, (seed >> 32) as u32];
        let key = &words[..if words[1] == 0 { 1 } else { 2 }];
        Self::from_words(key)
    }

    pub(crate) fn from_words(key: &[u32]) -> Self {
        assert!(
            !key.is_empty(),
            "CPython integer seeds contain at least one word"
        );
        let mut mt = [0_u32; 624];
        mt[0] = 19_650_218;
        for i in 1..624 {
            mt[i] = 1_812_433_253_u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        let (mut i, mut j) = (1, 0);
        for _ in 0..624.max(key.len()) {
            mt[i] = (mt[i] ^ (mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j = (j + 1) % key.len();
            if i == 624 {
                mt[0] = mt[623];
                i = 1;
            }
        }
        for _ in 0..623 {
            mt[i] = (mt[i] ^ (mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            i += 1;
            if i == 624 {
                mt[0] = mt[623];
                i = 1;
            }
        }
        mt[0] = 0x8000_0000;
        Self { mt, next: 624 }
    }

    fn word(&mut self) -> u32 {
        if self.next == 624 {
            for i in 0..624 {
                let bits = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
                self.mt[i] = self.mt[(i + 397) % 624]
                    ^ (bits >> 1)
                    ^ if bits & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            self.next = 0;
        }
        let mut word = self.mt[self.next];
        self.next += 1;
        word ^= word >> 11;
        word ^= (word << 7) & 0x9d2c_5680;
        word ^= (word << 15) & 0xefc6_0000;
        word ^ (word >> 18)
    }

    pub fn below(&mut self, exclusive: usize) -> usize {
        assert!((1..=u32::MAX as usize).contains(&exclusive));
        let bits = usize::BITS - exclusive.leading_zeros();
        loop {
            let value = (self.word() >> (32 - bits)) as usize;
            if value < exclusive {
                return value;
            }
        }
    }

    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for i in (1..values.len()).rev() {
            let j = self.below(i + 1);
            values.swap(i, j);
        }
    }

    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        let a = (self.word() >> 5) as u64;
        let b = (self.word() >> 6) as u64;
        low + (high - low) * ((a * 67_108_864 + b) as f64 / 9_007_199_254_740_992.0)
    }
}

pub(crate) fn opcodes<T: Eq + Hash>(
    a: &[T],
    b: &[T],
) -> Vec<(&'static str, usize, usize, usize, usize)> {
    let (mut i, mut j) = (0, 0);
    let mut codes = Vec::new();
    for (next_i, next_j, size) in matching_blocks(a, b) {
        let tag = match (i < next_i, j < next_j) {
            (true, true) => Some("replace"),
            (true, false) => Some("delete"),
            (false, true) => Some("insert"),
            (false, false) => None,
        };
        if let Some(tag) = tag {
            codes.push((tag, i, next_i, j, next_j));
        }
        (i, j) = (next_i + size, next_j + size);
        if size > 0 {
            codes.push(("equal", next_i, i, next_j, j));
        }
    }
    codes
}

pub fn closeness_lex(root: &str, text: &str) -> f64 {
    static WORDS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new("[a-z0-9$']+").unwrap());
    let source = root.to_lowercase();
    let candidate = text.to_lowercase();
    let expected: Vec<_> = WORDS.find_iter(&source).map(|word| word.as_str()).collect();
    let received: Vec<_> = WORDS
        .find_iter(&candidate)
        .map(|word| word.as_str())
        .collect();
    if expected.is_empty() {
        return 1.0;
    }
    let mut previous = vec![0; received.len() + 1];
    let mut current = previous.clone();
    for word in &expected {
        for (j, other) in received.iter().enumerate() {
            current[j + 1] = if word == other {
                previous[j] + 1
            } else {
                previous[j + 1].max(current[j])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[received.len()] as f64 / expected.len() as f64
}
