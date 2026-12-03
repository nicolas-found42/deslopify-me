use super::*;
use crate::chains;
use prompts::{ALL_SMALL, CONTRAST, CROSS, Slot, local_prompt, prompt, repair, string};

pub(super) struct Attempt<'a> {
    pub island: usize,
    pub entries: &'a [Entry],
    pub slot: Slot,
    pub key: usize,
}

impl Attempt<'_> {
    pub(super) fn candidate(&self, island: &Island) -> Candidate {
        Candidate::new(
            self.key,
            self.slot.focus,
            &self.slot.model,
            self.slot.label,
            self.slot.parent,
            &island.name,
        )
    }
}

pub(super) struct AttemptResult {
    pub island: usize,
    pub candidate: Candidate,
    pub outcome: String,
    pub retry: Option<f64>,
}

pub(super) struct Round {
    pub iteration: usize,
    lost_budget: Mutex<HashMap<usize, usize>>,
}

impl Round {
    pub fn new(iteration: usize, active: &[usize], lost_checks: usize) -> Self {
        Self {
            iteration,
            lost_budget: Mutex::new(active.iter().map(|index| (*index, lost_checks)).collect()),
        }
    }

    fn allow_loss_check(&self, index: usize) -> bool {
        let mut budget = locked(&self.lost_budget);
        let left = budget.entry(index).or_default();
        if *left == 0 {
            return false;
        }
        *left -= 1;
        true
    }
}

struct ActiveAttempt<'a> {
    state: &'a RunState,
    attempt: &'a Attempt<'a>,
    island: &'a Island,
    iteration: usize,
    result: &'a mut AttemptResult,
    record: Map<String, Value>,
    stages: IndexMap<&'static str, f64>,
    begun: f64,
    mark: f64,
    finished: bool,
}

impl<'a> ActiveAttempt<'a> {
    fn new(
        state: &'a RunState,
        attempt: &'a Attempt<'a>,
        island: &'a Island,
        iteration: usize,
        result: &'a mut AttemptResult,
    ) -> Self {
        let begun = state.now();
        Self {
            state,
            attempt,
            island,
            iteration,
            result,
            record: Map::new(),
            stages: IndexMap::new(),
            begun,
            mark: begun,
            finished: false,
        }
    }

    fn lap(&mut self, step: &'static str) {
        let now = self.state.now();
        let elapsed = self.stages.entry(step).or_default();
        *elapsed = round(*elapsed + now - self.mark, 2);
        self.mark = now;
    }

    fn status(&mut self, value: &str) {
        self.result.candidate.change_status(value);
        self.state.update_candidate(&self.result.candidate);
    }

    fn rejected(&mut self, state: &str, outcome: &str, reason: impl Into<String>) {
        self.result.candidate.reason = reason.into();
        self.result.outcome = outcome.into();
        self.status(state);
    }

    fn emit(&mut self) {
        self.result.candidate.ended = Some(self.state.now());
        self.lap("after");
        self.state.update_candidate(&self.result.candidate);
        let candidate = &self.result.candidate;
        let slot = &self.attempt.slot;
        let mut event = json!({
            "iteration": self.iteration, "k": candidate.k, "unit": self.island.key,
            "model": slot.model, "focus": slot.label, "temp": round(slot.temp, 2), "parent": slot.parent,
            "seconds": round(candidate.ended.unwrap() - self.begun, 2), "stages": self.stages,
            "n_fail": candidate.n_fail, "reason": prefix(&candidate.reason, 300)
        });
        let details = event.as_object_mut().unwrap();
        details.insert("outcome".into(), json!(self.result.outcome));
        details.extend(std::mem::take(&mut self.record));
        self.state.event("try", event);
        self.finished = true;
    }
}

impl Drop for ActiveAttempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.result.outcome = "cancelled".into();
            self.emit();
        }
    }
}

async fn yield_to_round() {
    let mut pending = true;
    std::future::poll_fn(move |context| {
        if std::mem::take(&mut pending) {
            context.waker().wake_by_ref();
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
}

fn set_fields(target: &mut Map<String, Value>, fields: Value) {
    if let Value::Object(fields) = fields {
        target.extend(fields);
    }
}

fn timing(state: &RunState, model: &str, reply: &Reply) {
    if let Some(timing) = &reply.timing
        && let Some(writer) = state.lock().model_stats.get_mut(model)
    {
        writer.timed += 1;
        writer.ttft_s += timing.ttft;
        writer.lat_s += timing.latency;
        writer.lat_max = writer.lat_max.max(timing.latency);
        if let Some(tokens) = timing.tokens.filter(|tokens| *tokens != 0) {
            writer.tok += tokens;
            writer.gen_s += (timing.latency - timing.ttft).max(0.0);
        }
    }
}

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

fn span_bounds(value: &Value) -> Option<(usize, usize)> {
    Some((
        value["start"].as_u64()? as usize,
        value["end"].as_u64()? as usize,
    ))
}

impl<A: EngineApi> Context<'_, A> {
    pub(super) async fn attempt(
        &self,
        plan: &Attempt<'_>,
        island: &Island,
        round: &Round,
    ) -> Result<AttemptResult> {
        let mut outcome = AttemptResult {
            island: plan.island,
            candidate: plan.candidate(island),
            outcome: "unknown".into(),
            retry: None,
        };
        let mut attempt =
            ActiveAttempt::new(self.state, plan, island, round.iteration, &mut outcome);
        let tag = format!(
            "{} {}{}",
            plan.key + 1,
            super::super::short(&plan.slot.model),
            if island.name.is_empty() {
                String::new()
            } else {
                format!(" {}", island.name)
            }
        );
        let result = self.try_edit(&mut attempt, round, &tag).await;
        if let Err(error) = &result
            && error.kind != "CostUnavailable"
        {
            let reason = format!("{}: {}", error.kind, prefix(&error.message, 90));
            attempt.rejected("error", "engine_error", &reason);
            attempt
                .record
                .insert("engine_error".into(), error.event_data());
            self.state.count("errors", 1);
            self.state
                .log(format!("  try {tag} error: {reason}"), "red");
        }
        attempt.emit();
        drop(attempt);
        if let Err(error) = result
            && error.kind == "CostUnavailable"
        {
            return Err(error);
        }
        self.state.check_events()?;
        Ok(outcome)
    }

    async fn generate(
        &self,
        task: &mut ActiveAttempt<'_>,
        prompt: &str,
        count: bool,
    ) -> Result<Option<Reply>> {
        self.state.check_events()?;
        let slot = &task.attempt.slot;
        let _model = match self.model_sems.get(&slot.model) {
            Some(limit) => Some(limit.acquire().await.expect("model semaphore still open")),
            None => None,
        };
        let _writer = self
            .writer_sem
            .acquire()
            .await
            .expect("writer semaphore still open");
        if count {
            task.lap("queue");
            if locked(&self.breaker).tripped.contains(&slot.model) {
                return Ok(None);
            }
            task.result.candidate.started = Some(self.state.now());
            task.status("generating");
            self.state.count("tries", 1);
            if let Some(writer) = self.state.lock().model_stats.get_mut(&slot.model) {
                writer.tries += 1;
            }
        }
        self.state.clear_stream(task.attempt.key);
        let state = self.state.clone();
        let k = task.attempt.key;
        let sink: StreamSink = Arc::new(move |fragment| state.stream(k, fragment));
        let reply = self
            .api
            .rewrite(&slot.model, prompt, slot.temp, sink)
            .await?;
        self.state
            .add_cost(check_cost(reply.cost, true)?, Some(&slot.model));
        timing(self.state, &slot.model, &reply);
        if count {
            locked(&self.breaker).streak.insert(slot.model.clone(), 0);
        }
        Ok(Some(reply))
    }

    fn writer_failure(&self, task: &mut ActiveAttempt<'_>, error: &EngineError, tag: &str) {
        let model = &task.attempt.slot.model;
        let class = error.classification();
        task.lap("writer");
        if let Some(writer) = self.state.lock().model_stats.get_mut(model) {
            writer.errors += 1;
        }
        self.state.count("errors", 1);
        task.rejected("error", &format!("writer_{class}"), error.reason(80));
        task.record
            .insert("writer_error".into(), error.event_data());
        let short = super::super::short(model);
        match class {
            "fatal" => {
                let mut breaker = locked(&self.breaker);
                if breaker.tripped.insert(model.clone()) {
                    let why = error.reason(140);
                    breaker.skipped.insert(model.clone(), why.clone());
                    self.trip(model, "fatal_error", error);
                    self.state.log(
                        format!(
                            "  {short} cannot be used, skipping it for the rest of the run: {why}"
                        ),
                        "red",
                    );
                }
            }
            "transient" => {
                self.state.count("transient", 1);
                task.result.retry = error.retry_after();
                self.state.log(
                    format!("  try {tag} {}, will retry in the next round", error.kind),
                    "dim",
                );
            }
            _ => {
                self.state.log(
                    format!("  try {tag} error: {}", task.result.candidate.reason),
                    "red",
                );
                if locked(&self.breaker).failed(self.config, model) {
                    let limit = Breaker::limit(self.config, model);
                    self.trip(model, &format!("{limit}_errors_in_a_row"), error);
                    self.state.log(format!("  {model}: {limit} errors in a row, skipping it for the rest of the run"), "yellow");
                }
            }
        }
    }

    fn trip(&self, model: &str, why: &str, error: &EngineError) {
        if let Some(writer) = self.state.lock().model_stats.get_mut(model) {
            writer.tripped = true;
        }
        self.state.event(
            "writer_skipped",
            json!({"model": model, "why": why, "error": error.event_data()}),
        );
    }

    async fn try_edit(
        &self,
        task: &mut ActiveAttempt<'_>,
        round_info: &Round,
        tag: &str,
    ) -> Result<()> {
        let island = task.island;
        let slot = &task.attempt.slot;
        let parent = &task.attempt.entries[slot.parent];
        let mut other = slot.other.map(|n| task.attempt.entries[n].text.as_str());
        let mut focus = if slot.label == CROSS && other.is_none() {
            ALL_SMALL.to_owned()
        } else {
            slot.focus.into()
        };
        task.result.candidate.base.clone_from(&parent.text);
        if slot.label == CONTRAST {
            let targets = self.fixable_targets(island, parent).await?;
            let labels = targets
                .iter()
                .map(|id| {
                    let p = self.parameter(id);
                    format!("{} ({})", p.label, p.fix)
                })
                .collect::<Vec<_>>()
                .join(" ");
            let mut sibling: Option<(&str, f64)> = None;
            for entry in task
                .attempt
                .entries
                .iter()
                .filter(|entry| entry.text != parent.text)
            {
                let value: f64 = targets.iter().map(|id| entry.scores[id]).sum();
                if sibling.is_none_or(|(_, best)| value > best) {
                    sibling = Some((&entry.text, value));
                }
            }
            if let Some((text, _)) = sibling.filter(|_| !targets.is_empty()) {
                focus = format!(
                    "The SECOND TEXT does better on: {labels} Borrow how it handles these, and change nothing else."
                );
                other = Some(text);
            } else {
                focus = if labels.is_empty() {
                    ALL_SMALL.to_owned()
                } else {
                    format!("Fix these failing items with the smallest edits: {labels}")
                };
                other = None;
            }
        }
        let mut target = None;
        let mut code = None;
        let mut sentence = None;
        if matches!(slot.label, chains::LOCAL | chains::SELECT) {
            let findings = self.flagged(island, parent).await?;
            if !findings.is_empty() {
                let start = task.attempt.key % findings.len();
                if slot.label == chains::LOCAL {
                    target = Some(findings[start].clone());
                } else if let Some((new, change, found, rewritten)) = self
                    .select_variant(
                        island,
                        parent,
                        findings
                            .iter()
                            .cycle()
                            .skip(start)
                            .take(findings.len().min(2)),
                    )
                    .await?
                {
                    code = Some((new, change));
                    target = Some(found);
                    sentence = Some(rewritten);
                }
            }
        } else if slot.label == chains::RECOMBINE {
            code = self.recombine(island, parent, task.attempt.entries).await?;
        }
        if matches!(slot.label, chains::SELECT | chains::RECOMBINE) && code.is_none() {
            task.rejected("skipped", "no_variant", "no variant to try");
            return Ok(());
        }
        if let Some(found) = &target {
            set_fields(
                &mut task.record,
                json!({
                    "target_parameter": found["parameter_id"], "target_sentence": prefix(string(found,"text"), 200),
                }),
            );
        }
        let diagnosed = self.diagnostics(island, parent).await?;
        let allow = self.allow(&island.source);
        let writer_prompt = match target.as_ref().filter(|_| slot.label == chains::LOCAL) {
            Some(found) => local_prompt(
                &parent.text,
                found,
                self.parameter(string(found, "parameter_id")),
                &allow,
            ),
            None => prompt(
                parent,
                self.config,
                island,
                &focus,
                other,
                &self.context_for(island, None)?,
                &diagnosed,
            ),
        };
        let original_failures = failing(&parent.scores, &self.floors);
        set_fields(
            &mut task.record,
            json!({
                "prompt_chars": writer_prompt.chars().count(), "parent_fail": original_failures.len(),
                "diagnosed": diagnosed.len(), "targets": original_failures,
            }),
        );
        task.lap("prepare");

        let code_made = code.is_some();
        let (mut new, mut change) = match code {
            Some(pair) => {
                task.lap("queue");
                pair
            }
            None => match self.generate(task, &writer_prompt, true).await {
                Ok(Some(reply)) => {
                    task.lap("writer");
                    task.record.insert("writer_cost".into(), json!(reply.cost));
                    if let Some(mut timing) = reply.timing {
                        timing.ttft = round(timing.ttft, 2);
                        timing.latency = round(timing.latency, 2);
                        task.record.insert("writer".into(), json!(timing));
                    }
                    (reply.text, reply.change)
                }
                Ok(None) => {
                    task.rejected("skipped", "skipped", "writer skipped after repeated errors");
                    return Ok(());
                }
                Err(error) if error.kind != "CostUnavailable" => {
                    self.writer_failure(task, &error, tag);
                    return Ok(());
                }
                Err(error) => return Err(error),
            },
        };
        if let Some(found) = target.as_ref().filter(|_| slot.label == chains::LOCAL) {
            let normalized = spec::normalize(&new, &self.config.profile);
            let mut local = normalized.trim().to_owned();
            if local
                .trim_matches(['"', '\'', ' ', '.'])
                .eq_ignore_ascii_case(chains::DELETE)
            {
                local.clear();
            }
            let (start, end) = span_bounds(found).expect("bound diagnostic span");
            new = chains::splice(&parent.text, start, end, &local);
            sentence = Some(local);
        }
        new = spec::restore_edges(
            &spec::normalize(&new, &self.config.profile),
            &island.source.text,
        );
        set_fields(
            &mut task.record,
            json!({
                "words": spec::word_count(&new), "parent_words": spec::word_count(&parent.text),
                "unchanged_from_parent": new == parent.text,
            }),
        );
        task.result.candidate.text.clone_from(&new);
        task.result.candidate.change.clone_from(&change);
        self.state.count("written", 1);
        task.status("checking");
        let mut problems = preservation::check(&new, &island.source);
        if !problems.is_empty() && self.config.repair && target.is_none() && !code_made {
            task.status("repairing");
            match self
                .generate(task, &repair(&writer_prompt, &new, &problems), false)
                .await
            {
                Ok(Some(reply)) => {
                    if let Some(writer) = self.state.lock().model_stats.get_mut(&slot.model) {
                        writer.repaired += 1;
                    }
                    new = spec::restore_edges(
                        &spec::normalize(&reply.text, &self.config.profile),
                        &island.source.text,
                    );
                    if !reply.change.is_empty() {
                        change = reply.change;
                    }
                    task.result.candidate.text.clone_from(&new);
                    task.result.candidate.change.clone_from(&change);
                    problems = preservation::check(&new, &island.source);
                    if problems.is_empty() {
                        self.state.count("repaired", 1);
                    }
                }
                Ok(None) => {}
                Err(error) if error.kind != "CostUnavailable" => {
                    problems.push(format!("repair failed: {}", error.kind))
                }
                Err(error) => return Err(error),
            }
            task.status("checking");
            task.lap("repair");
            task.record
                .insert("repaired".into(), json!(problems.is_empty()));
        }
        if !problems.is_empty() {
            let reason = problems
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ");
            task.rejected("rejected", "gates", &reason);
            task.record.insert(
                "gate_problems".into(),
                json!(problems.iter().take(6).collect::<Vec<_>>()),
            );
            self.state.count("gates", 1);
            self.state.log(
                format!("  try {tag} rejected by the content gates: {reason}"),
                "dim",
            );
            return Ok(());
        }
        self.state.count("content_passed", 1);
        if !locked(&self.seen).insert(spec::edit_key(&new)) {
            let unchanged = new == parent.text;
            task.rejected(
                "rejected",
                if unchanged {
                    "duplicate_parent"
                } else {
                    "duplicate"
                },
                "duplicate of an earlier text",
            );
            self.state.count("duplicate", 1);
            if unchanged {
                island.note(
                    "Returning the text unchanged does not help: edit the failing items.".into(),
                    true,
                );
            }
            return Ok(());
        }
        if let Some((target, sentence)) = target.as_ref().zip(sentence.as_deref()) {
            let (state, questions) = chains::screen_questions(
                string(target, "text"),
                sentence,
                &chains::defect_of(self.parameter(string(target, "parameter_id"))),
            );
            if let Some(answers) = self.chain("screen", island, &state, &questions).await? {
                task.lap("screen");
                let verdict: Scores = questions
                    .keys()
                    .map(|key| chains::noul(&answers, key).map(|score| (key.clone(), score)))
                    .collect::<Result<_>>()?;
                let rounded: Scores = verdict
                    .iter()
                    .map(|(key, value)| (key.clone(), round(*value, 3)))
                    .collect();
                task.record.insert("screen".into(), json!(rounded));
                let stays = verdict["defect_remains"] >= chains::SCREEN_DEFECT_MAX;
                if stays
                    || verdict.get("claims_kept").copied().unwrap_or(1.0) < chains::SCREEN_CLAIM_MIN
                {
                    let reason = format!(
                        "screened out: {}",
                        if stays {
                            "the flagged defect remains"
                        } else {
                            "the sentence's claim was lost"
                        }
                    );
                    task.rejected("rejected", "screened", &reason);
                    self.state.count("screened", 1);
                    self.state.log(format!("  try {tag} {reason}"), "dim");
                    return Ok(());
                }
            }
        }
        self.evaluate_attempt(task, round_info, tag, new, change, original_failures)
            .await
    }
}

impl<A: EngineApi> Context<'_, A> {
    async fn evaluate_attempt(
        &self,
        task: &mut ActiveAttempt<'_>,
        current_round: &Round,
        tag: &str,
        new: String,
        change: String,
        original_failures: Vec<String>,
    ) -> Result<()> {
        let island = task.island;
        let slot = &task.attempt.slot;
        let recall = spec::content_recall(&island.source.text, &new);
        task.status("faithful?");
        task.record.insert("recall".into(), json!(round(recall, 3)));
        task.lap("checks");
        let audit = self
            .audit(&island.source.text, &new, "candidate", &island.key, "full")
            .await?;
        task.lap("audit");
        let checked = audit.checked();
        let faith = checked
            .values()
            .filter_map(Value::as_f64)
            .min_by(f64::total_cmp);
        let failed: Scores = checked
            .iter()
            .filter_map(|(id, value)| {
                value
                    .as_f64()
                    .filter(|score| *score < preservation::AUTO_ACCEPT)
                    .map(|score| (id.clone(), round(score, 3)))
            })
            .collect();
        set_fields(
            &mut task.record,
            json!({
                "audit_questions": audit.expected.len(), "audit_failed": failed,
                "audit_min": faith.map(|score| round(score, 3))
            }),
        );
        if !audit.accepted() {
            let problems = audit.problems();
            let reason = if problems.is_empty() {
                "semantic audit has no checks".into()
            } else {
                problems
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            task.rejected("rejected", "semantic", &reason);
            self.state.count("semantic", 1);
            let mut note = format!(
                "Meaning preservation failed: {reason}; restore the affected source passage before changing style."
            );
            let mut worst: Vec<_> = checked
                .iter()
                .filter_map(|(id, value)| {
                    if preservation::PASSAGE_CHECKS
                        .iter()
                        .any(|prefix| id.starts_with(prefix))
                    {
                        value
                            .as_f64()
                            .filter(|value| *value < preservation::AUTO_ACCEPT)
                            .map(|value| (value, id))
                    } else {
                        None
                    }
                })
                .collect();
            worst.sort_by(|(a, id_a), (b, id_b)| a.total_cmp(b).then_with(|| id_a.cmp(id_b)));
            if let Some((_, id)) = worst.first()
                && current_round.allow_loss_check(task.attempt.island)
                && let Some((_, index)) = id.rsplit_once('_')
                && let Ok(index) = index.parse::<usize>()
                && let Some(passage) = spec::sentence_spans(&island.source.text, true).get(index)
            {
                let lost = self.lost_clauses(island, &passage.text, &new).await?;
                task.lap("lost_clause");
                task.record.insert("lost_clauses".into(), json!(lost));
                let supplement = if lost.is_empty() {
                    String::new()
                } else {
                    format!(
                        ": it no longer says {}",
                        lost.iter()
                            .map(|value| format!("\"{value}\""))
                            .collect::<Vec<_>>()
                            .join("; ")
                    )
                };
                note = format!(
                    "An edit lost meaning from the source sentence \"{}\"{supplement}. Keep that said, in plain words, while fixing the style.",
                    passage.text
                );
            }
            island.note(note, false);
            self.state.log(
                format!("  try {tag} needs semantic review: {reason}"),
                "yellow",
            );
            return Ok(());
        }
        let faith = faith.ok_or_else(|| EngineError::evaluation("Semantic audit has no checks"))?;
        let floor = self.floors["faithful"];
        if faith < floor {
            let reason = format!(
                "Meaning preservation does not meet its mandatory floor ({faith:.2} < {floor:.2})"
            );
            task.rejected("rejected", "faithful", &reason);
            self.state.count("faithful", 1);
            island.note(
                format!(
                    "\"{}...\" changed or dropped content (faithful {faith:.2})",
                    prefix(&new, 120)
                ),
                false,
            );
            self.state
                .log(format!("  try {tag} rejected: {reason}"), "yellow");
            return Ok(());
        }
        self.state.count("meaning_passed", 1);
        task.status("scoring");
        let mut scores = self.full_score(island, &new, faith, "search", None).await?;
        task.lap("score");
        let rechecks = StyleRechecks::plan(StyleStage::Search, &self.style_scores(&new, &scores));
        if rechecks.needs_reply() {
            scores = self
                .recheck(
                    island,
                    &new,
                    scores,
                    rechecks,
                    "search_recheck",
                    task.iteration,
                )
                .await?;
            task.lap("recheck");
        }
        let failed: BTreeSet<_> = failing(&scores, &self.floors).into_iter().collect();
        let prior: BTreeSet<_> = original_failures.into_iter().collect();
        let mut near: Vec<_> = self
            .style_scores(&new, &scores)
            .into_iter()
            .filter(|score| score.uncertain() && failed.contains(score.id))
            .map(|score| score.id.to_owned())
            .collect();
        near.sort();
        set_fields(
            &mut task.record,
            json!({
                "failing": failed, "fixed": prior.difference(&failed).collect::<Vec<_>>(),
                "broke": failed.difference(&prior).collect::<Vec<_>>(), "near_floor": near
            }),
        );
        let n_fail = failed.len();
        let avg = mean(&scores);
        task.result.candidate.scores = Some(scores.clone());
        task.result.candidate.mean = Some(avg);
        task.result.candidate.n_fail = Some(n_fail);
        task.result.outcome = "scored".into();
        task.status("scored");
        self.state.count("scored", 1);
        {
            let mut snapshot = self.state.lock();
            if let Some(writer) = snapshot.model_stats.get_mut(&slot.model) {
                writer.valid += 1;
            }
            for (id, score) in scores {
                let best = snapshot.best_seen.entry(id).or_insert(0.0);
                *best = best.max(score);
            }
        }
        self.state.log(
            format!(
                "  try {tag} [{}]: {n_fail} failing, mean {avg:.3}",
                slot.label
            ),
            "dim",
        );
        self.state.event(
            "candidate",
            json!({
                "iteration": task.iteration, "k": task.attempt.key, "model": slot.model,
                "unit": island.key, "focus": slot.label, "parent": slot.parent, "temp": slot.temp,
                "text": new, "change": change, "n_fail": n_fail, "mean": round(avg, 4),
                "faithful": round(faith, 3), "recall": round(recall, 3)
            }),
        );
        Ok(())
    }

    async fn diagnostics(&self, island: &Island, entry: &Entry) -> Result<Vec<Value>> {
        if !self.api.supports_diagnosis() {
            return Ok(Vec::new());
        }
        let failing: Vec<_> = failing(&entry.scores, &self.floors)
            .into_iter()
            .filter(|id| judged(self.parameter(id)))
            .collect();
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
        let mut failing: Vec<_> = failing(&entry.scores, &self.floors)
            .into_iter()
            .filter(|id| judged(self.parameter(id)))
            .collect();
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
        let mut spans = IndexMap::new();
        for evidence in self.diagnostics(island, entry).await? {
            let key = span_bounds(&evidence).expect("bound diagnostic span");
            let belief =
                |value: &Value| value["violation_probability"].as_f64().unwrap_or_default();
            if spans
                .get(&key)
                .is_none_or(|prior| belief(&evidence) > belief(prior))
            {
                spans.insert(key, evidence);
            }
        }
        let mut ordered: Vec<_> = spans.into_values().collect();
        ordered.sort_by(|a, b| {
            b["violation_probability"]
                .as_f64()
                .unwrap_or_default()
                .total_cmp(&a["violation_probability"].as_f64().unwrap_or_default())
        });
        Ok(ordered)
    }

    async fn chain(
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
            let sentence = string(target, "text");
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
                    self.parameter(string(target, "parameter_id")).label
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
        let failing: Vec<_> = failing(&parent.scores, &self.floors)
            .into_iter()
            .filter(|id| judged(self.parameter(id)))
            .take(6)
            .collect();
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

    async fn lost_clauses(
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
