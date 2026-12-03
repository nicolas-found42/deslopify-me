use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    battery::{self, DEFAULT_JUDGE, NATIVE_SCORER_VERSION, canonical_digest, text_hash},
    preservation::word_count,
    providers::{PRODUCTION_JEV_ENDPOINT, production_questions},
    spec::NORMALIZER_VERSION,
};

use super::{Result, pool};

const FORMAT_VERSION: u32 = 1;
pub(super) const STAGE: &str = "corpus_floor_study";
pub(super) const PROFILE: &str = "general";

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    schema_version: u32,
    pub(super) judge_model: String,
    pub(super) rubric_hash: String,
    pub(super) corpora: BTreeMap<String, String>,
    pub(super) per_domain: i64,
    evaluator_endpoint: String,
    scorer_version: String,
    questions_hash: String,
    normalizer_version: String,
    profile: String,
    stage: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Header {
    pub(super) corpus_score_manifest: Manifest,
}

impl Manifest {
    pub(super) fn read(data: &Path, per_domain: i64) -> Result<Self> {
        let questions = production_questions(battery::installed(), STAGE);
        Ok(Self {
            schema_version: FORMAT_VERSION,
            judge_model: DEFAULT_JUDGE.into(),
            rubric_hash: battery::rubric_hash(battery::installed()),
            corpora: checksums(data)?,
            per_domain,
            evaluator_endpoint: PRODUCTION_JEV_ENDPOINT.into(),
            scorer_version: NATIVE_SCORER_VERSION.into(),
            questions_hash: canonical_digest(&Value::Object(questions)),
            normalizer_version: NORMALIZER_VERSION.into(),
            profile: PROFILE.into(),
            stage: STAGE.into(),
        })
    }

    pub(super) fn digest(&self) -> String {
        canonical_digest(&json!(self))
    }
}

fn checksums(data: &Path) -> Result<BTreeMap<String, String>> {
    let paths = pool::MAGE_SPLITS
        .into_iter()
        .map(pool::mage_path)
        .chain([pool::BEEMO_PATH.to_owned()]);
    let mut buffer = vec![0; 1 << 20];
    paths
        .map(|name| {
            let path = data.join(&name);
            let mut checksum = || -> std::io::Result<String> {
                let mut file = File::open(&path)?;
                let mut hash = Sha256::new();
                loop {
                    let count = file.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(format!("{:x}", hash.finalize()));
                    }
                    hash.update(&buffer[..count]);
                }
            };
            checksum()
                .map(|hash| (name, hash))
                .map_err(|error| format!("{}: {error}", path.display()))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Human,
    Ai,
    Edited,
}

#[derive(Clone, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sample {
    pub(super) kind: Kind,
    group: Option<String>,
    split: Option<String>,
    pub(super) pair: Option<String>,
    pub(super) text_hash: String,
    pub(super) source_hash: String,
    words: usize,
}

impl Sample {
    fn from_passage(passage: &Value) -> Self {
        let field = |name| passage[name].as_str().map(str::to_owned);
        let (text, source) = pool::passage_texts(passage);
        Self {
            kind: match passage["kind"].as_str() {
                Some("human") => Kind::Human,
                Some("ai") => Kind::Ai,
                Some("edited") => Kind::Edited,
                _ => unreachable!("corpus passage kind"),
            },
            group: field("group"),
            split: field("split"),
            pair: field("pair"),
            text_hash: text_hash(text),
            source_hash: text_hash(source),
            words: word_count(text),
        }
    }

    pub(super) fn second_half(&self) -> bool {
        // Preserve the study split on the low bit of the first 64 hash bits.
        matches!(
            self.text_hash.as_bytes()[15],
            b'1' | b'3' | b'5' | b'7' | b'9' | b'b' | b'd' | b'f'
        )
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Score {
    pub(super) study_hash: String,
    pub(super) sample: Sample,
    pub(super) scores: Value,
    pub(super) cost: f64,
}

pub(super) struct Entry {
    pub(super) sample: Sample,
    pub(super) passage: Value,
    pub(super) score: Option<Score>,
}

pub(super) fn load_entries(
    data: &Path,
    manifest: &Manifest,
    rows: impl Iterator<Item = Result<Score>>,
) -> Result<Vec<Entry>> {
    let mut indices = HashMap::new();
    let mut entries = Vec::new();
    for passage in pool::build(data, manifest.per_domain)? {
        let sample = Sample::from_passage(&passage);
        // Exact duplicates share the same request and study metadata.
        if let std::collections::hash_map::Entry::Vacant(index) = indices.entry(sample.clone()) {
            index.insert(entries.len());
            entries.push(Entry {
                sample,
                passage,
                score: None,
            });
        }
    }
    if checksums(data)? != manifest.corpora {
        return Err("Corpus files changed while loading the study".into());
    }

    let study_hash = manifest.digest();
    let questions = production_questions(battery::installed(), STAGE);
    for row in rows {
        let row = row?;
        if row.study_hash != study_hash {
            return Err("Corpus score belongs to a different study".into());
        }
        let index = indices
            .get(&row.sample)
            .ok_or("Corpus score does not match a selected passage and original source")?;
        let entry = &mut entries[*index];
        if entry.score.is_some() {
            return Err("Duplicate score for a selected corpus passage".into());
        }
        if !row.cost.is_finite() || row.cost < 0.0 {
            return Err("Corpus score has an invalid cost".into());
        }
        battery::evaluation::validate_scores(&row.scores, questions.keys().map(String::as_str))?;
        entry.score = Some(row);
    }
    Ok(entries)
}

pub(super) fn decode<T: DeserializeOwned>(line: &str) -> Result<T> {
    let value = battery::parse_unique_json(line)?;
    serde_json::from_value(value).map_err(|error| error.to_string())
}

pub(super) fn save(file: &mut File, record: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(record).map_err(|error| error.to_string())?;
    line.push(b'\n');
    file.write_all(&line).map_err(|error| error.to_string())
}
