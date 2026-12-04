use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry as MapEntry},
    fs::File,
    io::{self, BufReader, Write},
    path::Path,
};

use crate::{engine::Mt19937, preservation::trim};
use parquet::{
    file::reader::{FileReader, SerializedFileReader},
    record::Field,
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

use super::Result;

mod selection;
pub(super) use selection::record_selection;

const MAGE_SPLITS: [&str; 3] = ["train", "valid", "test"];
const BEEMO_PATH: &str = "beemo/train-00000-of-00001.parquet";

fn mage_path(split: &str) -> String {
    format!("mage/{split}.csv")
}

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
    let paths = MAGE_SPLITS
        .into_iter()
        .map(mage_path)
        .chain([BEEMO_PATH.to_owned()]);
    paths
        .map(|name| {
            let path = data.join(&name);
            File::open(&path)
                .and_then(|file| {
                    let mut hash = Sha256::new();
                    io::copy(&mut BufReader::with_capacity(1 << 20, file), &mut hash)?;
                    Ok((name, format!("{:x}", hash.finalize())))
                })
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
    pub(super) group: Option<String>,
    split: Option<String>,
    pub(super) pair: Option<String>,
    pub(super) text_hash: String,
    pub(super) source_hash: String,
    words: usize,
}

impl Sample {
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
    pub(super) text: String,
    pub(super) source: Option<String>,
    pub(super) score: Option<Score>,
}

#[derive(Clone, Copy)]
enum Origin<'a> {
    Mage {
        domain: &'a str,
        split: &'a str,
    },
    Beemo {
        category: Option<&'a str>,
        pair: &'a str,
    },
}

impl Origin<'_> {
    fn passage(self, text: String, original: Option<&str>) -> Entry {
        let (kind, group, split, pair) = match self {
            Self::Mage { domain, split } => (Kind::Human, Some(domain), Some(split), None),
            Self::Beemo { category, pair } => (
                if original.is_some() {
                    Kind::Edited
                } else {
                    Kind::Ai
                },
                category,
                None,
                Some(pair),
            ),
        };
        let digest = text_hash(&text);
        Entry {
            sample: Sample {
                kind,
                group: group.map(str::to_owned),
                split: split.map(str::to_owned),
                pair: pair.map(str::to_owned),
                words: word_count(&text),
                source_hash: original.map_or_else(|| digest.clone(), text_hash),
                text_hash: digest,
            },
            text,
            source: original.map(str::to_owned),
            score: None,
        }
    }
}

pub(super) fn load_entries(
    data: &Path,
    manifest: &Manifest,
    rows: impl Iterator<Item = Result<Score>>,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let indices = read_passages(data, manifest.per_domain, |record| {
        if let Passage::Selected(_, entry) = record {
            entries.push(entry);
        }
        Ok(())
    })?;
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

type MageRecord = (&'static str, usize);

enum Passage<'a> {
    Selected(String, Entry),
    Duplicate(String, Sample),
    Excluded(String, &'a str, &'static str),
}

fn read_passages(
    data: &Path,
    per_domain: i64,
    mut record: impl FnMut(Passage<'_>) -> Result<()>,
) -> Result<HashMap<Sample, usize>> {
    let mut indices = HashMap::new();
    let mut record = |passage: Passage<'_>| {
        if let Passage::Selected(id, entry) = passage {
            let index = indices.len();
            match indices.entry(entry.sample.clone()) {
                MapEntry::Vacant(slot) => {
                    slot.insert(index);
                    record(Passage::Selected(id, entry))
                }
                MapEntry::Occupied(_) => record(Passage::Duplicate(id, entry.sample)),
            }
        } else {
            record(passage)
        }
    };
    let mut by_domain: BTreeMap<String, BTreeMap<String, MageRecord>> = BTreeMap::new();
    for split in MAGE_SPLITS {
        let path = data.join(mage_path(split));
        let mut csv = csv::ReaderBuilder::new()
            .flexible(true)
            .from_path(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let headers = csv.headers().map_err(|e| e.to_string())?;
        let column = |key| {
            headers
                .iter()
                .position(|name| name == key)
                .ok_or_else(|| format!("missing MAGE column {key}"))
        };
        let (label, text, src) = (column("label")?, column("text")?, column("src")?);
        for (index, row) in csv.records().enumerate() {
            let row = row.map_err(|e| e.to_string())?;
            let body = row.get(text).unwrap_or_default();
            if row.get(label) != Some("1") {
                record(Passage::Excluded(
                    format!("mage/{split}/{index}"),
                    body,
                    "non_human_label",
                ))?;
            } else if !(150..=250).contains(&word_count(body)) {
                record(Passage::Excluded(
                    format!("mage/{split}/{index}"),
                    body,
                    "word_count",
                ))?;
            } else {
                let domain = row.get(src).unwrap_or_default().split('_').next().unwrap();
                if let Some((prior_split, prior_index)) = by_domain
                    .entry(domain.to_owned())
                    .or_default()
                    .insert(body.to_owned(), (split, index))
                {
                    record(Passage::Excluded(
                        format!("mage/{prior_split}/{prior_index}"),
                        body,
                        "duplicate",
                    ))?;
                }
            }
        }
    }
    let mut rng = Mt19937::new(20_261_201);
    for (domain, texts) in by_domain {
        let mut rows: Vec<_> = texts.into_iter().collect();
        rng.shuffle(&mut rows);
        let take = if per_domain < 0 {
            rows.len()
                .saturating_sub(per_domain.unsigned_abs() as usize)
        } else {
            per_domain as usize
        };
        for (rank, (text, (split, index))) in rows.into_iter().enumerate() {
            let id = format!("mage/{split}/{index}");
            if rank < take {
                record(Passage::Selected(
                    id,
                    Origin::Mage {
                        domain: &domain,
                        split,
                    }
                    .passage(text, None),
                ))?;
            } else {
                record(Passage::Excluded(id, &text, "domain_cap"))?;
            }
        }
    }

    let path = data.join(BEEMO_PATH);
    let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let reader = SerializedFileReader::new(file).map_err(|error| error.to_string())?;
    for (index, row) in reader
        .get_row_iter(None)
        .map_err(|error| error.to_string())?
        .enumerate()
    {
        let row = row.map_err(|error| error.to_string())?;
        let (mut output, mut edit) = ("", "");
        let (mut id, mut category) = (String::new(), None);
        for (column, value) in row.get_column_iter() {
            match (column.as_str(), value) {
                ("model_output", Field::Str(text)) => output = text,
                ("human_edits", Field::Str(text)) => edit = text,
                ("id", Field::Str(text)) => id = text.clone(),
                ("id", Field::Null) => id = "None".into(),
                ("id", other) => id = other.to_string(),
                ("category", Field::Str(text)) => category = Some(text.clone()),
                ("category", Field::Null) => {}
                ("category", other) => return Err(format!("unexpected Beemo category: {other}")),
                _ => {}
            }
        }
        let output_id = format!("beemo/{index}/output");
        let edit_id = format!("beemo/{index}/edit");
        let reason = if !(120..=260).contains(&word_count(output)) {
            Some("original_word_count")
        } else if !(80..=300).contains(&word_count(edit)) {
            Some("edited_word_count")
        } else if trim(output) == trim(edit) {
            Some("unchanged_pair")
        } else {
            None
        };
        if let Some(reason) = reason {
            record(Passage::Excluded(output_id, output, reason))?;
            record(Passage::Excluded(edit_id, edit, reason))?;
        } else {
            let row = Origin::Beemo {
                category: category.as_deref(),
                pair: &id,
            };
            record(Passage::Selected(
                output_id,
                row.passage(output.into(), None),
            ))?;
            record(Passage::Selected(
                edit_id,
                row.passage(edit.into(), Some(output)),
            ))?;
        }
    }
    Ok(indices)
}

#[cfg(test)]
mod tests {
    use super::Mt19937;

    #[test]
    fn shuffle_is_stable_across_domains() {
        let mut rng = Mt19937::new(20_261_201);
        let mut first = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        let mut second = [0, 1, 2, 3, 4, 5, 6];
        rng.shuffle(&mut first);
        rng.shuffle(&mut second);
        assert_eq!(first, [4, 7, 8, 0, 5, 6, 1, 9, 3, 2]);
        assert_eq!(second, [6, 5, 4, 3, 0, 2, 1]);
    }
}
