//! Score candidate locator spans against the frozen diagnostic labels.
use deslopify_me::spec;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ops::Range;

#[derive(Deserialize)]
struct Corpus {
    families: Vec<Family>,
}

#[derive(Deserialize)]
struct Family {
    id: String,
    target_parameter: String,
    native_locator: bool,
    #[serde(default)]
    allowed_terms: Vec<String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    role: String,
    text: String,
    locator_spans: Vec<LabeledSpan>,
}

#[derive(Deserialize)]
struct LabeledSpan {
    start: usize,
    end: usize,
}

fn coordinates(range: &Range<usize>) -> (usize, usize) {
    (range.start, range.end)
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn assign(
    prediction: usize,
    predicted: &[Range<usize>],
    target: &[Range<usize>],
    owner: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for (label, span) in target.iter().enumerate() {
        if visited[label] || !overlaps(&predicted[prediction], span) {
            continue;
        }
        visited[label] = true;
        if owner[label].is_none_or(|prior| assign(prior, predicted, target, owner, visited)) {
            owner[label] = Some(prediction);
            return true;
        }
    }
    false
}

// Find a maximum-cardinality assignment. An earlier prediction can move to
// another label to make room for a prediction with fewer possible matches.
fn matched_spans(
    mut predicted: Vec<Range<usize>>,
    mut target: Vec<Range<usize>>,
) -> Vec<((usize, usize), (usize, usize))> {
    predicted.sort_unstable_by_key(coordinates);
    target.sort_unstable_by_key(coordinates);
    let mut owner = vec![None; target.len()];
    for prediction in 0..predicted.len() {
        assign(
            prediction,
            &predicted,
            &target,
            &mut owner,
            &mut vec![false; target.len()],
        );
    }
    owner
        .into_iter()
        .enumerate()
        .filter_map(|(label, prediction)| {
            Some((
                coordinates(&target[label]),
                coordinates(&predicted[prediction?]),
            ))
        })
        .collect()
}

fn score(corpus: &Corpus, profile: &str) -> Value {
    let mut rows = Vec::new();
    let (mut labels, mut targets_found, mut other_parameters, mut near_misses, mut near_miss_hits) =
        (0, 0, 0, 0, 0);
    for family in corpus
        .families
        .iter()
        .filter(|family| family.native_locator)
    {
        for case in family
            .cases
            .iter()
            .filter(|case| matches!(case.role.as_str(), "seeded" | "near_miss"))
        {
            let findings = spec::findings(&case.text, &family.allowed_terms, profile);
            let predicted: Vec<_> = findings
                .iter()
                .filter(|item| item["parameter_id"] == family.target_parameter)
                .map(|item| {
                    item["start"].as_u64().unwrap() as usize..item["end"].as_u64().unwrap() as usize
                })
                .collect();
            let target: Vec<_> = case
                .locator_spans
                .iter()
                .map(|span| span.start..span.end)
                .collect();
            let other = findings.len() - predicted.len();
            let n_target = target.len();
            let n_predictions = predicted.len();
            let matches = matched_spans(predicted, target);
            if case.role == "seeded" {
                labels += n_target;
                targets_found += matches.len();
                other_parameters += other;
            } else {
                near_misses += 1;
                near_miss_hits += usize::from(n_predictions > 0);
            }
            rows.push(json!({
                "case_id": case.id, "family_id": family.id, "role": case.role,
                "parameter_id": family.target_parameter, "label_count": n_target,
                "predictions": n_predictions, "matches": matches,
                "unmatched_target_predictions": n_predictions - matches.len(),
                "other_parameter_candidates": other,
            }));
        }
    }
    json!({
        "schema_version": 1, "profile": profile, "rows": rows,
        "targets": labels, "targets_found": targets_found, "missed_targets": labels - targets_found,
        "other_parameter_candidates_on_seeded": other_parameters,
        "near_misses": near_misses, "near_misses_flagged_for_target": near_miss_hits,
    })
}

fn main() {
    let corpus: Corpus =
        serde_json::from_str(include_str!("../rust/bench/reference_corpus.json")).unwrap();
    let profiles = ["general", "academic"].map(|profile| score(&corpus, profile));
    println!("{}", serde_json::to_string_pretty(&profiles).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broad_prediction_can_match_only_one_of_two_adjacent_labels() {
        let labels = vec![0..4, 4..8];
        assert_eq!(
            matched_spans(vec![0..8], labels.clone()),
            [((0, 4), (0, 8))]
        );
        assert!(matched_spans(vec![8..9], labels).is_empty());
    }

    #[test]
    fn repeated_phrases_use_their_offsets_and_prediction_order_does_not_change_matches() {
        let text = "robust robust";
        let labels = vec![0..6, 7..13];
        assert_eq!(&text[labels[0].clone()], &text[labels[1].clone()]);
        let expected = [((0, 6), (0, 6)), ((7, 13), (0, 13))];
        assert_eq!(matched_spans(vec![0..6, 0..13], labels.clone()), expected);
        assert_eq!(
            matched_spans(vec![0..13, 0..6], labels.into_iter().rev().collect()),
            expected
        );
    }
}
