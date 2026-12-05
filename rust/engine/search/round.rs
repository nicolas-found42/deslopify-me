//! Plan and run the concurrent tries before applying their results to the passage archives.

use super::{
    Breaker, Candidate, Context, EngineApi, EngineError, Finish, Island, Mt19937, Result, Scores,
    Value,
    attempts::{Attempt, Round},
    duration_text, failing, locked, mean, model_names, n_failing, prefix,
    prompts::{self, Slot, plan_slots},
    round, text_hash,
};
use crate::engine::{objective, short};
use futures_util::{StreamExt, stream::FuturesUnordered};
use indexmap::IndexMap;
use serde_json::json;
use std::{collections::HashSet, time::Duration};

pub(super) struct RoundWin {
    pub candidate: usize,
    pub summary: Value,
    pub previous_scores: Scores,
    pub change: String,
}

struct PlayedRound {
    pub scored: Vec<Vec<Candidate>>,
    pub outcomes: IndexMap<String, usize>,
    pub reached: usize,
    pub retry: Option<f64>,
    pub planned: usize,
    pub cut: bool,
    pub began: f64,
}

impl<A: EngineApi> Context<'_, A> {
    fn plan_attempts<'a>(
        &self,
        islands: &'a [Island],
        active: &[usize],
        writers: &[String],
        iteration: usize,
        rng: &mut Mt19937,
    ) -> Result<Vec<Attempt<'a>>> {
        let shares: Vec<_> = writers
            .iter()
            .flat_map(|name| {
                std::iter::repeat_n(
                    name.clone(),
                    self.config.copies.get(name).copied().unwrap_or(1).max(1),
                )
            })
            .collect();
        let mut plans = Vec::new();
        let count = self
            .config
            .k
            .checked_mul(active.len())
            .ok_or_else(|| EngineError::new("MemoryError", ""))?;
        plans
            .try_reserve_exact(count)
            .map_err(|_| EngineError::new("MemoryError", ""))?;
        for (offset, index) in active.iter().copied().enumerate() {
            let island = &islands[index];
            let entries = if iteration <= self.config.seed_rounds {
                std::slice::from_ref(island.seed_entry.as_ref().expect("baseline initialized"))
            } else {
                &island.archive.entries
            };
            let mut slots = plan_slots(
                &shares,
                self.config.k,
                iteration + offset,
                entries.len(),
                rng,
                self.config.contrast_share,
                &self.config.temp_range,
            )?;
            self.assign_chains(&mut slots, island, entries.len());
            for slot in slots {
                let key = plans.len();
                plans.push(Attempt {
                    island: index,
                    entries,
                    slot,
                    key,
                });
            }
        }
        Ok(plans)
    }

    fn assign_chains(&self, slots: &mut [Slot], island: &Island, entries: usize) {
        if !self.api.supports_chains() || slots.len() < 2 {
            return;
        }
        let reserve = slots.len() - 1;
        let local = if self.config.chain_share > 0.0 {
            (slots.len() as f64 * self.config.chain_share)
                .round_ties_even()
                .max(1.0) as usize
        } else {
            0
        };
        let labels = std::iter::repeat_n(crate::chains::LOCAL, local)
            .chain(std::iter::repeat_n(
                crate::chains::SELECT,
                self.config.select_tries,
            ))
            .chain(std::iter::repeat_n(
                crate::chains::RECOMBINE,
                if entries > 1 {
                    self.config.recombine_tries
                } else {
                    0
                },
            ));
        let escalation = self.config.escalate.as_deref().filter(|escalation| {
            self.state.lock().model_stats.contains_key(*escalation)
                && island.stagnant >= self.config.escalate_after
                && !locked(&self.breaker).tripped.contains(*escalation)
        });
        for (slot, label) in slots
            .iter_mut()
            .rev()
            .filter(|slot| slot.label != prompts::CONTRAST)
            .zip(labels.take(reserve))
        {
            slot.label = label;
            slot.focus = prompts::ALL_SMALL;
            slot.other = None;
            if let Some(model) = escalation.filter(|_| label == crate::chains::LOCAL) {
                slot.model = model.into();
            }
        }
    }

    async fn play_round(
        &self,
        islands: &[Island],
        active: &[usize],
        writers: &[String],
        iteration: usize,
        rng: &mut Mt19937,
    ) -> Result<PlayedRound> {
        let plans = self.plan_attempts(islands, active, writers, iteration, rng)?;
        let candidates = plans
            .iter()
            .map(|plan| plan.candidate(&islands[plan.island]))
            .collect();
        self.state.count("planned", plans.len());
        {
            let mut snapshot = self.state.lock();
            snapshot.iteration = iteration;
            snapshot.phase = format!(
                "round {iteration}: {} tries across {} writers{}",
                plans.len(),
                writers.len(),
                if islands.len() > 1 {
                    format!(" and {} units", active.len())
                } else {
                    String::new()
                }
            );
            snapshot
                .accepted_attempts
                .keys
                .retain(|key| key.round + 1 == iteration);
            snapshot.prev_cands = std::mem::replace(&mut snapshot.cands, candidates);
            snapshot.spotlight = None;
        }
        let before = active
            .iter()
            .map(|index| {
                let island = &islands[*index];
                format!(
                    "{}best has {} failing",
                    island.label(),
                    n_failing(&island.archive.best().scores, &self.floors)
                )
            })
            .collect::<Vec<_>>();
        self.state.log(
            format!(
                "round {iteration}: {}; {} tries over {}",
                before.join("; "),
                plans.len(),
                model_names(writers)
            ),
            "cyan",
        );
        let began = self.state.now();
        let playing = Round::new(iteration, active, self.config.lost_clause_checks);
        let mut work: FuturesUnordered<_> = plans
            .iter()
            .map(|plan| self.attempt(plan, &islands[plan.island], &playing))
            .collect();
        let mut results = Vec::with_capacity(plans.len());
        let mut cut = false;
        while !work.is_empty() {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(200);
            let mut failure = None;
            while !work.is_empty() {
                match tokio::time::timeout_at(deadline, work.next()).await {
                    Ok(Some(Ok(outcome))) => results.push(outcome),
                    Ok(Some(Err(error))) => {
                        failure.get_or_insert(error);
                    }
                    _ => break,
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
            if !work.is_empty() && (self.state.abort_requested() || self.out_of_time()) {
                let remaining = work.len();
                drop(work);
                self.state.log(
                    format!(
                        "  {remaining} tries dropped: {}",
                        if self.state.abort_requested() {
                            "stopped by you"
                        } else {
                            "out of time"
                        }
                    ),
                    "yellow",
                );
                cut = true;
                break;
            }
        }
        let mut scored = vec![Vec::new(); islands.len()];
        let mut outcomes = IndexMap::new();
        let mut reached = 0;
        let mut retry = None;
        let cancelled = plans.len() - results.len();
        for result in results {
            reached += usize::from(!matches!(
                result.candidate.status.as_str(),
                "error" | "skipped" | "generating" | "queued"
            ));
            *outcomes.entry(result.outcome).or_default() += 1;
            if let Some(wait) = result.retry {
                retry = Some(retry.map_or(wait, |previous: f64| previous.max(wait)));
            }
            if result.candidate.status == "scored" && result.candidate.scores.is_some() {
                scored[result.island].push(result.candidate);
            }
        }
        if cut {
            *outcomes.entry("cancelled".into()).or_default() += cancelled;
        }
        Ok(PlayedRound {
            scored,
            outcomes,
            reached,
            retry,
            cut,
            began,
            planned: plans.len(),
        })
    }

    fn select_elite(
        &self,
        islands: &mut [Island],
        active: &[usize],
        mut scored: Vec<Vec<Candidate>>,
        throttled: bool,
    ) -> (Vec<RoundWin>, usize) {
        let mut total_valid = 0;
        let mut wins = Vec::new();
        for index in active {
            let island = &mut islands[*index];
            let valid = &mut scored[*index];
            valid.sort_by_key(|candidate| {
                (
                    objective(candidate.scores.as_ref().unwrap(), &self.floors, 0.0),
                    candidate.k,
                )
            });
            total_valid += valid.len();
            let previous = island.archive.best().clone();
            for candidate in valid.iter() {
                if island.archive.offer(
                    &candidate.text,
                    candidate.scores.as_ref().unwrap(),
                    &self.floors,
                    &candidate.model,
                ) {
                    if let Some(writer) = self.state.lock().model_stats.get_mut(&candidate.model) {
                        writer.elite += 1;
                    }
                    self.state.count("elite", 1);
                }
            }
            if island.archive.best().obj < previous.obj {
                let best = island.archive.best();
                let winner = valid
                    .iter()
                    .find(|candidate| candidate.text == best.text)
                    .expect("new best matches scored candidate");
                island.wins += 1;
                island.stagnant = 0;
                island.prev_text.clone_from(&previous.text);
                island.changed_at = Some(self.state.now());
                island.change.clone_from(&winner.change);
                let before = n_failing(&previous.scores, &self.floors);
                let after = winner.n_fail.unwrap();
                wins.push(RoundWin {
                    candidate: winner.k,
                    summary: json!({
                        "model": winner.model, "label": winner.label, "unit": island.name,
                        "before": before, "after": after,
                    }),
                    previous_scores: previous.scores,
                    change: winner.change.clone(),
                });
                if let Some(stats) = self.state.lock().model_stats.get_mut(&winner.model) {
                    stats.wins += 1;
                }
                self.state.log(
                    format!(
                        "  {}new best from {} [{}]: {before} -> {after} failing, mean {:.3}",
                        island.label(),
                        short(&winner.model),
                        winner.label,
                        mean(&best.scores)
                    ),
                    "green",
                );
            } else if throttled {
                self.state.log(
                    format!(
                        "  {}nothing beat the best; round throttled, patience unchanged ({}/{})",
                        island.label(),
                        island.stagnant,
                        self.config.count_text("patience", self.config.patience)
                    ),
                    "yellow",
                );
            } else {
                island.stagnant += 1;
                for candidate in valid {
                    let broke: Vec<_> = candidate
                        .scores
                        .as_ref()
                        .unwrap()
                        .iter()
                        .filter(|(id, score)| {
                            **score < self.floors[id.as_str()]
                                && self.floors[id.as_str()] <= previous.scores[id.as_str()]
                        })
                        .take(3)
                        .map(|(id, _)| self.parameter(id).label.as_str())
                        .collect();
                    let note = if broke.is_empty() {
                        String::new()
                    } else {
                        format!("; broke: {}", broke.join(", "))
                    };
                    island.note(
                        format!(
                            "\"{}...\" gave {} failing{note}",
                            prefix(&candidate.text, 140),
                            candidate.n_fail.unwrap()
                        ),
                        false,
                    );
                }
                let limit = if island.passing {
                    self.config.count_text("polish", self.config.polish)
                } else {
                    self.config.count_text("patience", self.config.patience)
                };
                self.state.log(
                    format!(
                        "  {}nothing beat the best ({}/{limit})",
                        island.label(),
                        island.stagnant
                    ),
                    "yellow",
                );
            }
            island.record_best(&self.floors);
        }
        (wins, total_valid)
    }

    pub(super) fn round_record(
        &self,
        iteration: usize,
        islands: &[Island],
        accepted: bool,
        valid: usize,
        detail: Value,
    ) {
        let units: IndexMap<_, _> = islands
            .iter()
            .map(|island| {
                (
                    &island.key,
                    n_failing(&island.archive.best().scores, &self.floors),
                )
            })
            .collect();
        let avg = crate::math::sum_with_finite_correction(
            islands
                .iter()
                .map(|island| mean(&island.archive.best().scores)),
        ) / islands.len() as f64;
        let record = json!({
            "iteration": iteration, "n_fail": units.values().sum::<usize>(),
            "mean": round(avg, 4), "accepted": accepted, "valid": valid, "units": units,
        });
        self.state.lock().rounds.push(record.clone());
        let mut event = record.as_object().unwrap().clone();
        if let Value::Object(detail) = detail {
            event.extend(detail);
        }
        let best_failing: IndexMap<_, _> = islands
            .iter()
            .map(|island| {
                let mut failed: Vec<_> =
                    failing(&island.archive.best().scores, &self.floors).collect();
                failed.sort();
                (&island.key, failed)
            })
            .collect();
        event.insert("best_failing".into(), json!(best_failing));
        self.state.event("round", Value::Object(event));
    }

    pub(super) async fn rounds(
        &self,
        mut islands: Vec<Island>,
        models: Vec<String>,
    ) -> Result<String> {
        let mut rng = Mt19937::new(self.config.seed);
        let mut failed_finals = HashSet::new();
        let mut iteration = 0;
        let mut dead = 0;
        loop {
            if self.state.stop_requested() || self.state.abort_requested() {
                let outcome = if self.state.abort_requested() {
                    "Stopped by you (in-flight tries dropped)."
                } else {
                    "Stopped by you."
                };
                return self.finish(&islands, Finish::Stopped(outcome.into())).await;
            }
            let reopened = !failed_finals.is_empty();
            for island in islands.iter_mut().filter(|island| !island.done) {
                self.settle(island, reopened, iteration).await?;
            }
            self.publish(&islands, Vec::new())?;
            let ready_to_recheck = self.config.endless
                && reopened
                && islands.iter().all(|island| island.passing || island.passed)
                && !failed_finals.contains(&text_hash(&self.assemble(&islands)?));
            let all_done = islands.iter().all(|island| island.done);
            if ready_to_recheck || (all_done && islands.iter().all(|island| island.passed)) {
                let text = self.finish(&islands, Finish::Verify).await?;
                if !self.config.endless
                    || self.state.lock().success
                    || self.state.stop_requested()
                    || self.state.abort_requested()
                {
                    return Ok(text);
                }
                self.reopen(&mut islands, &mut failed_finals)?;
                continue;
            }
            if all_done {
                let reasons = islands
                    .iter()
                    .map(|island| format!("{}{}", island.label(), island.why))
                    .collect::<Vec<_>>();
                return self
                    .finish(
                        &islands,
                        Finish::Stopped(format!("STOPPED: {}.", reasons.join("; "))),
                    )
                    .await;
            }
            let limit = if self.out_of_time() {
                Some(format!(
                    "STOPPED: reached the {} time limit.",
                    duration_text(self.config.time_limit.unwrap_or(0.0))
                ))
            } else if self.out_of_budget() {
                let state = self.state.lock();
                Some(format!(
                    "STOPPED: reached the ${:.2} budget (spent ${:.4}).",
                    self.config.budget.unwrap_or(0.0),
                    state.cost_jev + state.cost_gen
                ))
            } else {
                self.config
                    .max_iters
                    .filter(|limit| iteration >= *limit)
                    .map(|limit| {
                        let limit = self.config.count_text("max_iters", limit);
                        format!("STOPPED: reached the {limit}-round limit.")
                    })
            };
            if let Some(outcome) = limit {
                if self.config.polish == 0
                    && islands.iter().all(|island| {
                        if island.done {
                            island.passed
                        } else {
                            island.passing
                        }
                    })
                {
                    return self.finish(&islands, Finish::Verify).await;
                }
                return self.finish(&islands, Finish::Stopped(outcome)).await;
            }
            for island in islands.iter_mut().filter(|island| {
                !self.config.endless
                    && !island.done
                    && !island.passing
                    && island.stagnant >= self.config.patience
            }) {
                island.done = true;
                island.why = format!(
                    "no new best in {} rounds",
                    self.config.count_text("patience", self.config.patience)
                );
                self.state.log(
                    format!("{}stopping: {}", island.label(), island.why),
                    "yellow",
                );
            }
            let active: Vec<_> = islands
                .iter()
                .enumerate()
                .filter(|(_, island)| !island.done)
                .map(|(n, _)| n)
                .collect();
            if active.is_empty() {
                continue;
            }
            let writers: Vec<_> = {
                let breaker = locked(&self.breaker);
                models
                    .iter()
                    .filter(|model| !breaker.tripped.contains(*model))
                    .cloned()
                    .collect()
            };
            if writers.is_empty() {
                if self.config.endless {
                    self.state.log(format!("all writers were skipped after errors; trying them again in {:.0}s (stop the run to end it)",
                        self.config.max_rate_wait), "yellow");
                    self.state.lock().phase = "waiting to retry the writers".into();
                    self.pause(self.config.max_rate_wait).await;
                    *locked(&self.breaker) = Breaker::default();
                    for name in &models {
                        if let Some(stats) = self.state.lock().model_stats.get_mut(name) {
                            stats.tripped = false;
                        }
                    }
                    continue;
                }
                let issues = {
                    let breaker = locked(&self.breaker);
                    breaker
                        .skipped
                        .iter()
                        .map(|(name, issue)| format!(" {}: {issue}.", short(name)))
                        .collect::<String>()
                };
                self.state
                    .event("writers_exhausted", json!({"iteration": iteration}));
                return self
                    .finish(
                        &islands,
                        Finish::Stopped(format!(
                            "STOPPED: all writers were skipped after repeated errors.{issues}"
                        )),
                    )
                    .await;
            }
            iteration += 1;
            let PlayedRound {
                scored,
                outcomes,
                reached,
                retry,
                planned,
                cut,
                began,
            } = self
                .play_round(&islands, &active, &writers, iteration, &mut rng)
                .await?;
            let throttled = outcomes.get("writer_transient").copied().unwrap_or(0);
            let mostly_throttled = !cut && throttled * 2 > planned;
            if !cut {
                dead = if reached == 0 { dead + 1 } else { 0 };
            }
            if mostly_throttled || (reached == 0 && !cut) {
                let terminal =
                    reached == 0 && dead >= self.config.dead_rounds && !self.config.endless;
                let mut wait = (self.config.backoff * dead.max(1) as f64)
                    .max(retry.unwrap_or(0.0))
                    .min(self.config.max_rate_wait);
                if let Some(limit) = self.config.time_limit {
                    wait = wait.min(limit - self.state.elapsed()).max(0.0);
                }
                self.state.event(if reached == 0 { "writers_unreachable" } else { "writers_throttled" },
                    json!({"iteration": iteration, "streak": dead, "limit": self.config.dead_rounds,
                        "throttled": throttled, "tries": planned, "retry_after": retry, "wait": round(wait, 2),
                        "terminal": terminal}));
                if reached == 0 {
                    self.state.log(
                        format!(
                            "no writer call got through in round {iteration} ({dead}/{})",
                            self.config.dead_rounds
                        ),
                        "yellow",
                    );
                    if terminal {
                        return self.finish(&islands, Finish::Stopped(format!(
                            "STOPPED: the writers could not be reached in {} rounds in a row.", self.config.dead_rounds))).await;
                    }
                } else {
                    self.state.log(format!("round {iteration}: {throttled} of {} writer calls throttled; not counted toward patience", planned), "yellow");
                }
                if wait > 0.0 {
                    self.state.lock().phase =
                        format!("waiting {wait:.0}s for the writers' rate limit");
                    let provider = retry.map_or_else(String::new, |delay| {
                        format!(" (the provider asked for {delay:.0}s)")
                    });
                    self.state.log(
                        format!("waiting {wait:.0}s before the next round{provider}"),
                        "yellow",
                    );
                    self.pause(wait).await;
                }
            }
            let (wins, valid) = self.select_elite(&mut islands, &active, scored, mostly_throttled);
            let accepted = !wins.is_empty();
            self.publish(&islands, wins)?;
            self.round_record(iteration, &islands, accepted, valid, json!({
                "seconds": round(self.state.now() - began, 2), "tries": planned, "outcomes": outcomes,
                "writers": writers, "dead_streak": dead, "cut": cut,
            }));
            self.state.lock().phase = format!("round {iteration} done");
            self.state.check_events()?;
        }
    }
}
