use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    NORMALIZER_VERSION, PROFILE, Passage, Result, checksums, decode, read_passages, text_hash,
};

const SCHEMA_VERSION: u32 = 1;

#[derive(Deserialize, Serialize)]
struct Header {
    schema_version: u32,
    per_domain: i64,
    normalizer_version: String,
    corpora: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
struct Decision {
    id: String,
    selected: bool,
    reason: String,
    input_hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    normalized_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pair: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Record {
    SelectionHeader(Header),
    Decision(Decision),
    Comparison(serde_json::Value),
}

fn line(output: &mut impl Write, record: Record) -> Result<()> {
    serde_json::to_writer(&mut *output, &record).map_err(|error| error.to_string())?;
    writeln!(output).map_err(|error| error.to_string())
}

fn previous_selection(path: &Path) -> Result<(Header, BTreeMap<String, Decision>)> {
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut lines = BufReader::new(file).lines();
    let mut next = || {
        lines
            .next()
            .transpose()
            .map_err(|error| error.to_string())?
            .map(|line| decode(&line))
            .transpose()
    };
    let Some(Record::SelectionHeader(header)) = next()? else {
        return Err("Previous selection ledger needs a header".into());
    };
    if header.schema_version != SCHEMA_VERSION {
        return Err("Unsupported selection ledger version".into());
    }
    let mut selected = BTreeMap::new();
    while let Some(record) = next()? {
        match record {
            Record::Decision(decision) if decision.selected => {
                if selected.insert(decision.id.clone(), decision).is_some() {
                    return Err("Duplicate selected item in previous ledger".into());
                }
            }
            Record::SelectionHeader(_) => return Err("Duplicate selection header".into()),
            _ => {}
        }
    }
    Ok((header, selected))
}

pub(in crate::corpus_floors) fn record_selection(
    data: &Path,
    output: &Path,
    previous: Option<&Path>,
    per_domain: i64,
) -> Result<()> {
    let corpora = checksums(data)?;
    let (previous_header, mut previous_rows) = match previous {
        Some(path) => {
            let (header, rows) = previous_selection(path)?;
            if header.corpora != corpora {
                return Err("Selection comparison requires identical source corpus bytes".into());
            }
            (Some(header), rows)
        }
        None => (None, BTreeMap::new()),
    };
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| format!("{}: {error}", parent.display()))?;
    {
        let mut writer = BufWriter::new(file.as_file_mut());
        line(
            &mut writer,
            Record::SelectionHeader(Header {
                schema_version: SCHEMA_VERSION,
                per_domain,
                normalizer_version: NORMALIZER_VERSION.into(),
                corpora: corpora.clone(),
            }),
        )?;
        let mut comparison = BTreeMap::new();
        let mut unchanged = 0usize;
        read_passages(data, per_domain, |record| {
            let decision = match record {
                Passage::Selected(id, entry) => Decision {
                    id,
                    selected: true,
                    reason: "eligible".into(),
                    input_hash: entry.sample.text_hash,
                    normalized_hash: Some(text_hash(&crate::spec::normalize(&entry.text, PROFILE))),
                    source_hash: Some(entry.sample.source_hash),
                    pair: entry.sample.pair,
                },
                Passage::Duplicate(id, sample) => Decision {
                    id,
                    selected: false,
                    reason: "duplicate_sample".into(),
                    input_hash: sample.text_hash,
                    normalized_hash: None,
                    source_hash: None,
                    pair: sample.pair,
                },
                Passage::Excluded(id, body, reason) => Decision {
                    id,
                    selected: false,
                    reason: reason.into(),
                    input_hash: text_hash(body),
                    normalized_hash: None,
                    source_hash: None,
                    pair: None,
                },
            };
            if previous_header.is_some() {
                let old = previous_rows.remove(&decision.id);
                let status = match (old.as_ref(), decision.selected) {
                    (None, true) => Some("entered"),
                    (Some(_), false) => Some("left"),
                    (Some(old), true)
                        if old.normalized_hash != decision.normalized_hash
                            || old.source_hash != decision.source_hash
                            || old.pair != decision.pair =>
                    {
                        Some("changed")
                    }
                    (Some(_), true) => {
                        unchanged += 1;
                        None
                    }
                    (None, false) => None,
                };
                if let Some(status) = status {
                    comparison.insert(
                        decision.id.clone(),
                        json!({"status": status, "previous": old, "current": decision}),
                    );
                }
            }
            line(&mut writer, Record::Decision(decision))
        })?;
        if checksums(data)? != corpora {
            return Err("Corpus files changed while recording selection".into());
        }
        if let Some(header) = previous_header {
            for (id, old) in previous_rows {
                comparison.insert(
                    id,
                    json!({"status": "left", "previous": old, "current": null}),
                );
            }
            line(
                &mut writer,
                Record::Comparison(json!({
                    "previous_normalizer_version": header.normalizer_version,
                    "current_normalizer_version": NORMALIZER_VERSION,
                    "previous_per_domain": header.per_domain,
                    "current_per_domain": per_domain,
                    "unchanged": unchanged,
                    "changes": comparison,
                })),
            )?;
        }
        writer.flush().map_err(|error| error.to_string())?;
    }
    file.persist_noclobber(output)
        .map_err(|error| format!("{}: {}", output.display(), error.error))?;
    Ok(())
}
