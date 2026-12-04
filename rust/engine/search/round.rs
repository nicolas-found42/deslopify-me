//! Plan and run the concurrent tries before applying their results to the passage archives.

use super::{
    Candidate, Context, EngineApi, EngineError, Island, Mt19937, Result, Value,
    attempts::{Attempt, Round},
    locked, mean, model_names, n_failing, prefix,
    prompts::{self, Slot, plan_slots},
};
use crate::engine::{objective, short};
use futures_util::{StreamExt, stream::FuturesUnordered};
use indexmap::IndexMap;
use serde_json::json;
use std::time::Duration;

pub(super) struct PlayedRound {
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

    pub(super) async fn play_round(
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

    pub(super) fn select_elite(
        &self,
        islands: &mut [Island],
        active: &[usize],
        mut scored: Vec<Vec<Candidate>>,
        throttled: bool,
    ) -> (bool, usize, Value) {
        let mut accepted = false;
        let mut total_valid = 0;
        let mut win = json!({});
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
                accepted = true;
                island.prev_text.clone_from(&previous.text);
                island.changed_at = Some(self.state.now());
                island.change.clone_from(&winner.change);
                let before = n_failing(&previous.scores, &self.floors);
                let after = winner.n_fail.unwrap();
                win = json!({"model": winner.model, "label": winner.label, "unit": island.name, "before": before, "after": after});
                {
                    let mut snapshot = self.state.lock();
                    if let Some(stats) = snapshot.model_stats.get_mut(&winner.model) {
                        stats.wins += 1;
                    }
                    snapshot.prev_scores = previous.scores;
                    snapshot.change.clone_from(&winner.change);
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
        (accepted, total_valid, win)
    }
}
