//! Find and build focused edits from diagnostic evidence.

use super::*;

fn char_slice(text: &str, start: usize, end: usize) -> Option<&str> {
    if start > end {
        return None;
    }
    let boundary = |pos| {
        text.char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .nth(pos)
    };
    text.get(boundary(start)?..boundary(end)?)
}

impl<A: EngineApi> Context<'_, A> {
    pub(super) async fn contrast_focus<'a>(
        &self,
        island: &Island,
        parent: &Entry,
        entries: &'a [Entry],
    ) -> Result<(String, Option<&'a str>)> {
        let targets = self.fixable_targets(island, parent).await?;
        if targets.is_empty() {
            return Ok((ALL_SMALL.to_owned(), None));
        }
        let labels = targets
            .iter()
            .map(|id| {
                let p = self.parameter(id);
                format!("{} ({})", p.label, p.fix)
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut sibling: Option<(&str, f64)> = None;
        for entry in entries.iter().filter(|entry| entry.text != parent.text) {
            let value: f64 = targets.iter().map(|id| entry.scores[id]).sum();
            if sibling.is_none_or(|(_, best)| value > best) {
                sibling = Some((&entry.text, value));
            }
        }
        Ok(match sibling {
            Some((text, _)) => (
                format!(
                    "The SECOND TEXT does better on: {labels} Borrow how it handles these, and change nothing else."
                ),
                Some(text),
            ),
            None => (
                format!("Fix these failing items with the smallest edits: {labels}"),
                None,
            ),
        })
    }

    pub(super) async fn edit_source(
        &self,
        attempt: &Attempt<'_>,
        island: &Island,
        parent: &Entry,
    ) -> Result<Option<EditSource>> {
        match attempt.slot.label {
            chains::LOCAL | chains::SELECT => {
                let findings = self.flagged(island, parent).await?;
                let local = attempt.slot.label == chains::LOCAL;
                if findings.is_empty() {
                    return Ok(local.then_some(EditSource::Writer(None)));
                }
                let start = attempt.key % findings.len();
                if local {
                    return Ok(Some(EditSource::Writer(Some(findings[start].clone()))));
                }
                let selected = self
                    .select_variant(
                        island,
                        parent,
                        findings
                            .iter()
                            .cycle()
                            .skip(start)
                            .take(findings.len().min(2)),
                    )
                    .await?;
                Ok(
                    selected.map(|(text, change, finding, sentence)| EditSource::Computed {
                        text,
                        change,
                        target: Some((finding, sentence)),
                    }),
                )
            }
            chains::RECOMBINE => {
                Ok(self
                    .recombine(island, parent, attempt.entries)
                    .await?
                    .map(|(text, change)| EditSource::Computed {
                        text,
                        change,
                        target: None,
                    }))
            }
            _ => Ok(Some(EditSource::Writer(None))),
        }
    }

    fn failing_judgments<'a>(&'a self, entry: &'a Entry) -> impl Iterator<Item = String> + 'a {
        failing(&entry.scores, &self.floors)
            .filter(|id| self.parameter(id).is_judged())
            .map(str::to_owned)
    }

    pub(super) async fn diagnostics(&self, island: &Island, entry: &Entry) -> Result<Vec<Value>> {
        if !self.api.supports_diagnosis() {
            return Ok(Vec::new());
        }
        let failing: Vec<_> = self.failing_judgments(entry).collect();
        if failing.is_empty() {
            return Ok(Vec::new());
        }
        let context = self.context_for(island, None)?;
        let key = (
            island.key.clone(),
            text_hash(&entry.text),
            canonical_digest(&context),
        );
        let task = locked(&self.diagnosis)
            .entry(key.clone())
            .or_default()
            .clone();
        let result = task.get_or_init(|| async {
            // Start shared diagnosis after the ready attempts have registered as waiters.
            yield_to_round().await;
            let allow = self.allow(&island.source);
            let value = self.jev_call("diagnose", "search", json!({
                "unit": island.key, "candidate_hash": key.1, "parameters": failing.len(),
            }), async {
                self.api.diagnose(ScoreRequest {
                    text: &entry.text, original: &island.source.text, profile: &self.config.profile,
                    allow: &allow, context: &context, stage: "search", shuffle_seed: None,
                }, &failing).await.map(|value| value.unwrap_or_default())
            }).await?;
            for item in &value {
                let bounded = span_bounds(item).and_then(|(start, end)|
                    (start < end).then(|| char_slice(&entry.text, start, end)).flatten());
                if bounded.is_none() || bounded != item["text"].as_str() {
                    return Err(EngineError::evaluation("Diagnostic evidence is not bound to an exact candidate span"));
                }
            }
            self.state.event("diagnostic_evidence", json!({
                "candidate_hash": key.1, "policy_hash": self.policy, "context_hash": key.2, "findings": value
            }));
            Ok(value)
        }).await;
        match result {
            Ok(value) => Ok(value.clone()),
            Err(error) if error.kind == "CostUnavailable" => Err(error.clone()),
            Err(error) => {
                let mut cache = locked(&self.diagnosis);
                if cache.get(&key).is_some_and(|old| Arc::ptr_eq(old, &task)) {
                    cache.remove(&key);
                    self.state.log(
                        format!(
                            "  span diagnosis failed ({}); writing without it",
                            error.kind
                        ),
                        "yellow",
                    );
                    self.state.event("diagnostic_error", json!({
                        "candidate_hash": key.1, "context_hash": key.2, "error": error.reason(200)
                    }));
                }
                Ok(Vec::new())
            }
        }
    }

    async fn fixable_targets(&self, island: &Island, entry: &Entry) -> Result<Vec<String>> {
        let mut failing: Vec<_> = self.failing_judgments(entry).collect();
        if !self.api.supports_fixability() {
            failing.sort_by(|a, b| {
                (self.floors[b] - entry.scores[b]).total_cmp(&(self.floors[a] - entry.scores[a]))
            });
            failing.truncate(3);
            return Ok(failing);
        }
        let key = (island.key.clone(), entry.text.clone());
        let task = locked(&self.fixes).entry(key.clone()).or_default().clone();
        let result = task
            .get_or_init(|| async {
                yield_to_round().await;
                let context = self.context_for(island, None)?;
                let allow = self.allow(&island.source);
                let data = self
                    .jev_call(
                        "fixability",
                        "search",
                        json!({
                            "unit": island.key, "candidate_hash": text_hash(&entry.text)
                        }),
                        async {
                            let editable = preservation::editable_view(&entry.text);
                            self.api
                                .fixability(
                                    ScoreRequest {
                                        text: &editable,
                                        original: &island.source.text,
                                        profile: &self.config.profile,
                                        allow: &allow,
                                        context: &context,
                                        stage: "search",
                                        shuffle_seed: None,
                                    },
                                    &failing,
                                )
                                .await
                                .map(|value| value.unwrap_or_default())
                        },
                    )
                    .await?;
                let priority = |id: &str| {
                    (self.floors[id] - entry.scores[id]) * data.get(id).copied().unwrap_or(0.5)
                };
                failing.sort_by(|a, b| priority(b).total_cmp(&priority(a)));
                failing.truncate(3);
                Ok(failing)
            })
            .await;
        if result.is_err() {
            let mut cache = locked(&self.fixes);
            if cache.get(&key).is_some_and(|old| Arc::ptr_eq(old, &task)) {
                cache.remove(&key);
            }
        }
        result.clone()
    }

    async fn flagged(&self, island: &Island, entry: &Entry) -> Result<Vec<Value>> {
        let belief = |value: &Value| value["violation_probability"].as_f64().unwrap_or_default();
        let mut spans = IndexMap::new();
        for evidence in self.diagnostics(island, entry).await? {
            let key = span_bounds(&evidence).expect("bound diagnostic span");
            if spans
                .get(&key)
                .is_none_or(|prior| belief(&evidence) > belief(prior))
            {
                spans.insert(key, evidence);
            }
        }
        let mut ordered: Vec<_> = spans.into_values().collect();
        ordered.sort_by(|a, b| belief(b).total_cmp(&belief(a)));
        Ok(ordered)
    }

    pub(super) async fn chain(
        &self,
        name: &str,
        island: &Island,
        state: &Value,
        questions: &Map<String, Value>,
    ) -> Result<Option<Map<String, Value>>> {
        if !self.api.supports_chains() {
            return Ok(None);
        }
        self.jev_call(
            name,
            "search",
            json!({"unit": island.key, "questions": questions.len()}),
            self.api.chain(state, questions),
        )
        .await
        .map(Some)
    }

    async fn select_variant(
        &self,
        island: &Island,
        parent: &Entry,
        targets: impl Iterator<Item = &Value>,
    ) -> Result<Option<(String, String, Value, String)>> {
        let allow = self
            .config
            .allow
            .union(&island.source.allow())
            .cloned()
            .collect();
        for target in targets {
            let sentence = str_field(target, "text");
            let options = chains::variants(sentence, &allow);
            if options.is_empty() {
                continue;
            }
            let (state, questions) = chains::select_questions(sentence, &options);
            let Some(answers) = self.chain("select", island, &state, &questions).await? else {
                return Ok(None);
            };
            let mut keep = Vec::new();
            for name in options.keys() {
                if chains::noul(&answers, &format!("keeps__{name}"))? >= chains::KEEPS_CLAIMS_MIN {
                    keep.push(name);
                }
            }
            if keep.is_empty() {
                continue;
            }
            let names = options.keys().cloned().collect::<Vec<_>>();
            let plain = chains::choice(&answers, "plainest", &names)?;
            let name = keep
                .into_iter()
                .rev()
                .max_by(|a, b| plain[*a].total_cmp(&plain[*b]))
                .unwrap();
            let (start, end) = span_bounds(target).expect("bound diagnostic span");
            let rewritten = &options[name];
            return Ok(Some((
                chains::splice(&parent.text, start, end, rewritten),
                format!(
                    "Picked the {} version of a sentence flagged for {}.",
                    name.replace('_', " "),
                    self.parameter(str_field(target, "parameter_id")).label
                ),
                target.clone(),
                rewritten.clone(),
            )));
        }
        Ok(None)
    }

    async fn recombine(
        &self,
        island: &Island,
        parent: &Entry,
        entries: &[Entry],
    ) -> Result<Option<(String, String)>> {
        let other: Vec<_> = entries
            .iter()
            .filter(|entry| entry.text != parent.text)
            .map(|entry| entry.text.clone())
            .collect();
        let mut alternatives = chains::alternatives(&parent.text, &other, &self.config.profile);
        alternatives.truncate(12);
        let failing: Vec<_> = self.failing_judgments(parent).take(6).collect();
        if alternatives.is_empty() || failing.is_empty() {
            return Ok(None);
        }
        let spans = spec::sentence_spans(&parent.text, true);
        let indices: BTreeSet<_> = alternatives
            .iter()
            .map(|alternative| alternative.index)
            .collect();
        let mut sentences: IndexMap<_, _> = indices
            .into_iter()
            .map(|index| (format!("current_{index}"), spans[index].text.clone()))
            .collect();
        sentences.extend(
            alternatives
                .iter()
                .enumerate()
                .map(|(index, alternative)| (format!("version_{index}"), alternative.text.clone())),
        );
        let defects = failing
            .iter()
            .map(|id| (id.clone(), chains::defect_of(self.parameter(id))))
            .collect();
        let (state, questions) = chains::sentence_defect_questions(&sentences, &defects);
        let Some(answers) = self.chain("recombine", island, &state, &questions).await? else {
            return Ok(None);
        };
        let mut load = HashMap::new();
        for name in sentences.keys() {
            let mut sum = 0.0;
            for id in defects.keys() {
                sum += chains::noul(&answers, &format!("{name}__{id}"))?;
            }
            load.insert(name.clone(), sum);
        }
        let mut best = IndexMap::new();
        for (index, alternative) in alternatives.iter().enumerate() {
            let gain =
                load[&format!("current_{}", alternative.index)] - load[&format!("version_{index}")];
            let current = best.entry(alternative.index).or_insert((0.0, alternative));
            if gain >= chains::RECOMBINE_GAIN && gain > current.0 {
                *current = (gain, alternative);
            }
        }
        let mut picked: Vec<_> = best
            .into_values()
            .filter_map(|(gain, alternative)| (gain > 0.0).then_some(alternative))
            .collect();
        picked.sort_by_key(|item| std::cmp::Reverse(item.start));
        if picked.is_empty() {
            return Ok(None);
        }
        let mut text = parent.text.clone();
        for version in &picked {
            text = chains::splice(&text, version.start, version.end, &version.text);
        }
        Ok(Some((
            text,
            format!(
                "Recombined {} sentence{} from other archive texts that Jev flagged for fewer defects.",
                picked.len(),
                if picked.len() == 1 { "" } else { "s" }
            ),
        )))
    }

    pub(super) async fn lost_clauses(
        &self,
        island: &Island,
        passage: &str,
        rewritten: &str,
    ) -> Result<Vec<String>> {
        let mut taken = BTreeSet::new();
        let mut remaining: IndexMap<_, _> = chains::clauses(passage)
            .into_iter()
            .map(|clause| (chains::slug(&clause, &mut taken), clause))
            .collect();
        let mut lost = Vec::new();
        for _ in 0..chains::MAX_LOST_CLAUSES {
            if remaining.is_empty() {
                break;
            }
            let (state, mut questions) =
                chains::lost_clause_questions(passage, rewritten, &remaining);
            if remaining.len() == 1 {
                questions.shift_remove("which_missing");
            }
            let Some(answers) = self
                .chain("lost_clause", island, &state, &questions)
                .await?
            else {
                break;
            };
            if chains::noul(&answers, "any_missing")? < chains::MISSING_MIN {
                break;
            }
            let choice = if remaining.len() == 1 {
                0
            } else {
                let keys: Vec<_> = remaining.keys().cloned().collect();
                let probs = chains::choice(&answers, "which_missing", &keys)?;
                keys.iter()
                    .enumerate()
                    .rev()
                    .max_by(|(_, a), (_, b)| probs[*a].total_cmp(&probs[*b]))
                    .unwrap()
                    .0
            };
            lost.push(remaining.shift_remove_index(choice).unwrap().1);
        }
        Ok(lost)
    }
}
