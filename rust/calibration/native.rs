//! Verify native editor evidence against the saved evaluator's typed replies.
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::Path,
};

use serde_json::{Value, json};

use crate::{
    battery::{
        self, NATIVE_SCORER_ORIGIN, Param, ProductionScorer, canonical_digest,
        evaluation::{AnswerOptions, Evaluate, SCHEMA_VERSION, answer_record, evaluate},
    },
    engine::{LOW_CONFIDENCE, RECHECK_BAND, recheck_merge},
    preservation,
    providers::{
        noul, production_occurrence_questions, production_questions, receipt_score_state_matches,
    },
    units,
};

use super::{
    Result,
    evidence::{recorded_gates, recorded_scores},
    has_exact_keys, jsonl_with, read_text, served_models, text_hash,
};

pub(super) fn read_receipt(path: &Path) -> Result<Value> {
    let body = read_text(path)?;
    battery::parse_unique_json(&body).map_err(|error| format!("{}: {error}", path.display()))
}

struct Pair {
    ordinal: usize,
    request: Value,
    response: Value,
}

fn request_files(dir: &Path, suffix: &str) -> Result<BTreeMap<usize, std::path::PathBuf>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir)
        .map_err(|error| format!("cannot read saved evaluator responses: {error}"))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str().and_then(|name| name.strip_suffix(suffix)) else {
            continue;
        };
        let number: usize = name
            .parse()
            .map_err(|_| "invalid typed evaluator receipt filename")?;
        if number == 0
            || format!("{number:05}") != name
            || !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
            || files.insert(number, entry.path()).is_some()
        {
            return Err("invalid typed evaluator receipt filename".into());
        }
    }
    Ok(files)
}

fn load_pairs(root: &Path, metadata: &Value) -> Result<Vec<Pair>> {
    let dir = root.join("requests");
    let requests = request_files(&dir, "-request.json")?;
    let responses = request_files(&dir, "-response.json")?;
    if requests.is_empty()
        || requests.keys().ne(responses.keys())
        || requests.keys().copied().ne(1..=requests.len())
    {
        return Err(
            "saved native typed requests and responses must form a complete paired sequence".into(),
        );
    }
    let expected = served_models(&metadata["served_models"])?;
    let mut served = BTreeSet::new();
    let pairs = requests
        .into_iter()
        .map(|(ordinal, path)| {
            let request = read_receipt(&path)?;
            let response = read_receipt(&responses[&ordinal])?;
            if request["model"] != metadata["requested_model"]
                || request["schema_version"] != SCHEMA_VERSION
                || request["evaluator_endpoint"] != metadata["evaluator_endpoint"]
                || ["evidence_origin", "evaluator_adapter", "sdk_version"]
                    .into_iter()
                    .any(|key| request[key] != metadata[key])
            {
                return Err(
                    "saved typed request does not identify the pinned native production evaluator"
                        .into(),
                );
            }
            let model = response["model"]
                .as_str()
                .ok_or("saved native response lacks a served model")?;
            served.insert(model.to_owned());
            let questions = request["questions"]
                .as_object()
                .filter(|items| !items.is_empty())
                .ok_or("saved native request lacks typed questions")?;
            let keys = questions.keys().map(String::as_str).collect::<HashSet<_>>();
            if !has_exact_keys(&response["answers"], &keys) {
                return Err("saved typed answer IDs differ from the requested questions".into());
            }
            for (id, question) in questions {
                let answer = &response["answers"][id];
                let kind = question["type"]
                    .as_str()
                    .ok_or("saved native question lacks a type")?;
                if answer["type"] != kind {
                    return Err(format!(
                        "{id}: saved typed answer differs from the requested type"
                    ));
                }
                match kind {
                    "noul" => {
                        battery::evaluation::probability(&answer["noul"], id)?;
                    }
                    "score" => {
                        let levels = question["criteria"]
                            .as_array()
                            .and_then(|rows| {
                                rows.iter()
                                    .map(|level| level.as_str().map(str::to_owned))
                                    .collect::<Option<Vec<_>>>()
                            })
                            .ok_or("saved native Score request lacks level definitions")?;
                        let accepted: Vec<_> = levels.len().checked_sub(1).into_iter().collect();
                        answer_record(
                            id,
                            answer,
                            AnswerOptions {
                                kind,
                                levels: &levels,
                                acceptable_levels: &accepted,
                                ..Default::default()
                            },
                        )?;
                    }
                    "choice" => {
                        let selected = answer["choice"]
                            .as_str()
                            .ok_or("saved native Choice response lacks a selection")?;
                        let choices = &question["criteria"];
                        let valid = choices.as_object().map_or_else(
                            || {
                                choices.as_array().is_some_and(|options| {
                                    selected.parse::<usize>().is_ok_and(|i| i < options.len())
                                })
                            },
                            |options| options.contains_key(selected),
                        );
                        if !valid {
                            return Err(format!(
                                "{id}: saved Choice response selects an unknown option"
                            ));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "{id}: saved evaluator question has an unsupported type"
                        ));
                    }
                }
            }
            Ok(Pair {
                ordinal,
                request,
                response,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let captured = json!(served);
    if served.len() != 1
        || expected != served_models(&captured)?
        || captured != metadata["served_models"]
    {
        return Err("saved native responses must agree on the pinned served model".into());
    }
    Ok(pairs)
}

#[derive(Clone)]
struct ScoreSet<'a> {
    stage: &'a str,
    source_hash: &'a str,
    candidate_hash: &'a str,
    pairs: Vec<&'a Pair>,
}

fn score_sets(pairs: &[Pair]) -> Result<BTreeMap<usize, ScoreSet<'_>>> {
    let mut sets = BTreeMap::new();
    for pair in pairs {
        let Some(binding) = pair.request.get("score_binding") else {
            continue;
        };
        let sequence = binding["sequence"]
            .as_u64()
            .filter(|n| *n > 0)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("saved style receipt lacks a valid score sequence")?;
        let stage = binding["stage"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("saved style receipt lacks a scoring stage")?;
        let hash_field = |key| {
            binding[key]
                .as_str()
                .filter(|s| digest_text(s))
                .ok_or("saved style receipt lacks a source or candidate hash")
        };
        let (source_hash, candidate_hash) =
            (hash_field("source_hash")?, hash_field("candidate_hash")?);
        let set = sets.entry(sequence).or_insert_with(|| ScoreSet {
            stage,
            source_hash,
            candidate_hash,
            pairs: Vec::new(),
        });
        if (set.stage, set.source_hash, set.candidate_hash) != (stage, source_hash, candidate_hash)
        {
            return Err("saved style receipt mixes score set bindings".into());
        }
        set.pairs.push(pair);
    }
    Ok(sets)
}

fn digest_text(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn style_scores(
    set: &ScoreSet<'_>,
    params: &[Param],
    source: &str,
    candidate: &str,
    profile: &str,
    declared_allow: &[String],
) -> Result<BTreeMap<String, f64>> {
    if set.source_hash != text_hash(source) || set.candidate_hash != text_hash(candidate) {
        return Err("saved style request does not match source and candidate".into());
    }
    let expected_questions = production_questions(params, set.stage);
    let mut allowed = preservation::Source::of(source, profile).allow();
    allowed.extend(declared_allow.iter().cloned());
    let allowed: Vec<_> = allowed.into_iter().collect();
    let (findings, occurrence_questions) =
        production_occurrence_questions(params, candidate, &allowed, profile);
    let mut base = BTreeMap::new();
    let mut occurrences = BTreeMap::<String, f64>::new();
    let mut seen = HashSet::new();
    for pair in &set.pairs {
        let state = &pair.request["state"];
        if state["profile"] != profile
            || state["allowed_terms"] != json!(allowed)
            || state["candidate_findings"] != json!(findings)
        {
            return Err(
                "saved style request has mismatched writing context or occurrence findings".into(),
            );
        }
        for (key, question) in pair.request["questions"].as_object().unwrap() {
            if !seen.insert(key) {
                return Err("saved style score set contains duplicate questions".into());
            }
            let pid = key
                .split_once("__occurrence_")
                .map_or(key.as_str(), |(id, _)| id);
            let param = params
                .iter()
                .find(|p| p.id == pid && matches!(p.kind.as_str(), "jev" | "hybrid" | "score"))
                .ok_or_else(|| format!("{pid}: unknown parameter in saved style evidence"))?;
            if !receipt_score_state_matches(pid, state, source, candidate, profile) {
                return Err(format!(
                    "{pid}: saved style request evaluated different text"
                ));
            }
            let occurrence = key != pid;
            if occurrence && (param.aggregate != "worst_occurrence" || param.kind != "hybrid") {
                return Err(format!("{pid}: unexpected occurrence evidence"));
            }
            if !occurrence && expected_questions.get(pid) != Some(question) {
                return Err(format!(
                    "{pid}: native score question differs from its saved rubric"
                ));
            }
            if occurrence && occurrence_questions.get(key) != Some(question) {
                return Err(format!(
                    "{pid}: occurrence answer lacks its matching finding or question"
                ));
            }
            let record = answer_record(
                pid,
                &pair.response["answers"][key],
                AnswerOptions {
                    kind: &param.kind,
                    levels: &param.levels,
                    acceptable_levels: &param.acceptable_levels,
                    invert: matches!(param.kind.as_str(), "jev" | "hybrid"),
                    ..Default::default()
                },
            )?;
            let value = record["score"].as_f64().unwrap();
            if occurrence {
                occurrences
                    .entry(pid.to_owned())
                    .and_modify(|worst| *worst = worst.min(value))
                    .or_insert(value);
            } else {
                base.insert(pid.to_owned(), value);
            }
        }
    }
    if occurrence_questions.keys().any(|key| !seen.contains(key)) {
        return Err("saved style score set omitted mandatory occurrence answers".into());
    }
    fn headings(text: &str) -> Vec<&str> {
        preservation::protected_spans(text)
            .into_iter()
            .filter(|span| span.kind == "heading")
            .map(|span| span.text.trim())
            .collect()
    }
    if params.iter().any(|p| p.id == "heading_style")
        && !source.is_empty()
        && headings(source) == headings(candidate)
    {
        if base.insert("heading_style".into(), 1.0).is_some() {
            return Err(
                "saved style evidence replaced the exact heading check with a judgment".into(),
            );
        }
    }
    for param in params
        .iter()
        .filter(|p| matches!(p.kind.as_str(), "jev" | "hybrid" | "score"))
    {
        let score = base
            .get_mut(&param.id)
            .ok_or_else(|| format!("{}: missing typed style evidence", param.id))?;
        if let Some(worst) = occurrences.get(&param.id) {
            *score = score.min(*worst);
        }
    }
    Ok(base)
}

fn semantic_values(
    pairs: &[Pair],
    source: &str,
    candidate: &str,
    scope: &str,
) -> Result<BTreeMap<String, Vec<f64>>> {
    let mut values = BTreeMap::<String, Vec<f64>>::new();
    let expected = preservation::audit_requests(source, candidate, scope)?;
    for (state, questions) in expected {
        for (id, question) in questions {
            let expected_question = noul(
                question["instructions"].clone(),
                question["criteria"].clone(),
            );
            for pair in pairs {
                if pair.request["state"] == state
                    && pair.request["questions"][&id] == expected_question
                {
                    let score = battery::evaluation::probability(
                        &pair.response["answers"][&id]["noul"],
                        &id,
                    )?;
                    values.entry(id.clone()).or_default().push(score);
                }
            }
            if !values.contains_key(&id) {
                return Err(format!(
                    "{id}: missing typed semantic evidence for source and candidate"
                ));
            }
        }
    }
    if values.is_empty() {
        return Err("saved native run lacks semantic verification".into());
    }
    Ok(values)
}

fn replay_audit(values: BTreeMap<String, Vec<f64>>) -> Result<preservation::Audit> {
    let shots = values.values().next().map_or(0, Vec::len);
    if !(1..=3).contains(&shots) || values.values().any(|readings| readings.len() != shots) {
        return Err("saved semantic audit lacks complete ordered replies".into());
    }
    let mut audit = preservation::Audit {
        expected: values.keys().cloned().collect(),
        probabilities: values
            .iter()
            .map(|(id, readings)| (id.clone(), json!(readings[0])))
            .collect(),
    };
    // The editor repeats only the failed mandatory checks near the floor. Waiver
    // questions always keep their initial typed replies, including low answers.
    let floor = preservation::AUTO_ACCEPT;
    let mut pending: Vec<_> = audit
        .checked()
        .into_iter()
        .filter_map(|(id, value)| (value.as_f64().unwrap() < floor).then_some(id))
        .collect();
    if pending
        .iter()
        .any(|id| values[id][0] < floor - RECHECK_BAND)
    {
        return Err("saved semantic evidence failed its mandatory floor".into());
    }
    for shot in 2..=shots {
        if pending.is_empty() {
            return Err("saved semantic evidence contains unused replies".into());
        }
        pending.retain(|id| {
            let (merged, again) = recheck_merge(&values[id][..shot], floor);
            audit.probabilities.insert(id.clone(), json!(merged));
            again
        });
    }
    if !pending.is_empty() {
        return Err("saved semantic audit is missing a mandatory repeat or tiebreaker".into());
    }
    if !audit.accepted() {
        return Err(format!(
            "saved semantic evidence failed the mandatory checks: {}",
            audit.problems().join("; ")
        ));
    }
    Ok(audit)
}

fn minimum_preservation(audit: &preservation::Audit) -> Result<f64> {
    audit
        .checked()
        .values()
        .filter_map(Value::as_f64)
        .min_by(f64::total_cmp)
        .ok_or_else(|| "saved native run lacks mandatory semantic checks".into())
}

fn final_audit(
    pairs: &[Pair],
    source: &str,
    candidate: &str,
    scope: &str,
    probabilities: &Value,
) -> Result<f64> {
    let audit = replay_audit(semantic_values(pairs, source, candidate, scope)?)?;
    if probabilities.as_object() != Some(&audit.probabilities) {
        return Err("saved final semantic probabilities disagree with the typed replies".into());
    }
    minimum_preservation(&audit)
}

fn alternatives_for(source: &str, context: &Value) -> Result<Vec<units::Unit>> {
    let words: String = context["unit_words"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| crate::cli::decimal(c).unwrap_or(c))
        .collect();
    let words = crate::json::count_from_token(&words)
        .as_ref()
        .and_then(crate::runner::count)
        .ok_or("native unit word count cannot be parsed")?;
    units::split_units(source, words).map_err(str::to_owned)
}

fn exact_scores(value: &Value, params: &[Param]) -> Result<BTreeMap<String, f64>> {
    let scores = battery::evaluation::validate_scores(value, params.iter().map(|p| p.id.as_str()))?;
    Ok(scores
        .into_iter()
        .map(|(id, score)| (id, score.as_f64().unwrap()))
        .collect())
}

fn low_confidence(set: &ScoreSet<'_>, id: &str) -> bool {
    set.pairs.iter().any(|pair| {
        pair.response["answers"][id]["confidence"]
            .as_f64()
            .is_some_and(|confidence| confidence < LOW_CONFIDENCE)
    })
}

fn replay_unit_style(
    sets: &[&ScoreSet<'_>],
    source: &str,
    candidate: &str,
    profile: &str,
    declared_allow: &[String],
    params: &[Param],
) -> Result<BTreeMap<String, f64>> {
    let (initial, remaining) = sets
        .split_first()
        .filter(|(initial, _)| initial.stage == "search")
        .ok_or("saved unit lacks its first typed score set")?;
    let mut scores = style_scores(initial, params, source, candidate, profile, declared_allow)?;
    let floors: BTreeMap<_, _> = params
        .iter()
        .map(|param| (param.id.as_str(), param.floor()))
        .collect();
    let repeat = |sets: &[&ScoreSet<'_>],
                  pending: Vec<String>,
                  scores: &mut BTreeMap<String, f64>|
     -> Result<()> {
        let mut reads: BTreeMap<_, _> = pending
            .into_iter()
            .map(|id| (id.clone(), vec![scores[&id]]))
            .collect();
        for set in sets {
            if reads.is_empty() {
                return Err("saved unit has unexpected repeatability scoring requests".into());
            }
            let typed = style_scores(set, params, source, candidate, profile, declared_allow)?;
            reads.retain(|id, seen| {
                seen.push(typed[id]);
                let (value, pending) = recheck_merge(seen, floors[id.as_str()]);
                scores.insert(id.clone(), value);
                pending
            });
        }
        if !reads.is_empty() {
            return Err("saved unit repeatability scoring requests are incomplete".into());
        }
        Ok(())
    };
    let uncertain = |set: &ScoreSet<'_>, scores: &BTreeMap<String, f64>, id: &str| {
        (scores[id] - floors[id]).abs() < RECHECK_BAND || low_confidence(set, id)
    };
    let search_end = remaining
        .iter()
        .take_while(|set| set.stage == "search_recheck")
        .count();
    let (search, repeated) = remaining.split_at(search_end);
    if repeated.iter().any(|set| set.stage != "repeatability") {
        return Err("saved unit mixes repeatability and unrelated style requests".into());
    }
    let mut failing: Vec<_> = scores
        .iter()
        .filter(|(id, score)| **score < floors[id.as_str()])
        .map(|(id, _)| id.clone())
        .collect();
    if source == candidate || failing.iter().any(|id| !uncertain(initial, &scores, id)) {
        failing.clear();
    }
    repeat(search, failing, &mut scores)?;
    let last_search = search.last().unwrap_or(initial);
    let pending = if scores
        .iter()
        .all(|(id, score)| *score >= floors[id.as_str()])
    {
        scores
            .keys()
            .filter(|id| uncertain(last_search, &scores, id))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    repeat(repeated, pending, &mut scores)?;
    Ok(scores)
}

fn local_scores(
    source: &str,
    candidate: &str,
    context: &Value,
    history: &Value,
    params: &[Param],
    pairs: &[Pair],
    sets: &BTreeMap<usize, ScoreSet<'_>>,
    declared_allow: &[String],
) -> Result<BTreeMap<String, f64>> {
    let units = alternatives_for(source, context)?;
    let profile = context["profile"]
        .as_str()
        .ok_or("missing native score profile")?;
    let rows = history["units"]
        .as_array()
        .ok_or("saved native run lacks unit scores")?;
    let mut bodies: Vec<_> = units.iter().map(|unit| unit.text.clone()).collect();
    let mut native_units = rows.iter();
    let mut mins = BTreeMap::<String, f64>::new();
    for (index, unit) in units.iter().enumerate().filter(|(_, unit)| !unit.frozen) {
        let row = native_units
            .next()
            .ok_or("saved native run is missing a scored unit")?;
        let text = row["text"]
            .as_str()
            .ok_or("saved native unit lacks candidate text")?;
        if row["key"] != format!("u{index}") || row["source"] != unit.text {
            return Err("saved unit does not match the source segmentation".into());
        }
        bodies[index] = text.to_owned();
        let scores = exact_scores(&row["scores"], params)?;
        let candidate_hash = text_hash(text);
        let source_hash = text_hash(&unit.text);
        let unit_sets: Vec<_> = sets
            .values()
            .filter(|set| {
                set.source_hash == source_hash
                    && set.candidate_hash == candidate_hash
                    && matches!(set.stage, "search" | "search_recheck" | "repeatability")
                    && set.pairs.iter().all(|pair| {
                        pair.request["state"]["context"]["unit_index"] == index
                            && pair.request["state"]["context"]["unit_count"] == units.len()
                            && pair.request["state"]["context"]["audience"] == context["audience"]
                    })
            })
            .collect();
        let observed = replay_unit_style(
            &unit_sets,
            &unit.text,
            text,
            profile,
            declared_allow,
            params,
        )?;
        for (id, score) in &scores {
            let evidence = if id == "faithful" {
                if text == unit.text {
                    *score == 1.0
                } else {
                    let first_style_request = unit_sets[0].pairs[0].ordinal;
                    let before_scoring = &pairs[..first_style_request - 1];
                    let audit =
                        replay_audit(semantic_values(before_scoring, &unit.text, text, "full")?)?;
                    minimum_preservation(&audit)? == *score
                }
            } else {
                observed.get(id).is_some_and(|reading| reading == score)
            };
            if !evidence {
                return Err(format!(
                    "{id}: saved unit score is disconnected from typed evidence"
                ));
            }
            mins.entry(id.clone())
                .and_modify(|old| *old = old.min(*score))
                .or_insert(*score);
        }
    }
    if native_units.next().is_some() || units::join_units(&bodies, &units)? != candidate {
        return Err("saved unit candidates do not assemble to the returned text".into());
    }
    Ok(mins)
}

fn fresh_scores(
    saved: &Value,
    source: &str,
    candidate: &str,
    context: &Value,
    params: &[Param],
    pairs: &[Pair],
    sets: &BTreeMap<usize, ScoreSet<'_>>,
    declared_allow: &[String],
) -> Result<BTreeMap<String, f64>> {
    let profile = context["profile"]
        .as_str()
        .ok_or("missing native score profile")?;
    let source_hash = text_hash(source);
    let candidate_hash = text_hash(candidate);
    let mut matches = sets.values().filter(|set| {
        set.source_hash == source_hash
            && set.candidate_hash == candidate_hash
            && matches!(set.stage, "final_verification" | "final_recheck")
    });
    let first = matches
        .next()
        .filter(|set| set.stage == "final_verification")
        .ok_or("missing typed final score for the returned text")?;
    let check_scope = |set: &ScoreSet<'_>| {
        set.pairs.iter().all(|pair| {
            pair.request["state"]["context"]["scope"] == "document"
                && pair.request["state"]["context"]["audience"] == context["audience"]
        })
    };
    if !check_scope(first) {
        return Err("saved final score request has a mismatched document context".into());
    }
    let mut scores = style_scores(first, params, source, candidate, profile, declared_allow)?;
    let evidence = saved["final_recheck_readings"]
        .as_object()
        .ok_or("invalid final recheck receipts")?;
    let mut required = HashSet::new();
    for (id, score) in &scores {
        let floor = params.iter().find(|p| &p.id == id).unwrap().floor();
        let low_confidence = low_confidence(first, id);
        let local = saved["local_scores"][id]
            .as_f64()
            .ok_or("missing local score at final verification")?;
        if (score - floor).abs() < RECHECK_BAND
            || low_confidence
            || (*score < floor && floor <= local)
        {
            required.insert(id.as_str());
        }
    }
    if evidence.len() != required.len() || !evidence.keys().all(|id| required.contains(id.as_str()))
    {
        return Err("saved final rechecks do not cover the parameters requiring a repeat".into());
    }
    let mut open = BTreeMap::new();
    for (id, values) in evidence {
        let readings = values
            .as_array()
            .filter(|v| (2..=3).contains(&v.len()))
            .ok_or("invalid final recheck length")?;
        if scores.get(id).copied() != readings[0].as_f64() {
            return Err(format!(
                "{id}: final recheck is disconnected from the initial score"
            ));
        }
        open.insert(id.as_str(), vec![scores[id]]);
    }
    for set in matches {
        if set.stage != "final_recheck" || !check_scope(set) || open.is_empty() {
            return Err("unexpected final score set or extra recheck receipt".into());
        }
        let reading = style_scores(set, params, source, candidate, profile, declared_allow)?;
        let mut finish = Vec::new();
        for (&id, observed) in &mut open {
            let expected = evidence[id].as_array().unwrap();
            let value = reading[id];
            if expected.get(observed.len()).and_then(Value::as_f64) != Some(value) {
                return Err(format!(
                    "{id}: saved final recheck differs from the typed response"
                ));
            }
            observed.push(value);
            let floor = params.iter().find(|p| p.id == id).unwrap().floor();
            let (merged, more) = recheck_merge(observed, floor);
            if !more {
                if expected.len() != observed.len() {
                    return Err(format!("{id}: saved final recheck has unused responses"));
                }
                scores.insert(id.to_owned(), merged);
                finish.push(id);
            }
        }
        for id in finish {
            open.remove(id);
        }
    }
    if !open.is_empty() {
        return Err("saved final rechecks are incomplete".into());
    }
    let audit_scope = if alternatives_for(source, context)?.len() > 1 {
        "document"
    } else {
        "full"
    };
    if saved["audit_scope"] != audit_scope {
        return Err("saved final semantic audit has a mismatched document scope".into());
    }
    let first_score = first.pairs[0].ordinal;
    let first_audit = pairs[..first_score - 1]
        .iter()
        .rposition(|pair| pair.request.get("score_binding").is_some())
        .map_or(0, |index| index + 1);
    let faithful = final_audit(
        &pairs[first_audit..first_score - 1],
        source,
        candidate,
        audit_scope,
        &saved["semantic_probabilities"],
    )?;
    scores.insert(
        "faithful".into(),
        if source == candidate { 1.0 } else { faithful },
    );
    Ok(scores)
}

pub(super) fn verify_saved(
    root: &Path,
    saved: &Value,
    source: &str,
    candidate: &str,
    params: &[Param],
) -> Result<Value> {
    let metadata = &saved["metadata"];
    let context = &metadata["scoring_context"];
    battery::validate_scoring_context(context, params, true)?;
    if battery::validate_receipt_scorer(metadata, context)? != ProductionScorer::NativeRust {
        return Err("native calibration requires native production evaluator receipts".into());
    }
    replay_saved(root, saved, source, candidate, params)
}

fn replay_saved(
    root: &Path,
    saved: &Value,
    source: &str,
    candidate: &str,
    params: &[Param],
) -> Result<Value> {
    let metadata = &saved["metadata"];
    let context = &metadata["scoring_context"];
    let source_hash = text_hash(source);
    let candidate_hash = text_hash(candidate);
    let receipt = &metadata["native_final_score_receipt"];
    let returned = &saved["returned_text"];
    if metadata["source_hash"] != source_hash
        || receipt["evidence_origin"] != context["evidence_origin"]
        || receipt["source_hash"] != source_hash
        || receipt["candidate_hash"] != candidate_hash
        || returned["candidate_hash"] != candidate_hash
        || receipt["policy_hash"] != metadata["policy_hash"]
        || returned["policy_hash"] != metadata["policy_hash"]
        || metadata["schema_version"] != SCHEMA_VERSION
        || returned["complete"] != true
        || returned["final_verifier_checked"] != true
    {
        return Err("native receipt is not bound to complete final evidence for this input and returned text".into());
    }
    let execution_params: Vec<Param> = serde_json::from_value(metadata["parameters"].clone())
        .map_err(|_| "native receipt lacks the battery used to score the run")?;
    battery::validate(&execution_params, true)?;
    if battery::rubric_hash(&execution_params) != battery::rubric_hash(params) {
        return Err("native receipt was scored with a different rubric".into());
    }
    let profile = context["profile"]
        .as_str()
        .ok_or("native receipt is missing a writing profile")?;
    let allow = receipt["allow"]
        .as_array()
        .ok_or("native receipt is missing the declared allowed terms")?;
    if context["allow_hash"] != canonical_digest(&json!(allow))
        || allow.iter().any(|term| !term.is_string())
    {
        return Err("native receipt allowed terms differ from the scoring context".into());
    }
    let floors: BTreeMap<_, _> = execution_params
        .iter()
        .map(|p| (p.id.clone(), p.floor()))
        .collect();
    let policy = canonical_digest(&json!({
        "schema_version": SCHEMA_VERSION, "parameters": execution_params,
        "profile": profile, "audience": context["audience"], "allow": allow,
        "model": context["model"], "semantic_floor": preservation::AUTO_ACCEPT,
        "floors": floors, "scoring_context": context,
    }));
    if metadata["policy_hash"] != policy {
        return Err("native receipt does not match the saved scoring policy".into());
    }
    let declared_allow: Vec<_> = allow
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect();
    let pairs = load_pairs(root, metadata)?;
    let sets = score_sets(&pairs)?;
    let history = read_receipt(&root.join("history.json"))?;
    let local = local_scores(
        source,
        candidate,
        context,
        &history,
        &execution_params,
        &pairs,
        &sets,
        &declared_allow,
    )?;
    let fresh = fresh_scores(
        receipt,
        source,
        candidate,
        context,
        &execution_params,
        &pairs,
        &sets,
        &declared_allow,
    )?;
    if local != exact_scores(&receipt["local_scores"], &execution_params)?
        || fresh != exact_scores(&receipt["final_scores"], &execution_params)?
    {
        return Err("native calibration receipt scores disagree with typed evidence".into());
    }
    let combined: BTreeMap<_, _> = floors
        .keys()
        .map(|id| (id.clone(), local[id].min(fresh[id])))
        .collect();
    let exact =
        preservation::check(candidate, &preservation::Source::of(source, profile)).is_empty();
    let repeated = history["units"]
        .as_array()
        .unwrap()
        .iter()
        .all(|unit| unit["confirmed"] == true);
    let verified = evaluate(
        &json!(combined),
        &json!(floors),
        Evaluate {
            candidate,
            policy: &policy,
            exact,
            semantic: combined["faithful"] >= floors["faithful"],
            repeated,
            final_verified: true,
            bound_hash: Some(&candidate_hash),
            ..Evaluate::default()
        },
    );
    if !exact
        || &verified != returned
        || returned != &saved["final_verification"]
        || !matches!(returned["status"].as_str(), Some("PASS" | "FAIL"))
        || exact_scores(&history["final_scores"], &execution_params)? != combined
    {
        return Err(
            "saved final scores or certification flags differ from verified native evidence".into(),
        );
    }
    let events = jsonl_with(
        &read_text(&root.join("events.jsonl"))?,
        crate::observe::parse_event,
    )?;
    let final_event = events
        .iter()
        .rev()
        .find(|row| row["kind"] == "final_validation")
        .ok_or("saved native run lacks its final validation event")?;
    let final_audit = events
        .iter()
        .rev()
        .find(|row| {
            row["kind"] == "semantic_audit"
                && row["stage"] == "final_verification"
                && row["source_hash"] == source_hash
                && row["candidate_hash"] == candidate_hash
        })
        .ok_or("saved native run lacks its final semantic audit event")?;
    if final_audit["policy_hash"] != policy
        || final_audit["scope"] != receipt["audit_scope"]
        || final_audit["accepted"] != true
        || final_audit["probabilities"] != receipt["semantic_probabilities"]
    {
        return Err("saved final audit event differs from the native score receipt".into());
    }
    if verified
        .as_object()
        .unwrap()
        .iter()
        .any(|(key, value)| final_event[key] != *value)
    {
        return Err("saved final validation event differs from verified native evidence".into());
    }
    let raw_digest = canonical_digest(&json!(pairs.iter().map(|pair|
        json!({"request": pair.request, "response": pair.response, "ordinal": pair.ordinal})
    ).collect::<Vec<_>>()));
    Ok(json!({
        "served_models": metadata["served_models"],
        "typed_response_count": pairs.len(),
        "raw_evidence_digest": raw_digest,
        "native_score_receipt": {
            "schema_version": 1,
            "evaluator_adapter": NATIVE_SCORER_ORIGIN,
            "evidence_origin": context["evidence_origin"],
            "evaluator_endpoint": metadata["evaluator_endpoint"],
            "sdk_version": metadata["sdk_version"],
            "source_hash": source_hash,
            "candidate_hash": candidate_hash,
            "policy_hash": policy,
            "score_digest": canonical_digest(&json!(combined)),
            "final_evidence_digest": canonical_digest(&json!({"receipt": receipt, "verified": verified})),
        },
    }))
}

pub(super) fn verify_row(
    row: &Value,
    context: &Value,
    params: &[Param],
    base: &Path,
) -> Result<()> {
    let directory = row["evidence_directory"]
        .as_str()
        .filter(|path| !path.is_empty() && !Path::new(path).is_absolute())
        .ok_or("native evidence directory must be relative to the annotation file")?;
    let root = base.join(directory);
    let saved = read_receipt(&root.join("evaluation.json"))?;
    if saved["metadata"]["scoring_context"] != *context {
        return Err("native receipt does not use the dataset scoring context".into());
    }
    let source = fs::read_to_string(root.join("input.txt")).map_err(|error| error.to_string())?;
    let candidate = fs::read_to_string(root.join("best.txt")).map_err(|error| error.to_string())?;
    if row["original"] != source || row["text"] != candidate {
        return Err("annotation source or candidate differs from the saved native run".into());
    }
    let provenance = verify_saved(&root, &saved, &source, &candidate, params)?;
    if provenance != row["score_provenance"]
        || Value::Object(recorded_scores(&saved["returned_text"], params)?) != row["scores"]
        || row["hard_gates_pass"] != recorded_gates(&saved["returned_text"])
    {
        return Err(
            "native annotation scores, gates, or receipt digest differ from saved typed evidence"
                .into(),
        );
    }
    Ok(())
}

#[cfg(any(test, feature = "parity-fixtures"))]
pub(super) fn replay_fixture_receipt(root: &Path) -> Result<()> {
    use crate::providers::FIXTURE_JEV_ORIGIN;
    use std::net::IpAddr;

    let saved = read_receipt(&root.join("evaluation.json"))?;
    let metadata = &saved["metadata"];
    let context = &metadata["scoring_context"];
    let params = battery::installed();
    battery::validate_scoring_context(context, params, false)?;
    let endpoint = metadata["evaluator_endpoint"]
        .as_str()
        .and_then(|url| reqwest::Url::parse(url).ok())
        .ok_or("fixture receipt lacks a valid evaluator endpoint")?;
    if endpoint.scheme() != "http"
        || endpoint
            .host_str()
            .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok())
            .is_none_or(|host| !host.is_loopback())
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
        || context["evidence_origin"] != FIXTURE_JEV_ORIGIN
        || metadata["evidence_origin"] != FIXTURE_JEV_ORIGIN
        || context["evaluator_adapter"] != NATIVE_SCORER_ORIGIN
        || metadata["evaluator_adapter"] != context["evaluator_adapter"]
        || context["sdk_version"] != battery::NATIVE_SCORER_VERSION
        || metadata["sdk_version"] != context["sdk_version"]
        || metadata["requested_model"] != context["model"]
    {
        return Err("test replay accepts only explicitly marked native loopback evidence".into());
    }
    let source = fs::read_to_string(root.join("input.txt")).map_err(|error| error.to_string())?;
    let candidate = fs::read_to_string(root.join("best.txt")).map_err(|error| error.to_string())?;
    replay_saved(root, &saved, &source, &candidate, params)?;
    if verify_saved(root, &saved, &source, &candidate, params).is_ok() {
        return Err("loopback fixture escaped the production provenance check".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
