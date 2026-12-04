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
        evaluation::{Evaluate, SCHEMA_VERSION, evaluate},
    },
    engine::{AuditRechecks, LOW_CONFIDENCE, Rechecks, Scores, StyleScore, StyleStage},
    payload::Version,
    preservation,
    providers::{
        ScoreRequest, StyleAnswers, StyleQuestions, TypedAudit, production_answer_options,
        score_passages,
    },
    units,
};

#[cfg(test)]
use crate::providers::production_questions;

use super::{
    Result,
    evidence::{check_answer, recorded_gates, recorded_scores, saved_questions},
    jsonl_with, read_text, served_models, text_hash,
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

fn load_pairs(root: &Path, metadata: &Value, version: Version) -> Result<Vec<Pair>> {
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
                || !version.matches_receipt(&request)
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
            let questions = saved_questions(
                &request,
                &response,
                "saved native request lacks typed questions",
            )?;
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
                        let levels = battery::evaluation::question_levels(question)
                            .ok_or("saved native Score request lacks level definitions")?;
                        check_answer(id, answer, kind, &levels)?;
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
                .filter(|s| battery::is_digest_text(s))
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

#[derive(Default)]
struct StyleRound {
    scores: BTreeMap<String, f64>,
    low_confidence: HashSet<String>,
}

fn style_scores(
    set: &ScoreSet<'_>,
    params: &[Param],
    source: &str,
    candidate: &str,
    profile: &str,
    declared_allow: &[String],
    version: Version,
) -> Result<StyleRound> {
    if set.source_hash != text_hash(source) || set.candidate_hash != text_hash(candidate) {
        return Err("saved style request does not match source and candidate".into());
    }
    let mut allowed = preservation::Source::for_payload(source, profile, version).allow();
    allowed.extend(declared_allow.iter().cloned());
    let allowed: Vec<_> = allowed.into_iter().collect();
    let plan = StyleQuestions::production_for_payload(
        params,
        ScoreRequest {
            text: candidate,
            original: source,
            profile,
            allow: &allowed,
            stage: set.stage,
            ..Default::default()
        },
        version,
    );
    let allowed = json!(allowed);
    let findings = json!(plan.findings);
    let source_views = crate::spec::ScoringViews::for_payload(source, version);
    let mut answers = StyleAnswers::default();
    let mut seen = HashSet::new();
    for pair in &set.pairs {
        let state = &pair.request["state"];
        if state["profile"] != profile
            || state["allowed_terms"] != allowed
            || state["candidate_findings"] != findings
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
                .find(|p| p.id == pid && p.is_judged())
                .ok_or_else(|| format!("{pid}: unknown parameter in saved style evidence"))?;
            let (text, original) = score_passages(pid, &plan.views, &source_views);
            let original_matches = match original {
                Some(original) => state["original"] == original,
                None => state.get("original").is_none(),
            };
            if state["text"] != text || !original_matches {
                return Err(format!(
                    "{pid}: saved style request evaluated different text"
                ));
            }
            let occurrence = key != pid;
            if occurrence && (param.aggregate != "worst_occurrence" || param.kind != "hybrid") {
                return Err(format!("{pid}: unexpected occurrence evidence"));
            }
            if !occurrence && plan.questions.get(pid) != Some(question) {
                return Err(format!(
                    "{pid}: native score question differs from its saved rubric"
                ));
            }
            if occurrence && plan.questions.get(key) != Some(question) {
                return Err(format!(
                    "{pid}: occurrence answer lacks its matching finding or question"
                ));
            }
            answers.add(
                pid,
                question,
                &pair.response["answers"][key],
                production_answer_options(param),
            )?;
        }
    }
    if plan
        .questions
        .iter()
        .any(|(key, q)| q["instructions"].get("finding").is_some() && !seen.contains(key))
    {
        return Err("saved style score set omitted mandatory occurrence answers".into());
    }
    if params.iter().any(|p| p.id == "heading_style")
        && preservation::headings_unchanged_for_payload(source, candidate, version)
    {
        if answers
            .records
            .insert("heading_style".into(), json!({"score":1.0}))
            .is_some()
        {
            return Err(
                "saved style evidence replaced the exact heading check with a judgment".into(),
            );
        }
    }
    for param in params.iter().filter(|p| p.is_judged()) {
        if !answers.records.contains_key(&param.id) {
            return Err(format!("{}: missing typed style evidence", param.id));
        }
    }
    let mut round = StyleRound::default();
    for (id, record) in answers.finish() {
        if record["confidence"]
            .as_f64()
            .is_some_and(|value| value < LOW_CONFIDENCE)
        {
            round.low_confidence.insert(id.clone());
        }
        round
            .scores
            .insert(id, record["score"].as_f64().expect("validated score"));
    }
    Ok(round)
}

fn semantic_values(
    pairs: &[Pair],
    source: &str,
    candidate: &str,
    scope: &str,
    allow: &[String],
    version: Version,
) -> Result<BTreeMap<String, Vec<f64>>> {
    let mut values = BTreeMap::<String, Vec<f64>>::new();
    let plan = TypedAudit::for_payload(source, candidate, scope, allow, version)?;
    for (state, questions) in plan.requests {
        for (id, expected_question) in questions {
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
    let mut rechecks =
        AuditRechecks::start(&audit).ok_or("saved semantic evidence failed its mandatory floor")?;
    for shot in 1..shots {
        if !rechecks.needs_reply() {
            return Err("saved semantic evidence contains unused replies".into());
        }
        rechecks = rechecks.with_reply(|id| Ok(values[id][shot]))?;
    }
    rechecks
        .finish(&mut audit)
        .ok_or("saved semantic audit is missing a mandatory repeat or tiebreaker")?;
    if let (false, problems) = audit.verdict() {
        return Err(format!(
            "saved semantic evidence failed the mandatory checks: {}",
            problems.join("; ")
        ));
    }
    Ok(audit)
}

fn minimum_preservation(audit: &preservation::Audit) -> Result<f64> {
    audit
        .checked_entries()
        .filter_map(|(_, value)| value.as_f64())
        .min_by(f64::total_cmp)
        .ok_or_else(|| "saved native run lacks mandatory semantic checks".into())
}

fn alternatives_for(source: &str, context: &Value, version: Version) -> Result<Vec<units::Unit>> {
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
    units::split_for_payload(source, words, version).map_err(str::to_owned)
}

fn exact_scores(value: &Value, params: &[Param]) -> Result<BTreeMap<String, f64>> {
    battery::evaluation::collect_scores(value, params.iter().map(|p| p.id.as_str()))
}

fn style_recheck_inputs<'a>(round: &'a StyleRound, params: &[Param]) -> Vec<StyleScore<'a>> {
    round
        .scores
        .iter()
        .map(|(id, &value)| StyleScore {
            id,
            value,
            floor: params
                .iter()
                .find(|p| &p.id == id)
                .expect("verified style parameter")
                .floor(),
            judged: true, // style_scores has already selected the judged parameters.
            low_confidence: round.low_confidence.contains(id),
        })
        .collect()
}

fn replay_unit_style(
    sets: &[&ScoreSet<'_>],
    source: &str,
    candidate: &str,
    profile: &str,
    declared_allow: &[String],
    params: &[Param],
    version: Version,
) -> Result<BTreeMap<String, f64>> {
    let (initial, remaining) = sets
        .split_first()
        .filter(|(initial, _)| initial.stage == "search")
        .ok_or("saved unit lacks its first typed score set")?;
    let mut round = style_scores(
        initial,
        params,
        source,
        candidate,
        profile,
        declared_allow,
        version,
    )?;
    let repeat =
        |sets: &[&ScoreSet<'_>], mut rechecks: Rechecks, round: &mut StyleRound| -> Result<()> {
            for set in sets {
                if !rechecks.needs_reply() {
                    return Err("saved unit has unexpected repeatability scoring requests".into());
                }
                let typed = style_scores(
                    set,
                    params,
                    source,
                    candidate,
                    profile,
                    declared_allow,
                    version,
                )?;
                rechecks.record(|id| typed.scores[id]);
                round.low_confidence = typed.low_confidence;
            }
            rechecks
                .finish(|id, value| *round.scores.get_mut(id).unwrap() = value)
                .ok_or("saved unit repeatability scoring requests are incomplete")?;
            Ok(())
        };
    let search_end = remaining
        .iter()
        .take_while(|set| set.stage == "search_recheck")
        .count();
    let (search, repeated) = remaining.split_at(search_end);
    if repeated.iter().any(|set| set.stage != "repeatability") {
        return Err("saved unit mixes repeatability and unrelated style requests".into());
    }
    let search_plan = if source == candidate {
        Rechecks::default()
    } else {
        Rechecks::for_style(StyleStage::Search, &style_recheck_inputs(&round, params))
    };
    repeat(search, search_plan, &mut round)?;
    let repeatability = Rechecks::for_style(
        StyleStage::Repeatability,
        &style_recheck_inputs(&round, params),
    );
    repeat(repeated, repeatability, &mut round)?;
    Ok(round.scores)
}

struct ScoreReplay<'a> {
    units: Vec<units::Unit>,
    audience: &'a Value,
    profile: &'a str,
    params: &'a [Param],
    declared_allow: &'a [String],
    pairs: &'a [Pair],
    sets: BTreeMap<usize, ScoreSet<'a>>,
    version: Version,
}

impl ScoreReplay<'_> {
    fn audit(
        &self,
        pairs: &[Pair],
        source: &str,
        candidate: &str,
        scope: &str,
    ) -> Result<preservation::Audit> {
        let mut allowed =
            preservation::Source::for_payload(source, self.profile, self.version).allow();
        allowed.extend(self.declared_allow.iter().cloned());
        let allow: Vec<_> = allowed.into_iter().collect();
        replay_audit(semantic_values(
            pairs,
            source,
            candidate,
            scope,
            &allow,
            self.version,
        )?)
    }

    fn local_scores(&self, candidate: &str, history: &Value) -> Result<BTreeMap<String, f64>> {
        let units = &self.units;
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
            let scores = exact_scores(&row["scores"], self.params)?;
            let candidate_hash = text_hash(text);
            let source_hash = text_hash(&unit.text);
            let unit_sets: Vec<_> = self
                .sets
                .values()
                .filter(|set| {
                    set.source_hash == source_hash
                        && set.candidate_hash == candidate_hash
                        && matches!(set.stage, "search" | "search_recheck" | "repeatability")
                        && set.pairs.iter().all(|pair| {
                            pair.request["state"]["context"]["unit_index"] == index
                                && pair.request["state"]["context"]["unit_count"] == units.len()
                                && pair.request["state"]["context"]["audience"] == *self.audience
                        })
                })
                .collect();
            let observed = replay_unit_style(
                &unit_sets,
                &unit.text,
                text,
                self.profile,
                self.declared_allow,
                self.params,
                self.version,
            )?;
            for (id, score) in &scores {
                let evidence = if id == "faithful" {
                    if text == unit.text {
                        *score == 1.0
                    } else {
                        let first_style_request = unit_sets[0].pairs[0].ordinal;
                        let before_scoring = &self.pairs[..first_style_request - 1];
                        let audit = self.audit(before_scoring, &unit.text, text, "full")?;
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
        if native_units.next().is_some() || units::join_units(&bodies, units)? != candidate {
            return Err("saved unit candidates do not assemble to the returned text".into());
        }
        Ok(mins)
    }

    fn fresh_scores(
        &self,
        source: &str,
        candidate: &str,
        saved: &Value,
    ) -> Result<BTreeMap<String, f64>> {
        let source_hash = text_hash(source);
        let candidate_hash = text_hash(candidate);
        let mut matches = self.sets.values().filter(|set| {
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
                    && pair.request["state"]["context"]["audience"] == *self.audience
            })
        };
        if !check_scope(first) {
            return Err("saved final score request has a mismatched document context".into());
        }
        let read_scores = |set: &ScoreSet<'_>| {
            style_scores(
                set,
                self.params,
                source,
                candidate,
                self.profile,
                self.declared_allow,
                self.version,
            )
        };
        let round = read_scores(first)?;
        let evidence = saved["final_recheck_readings"]
            .as_object()
            .ok_or("invalid final recheck receipts")?;
        let local = round
            .scores
            .keys()
            .map(|id| {
                let value = saved["local_scores"][id]
                    .as_f64()
                    .ok_or("missing local score at final verification")?;
                Ok((id.clone(), value))
            })
            .collect::<Result<Scores>>()?;
        let mut rechecks = Rechecks::for_style(
            StyleStage::Document(&local),
            &style_recheck_inputs(&round, self.params),
        );
        let mut scores = round.scores;
        if evidence.len() != rechecks.ids().len()
            || !rechecks.ids().all(|id| evidence.contains_key(id))
        {
            return Err(
                "saved final rechecks do not cover the parameters requiring a repeat".into(),
            );
        }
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
        }
        for set in matches {
            if set.stage != "final_recheck" || !check_scope(set) || !rechecks.needs_reply() {
                return Err("unexpected final score set or extra recheck receipt".into());
            }
            let reading = read_scores(set)?;
            // Report faults in saved receipts in parameter order.
            let mut pending: Vec<_> = rechecks.pending().collect();
            pending.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (id, row) in pending {
                let expected = evidence[id].as_array().unwrap();
                let value = reading.scores[id];
                if expected.get(row.len()).and_then(Value::as_f64) != Some(value) {
                    return Err(format!(
                        "{id}: saved final recheck differs from the typed response"
                    ));
                }
                row.push(value);
                if !row.needs_reply() && row.len() != expected.len() {
                    return Err(format!("{id}: saved final recheck has unused responses"));
                }
            }
        }
        rechecks
            .finish(|id, value| *scores.get_mut(id).unwrap() = value)
            .ok_or("saved final rechecks are incomplete")?;
        let audit_scope = if self.units.len() > 1 {
            "document"
        } else {
            "full"
        };
        if saved["audit_scope"] != audit_scope {
            return Err("saved final semantic audit has a mismatched document scope".into());
        }
        let first_score = first.pairs[0].ordinal;
        let first_audit = self.pairs[..first_score - 1]
            .iter()
            .rposition(|pair| pair.request.get("score_binding").is_some())
            .map_or(0, |index| index + 1);
        let audit = self.audit(
            &self.pairs[first_audit..first_score - 1],
            source,
            candidate,
            audit_scope,
        )?;
        if saved["semantic_probabilities"].as_object() != Some(&audit.probabilities) {
            return Err(
                "saved final semantic probabilities disagree with the typed replies".into(),
            );
        }
        let faithful = minimum_preservation(&audit)?;
        scores.insert(
            "faithful".into(),
            if source == candidate { 1.0 } else { faithful },
        );
        Ok(scores)
    }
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
    let version = Version::from_context(context)?;
    let source_hash = text_hash(source);
    let candidate_hash = text_hash(candidate);
    let receipt = &metadata["native_final_score_receipt"];
    let returned = &saved["returned_text"];
    if !version.matches_receipt(metadata) || !version.matches_receipt(receipt) {
        return Err("native receipt payload version disagrees with its scoring context".into());
    }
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
    let declared_allow: Vec<_> = allow
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect();
    let policy =
        battery::evaluation::policy_hash(&execution_params, context, &declared_allow, &floors);
    if metadata["policy_hash"] != policy {
        return Err("native receipt does not match the saved scoring policy".into());
    }
    let pairs = load_pairs(root, metadata, version)?;
    let sets = score_sets(&pairs)?;
    let history = read_receipt(&root.join("history.json"))?;
    let replay = ScoreReplay {
        units: alternatives_for(source, context, version)?,
        audience: &context["audience"],
        profile,
        params: &execution_params,
        declared_allow: &declared_allow,
        pairs: &pairs,
        sets,
        version,
    };
    let local = replay.local_scores(candidate, &history)?;
    let fresh = replay.fresh_scores(source, candidate, receipt)?;
    if local != exact_scores(&receipt["local_scores"], &execution_params)?
        || fresh != exact_scores(&receipt["final_scores"], &execution_params)?
    {
        return Err("native calibration receipt scores disagree with typed evidence".into());
    }
    let combined: BTreeMap<_, _> = floors
        .keys()
        .map(|id| (id.clone(), local[id].min(fresh[id])))
        .collect();
    let baseline = preservation::Source::for_payload(source, profile, version);
    let exact = preservation::check_for_payload(candidate, &baseline, version).is_empty();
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
    let event_path = root.join("events.jsonl");
    let events = jsonl_with(&read_text(&event_path)?, crate::json::parse_event)?;
    crate::json::validate_run_event_version(&events)
        .map_err(|error| format!("{}: {error}", event_path.display()))?;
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

fn saved_texts(root: &Path) -> Result<(String, String)> {
    let read = |name| fs::read_to_string(root.join(name)).map_err(|error| error.to_string());
    Ok((read("input.txt")?, read("best.txt")?))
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
    let (source, candidate) = saved_texts(&root)?;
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
        || !crate::providers::is_local_fixture_url(&endpoint)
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
    let (source, candidate) = saved_texts(root)?;
    replay_saved(root, &saved, &source, &candidate, params)?;
    if verify_saved(root, &saved, &source, &candidate, params).is_ok() {
        return Err("loopback fixture escaped the production provenance check".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
