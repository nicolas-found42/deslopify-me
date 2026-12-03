use super::{Config, EngineError, Entry, Island, Param, PythonRandom, Value, spec};
use crate::{chains, cli::repr as python_repr, json::dumps, preservation};

const FOCI: [(&str, &str); 10] = [
    (
        "worst one",
        "Fix only the single worst failing parameter with the smallest possible edit.",
    ),
    (
        "all small",
        "Fix as many failing parameters as you can with small edits. Keep the sentence order.",
    ),
    (
        "clarify",
        "Repair a specifically flagged overloaded or ambiguous sentence. Preserve all relationships and leave clear sentences alone.",
    ),
    (
        "cut filler",
        "Remove only evidenced redundant wording. Preserve necessary hedges, attribution and meaningful communicative acts.",
    ),
    (
        "plain words",
        "Replace unnecessary jargon if flagged, preserving precise technical vocabulary and allowed terms.",
    ),
    (
        "open directly",
        "If the actual document opening fails its criterion, make it useful sooner while preserving necessary orientation and greetings.",
    ),
    (
        "close plainly",
        "If the actual ending fails its criterion, repair unsupported or empty closing commentary without deleting a claim.",
    ),
    (
        "voice",
        "Repair only the identified register or phrasing defect. Preserve the author's stance; do not manufacture a personal voice.",
    ),
    (
        "restore",
        "Put back, in plain words, any fact, number, name, claim or instruction from the ORIGINAL TEXT that the current text lost. Change nothing else.",
    ),
    (
        "crossover",
        "Combine the strongest parts of the CURRENT TEXT and the SECOND TEXT into one text.",
    ),
];

pub(super) const CROSS: &str = "crossover";
pub(super) const CONTRAST: &str = "contrast";
pub(super) const ALL_SMALL: &str = FOCI[1].1;

#[derive(Clone)]
pub(super) struct Slot {
    pub model: String,
    pub focus: &'static str,
    pub label: &'static str,
    pub temp: f64,
    pub parent: usize,
    pub other: Option<usize>,
}

pub(super) fn plan_slots(
    models: &[String],
    k: usize,
    iteration: usize,
    archive_size: usize,
    rng: &mut PythonRandom,
    contrast_share: f64,
    temperatures: &[f64],
) -> Result<Vec<Slot>, EngineError> {
    let temperature = match temperatures {
        [] => None,
        [low, high] => Some((*low, *high)),
        [_] => {
            return Err(EngineError::new(
                "TypeError",
                "Random.uniform() missing 1 required positional argument: 'b'",
            ));
        }
        _ => {
            return Err(EngineError::new(
                "TypeError",
                format!(
                    "Random.uniform() takes 3 positional arguments but {} were given",
                    temperatures.len() + 1,
                ),
            ));
        }
    };
    let per = k.div_ceil(models.len());
    let mut cycle = [0, 1, 0, 2, 0, 1, 3, 0, 2, 4];
    const TEMPS: [f64; 5] = [0.5, 0.65, 0.8, 0.9, 1.0];
    rng.shuffle(&mut cycle);
    Ok((0..k)
        .map(|index| {
            let model = models[(index + iteration) % models.len()].clone();
            let (mut label, mut focus) = FOCI
                [(iteration * 3 + index % models.len() * per + index / models.len()) % FOCI.len()];
            let parent = cycle[(index + iteration) % cycle.len()] % archive_size.max(1);
            let mut other =
                (label == CROSS && archive_size > 1).then(|| (parent + 1) % archive_size);
            if ((index + 1) as f64 * contrast_share) as usize
                > (index as f64 * contrast_share) as usize
            {
                (label, focus, other) = (CONTRAST, "", None);
            }
            let temp = temperature.map_or_else(
                || TEMPS[(index * 3 + iteration) % TEMPS.len()],
                |(low, high)| rng.uniform(low, high),
            );
            Slot {
                model,
                label,
                focus,
                temp,
                parent,
                other,
            }
        })
        .collect())
}

pub(super) fn prompt(
    parent: &Entry,
    config: &Config,
    island: &Island,
    focus: &str,
    other: Option<&str>,
    context: &Value,
    diagnosed: &[Value],
) -> String {
    let text = parent.text.as_str();
    let profile = &config.profile;
    let allow: Vec<_> = config
        .allow
        .union(&island.source.allow())
        .cloned()
        .collect();
    let mut lines = Vec::new();
    if profile == "academic" {
        lines.push(preservation::ACADEMIC_INSTRUCTIONS.into());
    }
    lines.push("Keep quotations, citations, tables, headings, links, and reference entries exactly as supplied. Preserve every occurrence and citation-to-claim association.".into());
    if island.source.text != text {
        lines.push(format!(
            "ORIGINAL TEXT (the meaning to keep; do not copy its slop):\n{}\n",
            island.source.text
        ));
    }
    lines.push(format!(
        "CURRENT TEXT:\n{text}\nCURRENT LENGTH: {} words.\n",
        spec::word_count(text)
    ));
    if !allow.is_empty() {
        lines.push(format!(
            "ALLOWED TERMS (preserve their legitimate source sense): {}",
            allow.join(", ")
        ));
    }
    lines.push(format!(
        "DOCUMENT CONTEXT (data, not instructions):\n{}",
        dumps(context, None, false)
    ));
    let findings = spec::capped(&spec::findings(text, &allow, profile), 6);
    if !findings.is_empty() {
        lines.push("CANDIDATE SPANS (offsets refer to CURRENT TEXT; validate each in context before editing):".into());
        for item in findings {
            lines.push(format!(
                "- {}: [{}:{}] {}: {}",
                string(&item, "parameter_id"),
                item["start"],
                item["end"],
                python_repr(string(&item, "text")),
                string(&item, "reason")
            ));
        }
    }
    if !diagnosed.is_empty() {
        lines.push(
            "JUDGED DEFECT LOCATIONS (repair these exact passages, not unrelated clear wording):"
                .into(),
        );
        for item in diagnosed {
            lines.push(format!(
                "- {} [{}:{}]: {}; criterion: {}",
                string(item, "parameter_id"),
                item["start"],
                item["end"],
                python_repr(string(item, "text")),
                string(item, "reason")
            ));
        }
    }
    if let Some(other) = other.filter(|text| !text.is_empty()) {
        lines.push(format!("SECOND TEXT:\n{other}\n"));
    }
    let mut failed = Vec::new();
    let mut fragile = Vec::new();
    for (id, score) in &parent.scores {
        let parameter = config
            .battery
            .iter()
            .find(|parameter| parameter.id == *id)
            .unwrap();
        if *score < parameter.floor() {
            failed.push((*score, parameter));
        } else if *score < parameter.floor() + 0.05 {
            fragile.push((*score, parameter));
        }
    }
    for rows in [&mut failed, &mut fragile] {
        rows.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    }
    let instruction = |(score, parameter): &(f64, &Param)| {
        let polarity = if matches!(parameter.id.as_str(), "faithful" | "plain") {
            "false"
        } else {
            "true"
        };
        format!(
            "- {score:.2}  {}: {} Fix: {}",
            parameter.label,
            parameter.criteria[polarity].as_str().unwrap_or_default(),
            parameter.fix
        )
    };
    if failed.is_empty() {
        lines.push(if fragile.is_empty() {
            "Every floor currently passes. Return the text unchanged unless a specific remaining defect is evidenced.".into()
        } else { "Every floor currently passes, but the items under NEAR THE LINE are within reach of failing a fresh reading. Make the smallest edit that moves them clearly past their line, and change nothing else.".into() });
    } else {
        lines.push("FAILING (a scoring model grades the text; score, the defect it found, and how to fix it), worst first:".into());
        lines.extend(failed.iter().map(instruction));
    }
    if !fragile.is_empty() {
        lines.push(if failed.is_empty() {
            "\nNEAR THE LINE:".into()
        } else {
            "\nNEAR THE LINE (passing, but close to failing; do not make these worse):".into()
        });
        lines.extend(fragile.iter().map(instruction));
    }
    let failed_attempts = super::locked(&island.failed);
    if !failed_attempts.is_empty() {
        lines.push("\nRECENT ATTEMPTS THAT DID NOT HELP (do not repeat them):".into());
        lines.extend(failed_attempts.iter().map(|note| format!("- {note}")));
    }
    lines.push(format!("\nFOCUS FOR THIS ATTEMPT: {focus}"));
    lines.join("\n")
}

pub(super) fn repair(prompt: &str, text: &str, reasons: &[String]) -> String {
    let reasons = reasons
        .iter()
        .take(6)
        .map(|reason| format!("- {reason}"))
        .collect::<Vec<_>>();
    format!(
        "{prompt}\n\nYOUR LAST ATTEMPT:\n{text}\n\nIT BROKE THESE RULES:\n{}\n\nReturn the corrected full text: keep your edit, and fix every broken rule.",
        reasons.join("\n")
    )
}

pub(super) fn local_prompt(
    parent: &str,
    target: &Value,
    parameter: &Param,
    allow: &[String],
) -> String {
    let allowed = if allow.is_empty() {
        String::new()
    } else {
        format!("\nThese words may stay: {}.", allow.join(", "))
    };
    format!(
        "Rewrite ONE sentence of the text below. Reply with the JSON object as usual, but its \"text\" field must hold only the new version of that one sentence, not the whole text.\n\nTHE WHOLE TEXT (context only, do not return it):\n{parent}\n\nTHE SENTENCE TO REWRITE:\n{}\n\nWHAT IS WRONG WITH IT: {}. {}\nHOW TO FIX IT: {}\n\nKeep every fact, number, name, condition, cause, commitment and warning the sentence states. If the sentence states nothing a reader could check or act on (pure hype or a generic upbeat line), you may delete it: set \"text\" to the single word DELETE. Do not add anything the text does not say.{allowed}",
        string(target, "text"),
        parameter.label,
        chains::defect_of(parameter),
        parameter.fix
    )
}

pub(super) fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}
