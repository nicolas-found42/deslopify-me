//! Text layouts for plain, highlighted and compared drafts.

use super::theme::{AMBER, INK, MARK, ROSE, TEAL, TEAL_WASH};
use eframe::egui::{self, Color32, FontId, Stroke, TextFormat, text::LayoutJob};

fn format(font: &FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    }
}

pub(super) fn plain_job(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, format(&font, color));
    job
}

/// Text with byte ranges highlighted as spotted phrases.
pub(super) fn marked_job(text: &str, spans: &[(usize, usize)], font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut at = 0;
    for &(start, end) in spans {
        if start < at || end > text.len() || start >= end {
            continue;
        }
        job.append(&text[at..start], 0.0, format(&font, INK));
        job.append(
            &text[start..end],
            0.0,
            TextFormat {
                background: MARK,
                underline: Stroke::new(1.5, AMBER),
                ..format(&font, INK)
            },
        );
        at = end;
    }
    job.append(&text[at..], 0.0, format(&font, INK));
    job
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Same,
    Added,
    Removed,
}

/// Larger inputs skip the word diff and show the new text plainly.
const DIFF_CELLS: usize = 6_000_000;

fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (index, ch) in text.char_indices() {
        let is_space = ch.is_whitespace();
        if space.is_some_and(|previous| previous != is_space) {
            out.push(&text[start..index]);
            start = index;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// A word-level diff that keeps the original spacing and line breaks.
fn word_diff(old: &str, new: &str) -> Option<Vec<(Change, String)>> {
    let a = tokens(old);
    let b = tokens(new);
    let (n, m) = (a.len(), b.len());
    if (n + 1).saturating_mul(m + 1) > DIFF_CELLS {
        return None;
    }
    let mut table = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if a[i] == b[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let mut out: Vec<(Change, String)> = Vec::new();
    let mut push = |kind: Change, token: &str| match out.last_mut() {
        Some(last) if last.0 == kind => last.1.push_str(token),
        _ => out.push((kind, token.to_owned())),
    };
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            push(Change::Same, a[i]);
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            push(Change::Removed, a[i]);
            i += 1;
        } else {
            push(Change::Added, b[j]);
            j += 1;
        }
    }
    a[i..].iter().for_each(|token| push(Change::Removed, token));
    b[j..].iter().for_each(|token| push(Change::Added, token));
    Some(out)
}

/// The visual and accessible renderings of one word comparison.
pub(super) struct Comparison {
    job: LayoutJob,
    spoken: Option<String>,
    added: usize,
    removed: usize,
}

impl Comparison {
    pub(super) fn new(before: &str, after: &str, font: FontId) -> Self {
        let mut comparison = Self {
            job: LayoutJob::default(),
            spoken: None,
            added: 0,
            removed: 0,
        };
        let Some(changes) = word_diff(before, after) else {
            comparison.job = plain_job(after, font, INK);
            return comparison;
        };

        let mut spoken = String::new();
        let mut previous = Change::Same;
        for (kind, chunk) in changes {
            if matches!(
                (previous, kind),
                (Change::Removed, Change::Added) | (Change::Added, Change::Removed)
            ) && !comparison.job.text.ends_with(char::is_whitespace)
                && !chunk.starts_with(char::is_whitespace)
            {
                comparison.job.append(" ", 0.0, format(&font, INK));
            }
            previous = kind;
            let style = match kind {
                Change::Same => {
                    spoken.push_str(&chunk);
                    format(&font, INK)
                }
                Change::Added => {
                    comparison.added += chunk.split_whitespace().count();
                    spoken.push_str(&format!(" [Added: {}] ", chunk.trim()));
                    TextFormat {
                        underline: Stroke::new(1.5, TEAL),
                        background: TEAL_WASH,
                        ..format(&font, TEAL)
                    }
                }
                Change::Removed => {
                    comparison.removed += chunk.split_whitespace().count();
                    spoken.push_str(&format!(" [Removed: {}] ", chunk.trim()));
                    TextFormat {
                        strikethrough: Stroke::new(1.2, ROSE),
                        ..format(&font, ROSE)
                    }
                }
            };
            comparison.job.append(&chunk, 0.0, style);
        }
        comparison.spoken = Some(spoken);
        comparison
    }

    pub(super) fn counts(&self) -> (usize, usize) {
        (self.added, self.removed)
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let response = ui.add(egui::Label::new(self.job.clone()).wrap());
        if ui.ctx().has_accesskit_node(response.id) {
            let label = self.spoken.as_deref().unwrap_or(&self.job.text);
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_keeps_spacing_and_marks_changed_words() {
        let changes = word_diff(
            "It is truly a robust tool.\n\nNext.",
            "It is a sturdy tool.\n\nNext.",
        )
        .unwrap();
        let rebuilt_new: String = changes
            .iter()
            .filter(|(kind, _)| *kind != Change::Removed)
            .map(|(_, chunk)| chunk.as_str())
            .collect();
        let rebuilt_old: String = changes
            .iter()
            .filter(|(kind, _)| *kind != Change::Added)
            .map(|(_, chunk)| chunk.as_str())
            .collect();
        assert_eq!(rebuilt_new, "It is a sturdy tool.\n\nNext.");
        assert_eq!(rebuilt_old, "It is truly a robust tool.\n\nNext.");
        assert_eq!(
            Comparison::new(
                "It is truly a robust tool.",
                "It is a sturdy tool.",
                FontId::default()
            )
            .counts(),
            (1, 2)
        );
    }

    #[test]
    fn visual_replacement_separates_adjacent_revision_runs() {
        let diff = Comparison::new("old", "new", FontId::proportional(16.0));
        assert_eq!(diff.job.text, "old new");
        assert_eq!(
            diff.spoken.as_deref(),
            Some(" [Removed: old]  [Added: new] ")
        );
        assert_eq!(diff.counts(), (1, 1));
    }

    #[test]
    fn huge_diffs_fall_back_to_plain_text() {
        let long = "word ".repeat(3000);
        assert!(word_diff(&long, &long).is_none());
        let other = long.replace("word", "verb");
        let diff = Comparison::new(&long, &other, FontId::default());
        assert_eq!(diff.job.text, other);
        assert!(diff.spoken.is_none());
        assert_eq!(diff.counts(), (0, 0));
    }
}
