mod evidence;

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Read,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use num_rational::BigRational;
use num_traits::ToPrimitive;
use serde_json::{Map, Value, json};

use crate::{
    battery::{self, DEFAULT_JUDGE, NATIVE_SCORER_ORIGIN},
    calibration::{path_arg, write_output},
    json::dumps,
    math::round,
    providers::{JevScorer, PRODUCTION_JEV_ENDPOINT, ScoreRequest},
};

use evidence::{Header, Kind, Manifest, Score};

type Result<T> = std::result::Result<T, String>;
const PERCENTILE: f64 = 0.02;
const MIN_FLOOR: f64 = 0.30;
const MAX_FLOOR: f64 = 0.70;

fn score_for(row: &Score, id: &str) -> Result<f64> {
    row.scores[id]
        .as_f64()
        .ok_or_else(|| format!("missing or invalid score for {id}"))
}

fn auc(human: &[f64], ai: &[f64]) -> f64 {
    let mut merged: Vec<_> = human
        .iter()
        .map(|&score| (score, true))
        .chain(ai.iter().map(|&score| (score, false)))
        .collect();
    merged
        .sort_by(|(a, label_a), (b, label_b)| a.partial_cmp(b).unwrap().then(label_a.cmp(label_b)));
    let (mut ranks, mut i) = (0.0, 0);
    while i < merged.len() {
        let tied = merged[i..]
            .iter()
            .take_while(|(score, _)| *score == merged[i].0);
        let (count, positives) = tied.fold((0, 0), |(count, positives), (_, positive)| {
            (count + 1, positives + usize::from(*positive))
        });
        let j = i + count;
        ranks += (i + j + 1) as f64 / 2.0 * positives as f64;
        i = j;
    }
    let human = human.len() as f64;
    (ranks - human * (human + 1.0) / 2.0) / (human * ai.len() as f64)
}

fn proportion(count: usize, total: usize, digits: usize) -> Result<f64> {
    if total == 0 {
        return Err("division by zero".into());
    }
    Ok(round(count as f64 / total as f64, digits))
}

fn mean_delta(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    // Sum exact ratios before dividing and rounding the mean.
    let sum: BigRational = values
        .iter()
        .filter_map(|&value| BigRational::from_float(value))
        .sum();
    let count = BigRational::from_integer(values.len().into());
    (sum / count).to_f64().map(|mean| round(mean, 3))
}

fn derive(rows: &[Score], manifest: &Manifest, selected_count: usize) -> Result<Value> {
    let human: Vec<_> = rows
        .iter()
        .filter(|r| r.sample.kind == Kind::Human)
        .collect();
    let ai: Vec<_> = rows.iter().filter(|r| r.sample.kind == Kind::Ai).collect();
    let originals: HashMap<_, _> = ai
        .iter()
        .map(|&row| ((&row.sample.pair, &row.sample.text_hash), row))
        .collect();
    let pairs: Vec<_> = rows
        .iter()
        .filter(|row| row.sample.kind == Kind::Edited)
        .filter_map(|edit| {
            originals
                .get(&(&edit.sample.pair, &edit.sample.source_hash))
                .map(|&original| (original, edit))
        })
        .collect();
    let mut ids: Vec<_> = human
        .first()
        .ok_or("No human scores in the corpus study")?
        .scores
        .as_object()
        .expect("validated corpus scores")
        .keys()
        .map(String::as_str)
        .collect();
    ids.sort_unstable();
    let (human_b, human_a): (Vec<_>, Vec<_>) = human
        .iter()
        .copied()
        .partition(|row| row.sample.second_half());
    let ai_b: Vec<_> = ai
        .iter()
        .copied()
        .filter(|row| row.sample.second_half())
        .collect();
    let edited_b: Vec<_> = pairs
        .iter()
        .map(|&(_, edit)| edit)
        .filter(|row| row.sample.second_half())
        .collect();
    let mut params = Map::new();
    let mut floors = Vec::new();
    for &id in &ids {
        let mut clean_a: Vec<_> = human_a
            .iter()
            .map(|row| score_for(row, id).map(|score| (score, &row.scores[id])))
            .collect::<Result<_>>()?;
        clean_a.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap());
        if clean_a.is_empty() {
            return Err("list index out of range".into());
        }
        let (raw, original_number) =
            clean_a[((PERCENTILE * clean_a.len() as f64) as usize).min(clean_a.len() - 1)];
        let floor = round(raw.clamp(MIN_FLOOR, MAX_FLOOR), 2);
        floors.push((id, floor));
        let param = battery::installed()
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("KeyError: {}", crate::cli::repr(id)))?;
        let delta: Vec<_> = pairs
            .iter()
            .map(|(a, e)| Ok(score_for(e, id)? - score_for(a, id)?))
            .collect::<Result<_>>()?;
        let below_floor = |sample: &[&Score]| {
            let mut count = 0;
            for row in sample {
                count += usize::from(score_for(row, id)? < floor);
            }
            proportion(count, sample.len(), 4)
        };
        let positive: Vec<_> = human
            .iter()
            .map(|r| score_for(r, id))
            .collect::<Result<_>>()?;
        let negative: Vec<_> = ai.iter().map(|r| score_for(r, id)).collect::<Result<_>>()?;
        let human_p2 = if original_number.is_f64() {
            json!(round(raw, 3))
        } else {
            original_number.clone()
        };
        params.insert(
            id.to_owned(),
            json!({
                "floor": floor,
                "definition_hash": battery::param_hash(param),
                "human_p2_A": human_p2,
                "clamped_low": raw < MIN_FLOOR,
                "human_false_reject_B": below_floor(&human_b)?,
                "ai_flagged_B": below_floor(&ai_b)?,
                "auc_human_vs_ai": round(auc(&positive, &negative), 3),
                "expert_edit_mean_delta": mean_delta(&delta),
            }),
        );
    }
    let pass_all = |sample: &[&Score]| -> Result<f64> {
        let mut count = 0;
        'rows: for row in sample {
            for &(id, floor) in &floors {
                if score_for(row, id)? < floor {
                    continue 'rows;
                }
            }
            count += 1;
        }
        proportion(count, sample.len(), 4)
    };
    Ok(json!({
        "policy": {
            "percentile": PERCENTILE,
            "min_floor": MIN_FLOOR,
            "max_floor": MAX_FLOOR,
            "split": "parity of the first 16 hex digits of sha256(text): even=A chooses, odd=B reports",
        },
        "rubric_hash": manifest.rubric_hash,
        "judge_model": manifest.judge_model,
        "corpora": manifest.corpora,
        "corpus_score_manifest_hash": manifest.digest(),
        "study_coverage": { "selected": selected_count, "scored": rows.len() },
        "counts": {
            "human": human.len(),
            "human_A": human_a.len(),
            "human_B": human_b.len(),
            "ai": ai.len(),
            "pairs": pairs.len(),
        },
        "held_out_pass_all_B": {
            "human": pass_all(&human_b)?, "ai": pass_all(&ai_b)?, "edited": pass_all(&edited_b)?,
        },
        "parameters": params,
    }))
}

fn read_study(
    data: &Path,
    input: &str,
    per_domain: Option<i64>,
) -> Result<(Manifest, Vec<evidence::Entry>)> {
    let mut lines = input.lines().filter(|line| !line.trim().is_empty());
    let manifest = match (lines.next(), per_domain) {
        (Some(line), per_domain) => {
            let header = evidence::decode::<Header>(line).map_err(
                |_| "Missing or invalid corpus score manifest; rescore the corpus into a new file",
            )?;
            let manifest = header.corpus_score_manifest;
            let expected = Manifest::read(data, per_domain.unwrap_or(manifest.per_domain))?;
            if manifest != expected {
                return Err("Corpus score manifest does not match the current judge, rubric, corpus files, or sampling settings; rescore into a new file".into());
            }
            manifest
        }
        (None, Some(per_domain)) if input.is_empty() => Manifest::read(data, per_domain)?,
        (None, _) => return Err("Corpus scores require a score-time manifest".into()),
    };
    let entries = evidence::load_entries(data, &manifest, lines.map(evidence::decode))?;
    Ok((manifest, entries))
}

fn run_floors(args: &Value, data: &Path) -> Result<()> {
    let mut file = File::open(path_arg(args, "scores")).map_err(|error| error.to_string())?;
    file.lock_shared().map_err(|error| error.to_string())?;
    let mut input = String::new();
    file.read_to_string(&mut input)
        .map_err(|error| error.to_string())?;
    drop(file);
    let (manifest, entries) = read_study(data, &input, None)?;
    let selected_count = entries.len();
    let rows: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| entry.score)
        .collect();
    let result = derive(&rows, &manifest, selected_count)?;
    write_output(
        &path_arg(args, "out"),
        dumps(&result, Some(1), true) + "\n",
        false,
    )?;
    let params = result["parameters"].as_object().unwrap();
    crate::output::print_line(format_args!(
        "{} floors from {} human / {} AI texts; held-out human pass-all {:.1}%, AI {:.1}%",
        params.len(),
        result["counts"]["human"],
        result["counts"]["ai"],
        result["held_out_pass_all_B"]["human"].as_f64().unwrap() * 100.0,
        result["held_out_pass_all_B"]["ai"].as_f64().unwrap() * 100.0,
    ))?;
    let clamped = params
        .iter()
        .filter(|(_, value)| value["clamped_low"] == true)
        .map(|(id, _)| id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    crate::output::print_line(format_args!(
        "cannot reach the target even at 0.30: {clamped}"
    ))
}

#[derive(Default)]
struct Stats {
    ok: usize,
    error: usize,
    cost: f64,
}

fn report_progress(message: impl AsRef<str>) {
    crate::output::print_progress(format_args!("{}", message.as_ref()));
}

fn run_score(args: &Value, data: &Path) -> Result<()> {
    let output = path_arg(args, "out");
    let concurrency = args["concurrency"].as_i64().unwrap_or(12);
    if concurrency < 1 {
        return Err("Corpus scoring concurrency must be positive".into());
    }
    if let Some(parent) = output.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .create(true)
        .append(true)
        .open(&output)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    file.lock().map_err(|error| error.to_string())?;
    let mut input = String::new();
    file.read_to_string(&mut input)
        .map_err(|error| error.to_string())?;
    if !input.is_empty() && !input.ends_with('\n') {
        return Err(
            "Corpus score file has an unterminated record; repair it before resuming".into(),
        );
    }
    let (manifest, entries) = read_study(
        data,
        &input,
        Some(args["per_domain"].as_i64().unwrap_or(1000)),
    )?;
    let total = entries.len();
    let todo: Vec<_> = entries
        .into_iter()
        .filter(|entry| entry.score.is_none())
        .collect();
    let n = todo.len();
    report_progress(format!(
        "pool {total}; {} already scored; {n} to score",
        total - n
    ));
    let study_hash = manifest.digest();
    if input.is_empty() {
        evidence::save(
            &mut file,
            &Header {
                corpus_score_manifest: manifest,
            },
        )?;
    }
    drop(input);
    if n == 0 {
        return Ok(());
    }
    let key_value = crate::providers::openrouter_key()?;
    let scorer =
        JevScorer::new(&key_value, DEFAULT_JUDGE, None).map_err(|error| error.to_string())?;
    if scorer.evidence_origin() != NATIVE_SCORER_ORIGIN
        || scorer.evaluator_endpoint() != PRODUCTION_JEV_ENDPOINT
    {
        return Err("Corpus scoring requires the pinned production evaluator".into());
    }
    let output_and_stats = Mutex::new((file, Stats::default()));
    let next = AtomicUsize::new(0);
    let start = Instant::now();
    thread::scope(|scope| -> Result<()> {
        let mut jobs = Vec::new();
        for _ in 0..concurrency.min(n as i64) {
            jobs.push(scope.spawn(|| -> Result<()> {
                while let Some(entry) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let text = entry.text.as_str();
                    let original = entry.source.as_deref().unwrap_or(text);
                    let mut last_error = String::new();
                    let mut result = None;
                    for attempt in 1..=3 {
                        match scorer.score_detailed(ScoreRequest {
                            text,
                            original,
                            profile: evidence::PROFILE,
                            allow: &[],
                            context: &json!({}),
                            stage: evidence::STAGE,
                            shuffle_seed: None,
                        }) {
                            Ok(scored) => {
                                result = Some(scored);
                                break;
                            }
                            Err(error) => {
                                last_error = format!(
                                    "{}: {}",
                                    error.name,
                                    error.message.chars().take(160).collect::<String>()
                                );
                                thread::sleep(Duration::from_secs(2 * attempt));
                            }
                        }
                    }
                    let (file, stats) = &mut *output_and_stats.lock().unwrap();
                    let Some((scores, cost)) = result else {
                        stats.error += 1;
                        report_progress(format!(
                            "ERROR {} {} {last_error}",
                            json!(entry.sample.kind).as_str().unwrap(),
                            entry.sample.group.as_deref().unwrap_or_default()
                        ));
                        continue;
                    };
                    let row = Score {
                        study_hash: study_hash.clone(),
                        sample: entry.sample.clone(),
                        scores: Value::Object(
                            scores
                                .into_iter()
                                .map(|(id, record)| (id, record["score"].clone()))
                                .collect(),
                        ),
                        cost,
                    };
                    evidence::save(file, &row)?;
                    stats.ok += 1;
                    stats.cost += cost;
                    if stats.ok % 250 == 0 {
                        report_progress(format!(
                            "{}/{n} scored, {} errors, ${:.3}, {:.1}/s",
                            stats.ok,
                            stats.error,
                            stats.cost,
                            stats.ok as f64 / start.elapsed().as_secs_f64()
                        ));
                    }
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join()
                .map_err(|_| "corpus scoring worker failed".to_owned())??;
        }
        Ok(())
    })?;
    let (_, stats) = output_and_stats.into_inner().unwrap();
    report_progress(format!(
        "done: {} scored, {} errors, ${:.3}",
        stats.ok, stats.error, stats.cost
    ));
    Ok(())
}

pub fn run(args: &[String]) -> i32 {
    crate::cli::run_command("corpus_floors", args, |args| {
        let data = crate::workspace().join("data/external");
        match args["command"].as_str() {
            Some("score") => run_score(args, &data),
            Some("select") => {
                let previous = args["previous"].as_str().map(Path::new);
                evidence::record_selection(
                    &path_arg(args, "data"),
                    &path_arg(args, "out"),
                    previous,
                    args["per_domain"].as_i64().unwrap_or(1000),
                )
            }
            _ => run_floors(args, &data),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::mean_delta;

    #[test]
    fn expert_edit_mean_rounds_the_exact_average() {
        let delta = [
            -0.03999999999999998,
            0.911,
            -0.135,
            0.287,
            0.18399999999999994,
            0.026000000000000023,
        ];
        assert_eq!(mean_delta(&delta), Some(0.205));
    }
}
