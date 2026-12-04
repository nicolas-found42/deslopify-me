//! Colors, fonts, reusable widgets and text layouts for the studio.

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextFormat,
    text::LayoutJob,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(244, 246, 251);
pub const CARD: Color32 = Color32::WHITE;
pub const INK: Color32 = Color32::from_rgb(28, 32, 48);
pub const SOFT: Color32 = Color32::from_rgb(96, 104, 126);
pub const LINE: Color32 = Color32::from_rgb(226, 230, 240);
pub const INDIGO: Color32 = Color32::from_rgb(88, 86, 214);
pub const INDIGO_WASH: Color32 = Color32::from_rgb(238, 237, 255);
pub const TEAL: Color32 = Color32::from_rgb(16, 140, 130);
pub const TEAL_WASH: Color32 = Color32::from_rgb(225, 245, 238);
pub const AMBER: Color32 = Color32::from_rgb(196, 120, 10);
pub const AMBER_WASH: Color32 = Color32::from_rgb(255, 241, 225);
pub const ROSE: Color32 = Color32::from_rgb(200, 60, 82);
pub const ROSE_WASH: Color32 = Color32::from_rgb(253, 232, 236);
pub const MARK: Color32 = Color32::from_rgb(255, 230, 150);

pub fn visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = CARD;
    visuals.selection.bg_fill = Color32::from_rgb(214, 212, 255);
    visuals.selection.stroke = Stroke::new(1.0, INDIGO);
    visuals.hyperlink_color = INDIGO;
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(8);
    }
    visuals
}

/// System fonts that read well at length, with egui's fonts as fallback for symbols.
pub fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let mut body = Vec::new();
    for (name, path) in [
        ("sf", "/System/Library/Fonts/SFNS.ttf"),
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf"),
        (
            "noto",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ),
        ("dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data
                .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            body.push(name.to_owned());
            break;
        }
    }
    // Symbols such as ⌘ and ⓘ are missing from most text fonts.
    let mut symbols = Vec::new();
    for (name, path) in [
        ("apple-symbols", "/System/Library/Fonts/Apple Symbols.ttf"),
        (
            "arial-unicode",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        ),
        ("segoe-symbol", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
    ] {
        if body.iter().any(|loaded| loaded == name) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data
                .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            symbols.push(name.to_owned());
        }
    }
    if let Some(family) = defs.families.get_mut(&FontFamily::Proportional) {
        for (index, name) in body.iter().enumerate() {
            family.insert(index, name.clone());
        }
        family.extend(symbols.iter().cloned());
    }
    if let Some(family) = defs.families.get_mut(&FontFamily::Monospace) {
        family.extend(body);
        family.extend(symbols);
    }
    defs
}

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.set_visuals_of(egui::Theme::Light, visuals());
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        for (text_style, size) in [
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            if let Some(font) = style.text_styles.get_mut(&text_style) {
                font.size = size;
            }
        }
    });
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    card_with(ui, CARD, LINE, add)
}

pub fn card_with<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    stroke: Color32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(16)
        .stroke(Stroke::new(1.0, stroke))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Columns lay out justified, which would stretch the gaps in wrapped text.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), add)
                .inner
        })
}

pub fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(26.0).strong().color(INK));
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0).strong().color(INK));
}

pub fn caption(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(SOFT)).wrap());
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(SOFT)
}

pub fn eyebrow(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(SOFT));
}

pub fn primary(text: &str, fill: Color32) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text)
            .size(15.5)
            .strong()
            .color(Color32::WHITE),
    )
    .fill(fill)
    .min_size(egui::vec2(200.0, 40.0))
}

pub fn chip(ui: &mut egui::Ui, text: impl Into<String>, fill: Color32, ink: Color32) {
    let text = text.into();
    // A frame cannot tell a wrapping row its size in advance, so measure it here.
    if ui.layout().main_wrap {
        let width = egui::WidgetText::from(RichText::new(&text).small())
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Small,
            )
            .size()
            .x
            + 16.0;
        // In a wrapping row, available_width() is the full width; this is what is left.
        let left = ui.available_size_before_wrap().x;
        if width > left && left < ui.max_rect().width() - 1.0 {
            ui.end_row();
        }
    }
    egui::Frame::new()
        .fill(fill)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            // A chip keeps its words on one line; the wrapping row moves it down instead.
            ui.add(egui::Label::new(RichText::new(text).small().color(ink)).extend());
        });
}

/// A stable color for each writer spec, so the same helper looks the same everywhere.
pub fn writer_color(spec: &str) -> Color32 {
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(88, 86, 214),
        Color32::from_rgb(232, 112, 56),
        Color32::from_rgb(16, 150, 140),
        Color32::from_rgb(214, 70, 140),
        Color32::from_rgb(60, 130, 230),
        Color32::from_rgb(150, 110, 40),
        Color32::from_rgb(120, 160, 40),
        Color32::from_rgb(140, 80, 200),
    ];
    let hash = spec.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    PALETTE[hash as usize % PALETTE.len()]
}

pub fn money(value: f64) -> String {
    if value <= 0.0 {
        "$0.00".into()
    } else if value < 0.01 {
        format!("${value:.4}")
    } else {
        format!("${value:.2}")
    }
}

fn format(font: &FontId, color: Color32) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    }
}

pub fn plain_job(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, format(&font, color));
    job
}

/// Text with byte ranges highlighted as spotted phrases.
pub fn marked_job(text: &str, spans: &[(usize, usize)], font: FontId) -> LayoutJob {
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
pub enum Change {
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
pub fn word_diff(old: &str, new: &str) -> Option<Vec<(Change, String)>> {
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

/// Removed words struck through in rose, added words underlined in teal.
pub fn diff_job(old: &str, new: &str, font: FontId) -> LayoutJob {
    let Some(changes) = word_diff(old, new) else {
        return plain_job(new, font, INK);
    };
    let mut job = LayoutJob::default();
    for (kind, chunk) in changes {
        let style = match kind {
            Change::Same => format(&font, INK),
            Change::Added => TextFormat {
                underline: Stroke::new(1.5, TEAL),
                background: TEAL_WASH,
                ..format(&font, TEAL)
            },
            Change::Removed => TextFormat {
                strikethrough: Stroke::new(1.2, ROSE),
                ..format(&font, ROSE)
            },
        };
        job.append(&chunk, 0.0, style);
    }
    job
}

/// Words added and removed between two versions.
pub fn change_counts(old: &str, new: &str) -> (usize, usize) {
    let count = |chunk: &str| chunk.split_whitespace().count();
    word_diff(old, new).map_or((0, 0), |changes| {
        changes
            .iter()
            .fold((0, 0), |(added, removed), (kind, chunk)| match kind {
                Change::Added => (added + count(chunk), removed),
                Change::Removed => (added, removed + count(chunk)),
                Change::Same => (added, removed),
            })
    })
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
            change_counts("It is truly a robust tool.", "It is a sturdy tool."),
            (1, 2)
        );
    }

    #[test]
    fn huge_diffs_fall_back_to_plain_text() {
        let long = "word ".repeat(3000);
        assert!(word_diff(&long, &long).is_none());
        let other = long.replace("word", "verb");
        assert_eq!(diff_job(&long, &other, FontId::default()).text, other);
    }

    #[test]
    fn writer_colors_are_stable() {
        assert_eq!(writer_color("groq:a"), writer_color("groq:a"));
        assert_eq!(money(0.0), "$0.00");
        assert_eq!(money(0.004), "$0.0040");
        assert_eq!(money(1.234), "$1.23");
    }
}
