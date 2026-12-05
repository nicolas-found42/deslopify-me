//! Colors, fonts, reusable widgets and text layouts for the studio.

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextFormat,
    text::LayoutJob,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(242, 239, 230);
pub const CARD: Color32 = Color32::from_rgb(252, 250, 244);
pub const INK: Color32 = Color32::from_rgb(34, 43, 39);
pub const SOFT: Color32 = Color32::from_rgb(86, 94, 83);
pub const LINE: Color32 = Color32::from_rgb(215, 212, 201);
pub const INDIGO: Color32 = Color32::from_rgb(137, 62, 43);
pub const INDIGO_WASH: Color32 = Color32::from_rgb(247, 231, 220);
pub const TEAL: Color32 = Color32::from_rgb(24, 105, 81);
pub const TEAL_WASH: Color32 = Color32::from_rgb(225, 240, 229);
pub const AMBER: Color32 = Color32::from_rgb(135, 80, 18);
pub const AMBER_WASH: Color32 = Color32::from_rgb(250, 237, 208);
pub const ROSE: Color32 = Color32::from_rgb(157, 43, 63);
pub const ROSE_WASH: Color32 = Color32::from_rgb(250, 229, 232);
pub const MARK: Color32 = Color32::from_rgb(255, 226, 153);
pub const PAPER: Color32 = Color32::from_rgb(255, 253, 246);
pub const DOCK: Color32 = Color32::from_rgb(234, 233, 222);
pub const CHROME: Color32 = Color32::from_rgb(25, 46, 40);
pub const CHROME_EDGE: Color32 = Color32::from_rgb(42, 65, 52);
pub const ON_CHROME: Color32 = Color32::from_rgb(242, 243, 225);
pub const CHROME_MUTED: Color32 = Color32::from_rgb(178, 198, 180);
pub const FOCUS: Color32 = Color32::from_rgb(63, 103, 148);

pub fn manuscript(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("manuscript".into()))
}

pub fn reduced_motion(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp(egui::Id::unique("studio-reduced-motion"))
            .unwrap_or(false)
    })
}

pub fn set_reduced_motion(ctx: &egui::Context, enabled: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("studio-reduced-motion"), enabled));
}

pub fn feedback(ctx: &egui::Context, id: egui::Id, target: bool, duration: f32) -> f32 {
    let time = if reduced_motion(ctx) { 0.0 } else { duration };
    ctx.animate_bool_with_time_and_easing(id, target, time, egui::emath::easing::cubic_in_out)
}

pub fn gradient(rect: egui::Rect, colors: [Color32; 4]) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

pub fn studio_mark(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(27.0, 27.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 7, ON_CHROME);
    let origin = rect.min.to_vec2();
    let point = |x, y| egui::pos2(x, y) + origin;
    for (y, width) in [(7.5, 13.0), (13.5, 10.0), (19.5, 13.0)] {
        let y = painter.round_to_pixel_center(rect.top() + y);
        painter.line_segment(
            [
                egui::pos2(rect.left() + 7.0, y),
                egui::pos2(rect.left() + 7.0 + width, y),
            ],
            Stroke::new(1.0, CHROME),
        );
    }
    painter.line_segment(
        [point(9.0, 21.0), point(21.0, 6.0)],
        Stroke::new(2.0, INDIGO),
    );
}

pub fn chrome_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let ink = if selected { INK } else { ON_CHROME };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), ink);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(text.size().x + 20.0, 28.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let hover = feedback(ui.ctx(), response.id, response.hovered(), 0.14);
    let fill = if selected {
        ON_CHROME
    } else {
        CHROME_EDGE.lerp_to_gamma(Color32::from_rgb(66, 91, 71), hover)
    };
    ui.painter().rect_filled(rect, 7, fill);
    ui.painter()
        .galley(rect.center() - text.size() * 0.5, text, ink);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            9,
            Stroke::new(1.5, ON_CHROME),
            egui::StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub struct Chapter<'a> {
    pub marker: &'a str,
    pub current: bool,
    pub warning: bool,
    pub reachable: bool,
}

pub fn chapter(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    subtitle: &str,
    Chapter {
        marker,
        current,
        warning,
        reachable,
    }: Chapter<'_>,
) -> egui::Response {
    let sense = if reachable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 52.0), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Tab,
            reachable,
            current,
            format!("{label}, {subtitle}"),
        )
    });
    let p = ui.painter_at(rect);
    let hover = feedback(
        ui.ctx(),
        response.id.with("hover"),
        reachable && response.hovered(),
        0.14,
    );
    let active = feedback(ui.ctx(), response.id.with("current"), current, 0.19);
    let fill = CHROME.lerp_to_gamma(CHROME_EDGE, hover * 0.9);
    p.rect_filled(rect, 8, if current { PAPER } else { fill });
    let rect_ink = if current {
        INK
    } else if reachable {
        ON_CHROME
    } else {
        CHROME_MUTED
    };
    let metadata = if current { SOFT } else { CHROME_MUTED };
    let marker_ink = if current { INDIGO } else { CHROME_MUTED };
    p.text(
        rect.left_top() + egui::vec2(8.0, 10.0),
        egui::Align2::LEFT_TOP,
        marker,
        FontId::monospace(10.5),
        marker_ink,
    );
    p.text(
        rect.left_top() + egui::vec2(29.0, 7.0),
        egui::Align2::LEFT_TOP,
        label,
        FontId::proportional(14.0),
        rect_ink,
    );
    let subtitle_color = if warning {
        if current {
            AMBER
        } else {
            Color32::from_rgb(255, 210, 133)
        }
    } else {
        metadata
    };
    p.text(
        rect.left_top() + egui::vec2(29.0, 27.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(12.0),
        subtitle_color,
    );
    if current {
        let y = p.round_to_pixel_center(rect.bottom() - 3.0);
        let half = (rect.width() * 0.5 - 9.0) * (0.55 + active * 0.45);
        p.line_segment(
            [
                egui::pos2(rect.center().x - half, y),
                egui::pos2(rect.center().x + half, y),
            ],
            Stroke::new(1.0, INDIGO),
        );
    }
    if response.has_focus() {
        p.rect_stroke(
            rect.shrink(2.0),
            7,
            Stroke::new(2.0, if current { FOCUS } else { ON_CHROME }),
            egui::StrokeKind::Inside,
        );
    }
    if reachable {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = PAPER;
    visuals.override_text_color = Some(INK);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    visuals.widgets.hovered.weak_bg_fill = INDIGO_WASH;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, INDIGO);
    visuals.widgets.active.weak_bg_fill = DOCK;
    visuals.widgets.active.bg_stroke = Stroke::new(2.0, FOCUS);
    visuals.widgets.open.weak_bg_fill = DOCK;
    visuals.selection.bg_fill = INDIGO_WASH;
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
    defs.font_data.insert(
        "instrument".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "assets/InstrumentSans.ttf"
        ))),
    );
    defs.font_data.insert(
        "newsreader".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "assets/Newsreader.ttf"
        ))),
    );
    let mut body = vec!["instrument".to_owned()];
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
    let mut manuscript = vec!["newsreader".to_owned()];
    manuscript.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families
        .insert(FontFamily::Name("manuscript".into()), manuscript);
    defs
}

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.set_visuals_of(egui::Theme::Light, visuals());
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(11.0, 5.0);
        style.spacing.interact_size.y = 27.0;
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

pub fn sheet<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(PAPER)
        .corner_radius(9)
        .inner_margin(24)
        .stroke(Stroke::new(1.0, LINE))
        .shadow(egui::Shadow {
            offset: [0, 3],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(24),
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
}

pub fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(manuscript(38.0)).color(INK));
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
    ui.label(RichText::new(text).monospace().size(11.5).color(SOFT));
}

pub fn primary<'a>(text: &'a str, fill: Color32) -> impl egui::Widget + 'a {
    move |ui: &mut egui::Ui| {
        let galley = ui.painter().layout_no_wrap(
            text.to_owned(),
            FontId::proportional(15.0),
            Color32::WHITE,
        );
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(galley.size().x + 32.0, 38.0),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
        if ui.is_rect_visible(rect) {
            let hover = feedback(ui.ctx(), response.id, response.hovered(), 0.14);
            let pressed = feedback(
                ui.ctx(),
                response.id.with("press"),
                response.is_pointer_button_down_on(),
                0.09,
            );
            let surface = fill.lerp_to_gamma(INK, (hover * 0.16 + pressed * 0.22).min(1.0));
            ui.painter().rect_filled(rect, 8, surface);
            let shift = if reduced_motion(ui.ctx()) {
                0.0
            } else {
                pressed
            };
            let pos = rect.center() - galley.size() * 0.5 + egui::vec2(0.0, shift);
            ui.painter().galley(pos, galley, Color32::WHITE);
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    10,
                    Stroke::new(2.0, FOCUS),
                    egui::StrokeKind::Outside,
                );
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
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

    #[test]
    fn editorial_palette_preserves_normal_text_contrast() {
        fn luminance(color: Color32) -> f64 {
            [color.r(), color.g(), color.b()]
                .into_iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(channel, weight)| {
                    let srgb = f64::from(channel) / 255.0;
                    weight
                        * if srgb <= 0.04045 {
                            srgb / 12.92
                        } else {
                            ((srgb + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum()
        }
        for (ink, fill) in [
            (INK, PAPER),
            (SOFT, BG),
            (SOFT, DOCK),
            (SOFT, CARD),
            (SOFT, INDIGO_WASH),
            (INDIGO, INDIGO_WASH),
            (INDIGO, PAPER),
            (TEAL, TEAL_WASH),
            (AMBER, AMBER_WASH),
            (ROSE, ROSE_WASH),
            (ON_CHROME, CHROME_EDGE),
            (CHROME_MUTED, CHROME_EDGE),
            (Color32::WHITE, INDIGO),
            (Color32::WHITE, TEAL),
            (Color32::WHITE, ROSE),
        ] {
            let (a, b) = (luminance(ink), luminance(fill));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{ink:?} / {fill:?} = {ratio:.2}");
        }
    }
}
