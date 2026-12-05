mod targeting;

use super::*;
use crate::chains;
use crate::json::str_field;
use prompts::{ALL_SMALL, CONTRAST, CROSS, Slot, local_prompt, prompt, repair};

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

enum EditSource {
    Writer(Option<Value>),
    Computed {
        text: String,
        change: String,
        target: Option<(Value, String)>,
    },
}

impl EditSource {
    fn target(&self) -> Option<&Value> {
        match self {
            Self::Writer(target) => target.as_ref(),
            Self::Computed { target, .. } => target.as_ref().map(|(finding, _)| finding),
        }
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
    writer_calls: usize,
    writer_ok: usize,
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
            writer_calls: 0,
            writer_ok: 0,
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
            "n_fail": candidate.n_fail, "reason": prefix(&candidate.reason, 300),
            "writer_calls": self.writer_calls, "writer_ok": self.writer_ok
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
        let reply = self.api.rewrite(&slot.model, prompt, slot.temp, sink).await;
        task.writer_calls += 1;
        let reply = reply?;
        task.writer_ok += 1;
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
        task.result.candidate.base.clone_from(&parent.text);
        let other = slot.other.map(|n| task.attempt.entries[n].text.as_str());
        let (focus, other) = match slot.label {
            CONTRAST => {
                self.contrast_focus(island, parent, task.attempt.entries)
                    .await?
            }
            CROSS if other.is_none() => (ALL_SMALL.to_owned(), other),
            _ => (slot.focus.to_owned(), other),
        };
        let Some(source) = self.edit_source(&task.attempt, island, parent).await? else {
            task.rejected("skipped", "no_variant", "no variant to try");
            return Ok(());
        };
        if let Some(found) = source.target() {
            set_fields(
                &mut task.record,
                json!({
                    "target_parameter": found["parameter_id"], "target_sentence": prefix(str_field(found,"text"), 200),
                }),
            );
        }
        let diagnosed = self.diagnostics(island, parent).await?;
        let allow = self.allow(&island.source);
        let writer_prompt = if let EditSource::Writer(Some(found)) = &source {
            local_prompt(
                &parent.text,
                found,
                self.parameter(str_field(found, "parameter_id")),
                &allow,
            )
        } else {
            prompt(
                parent,
                self.config,
                island,
                &focus,
                other,
                &self.context_for(island, None)?,
                &diagnosed,
            )
        };
        let original_failures: Vec<_> = failing(&parent.scores, &self.floors).collect();
        set_fields(
            &mut task.record,
            json!({
                "prompt_chars": writer_prompt.chars().count(), "parent_fail": original_failures.len(),
                "diagnosed": diagnosed.len(), "targets": original_failures,
            }),
        );
        task.lap("prepare");

        let repairable = matches!(source, EditSource::Writer(None));
        let (mut new, mut change, targeted) = match source {
            EditSource::Computed {
                text,
                change,
                target,
            } => {
                task.lap("queue");
                (text, change, target)
            }
            EditSource::Writer(target) => {
                let reply = match self.generate(task, &writer_prompt, true).await {
                    Ok(Some(reply)) => reply,
                    Ok(None) => {
                        task.rejected("skipped", "skipped", "writer skipped after repeated errors");
                        return Ok(());
                    }
                    Err(error) if error.kind != "CostUnavailable" => {
                        self.writer_failure(task, &error, tag);
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                task.lap("writer");
                task.record.insert("writer_cost".into(), json!(reply.cost));
                if let Some(mut timing) = reply.timing {
                    timing.ttft = round(timing.ttft, 2);
                    timing.latency = round(timing.latency, 2);
                    task.record.insert("writer".into(), json!(timing));
                }
                match target {
                    Some(found) => {
                        let sentence = reply.text.trim();
                        let sentence = if sentence
                            .trim_matches(['"', '\'', ' ', '.'])
                            .eq_ignore_ascii_case(chains::DELETE)
                        {
                            ""
                        } else {
                            sentence
                        };
                        let (start, end) = span_bounds(&found).expect("bound diagnostic span");
                        let text = chains::splice(&parent.text, start, end, sentence);
                        (text, reply.change, Some((found, sentence.to_owned())))
                    }
                    None => (reply.text, reply.change, None),
                }
            }
        };
        new = spec::restore_sentence_case(
            &spec::restore_edges(&new, &island.source.text),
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
        if !problems.is_empty() && self.config.repair && repairable {
            task.status("repairing");
            match self
                .generate(task, &repair(&writer_prompt, &new, &problems), false)
                .await
            {
                Ok(Some(reply)) => {
                    if let Some(writer) = self.state.lock().model_stats.get_mut(&slot.model) {
                        writer.repaired += 1;
                    }
                    new = spec::restore_sentence_case(
                        &spec::restore_edges(&reply.text, &island.source.text),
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
        if let Some((target, sentence)) = &targeted {
            let (state, questions) = chains::screen_questions(
                str_field(target, "text"),
                sentence,
                &chains::defect_of(self.parameter(str_field(target, "parameter_id"))),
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
        original_failures: Vec<&str>,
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
        let checked: Vec<_> = audit
            .checked_entries()
            .filter_map(|(id, value)| Some((id, value.as_f64()?)))
            .collect();
        let faith = checked
            .iter()
            .map(|&(_, score)| score)
            .min_by(f64::total_cmp);
        let failures = || {
            checked
                .iter()
                .copied()
                .filter(|&(_, score)| score < preservation::AUTO_ACCEPT)
        };
        let failed: Scores = failures()
            .map(|(id, score)| (id.clone(), round(score, 3)))
            .collect();
        set_fields(
            &mut task.record,
            json!({
                "audit_questions": audit.expected.len(), "audit_failed": failed,
                "audit_min": faith.map(|score| round(score, 3))
            }),
        );
        if let (false, problems) = audit.verdict() {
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
            let worst = failures()
                .filter(|(id, _)| {
                    preservation::PASSAGE_CHECKS
                        .iter()
                        .any(|prefix| id.starts_with(prefix))
                })
                .min_by(|(id_a, a), (id_b, b)| a.total_cmp(b).then_with(|| id_a.cmp(id_b)));
            if let Some((id, _)) = worst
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
        let rechecks = Rechecks::for_style(StyleStage::Search, &self.style_scores(&new, &scores));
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
        let failed: BTreeSet<_> = failing(&scores, &self.floors).collect();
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
}
