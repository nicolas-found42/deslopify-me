use std::{collections::BTreeMap, fs::File, path::Path};

use parquet::{
    file::reader::{FileReader, SerializedFileReader},
    record::Field,
};
use serde_json::{Value, json};

use crate::{engine::Mt19937, preservation::trim, preservation::word_count};

pub(super) const MAGE_SPLITS: [&str; 3] = ["train", "valid", "test"];
pub(super) const BEEMO_PATH: &str = "beemo/train-00000-of-00001.parquet";

pub(super) fn mage_path(split: &str) -> String {
    format!("mage/{split}.csv")
}

pub(super) fn passage_texts(passage: &Value) -> (&str, &str) {
    let text = passage["text"].as_str().expect("corpus passage text");
    let original = passage["source"].as_str().unwrap_or(text);
    (text, original)
}

pub(super) fn build(data: &Path, per_domain: i64) -> Result<Vec<Value>, String> {
    let mut by_domain: BTreeMap<String, BTreeMap<String, &str>> = BTreeMap::new();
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
        for row in csv.records() {
            let row = row.map_err(|e| e.to_string())?;
            let body = row.get(text).unwrap_or_default();
            if row.get(label) == Some("1") && (150..=250).contains(&word_count(body)) {
                let domain = row.get(src).unwrap_or_default().split('_').next().unwrap();
                by_domain
                    .entry(domain.to_owned())
                    .or_default()
                    .insert(body.to_owned(), split);
            }
        }
    }
    let mut rng = Mt19937::new(20_261_201);
    let mut items = Vec::new();
    for (domain, texts) in by_domain {
        let mut rows: Vec<_> = texts.into_iter().collect();
        rng.shuffle(&mut rows);
        let take = if per_domain < 0 {
            rows.len()
                .saturating_sub(per_domain.unsigned_abs() as usize)
        } else {
            per_domain as usize
        };
        for (text, split) in rows.into_iter().take(take) {
            items.push(json!({"kind": "human", "group": domain, "split": split, "text": text}));
        }
    }

    let path = data.join(BEEMO_PATH);
    let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let reader = SerializedFileReader::new(file).map_err(|error| error.to_string())?;
    for row in reader
        .get_row_iter(None)
        .map_err(|error| error.to_string())?
    {
        let row = row.map_err(|error| error.to_string())?;
        let (mut output, mut edit) = ("", "");
        let (mut id, mut category) = (String::new(), Value::Null);
        for (column, value) in row.get_column_iter() {
            match (column.as_str(), value) {
                ("model_output", Field::Str(text)) => output = text,
                ("human_edits", Field::Str(text)) => edit = text,
                ("id", Field::Str(text)) => id = text.clone(),
                ("id", Field::Null) => id = "None".into(),
                ("id", other) => id = other.to_string(),
                ("category", Field::Str(text)) => category = json!(text),
                ("category", Field::Null) => {}
                ("category", other) => return Err(format!("unexpected Beemo category: {other}")),
                _ => {}
            }
        }
        if (120..=260).contains(&word_count(output))
            && (80..=300).contains(&word_count(edit))
            && trim(output) != trim(edit)
        {
            items.push(json!({"kind": "ai", "group": category, "pair": id, "text": output}));
            items.push(json!({"kind": "edited", "group": category, "pair": id, "text": edit, "source": output}));
        }
    }
    Ok(items)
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
