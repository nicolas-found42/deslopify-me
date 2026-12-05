//! Replay unit selection and fresh document scores from typed evidence.

use super::*;

pub(super) struct ScoreReplay<'a> {
    pub(super) units: Vec<units::Unit>,
    pub(super) audience: &'a Value,
    pub(super) profile: &'a str,
    pub(super) params: &'a [Param],
    pub(super) declared_allow: &'a [String],
    pub(super) pairs: &'a [Pair],
    pub(super) sets: BTreeMap<usize, ScoreSet<'a>>,
    pub(super) version: Version,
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

    pub(super) fn local_scores(
        &self,
        candidate: &str,
        history: &Value,
    ) -> Result<BTreeMap<String, f64>> {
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

    pub(super) fn fresh_scores(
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
