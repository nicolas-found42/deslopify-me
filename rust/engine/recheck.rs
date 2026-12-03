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
    rows: RecheckRows,
}

impl AuditRechecks {
    /// A failure below the repeat band rules out repeats for the entire audit.
    /// A passing audit produces an empty set of readings.
    pub(crate) fn start(audit: &Audit) -> Option<Self> {
        let mut rows = RecheckRows::default();
        for (id, value) in audit.checked() {
            if let Some(score) = value.as_f64().filter(|score| *score < AUTO_ACCEPT) {
                if score < AUTO_ACCEPT - RECHECK_BAND {
                    return None;
                }
                rows.include(id, score, AUTO_ACCEPT);
            }
        }
        Some(Self { rows })
    }

    pub(crate) fn needs_reply(&self) -> bool {
        self.rows.needs_reply()
    }

    pub(crate) fn with_reply(
        mut self,
        probability: impl Fn(&str) -> Result<f64, String>,
    ) -> Result<Self, String> {
        for (id, row) in self.rows.pending() {
            row.push(probability(id)?);
        }
        Ok(self)
    }

    pub(crate) fn finish(self, audit: &mut Audit) -> Option<(IndexMap<String, Vec<f64>>, Scores)> {
        let mut merged = Scores::new();
        let readings = self.rows.finish(|id, value| {
            audit.probabilities.insert(id.into(), json!(value));
            merged.insert(id.into(), value);
        })?;
        Some((readings, merged))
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

pub(crate) struct Readings {
    floor: f64,
    values: Vec<f64>,
}

impl Readings {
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
    rows: RecheckRows,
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
            .include(score.id.to_owned(), score.value, score.floor);
    }

    pub(crate) fn ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.rows.by_id.keys().map(String::as_str)
    }

    pub(crate) fn needs_reply(&self) -> bool {
        self.rows.needs_reply()
    }

    pub(crate) fn pending(&mut self) -> impl Iterator<Item = (&str, &mut Readings)> {
        self.rows.pending()
    }

    pub(crate) fn record(&mut self, score: impl Fn(&str) -> f64) {
        for (id, row) in self.pending() {
            row.push(score(id));
        }
    }

    pub(crate) fn finish(self, apply: impl FnMut(&str, f64)) -> Option<IndexMap<String, Vec<f64>>> {
        self.rows.finish(apply)
    }
}

#[derive(Default)]
struct RecheckRows {
    by_id: IndexMap<String, Readings>,
}

impl RecheckRows {
    fn include(&mut self, id: String, first: f64, floor: f64) {
        self.by_id.entry(id).or_insert_with(|| Readings {
            floor,
            values: vec![first],
        });
    }

    fn needs_reply(&self) -> bool {
        self.by_id.values().any(Readings::needs_reply)
    }

    fn pending(&mut self) -> impl Iterator<Item = (&str, &mut Readings)> {
        self.by_id
            .iter_mut()
            .filter(|(_, row)| row.needs_reply())
            .map(|(id, row)| (id.as_str(), row))
    }

    fn finish(self, mut apply: impl FnMut(&str, f64)) -> Option<IndexMap<String, Vec<f64>>> {
        if self.needs_reply() {
            return None;
        }
        Some(
            self.by_id
                .into_iter()
                .map(|(id, row)| {
                    apply(&id, recheck_merge(&row.values, row.floor).0);
                    (id, row.values)
                })
                .collect(),
        )
    }
}
