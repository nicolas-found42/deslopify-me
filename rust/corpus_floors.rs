mod pool;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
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
use sha2::{Digest, Sha256};

use crate::{
    battery::{self, DEFAULT_JUDGE},
    calibration::{jsonl, path_arg, read_text, rounded, text_hash, word_count, write_output},
    json::dumps,
    providers::{JevScorer, ScoreRequest},
};

type Result<T> = std::result::Result<T, String>;
const PERCENTILE: f64 = 0.02;
const MIN_FLOOR: f64 = 0.30;
const MAX_FLOOR: f64 = 0.70;

fn key(item: &Value) -> String {
    let digest = text_hash(item["text"].as_str().unwrap_or_default());
    format!(
        "{}:{}",
        item["kind"].as_str().unwrap_or_default(),
        &digest[..16]
    )
}

fn second_half(row: &Value) -> Result<bool> {
    let hex = row["key"]
        .as_str()
        .and_then(|v| v.split(':').nth(1))
        .ok_or_else(|| "missing score key hash".to_owned())?;
    let hex = hex.trim().strip_prefix(['+', '-']).unwrap_or(hex.trim());
    let hex = hex
        .strip_prefix("0x")
        .or_else(|| hex.strip_prefix("0X"))
        .unwrap_or(hex);
    let cleaned = hex.replace('_', "");
    if cleaned.is_empty() || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid score key hash: {hex}"));
    }
    Ok(cleaned.chars().last().unwrap().to_digit(16).unwrap() % 2 != 0)
}

fn score_for(row: &Value, id: &str) -> Result<f64> {
    row["scores"][id]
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

fn checksums(data: &Path) -> Result<Map<String, Value>> {
    let mut result = Map::new();
    for dataset in ["mage", "beemo"] {
        let mut paths = match fs::read_dir(data.join(dataset)) {
            Ok(entries) => entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .collect::<Vec<_>>(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.to_string()),
        };
        paths.sort();
        for path in paths {
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("csv" | "parquet")
            ) {
                continue;
            }
            let mut file =
                File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let mut hash = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = file.read(&mut buf).map_err(|error| error.to_string())?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            result.insert(
                format!("{dataset}/{}", path.file_name().unwrap().to_string_lossy()),
                json!(format!("{:x}", hash.finalize())),
            );
        }
    }
    Ok(result)
}

fn proportion(count: usize, total: usize, digits: usize) -> Result<f64> {
    if total == 0 {
        return Err("division by zero".into());
    }
    Ok(rounded(count as f64 / total as f64, digits))
}

fn mean_delta(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    // Python statistics.mean sums exact ratios before dividing and rounding.
    let sum: BigRational = values
        .iter()
        .filter_map(|&value| BigRational::from_float(value))
        .sum();
    let count = BigRational::from_integer(values.len().into());
    (sum / count).to_f64().map(|mean| rounded(mean, 3))
}

fn derive(rows: &[Value], data: &Path) -> Result<Value> {
    let human: Vec<_> = rows.iter().filter(|r| r["kind"] == "human").collect();
    let ai: Vec<_> = rows.iter().filter(|r| r["kind"] == "ai").collect();
    let mut edited = HashMap::new();
    for row in rows.iter().filter(|r| r["kind"] == "edited") {
        let pair = row
            .get("pair")
            .ok_or_else(|| "KeyError: 'pair'".to_owned())?;
        edited.insert(dumps(pair, None, false), row);
    }
    let mut pairs = Vec::new();
    for row in &ai {
        let pair = row
            .get("pair")
            .ok_or_else(|| "KeyError: 'pair'".to_owned())?;
        if let Some(edit) = edited.get(&dumps(pair, None, false)) {
            pairs.push((*row, *edit));
        }
    }
    let mut ids: Vec<_> = human
        .first()
        .ok_or_else(|| "list index out of range".to_owned())?["scores"]
        .as_object()
        .ok_or_else(|| "missing human scores".to_owned())?
        .keys()
        .map(String::as_str)
        .collect();
    ids.sort_unstable();
    let (mut human_a, mut human_b, mut ai_b, mut edited_b) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &row in &human {
        if second_half(row)? {
            human_b.push(row);
        } else {
            human_a.push(row);
        }
    }
    for &row in &ai {
        if second_half(row)? {
            ai_b.push(row);
        }
    }
    for &(_, edit) in &pairs {
        if second_half(edit)? {
            edited_b.push(edit);
        }
    }
    let mut params = Map::new();
    let mut floors = Vec::new();
    for &id in &ids {
        let mut clean_a: Vec<_> = human_a
            .iter()
            .map(|row| score_for(row, id).map(|score| (score, &row["scores"][id])))
            .collect::<Result<_>>()?;
        clean_a.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap());
        if clean_a.is_empty() {
            return Err("list index out of range".into());
        }
        let (raw, original_number) =
            clean_a[((PERCENTILE * clean_a.len() as f64) as usize).min(clean_a.len() - 1)];
        let floor = rounded(raw.clamp(MIN_FLOOR, MAX_FLOOR), 2);
        floors.push((id, floor));
        let param = battery::installed()
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("KeyError: {}", crate::cli::repr(id)))?;
        let delta: Vec<_> = pairs
            .iter()
            .map(|(a, e)| Ok(score_for(e, id)? - score_for(a, id)?))
            .collect::<Result<_>>()?;
        let below_floor = |sample: &[&Value]| {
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
            json!(rounded(raw, 3))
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
                "auc_human_vs_ai": rounded(auc(&positive, &negative), 3),
                "expert_edit_mean_delta": mean_delta(&delta),
            }),
        );
    }
    let pass_all = |sample: &[&Value]| -> Result<f64> {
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
            "split": "sha256(text) parity: even=A chooses, odd=B reports",
        },
        "rubric_hash": battery::rubric_hash(battery::installed()),
        "judge_model": DEFAULT_JUDGE,
        "corpora": checksums(data)?,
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

fn run_floors(args: &Value, data: &Path) -> Result<()> {
    let rows = jsonl(&read_text(&path_arg(args, "scores"))?)?;
    let result = derive(&rows, data)?;
    write_output(
        &path_arg(args, "out"),
        dumps(&result, Some(1), true) + "\n",
        false,
    )?;
    let params = result["parameters"].as_object().unwrap();
    crate::arguments::print_line(format_args!(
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
    crate::arguments::print_line(format_args!(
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
    crate::arguments::print_flushed_line(format_args!("{}", message.as_ref()));
}

fn run_score(args: &Value, data: &Path) -> Result<()> {
    let output = path_arg(args, "out");
    let items = pool::build(data, args["per_domain"].as_i64().unwrap_or(1000))?;
    let mut done = HashSet::new();
    if output.exists() {
        for row in jsonl(&read_text(&output)?)? {
            done.insert(
                row["key"]
                    .as_str()
                    .ok_or_else(|| "KeyError: 'key'".to_owned())?
                    .to_owned(),
            );
        }
    }
    let todo: Vec<_> = items
        .iter()
        .filter(|item| !done.contains(&key(item)))
        .collect();
    if let Some(parent) = output.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    report_progress(format!(
        "pool {}; {} already scored; {} to score",
        items.len(),
        done.len(),
        todo.len()
    ));
    let concurrency = args["concurrency"].as_i64().unwrap_or(12);
    if concurrency < 0 {
        return Err("Semaphore initial value must be >= 0".into());
    }
    let key_value = std::env::var("OPENROUTER_API_KEY")
        .map_err(|_| "KeyError: 'OPENROUTER_API_KEY'".to_owned())?;
    let scorer =
        JevScorer::new(&key_value, DEFAULT_JUDGE, None).map_err(|error| error.to_string())?;
    let stats = Mutex::new(Stats::default());
    let next = AtomicUsize::new(0);
    let start = Instant::now();
    let n = todo.len();
    if n > 0 && concurrency == 0 {
        // The original zero-permit semaphore never starts a queued item.
        loop {
            thread::park();
        }
    }
    thread::scope(|scope| -> Result<()> {
        let mut jobs = Vec::new();
        for _ in 0..concurrency.min(n as i64) {
            jobs.push(scope.spawn(|| -> Result<()> {
                while let Some(item) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let text = item["text"].as_str().unwrap();
                    let original = item["source"].as_str().unwrap_or(text);
                    let mut last_error = String::new();
                    let mut result = None;
                    for attempt in 1..=3 {
                        match scorer.score_detailed(ScoreRequest {
                            text,
                            original,
                            profile: "general",
                            allow: &[],
                            context: &json!({}),
                            stage: "corpus_floor_study",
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
                    let mut stats = stats.lock().unwrap();
                    let Some((scores, cost)) = result else {
                        stats.error += 1;
                        report_progress(format!(
                            "ERROR {} {} {last_error}",
                            item["kind"].as_str().unwrap(),
                            item["group"].as_str().unwrap_or_default()
                        ));
                        continue;
                    };
                    let mut row = Map::new();
                    row.insert("key".into(), json!(key(item)));
                    row.extend(
                        item.as_object()
                            .unwrap()
                            .iter()
                            .filter(|(k, _)| !matches!(k.as_str(), "source" | "text"))
                            .map(|(key, value)| (key.clone(), value.clone())),
                    );
                    row.insert("words".into(), json!(word_count(text)));
                    row.insert("cost".into(), json!(cost));
                    row.insert(
                        "scores".into(),
                        Value::Object(
                            scores
                                .into_iter()
                                .map(|(p, r)| (p, r["score"].clone()))
                                .collect(),
                        ),
                    );
                    let mut file = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&output)
                        .map_err(|error| format!("{}: {error}", output.display()))?;
                    file.write_all((dumps(&Value::Object(row), None, true) + "\n").as_bytes())
                        .map_err(|error| error.to_string())?;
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
    let stats = stats.into_inner().unwrap();
    report_progress(format!(
        "done: {} scored, {} errors, ${:.3}",
        stats.ok, stats.error, stats.cost
    ));
    Ok(())
}

pub fn run(args: &[String]) -> i32 {
    let args = match crate::cli::parse("corpus_floors", args) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let data = crate::workspace().join("data/external");
    let result = if args["command"] == "score" {
        run_score(&args, &data)
    } else {
        run_floors(&args, &data)
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            crate::arguments::print_stderr(format_args!("{error}"));
            1
        }
    }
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
