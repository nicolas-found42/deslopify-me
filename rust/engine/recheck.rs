use super::{RECHECK_BAND, Scores};
use crate::preservation::{AUTO_ACCEPT, Audit};
use indexmap::IndexMap;
use serde_json::json;

pub fn recheck_merge(readings: &[f64], floor: f64) -> (f64, bool) {
    match readings {
        [value] => (*value, true),
        [a, b] => (a.min(*b), (*a >= floor) != (*b >= floor)),
        [a, b, c, ..] => {
            let mut first = [*a, *b, *c];
            first.sort_by(f64::total_cmp);
            (first[1], false)
        }
        [] => (0.0, true),
    }
}

/// The first meaning audit decides which answers can change on a repeat.
/// All other answers, including the two waiver controls, keep their first value.
pub(crate) struct AuditRechecks {
    readings: IndexMap<String, Vec<f64>>,
}

impl AuditRechecks {
    /// A failure below the repeat band rules out repeats for the entire audit.
    /// A passing audit produces an empty set of readings.
    pub(crate) fn start(audit: &Audit) -> Option<Self> {
        let mut readings = IndexMap::new();
        for (id, value) in audit.checked() {
            if let Some(score) = value.as_f64().filter(|score| *score < AUTO_ACCEPT) {
                if score < AUTO_ACCEPT - RECHECK_BAND {
                    return None;
                }
                readings.insert(id, vec![score]);
            }
        }
        Some(Self { readings })
    }

    pub(crate) fn needs_reply(&self) -> bool {
        self.readings
            .values()
            .any(|row| recheck_merge(row, AUTO_ACCEPT).1)
    }

    pub(crate) fn with_reply(
        mut self,
        probability: impl Fn(&str) -> Result<f64, String>,
    ) -> Result<Self, String> {
        for (id, row) in &mut self.readings {
            if recheck_merge(row, AUTO_ACCEPT).1 {
                row.push(probability(id)?);
            }
        }
        Ok(self)
    }

    pub(crate) fn finish(self, audit: &mut Audit) -> Option<(IndexMap<String, Vec<f64>>, Scores)> {
        if self.needs_reply() {
            return None;
        }
        let mut merged = Scores::new();
        for (id, row) in &self.readings {
            let (value, _) = recheck_merge(row, AUTO_ACCEPT);
            audit.probabilities.insert(id.clone(), json!(value));
            merged.insert(id.clone(), value);
        }
        Some((self.readings, merged))
    }
}

pub(crate) struct StyleScore<'a> {
    pub id: &'a str,
    pub value: f64,
    pub floor: f64,
    pub judged: bool,
    pub low_confidence: bool,
}

impl StyleScore<'_> {
    pub(crate) fn uncertain(&self) -> bool {
        self.judged && ((self.value - self.floor).abs() < RECHECK_BAND || self.low_confidence)
    }
}

pub(crate) enum StyleStage<'a> {
    Search,
    Repeatability,
    Document(&'a Scores),
}

pub(crate) struct StyleReadings {
    floor: f64,
    values: Vec<f64>,
}

impl StyleReadings {
    pub(crate) fn needs_reply(&self) -> bool {
        recheck_merge(&self.values, self.floor).1
    }

    pub(crate) fn push(&mut self, value: f64) {
        self.values.push(value);
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }
}

#[derive(Default)]
pub(crate) struct StyleRechecks {
    rows: IndexMap<String, StyleReadings>,
}

impl StyleRechecks {
    pub(crate) fn plan(stage: StyleStage<'_>, scores: &[StyleScore<'_>]) -> Self {
        let mut plan = Self::default();
        match stage {
            StyleStage::Search => {
                for score in scores.iter().filter(|s| s.value < s.floor) {
                    if !score.uncertain() {
                        return Self::default();
                    }
                    plan.include(score);
                }
            }
            StyleStage::Repeatability => {
                if scores.iter().all(|s| s.value >= s.floor) {
                    for score in scores.iter().filter(|s| s.uncertain()) {
                        plan.include(score);
                    }
                }
            }
            StyleStage::Document(local) => {
                // Preserve the editor's receipt order: uncertain readings first,
                // then newly failing readings that passed on the unit.
                for score in scores.iter().filter(|s| s.uncertain()) {
                    plan.include(score);
                }
                for score in scores {
                    if score.judged && score.value < score.floor && score.floor <= local[score.id] {
                        plan.include(score);
                    }
                }
            }
        }
        plan
    }

    fn include(&mut self, score: &StyleScore<'_>) {
        self.rows
            .entry(score.id.to_owned())
            .or_insert_with(|| StyleReadings {
                floor: score.floor,
                values: vec![score.value],
            });
    }

    pub(crate) fn ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.rows.keys().map(String::as_str)
    }

    pub(crate) fn needs_reply(&self) -> bool {
        self.rows.values().any(StyleReadings::needs_reply)
    }

    pub(crate) fn pending(&mut self) -> impl Iterator<Item = (&str, &mut StyleReadings)> {
        self.rows
            .iter_mut()
            .filter(|(_, row)| row.needs_reply())
            .map(|(id, row)| (id.as_str(), row))
    }

    pub(crate) fn record(&mut self, score: impl Fn(&str) -> f64) {
        for (id, row) in self.pending() {
            row.push(score(id));
        }
    }

    pub(crate) fn finish(
        self,
        mut apply: impl FnMut(&str, f64),
    ) -> Option<IndexMap<String, Vec<f64>>> {
        if self.needs_reply() {
            return None;
        }
        Some(
            self.rows
                .into_iter()
                .map(|(id, row)| {
                    apply(&id, recheck_merge(&row.values, row.floor).0);
                    (id, row.values)
                })
                .collect(),
        )
    }
}
