use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

use crate::battery::{
    self, canonical_digest,
    evaluation::{AnswerOptions, normalize},
};

use super::{
    Result, SPLITS, frozen_digest, jsonl, nonempty, path_arg, print_with_path, probability,
    read_text, served_models, text_hash, validate_dataset, word_count, write_jsonl,
};

pub(super) fn read_json(path: &Path) -> Result<Value> {
    let text = read_text(path)?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

const ANSWER_IDS_ERROR: &str = "saved typed answer IDs differ from the requested questions";

pub(super) fn saved_questions<'a>(
    request: &'a Value,
    response: &Value,
    missing: &str,
) -> Result<&'a Map<String, Value>> {
    let questions = request["questions"]
        .as_object()
        .filter(|q| !q.is_empty())
        .ok_or(missing)?;
    if response["answers"]
        .as_object()
        .is_some_and(|answers| crate::json::matches_keys(answers, questions.keys()))
    {
        Ok(questions)
    } else {
        Err(ANSWER_IDS_ERROR.into())
    }
}

pub(super) fn check_answer(id: &str, answer: &Value, kind: &str, levels: &[String]) -> Result<()> {
    let accepted = levels.len().checked_sub(1);
    normalize(
        id,
        answer,
        &AnswerOptions {
            kind,
            levels,
            acceptable_levels: accepted.as_slice(),
            ..Default::default()
        },
    )
    .map(|_| ())
}

fn legacy_score_provenance(root: &Path, metadata: &Value, context: &Value) -> Result<Value> {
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
        if [
            "evaluator_endpoint",
            "score_binding",
            "evidence_origin",
            "evaluator_adapter",
            "sdk_version",
        ]
        .into_iter()
        .any(|field| request.get(field).is_some())
        {
            return Err("native wire receipts cannot be relabeled as legacy SDK evidence".into());
        }
        let response = read_json(&response_path)?;
        if request["model"] != context["model"] {
            return Err("saved request model differs from the scoring context".into());
        }
        let known_models = json!([response["model"]]);
        served.extend(served_models(&known_models)?.into_iter().map(str::to_owned));
        let questions = saved_questions(&request, &response, ANSWER_IDS_ERROR)?;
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
            check_answer(key, &response["answers"][key], kind, &levels)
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

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    let directory = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    match fs::canonicalize(directory) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = directory.parent().ok_or_else(|| error.to_string())?;
            let name = directory.file_name().ok_or_else(|| error.to_string())?;
            Ok(canonical_directory(parent)?.join(name))
        }
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn parent_directory(file: &Path) -> Result<PathBuf> {
    if file.exists() {
        let canonical = fs::canonicalize(file).map_err(|error| error.to_string())?;
        return Ok(canonical
            .parent()
            .ok_or("file has no parent directory")?
            .to_owned());
    }
    canonical_directory(file.parent().unwrap_or(Path::new(".")))
}

pub(super) fn relative_to(path: &Path, base: &Path) -> Result<String> {
    let mut prefix = base;
    let mut relative = PathBuf::new();
    loop {
        if let Ok(suffix) = path.strip_prefix(prefix) {
            relative.push(suffix);
            break;
        }
        prefix = prefix
            .parent()
            .ok_or("receipt path is outside the filesystem root")?;
        relative.push("..");
    }
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    relative
        .into_os_string()
        .into_string()
        .map_err(|_| "evidence and dataset paths must be UTF-8".into())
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
        let saved = read_json(&root.join("evaluation.json"))?;
        let (metadata, returned) = (&saved["metadata"], &saved["returned_text"]);
        let scored_context = &metadata["scoring_context"];
        battery::validate_scoring_context(scored_context, battery::installed(), true)?;
        let evaluator = battery::validate_receipt_scorer(metadata, scored_context)?;
        let is_native = evaluator == battery::ProductionScorer::NativeRust;
        let read = |name: &str| {
            let path = root.join(name);
            if is_native {
                fs::read_to_string(path).map_err(|error| error.to_string())
            } else {
                read_text(&path)
            }
        };
        let original = read("input.txt")?;
        let text = read("best.txt")?;
        if metadata["source_hash"] != text_hash(&original)
            || returned["candidate_hash"] != text_hash(&text)
        {
            return Err(format!(
                "{id}: saved evidence is not bound to the input and returned text"
            ));
        }
        let provenance = if is_native {
            let wire_receipt = super::native::read_receipt(&root.join("evaluation.json"))?;
            if wire_receipt != saved {
                return Err("native evaluator receipt changed while it was being read".into());
            }
            super::native::verify_saved(
                &root,
                &wire_receipt,
                &original,
                &text,
                battery::installed(),
            )?
        } else {
            legacy_score_provenance(&root, metadata, scored_context)?
        };
        if context.is_null() {
            context = scored_context.clone();
        } else if context != *scored_context {
            return Err("one calibration dataset cannot mix scoring configurations".into());
        }
        let scores = recorded_scores(returned, battery::installed())
            .map_err(|error| format!("{id}: {error}"))?;
        let verified = recorded_gates(returned);
        let evidence_dir = fs::canonicalize(&root).map_err(|error| error.to_string())?;
        let evidence_dir = if is_native {
            relative_to(&evidence_dir, &parent_directory(&path_arg(args, "out"))?)?
        } else {
            evidence_dir.into_os_string().into_string().map_err(|_| {
                "'utf-8' codec can't encode surrogate characters in evidence directory".to_owned()
            })?
        };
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

pub(super) fn recorded_scores(
    returned: &Value,
    params: &[battery::Param],
) -> Result<Map<String, Value>> {
    let mut ids: Vec<_> = params.iter().map(|p| &p.id).collect();
    ids.sort();
    ids.into_iter()
        .map(|pid| {
            let value = returned["parameters"][pid]["score"].clone();
            if !value.is_null() && !probability(&value) {
                return Err("malformed recorded probability".into());
            }
            Ok((pid.clone(), value))
        })
        .collect()
}

pub(super) fn recorded_gates(returned: &Value) -> bool {
    [
        "exact_preservation",
        "semantic_preservation",
        "repeatability_checked",
        "final_verifier_checked",
    ]
    .into_iter()
    .all(|key| returned[key] == true)
}

pub(super) fn freeze(args: &Value) -> Result<()> {
    let input = path_arg(args, "annotations");
    let text = read_text(&input)?;
    let mut items = jsonl(&text)?.into_iter();
    let mut meta = items
        .next()
        .ok_or_else(|| "annotation file is empty".to_owned())?;
    let mut records: Vec<_> = items.collect();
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
    let base = parent_directory(&input)?;
    validate_dataset(&meta, &records, battery::installed(), false, &base)?;
    let out = path_arg(args, "out");
    if battery::production_scorer(&meta["scorer"])? == battery::ProductionScorer::NativeRust {
        let destination = parent_directory(&out)?;
        for row in &mut records {
            let root = fs::canonicalize(base.join(row["evidence_directory"].as_str().unwrap()))
                .map_err(|error| error.to_string())?;
            row["evidence_directory"] = json!(relative_to(&root, &destination)?);
        }
    }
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
