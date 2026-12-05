//! Text layouts for plain, highlighted and compared drafts.

use super::theme::{self, Colors};
use eframe::egui::{self, Color32, FontId, Stroke, TextFormat, text::LayoutJob};

fn format(font: &FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color,
        line_height: Some((font.size * 1.4).ceil()),
        ..Default::default()
    }
}

pub(super) fn plain_job(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, format(&font, color));
    job
}

/// Text with byte ranges highlighted as spotted phrases.
pub(super) fn marked_job(
    text: &str,
    spans: &[(usize, usize)],
    font: FontId,
    colors: &Colors,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut at = 0;
    for &(start, end) in spans {
        if start < at || end > text.len() || start >= end {
            continue;
        }
        job.append(&text[at..start], 0.0, format(&font, colors.ink));
        job.append(
            &text[start..end],
            0.0,
            TextFormat {
                background: colors.mark,
                underline: Stroke::new(1.5, colors.warning),
                ..format(&font, colors.ink)
            },
        );
        at = end;
    }
    job.append(&text[at..], 0.0, format(&font, colors.ink));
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
pub(super) const DIFF_UNAVAILABLE: &str = "Change marks are unavailable for text this long.";

fn token_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut previous = None;
    text.char_indices().filter_map(move |(index, ch)| {
        let space = Some(ch.is_whitespace());
        (std::mem::replace(&mut previous, space) != space).then_some(index)
    })
}

fn tokens(text: &str) -> Vec<&str> {
    let mut starts = token_starts(text).peekable();
    let mut tokens = Vec::new();
    while let Some(start) = starts.next() {
        tokens.push(&text[start..starts.peek().copied().unwrap_or(text.len())]);
    }
    tokens
}

pub(super) fn diff_fits(before: &str, after: &str) -> bool {
    let rows = token_starts(before).count() + 1;
    let cols = token_starts(after).count() + 1;
    rows.saturating_mul(cols) <= DIFF_CELLS
}

/// A word-level diff that keeps the original spacing and line breaks.
fn word_diff(old: &str, new: &str) -> Vec<(Change, String)> {
    let a = tokens(old);
    let b = tokens(new);
    let (n, m) = (a.len(), b.len());
    debug_assert!((n + 1).saturating_mul(m + 1) <= DIFF_CELLS);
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
    out
}

/// Font-independent change runs. The caller checks the diff budget before constructing one.
pub(super) struct Comparison {
    changes: Vec<(Change, String)>,
    spoken: String,
    counts: (usize, usize),
}

impl Comparison {
    pub(super) fn new(before: &str, after: &str) -> Self {
        let changes = word_diff(before, after);
        let mut spoken = String::new();
        let mut counts = (0, 0);
        for (kind, chunk) in &changes {
            match kind {
                Change::Same => spoken.push_str(chunk),
                Change::Added => {
                    counts.0 += chunk.split_whitespace().count();
                    spoken.push_str(&format!(" [Added: {}] ", chunk.trim()));
                }
                Change::Removed => {
                    counts.1 += chunk.split_whitespace().count();
                    spoken.push_str(&format!(" [Removed: {}] ", chunk.trim()));
                }
            }
        }
        Self {
            changes,
            spoken,
            counts,
        }
    }

    fn job(&self, font: FontId, colors: &Colors) -> LayoutJob {
        let mut job = LayoutJob::default();
        let mut previous = Change::Same;
        for (kind, chunk) in &self.changes {
            if matches!(
                (previous, kind),
                (Change::Removed, Change::Added) | (Change::Added, Change::Removed)
            ) && !job.text.ends_with(char::is_whitespace)
                && !chunk.starts_with(char::is_whitespace)
            {
                job.append(" ", 0.0, format(&font, colors.ink));
            }
            previous = *kind;
            let style = match kind {
                Change::Same => format(&font, colors.ink),
                Change::Added => TextFormat {
                    underline: Stroke::new(1.5, colors.success),
                    background: colors.success_wash,
                    ..format(&font, colors.success)
                },
                Change::Removed => TextFormat {
                    strikethrough: Stroke::new(1.2, colors.error),
                    ..format(&font, colors.error)
                },
            };
            job.append(chunk, 0.0, style);
        }
        job
    }

    pub(super) fn counts(&self) -> (usize, usize) {
        self.counts
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, font: FontId) {
        let response = ui.add(egui::Label::new(self.job(font, theme::colors(ui))).wrap());
        if ui.ctx().has_accesskit_node(response.id) {
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(&self.spoken));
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
        );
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
            Comparison::new("It is truly a robust tool.", "It is a sturdy tool.").counts(),
            (1, 2)
        );
    }

    #[test]
    fn visual_replacement_separates_adjacent_revision_runs() {
        let diff = Comparison::new("old", "new");
        assert_eq!(
            diff.job(
                FontId::proportional(16.0),
                theme::palette(egui::Theme::Light)
            )
            .text,
            "old new"
        );
        assert_eq!(diff.spoken, " [Removed: old]  [Added: new] ");
        assert_eq!(diff.counts(), (1, 1));
    }

    #[test]
    fn huge_diffs_are_rejected_during_admission() {
        let long = "word ".repeat(3000);
        assert!(!diff_fits(&long, &long));
        assert!(diff_fits("", &long));
        assert!(diff_fits("", ""));
    }
}
