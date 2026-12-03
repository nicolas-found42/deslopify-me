use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use serde_json::{Map, Value, json};

use crate::battery::{
    self, canonical_digest,
    evaluation::{AnswerOptions, answer_record},
};

use super::{
    Result, SPLITS, frozen_digest, has_exact_keys, jsonl, nonempty, path_arg, print_with_path,
    probability, read_text, served_models, text_hash, validate_dataset, word_count, write_jsonl,
};

fn read_json(path: &Path) -> Result<Value> {
    let text = read_text(path)?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

fn score_provenance(root: &Path, metadata: &Value, context: &Value) -> Result<Value> {
    if ["evaluator_adapter", "evidence_origin"]
        .into_iter()
        .any(|key| metadata[key] != "typesafe_sdk")
    {
        return Err("production score provenance rejects injected or unrecorded evaluators".into());
    }
    let expected_models = served_models(&metadata["served_models"])?;
    let requests = root.join("requests");
    let mut files: Vec<_> = match fs::read_dir(&requests) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with("-request.json"))
            })
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(format!("{}: {error}", requests.display())),
    };
    files.sort();
    let mut pairs = Vec::new();
    let mut served = HashSet::new();
    let mut observed_parameters = HashSet::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy();
        let response_path = path.with_file_name(name.replace("-request.json", "-response.json"));
        if !response_path.exists() {
            return Err("saved typed request has no response evidence".into());
        }
        let request = read_json(&path)?;
        let response = read_json(&response_path)?;
        if request["model"] != context["model"] {
            return Err("saved request model differs from the scoring context".into());
        }
        let known_models = json!([response["model"]]);
        served.extend(served_models(&known_models)?.into_iter().map(str::to_owned));
        let questions = request["questions"]
            .as_object()
            .filter(|q| !q.is_empty())
            .ok_or_else(|| {
                "saved typed answer IDs differ from the requested questions".to_owned()
            })?;
        let question_keys = questions.keys().map(String::as_str).collect::<HashSet<_>>();
        if !has_exact_keys(&response["answers"], &question_keys) {
            return Err("saved typed answer IDs differ from the requested questions".into());
        }
        for (key, question) in questions {
            let kind = question["type"]
                .as_str()
                .filter(|v| ["noul", "score"].contains(v))
                .ok_or_else(|| "saved evaluation question has an unsupported type".to_owned())?;
            let levels = if kind == "score" {
                question["criteria"]
                    .as_array()
                    .map(|levels| {
                        levels
                            .iter()
                            .map(|level| level.as_str().unwrap_or_default().to_owned())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let accepted: Vec<_> = levels.len().checked_sub(1).into_iter().collect();
            answer_record(
                key,
                &response["answers"][key],
                AnswerOptions {
                    kind,
                    levels: &levels,
                    acceptable_levels: &accepted,
                    ..Default::default()
                },
            )
            .map_err(|error| format!("invalid saved typed response: {error}"))?;
            observed_parameters.insert(key.clone());
        }
        pairs.push(json!({"request": request, "response": response}));
    }
    let complete = battery::installed()
        .iter()
        .filter(|p| p.kind != "gate" && !battery::CODE_DECIDABLE.contains(&p.id.as_str()))
        .all(|p| observed_parameters.contains(&p.id));
    if pairs.is_empty()
        || !complete
        || expected_models != served.iter().map(String::as_str).collect()
    {
        return Err(
            "complete typed production score evidence and matching served models are required"
                .into(),
        );
    }
    let mut models = metadata["served_models"].as_array().unwrap().clone();
    models.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    let digest = canonical_digest(&json!(pairs));
    Ok(json!({
        "served_models": models,
        "typed_response_count": pairs.len(),
        "raw_evidence_digest": digest,
    }))
}

pub(super) fn prepare(args: &Value) -> Result<()> {
    let cases_path = path_arg(args, "cases");
    let cases = jsonl(&read_text(&cases_path)?)?;
    if cases.is_empty() {
        return Err("case manifest is empty".into());
    }
    let manifest = fs::canonicalize(cases_path).map_err(|error| error.to_string())?;
    let parent = manifest.parent().unwrap_or(Path::new("."));
    let (mut seen, mut families) = (HashSet::new(), HashMap::new());
    let mut context = Value::Null;
    let mut records = Vec::new();
    let mut param_ids: Vec<_> = battery::installed().iter().map(|p| &p.id).collect();
    param_ids.sort();
    for case in &cases {
        if ["id", "family_id", "split", "genre", "run_dir"]
            .into_iter()
            .any(|key| !nonempty(&case[key]))
        {
            return Err("case requires id, family_id, split, genre and run_dir".into());
        }
        let id = case["id"].as_str().unwrap();
        let split = case["split"].as_str().unwrap();
        if !seen.insert(id) || !SPLITS.contains(&split) {
            return Err("duplicate case ID or invalid split".into());
        }
        if families
            .insert(case["family_id"].as_str().unwrap(), split)
            .is_some_and(|prior| prior != split)
        {
            return Err("document-family leakage in case manifest".into());
        }
        let root = parent.join(case["run_dir"].as_str().unwrap());
        let original = read_text(&root.join("input.txt"))?;
        let text = read_text(&root.join("best.txt"))?;
        let saved = read_json(&root.join("evaluation.json"))?;
        let (metadata, returned) = (&saved["metadata"], &saved["returned_text"]);
        if metadata["source_hash"] != text_hash(&original)
            || returned["candidate_hash"] != text_hash(&text)
        {
            return Err(format!(
                "{id}: saved evidence is not bound to the input and returned text"
            ));
        }
        let scored_context = &metadata["scoring_context"];
        battery::validate_scoring_context(scored_context, battery::installed(), true)?;
        let provenance = score_provenance(&root, metadata, scored_context)?;
        if context.is_null() {
            context = scored_context.clone();
        } else if context != *scored_context {
            return Err("one calibration dataset cannot mix scoring configurations".into());
        }
        let scores: Map<_, _> = param_ids
            .iter()
            .map(|&pid| {
                let value = returned["parameters"][pid]["score"].clone();
                if !value.is_null() && !probability(&value) {
                    return Err(format!("{id}: malformed recorded probability"));
                }
                Ok((pid.clone(), value))
            })
            .collect::<Result<_>>()?;
        let verified = [
            "exact_preservation",
            "semantic_preservation",
            "repeatability_checked",
            "final_verifier_checked",
        ]
        .into_iter()
        .all(|key| returned[key] == true);
        let evidence_dir = fs::canonicalize(&root).map_err(|error| error.to_string())?;
        let evidence_dir = evidence_dir.to_str().ok_or_else(|| {
            "'utf-8' codec can't encode surrogate characters in evidence directory".to_owned()
        })?;
        records.push(json!({
            "id": id, "family_id": case["family_id"], "split": split, "genre": case["genre"],
            "word_count": word_count(&text), "original": original, "text": text,
            "labels": param_ids.iter().map(|id| ((*id).clone(), Value::Null)).collect::<Map<_, _>>(),
            "scores": scores, "hard_gates_pass": verified,
            "document_acceptable": null, "label_origin": "human", "annotators": [],
            "adjudicated": false, "evidence_directory": evidence_dir, "score_provenance": provenance,
            "annotation_notes": {},
        }));
    }
    let name = crate::arguments::encode(args["name"].as_str().unwrap_or_default());
    let name = std::str::from_utf8(&name).map_err(|_| {
        "'utf-8' codec can't encode surrogate characters in the dataset name".to_owned()
    })?;
    let meta = json!({
        "type": "metadata", "schema_version": 1, "name": name, "label_source": "human",
        "annotation_status": "pending_human_labels", "annotation_protocol": "",
        "frozen_at": null, "frozen_test_digest": null, "scorer": context,
    });
    let out = path_arg(args, "out");
    write_jsonl(&out, std::iter::once(&meta).chain(&records))?;
    print_with_path(
        &format!(
            "Pending independent human labels: {} records; ",
            records.len()
        ),
        &out,
        "",
    )
}

pub(super) fn freeze(args: &Value) -> Result<()> {
    let text = read_text(&path_arg(args, "annotations"))?;
    let mut items = jsonl(&text)?.into_iter();
    let mut meta = items
        .next()
        .ok_or_else(|| "annotation file is empty".to_owned())?;
    let records: Vec<_> = items.collect();
    if meta["label_source"] != "human" {
        return Err(
            "only independently human-labeled annotations can be frozen for calibration".into(),
        );
    }
    let digest = frozen_digest(&records)?;
    if nonempty(&meta["frozen_test_digest"]) && meta["frozen_test_digest"] != digest {
        return Err("frozen test changed; do not relabel or replace the inspected test to make calibration pass".into());
    }
    meta["frozen_test_digest"] = json!(digest);
    if meta["frozen_at"].is_null()
        || meta["frozen_at"] == ""
        || meta["frozen_at"] == false
        || meta["frozen_at"] == 0
    {
        let now = chrono::Utc::now();
        let timestamp = if now.timestamp_subsec_micros() == 0 {
            now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
        } else {
            now.format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()
        };
        meta["frozen_at"] = json!(timestamp);
    }
    meta["annotation_status"] = json!("adjudicated_and_frozen");
    validate_dataset(&meta, &records, battery::installed(), false)?;
    let out = path_arg(args, "out");
    write_jsonl(&out, std::iter::once(&meta).chain(&records))?;
    print_with_path(
        &format!(
            "Frozen {} annotated records; test digest={digest}; ",
            records.len()
        ),
        &out,
        "",
    )
}
