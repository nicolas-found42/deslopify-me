use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Value, json};

use super::{
    SPLITS,
    math::{binomial_upper, compensated_sum, power, wilson_interval},
};
use crate::battery::{self, Param};

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub false_accept: f64,
    pub false_reject: f64,
    pub confidence: f64,
}

type Records<'a> = [&'a Value];

fn errors(count: usize, mistakes: usize, confidence: f64) -> Value {
    let rate = (count > 0).then(|| mistakes as f64 / count as f64);
    json!({
        "errors": mistakes,
        "count": count,
        "rate": rate,
        "interval": wilson_interval(mistakes, count, confidence),
        "upper_bound": binomial_upper(mistakes, count, confidence),
    })
}

fn classify(
    rows: &Records<'_>,
    label: impl Fn(&Value) -> bool,
    predict: impl Fn(&Value) -> bool,
    confidence: f64,
) -> Value {
    let (mut good, mut bad, mut false_accept, mut false_reject) = (0, 0, 0, 0);
    let mut good_families: HashMap<&str, bool> = HashMap::new();
    let mut bad_families: HashMap<&str, bool> = HashMap::new();
    for row in rows {
        let accepted = predict(row);
        let family = row["family_id"].as_str().unwrap();
        if label(row) {
            good += 1;
            false_reject += usize::from(!accepted);
            *good_families.entry(family).or_default() |= !accepted;
        } else {
            bad += 1;
            false_accept += usize::from(accepted);
            *bad_families.entry(family).or_default() |= accepted;
        }
    }
    json!({
        "records": rows.len(),
        "families": rows.iter().map(|row| row["family_id"].as_str().unwrap()).collect::<HashSet<_>>().len(),
        "record_false_accept": errors(bad, false_accept, confidence),
        "record_false_reject": errors(good, false_reject, confidence),
        "family_false_accept": errors(bad_families.len(), bad_families.values().filter(|v| **v).count(), confidence),
        "family_false_reject": errors(good_families.len(), good_families.values().filter(|v| **v).count(), confidence),
    })
}

fn score_passes(row: &Value, pid: &str, floor: f64) -> bool {
    row["scores"][pid]
        .as_f64()
        .is_some_and(|score| score >= floor)
}

fn rule_metrics(rows: &Records<'_>, pid: &str, floor: f64, confidence: f64) -> Value {
    classify(
        rows,
        |row| row["labels"][pid] == true,
        |row| score_passes(row, pid, floor),
        confidence,
    )
}

fn reliability(rows: &Records<'_>, pid: &str) -> Value {
    const BINS: usize = 10;
    let observed: Vec<(f64, bool)> = rows
        .iter()
        .filter_map(|row| Some((row["scores"][pid].as_f64()?, row["labels"][pid] == true)))
        .collect();
    let mut points = Vec::new();
    for bin in 0..BINS {
        let chunk: Vec<_> = observed
            .iter()
            .filter(|(score, _)| ((*score * BINS as f64) as usize).min(BINS - 1) == bin)
            .collect();
        if !chunk.is_empty() {
            points.push(json!({
                "lower": bin as f64 / BINS as f64,
                "upper": (bin + 1) as f64 / BINS as f64,
                "count": chunk.len(),
                "mean_probability": compensated_sum(chunk.iter().map(|(p, _)| *p)) / chunk.len() as f64,
                "observed_acceptability": chunk.iter().filter(|(_, label)| *label).count() as f64 / chunk.len() as f64,
            }));
        }
    }
    let brier_score = (!observed.is_empty()).then(|| {
        compensated_sum(
            observed
                .iter()
                .map(|(p, label)| power(p - f64::from(u8::from(*label)), 2.0)),
        ) / observed.len() as f64
    });
    json!({
        "brier_score": brier_score,
        "missing_scores": rows.len() - observed.len(),
        "bins": points,
        "note": "Descriptive reliability, not evidence of independence or perfect calibration.",
    })
}

fn within_risk(metrics: &Value, policy: Policy) -> bool {
    metrics["family_false_accept"]["upper_bound"]
        .as_f64()
        .unwrap_or(1.0)
        <= policy.false_accept
        && metrics["family_false_reject"]["upper_bound"]
            .as_f64()
            .unwrap_or(1.0)
            <= policy.false_reject
}

fn choose_floor(rows: &Records<'_>, param: &Param, policy: Policy) -> Value {
    let pid = &param.id;
    let threshold = param.floor();
    let mut candidates = vec![threshold, 1.0];
    for score in rows.iter().filter_map(|row| row["scores"][pid].as_f64()) {
        if score > 0.0 {
            candidates.push(score);
        }
        let higher = score.next_up();
        if higher > 0.0 && higher <= 1.0 {
            candidates.push(higher);
        }
    }
    candidates.sort_by(f64::total_cmp);
    candidates.dedup();

    let mut results = Vec::new();
    for floor in candidates.iter().copied() {
        let (mut good, mut bad): (HashMap<&str, bool>, HashMap<&str, bool>) =
            (HashMap::new(), HashMap::new());
        for row in rows {
            let accepts = score_passes(row, pid, floor);
            let label = row["labels"][pid] == true;
            let target = if label { &mut good } else { &mut bad };
            *target
                .entry(row["family_id"].as_str().unwrap())
                .or_default() |= label != accepts;
        }
        if good.is_empty()
            || bad.is_empty()
            || bad.values().filter(|v| **v).count() as f64 / bad.len() as f64 > policy.false_accept
            || good.values().filter(|v| **v).count() as f64 / good.len() as f64
                > policy.false_reject
        {
            continue;
        }
        let metrics = rule_metrics(rows, pid, floor, policy.confidence);
        if within_risk(&metrics, policy) {
            let rank = [
                metrics["family_false_reject"]["rate"].as_f64().unwrap(),
                metrics["family_false_accept"]["rate"].as_f64().unwrap(),
                (floor - threshold).abs(),
                floor,
            ];
            results.push((rank, floor, metrics));
        }
    }
    let chosen = results.into_iter().min_by(|(a, _, _), (b, _, _)| {
        a.iter()
            .zip(b)
            .map(|(left, right)| left.total_cmp(right))
            .find(|ordering| ordering.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some((_, floor, metrics)) = chosen {
        json!({
            "status": "candidate",
            "floor": floor,
            "candidates": candidates.len(),
            "metrics": metrics,
            "note": "Adaptively selected; approval requires independent frozen-test validation.",
        })
    } else {
        json!({
            "status": "insufficient_data_or_no_feasible_floor",
            "floor": null,
            "provisional_floor": param.threshold,
            "candidates": candidates.len(),
            "at_provisional_floor": rule_metrics(rows, pid, threshold, policy.confidence),
        })
    }
}

fn evaluate(rows: &Records<'_>, thresholds: &Map<String, Value>, confidence: f64) -> Value {
    let per_parameter: Map<String, Value> = thresholds
        .iter()
        .map(|(pid, floor)| {
            let mut value = rule_metrics(rows, pid, floor.as_f64().unwrap(), confidence);
            value["reliability"] = reliability(rows, pid);
            (pid.clone(), value)
        })
        .collect();
    let conjunction = |subset: &Records<'_>| {
        classify(
            subset,
            |row| row["document_acceptable"] == true,
            |row| {
                row["hard_gates_pass"] == true
                    && thresholds
                        .iter()
                        .all(|(pid, floor)| score_passes(row, pid, floor.as_f64().unwrap()))
            },
            confidence,
        )
    };
    let mut genres: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    let mut lengths: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for row in rows {
        let genre = row["genre"].as_str().unwrap();
        let length = match row["word_count"].as_u64().unwrap() {
            0..=100 => "1-100",
            101..=500 => "101-500",
            _ => "501+",
        };
        genres.entry(genre).or_default().push(row);
        lengths.entry(length).or_default().push(row);
    }
    let dimension = |groups: BTreeMap<&str, Vec<&Value>>| {
        groups
            .into_iter()
            .map(|(name, group)| (name.to_owned(), conjunction(&group)))
            .collect::<Map<_, _>>()
    };
    json!({
        "per_parameter": per_parameter,
        "mandatory_conjunction": conjunction(rows),
        "strata": {
            "genre": dimension(genres),
            "length": dimension(lengths),
        },
    })
}

pub(super) fn frozen_confidence(confidence: f64, params_count: usize) -> f64 {
    1.0 - (1.0 - confidence) / (2 * (params_count + 1)) as f64
}

pub(super) fn create(
    meta: &Value,
    rows: &[Value],
    dataset_digest: &str,
    params: &[Param],
    policy: Policy,
) -> Value {
    let calibration: Vec<_> = rows
        .iter()
        .filter(|row| row["split"] == "calibration")
        .collect();
    let selection: Map<_, _> = params
        .iter()
        .map(|param| (param.id.clone(), choose_floor(&calibration, param, policy)))
        .collect();
    let thresholds: Map<_, _> = params
        .iter()
        .map(|param| {
            let selected = &selection[&param.id]["floor"];
            let value = if selected.is_null() {
                json!(param.threshold)
            } else {
                selected.clone()
            };
            (param.id.clone(), value)
        })
        .collect();
    let comparisons = 2 * (params.len() + 1);
    let frozen_confidence = frozen_confidence(policy.confidence, params.len());
    let evaluations: Map<_, _> = SPLITS
        .iter()
        .map(|split| {
            let group: Vec<_> = rows.iter().filter(|row| row["split"] == *split).collect();
            let confidence = if *split == "frozen_test" {
                frozen_confidence
            } else {
                policy.confidence
            };
            (split.to_string(), evaluate(&group, &thresholds, confidence))
        })
        .collect();
    let frozen = &evaluations["frozen_test"];
    let sufficient = selection.values().all(|c| !c["floor"].is_null())
        && frozen["per_parameter"]
            .as_object()
            .unwrap()
            .values()
            .all(|metrics| within_risk(metrics, policy))
        && within_risk(&frozen["mandatory_conjunction"], policy);
    let status = if meta["label_source"] != "human" {
        "diagnostic_only"
    } else if sufficient {
        "validated"
    } else {
        "insufficient_data"
    };
    let mut report = json!({
        "schema_version": 1,
        "status": status,
        "label_source": meta["label_source"],
        "dataset_name": meta["name"],
        "dataset_digest": dataset_digest,
        "frozen_test_digest": meta["frozen_test_digest"],
        "base_manifest_hash": battery::manifest_hash(params),
        "rubric_hash": battery::rubric_hash(params),
        "scorer": meta["scorer"],
        "policy": {
            "max_false_accept": policy.false_accept,
            "max_false_reject": policy.false_reject,
            "confidence": policy.confidence,
        },
        "thresholds": thresholds,
        "selection": selection,
        "evaluations": evaluations,
        "confidence_policy": {
            "risk_unit": "independent document family; any error within a class counts",
            "selection": "adaptive calibration search; bounds are descriptive until frozen evaluation",
            "frozen_per_bound_confidence": frozen_confidence,
            "frozen_familywise_confidence": policy.confidence,
            "comparisons": comparisons,
        },
        "limitations": [
            "Synthetic labels and synthetic scores are diagnostics only.",
            "A passed statistical check does not prove zero risk or semantic correctness.",
            "The frozen test must not be reused to tune prompts, rules or thresholds after inspecting results.",
            "Stratum metrics are descriptive; sparse genres and lengths require more independent examples.",
        ],
    });
    report["report_digest"] = json!(battery::canonical_digest(&report));
    report
}

pub(super) fn equivalent_bounds(saved: &Value, computed: &Value) -> bool {
    fn probability_close(a: &Value, b: &Value) -> bool {
        match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (0.0..=1.0).contains(&a) && (a - b).abs() <= 1e-10,
            _ => false,
        }
    }

    fn matches(a: &Value, b: &Value) -> bool {
        if a == b {
            return true;
        }
        let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
            return false;
        };
        let bounds = ["errors", "count", "rate", "interval", "upper_bound"];
        if [a, b].iter().all(|value| {
            value.len() == bounds.len() && bounds.iter().all(|key| value.contains_key(*key))
        }) {
            return ["errors", "count", "rate"]
                .iter()
                .all(|key| a[*key] == b[*key])
                && probability_close(&a["upper_bound"], &b["upper_bound"])
                && matches!((a["interval"].as_array(), b["interval"].as_array()),
                    (Some(a), Some(b)) if a.len() == 2 && b.len() == 2
                        && a.iter().zip(b).all(|(a, b)| probability_close(a, b)));
        }
        a.len() == b.len()
            && a.iter()
                .all(|(key, value)| b.get(key).is_some_and(|other| matches(value, other)))
    }

    let (mut saved, mut computed) = (saved.clone(), computed.clone());
    let digest = saved
        .as_object_mut()
        .and_then(|object| object.shift_remove("report_digest"));
    computed
        .as_object_mut()
        .unwrap()
        .shift_remove("report_digest");
    // Earlier reports used different numerical approximations. Verify their
    // checksum, then allow only small differences in the recomputed bounds.
    digest == Some(json!(battery::canonical_digest(&saved))) && matches(&saved, &computed)
}
