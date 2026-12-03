//! Setup widget geometry and default theme colors.

use super::{Control, Fragment, Rows};
use crate::ui::terminal::{BACKGROUND, Frame, LIGHT, SURFACE, Style, rgb, width};
use crossterm::style::Color;
use std::ops::Range;

pub(super) const DEFAULT_FG: Color = Color::Reset;
pub(super) const CANVAS: Style = Style::on_canvas(DEFAULT_FG);
pub(super) const EDITOR_MARGIN: Style = Style::new(DEFAULT_FG, SURFACE);
pub(super) const EDITOR_TEXT: Style = Style::new(LIGHT, SURFACE);
pub(super) const EDITOR_PLACEHOLDER: Style = Style::new(rgb(225, 225, 225), SURFACE);
pub(super) const EDITOR_CURRENT_LINE: Style = Style::new(LIGHT, rgb(38, 38, 38));
pub(super) const EDITOR_CARET: Style = Style::new(BACKGROUND, LIGHT);
pub(super) const EDITOR_SELECTION: Style = Style::new(LIGHT, rgb(13, 56, 91));
pub(super) const DEFAULT_EDITOR_HEIGHT: usize = 9;
pub(super) const ACCENT: Color = rgb(1, 120, 212);
pub(super) const INACTIVE: Color = rgb(25, 25, 25);
const PANEL: Color = rgb(36, 47, 56);
const SUBTITLE: Color = rgb(160, 163, 166);
const BUTTON_BG: Color = rgb(0, 83, 170);
const BUTTON_WHITE: Color = rgb(255, 255, 255);
const TOP_BORDER: Color = rgb(109, 178, 255);
const BOTTOM_BORDER: Color = rgb(0, 66, 149);
pub(super) fn editor_border(focus: bool, background: Color) -> Style {
    Style::new(if focus { ACCENT } else { INACTIVE }, background)
}

pub(super) fn sheet_width(width: usize) -> usize {
    width.saturating_sub(1).min(100).saturating_sub(2)
}

pub(super) fn sheet_left(width: usize) -> usize {
    width.saturating_sub(width.saturating_sub(1).min(100) + 1) / 2 + 1
}

pub(super) fn editor_height(screen_height: usize) -> usize {
    match screen_height {
        ..14 => 4,
        14..25 => 6,
        25..38 => DEFAULT_EDITOR_HEIGHT,
        _ => 17,
    }
}

pub(super) fn text_lines(text: &str, columns: usize) -> Vec<&str> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        for cut in crate::ui::text::LineBreaks::Characters
            .cuts(paragraph, columns)
            .windows(2)
        {
            lines.push(paragraph[cut[0]..cut[1]].trim_end_matches(crate::preservation::is_space));
        }
    }
    lines
}

pub(in crate::ui) fn header(frame: &mut Frame, subtitle: &str) {
    let title = "deslopify-me";
    let subtitle = format!(" — {subtitle}");
    let title_region = frame.width.saturating_sub(18);
    frame.fill(0, 0, frame.width, 1, Style::new(DEFAULT_FG, PANEL));
    frame.fill(
        1,
        0,
        frame.width.saturating_sub(2).min(6),
        1,
        Style::new(LIGHT, PANEL),
    );
    frame.text(1, 0, "⭘", 1, Style::new(LIGHT, PANEL));
    frame.segment(2, 0);

    if title_region == 0 {
        frame.widget_edges(0, 7, 8);
        frame.segments(0, [7, 8, frame.width.saturating_sub(1)]);
        return;
    }
    let clock = frame.width - 10;
    frame.widget_edges(0, 8, clock);
    frame.empty_segment(clock + 1, 0, Style::new(LIGHT, PANEL));
    frame.segment(clock + 9, 0);
    frame.fill(8, 0, title_region, 1, Style::new(LIGHT, PANEL));
    let full_width = width(title) + width(&subtitle);
    if full_width <= title_region {
        let start = 8 + (title_region - full_width) / 2;
        frame.text(start, 0, title, width(title), Style::new(LIGHT, PANEL));
        frame.text(
            start + width(title),
            0,
            &subtitle,
            width(&subtitle),
            Style::new(SUBTITLE, PANEL),
        );
        frame.segments(0, [start, start + width(title) + 3]);
    } else if title_region <= width(title) {
        let shortened: String = title.chars().take(title_region.saturating_sub(1)).collect();
        frame.text(
            8,
            0,
            &format!("{shortened}…"),
            title_region,
            Style::new(LIGHT, PANEL),
        );
    } else {
        let remaining = title_region - width(title);
        let shortened: String = subtitle.chars().take(remaining.saturating_sub(1)).collect();
        frame.text(8, 0, title, width(title), Style::new(LIGHT, PANEL));
        frame.text(
            8 + width(title),
            0,
            &format!("{shortened}…"),
            remaining,
            Style::new(SUBTITLE, PANEL),
        );
        if remaining > 3 {
            frame.segment(8 + width(title) + 3, 0);
        }
    }
}

pub(super) fn start_button(
    rows: &mut Rows,
    sheet: usize,
    screen_width: usize,
    screen_height: usize,
    focused: bool,
) {
    let background = if focused { ACCENT } else { BUTTON_BG };
    let control = Some(Control::Start);
    let label = if screen_width < 25 {
        "Start run"
    } else {
        "Start run (Ctrl+R)"
    };
    let border = |bar: &str, color| {
        vec![Fragment::new(
            bar.repeat(sheet),
            0,
            sheet,
            Style::new(color, background),
            control,
        )]
    };
    if screen_height >= 14 {
        rows.push(border("▔", TOP_BORDER));
    }
    let padded = format!(" {label} ");
    let label_width = width(&padded);
    let left = sheet.max(16).saturating_sub(label_width) / 2;
    rows.push(vec![
        Fragment::new("", 0, sheet, Style::new(DEFAULT_FG, background), control),
        Fragment::new(
            padded,
            left,
            label_width.min(sheet.saturating_sub(left)),
            Style::new(BUTTON_WHITE, background).bold(),
            None,
        ),
    ]);
    if screen_height >= 14 {
        rows.push(border("▁", BOTTOM_BORDER));
    }
}

pub(super) fn collapse_row(
    rows: &mut Rows,
    sheet: usize,
    expanded: bool,
    title: &str,
    control: Control,
    focused: bool,
) {
    let label = format!("{} {title}", if expanded { "▼" } else { "▶" });
    let bg = if focused { rgb(38, 38, 38) } else { SURFACE };
    let style = Style::new(LIGHT, bg);
    let blank = Style::new(DEFAULT_FG, bg);
    let len = width(&label).min(sheet.saturating_sub(3));
    let padding_after_label = usize::from(2 + len < sheet.saturating_sub(1));
    rows.push(vec![
        Fragment::new("", 0, sheet, blank, Some(control)),
        Fragment::new("", 1, usize::from(sheet > 1), blank, None),
        Fragment::new(&label, 2, len, style, None),
        Fragment::new("", 2 + len, padding_after_label, blank, None),
        Fragment::new(
            "",
            sheet.saturating_sub(1),
            usize::from(sheet > 0),
            blank,
            None,
        ),
    ]);
}

pub(in crate::ui) fn scrollbar(
    frame: &mut Frame,
    top: usize,
    viewport: usize,
    content_height: usize,
    offset: usize,
) {
    if viewport == 0 || content_height <= viewport {
        return;
    }
    let x = frame.width.saturating_sub(1);
    for (row, (glyph, style)) in
        scrollbar_cells(viewport, content_height, offset, BACKGROUND).enumerate()
    {
        frame.text(x, top + row, glyph.encode_utf8(&mut [0; 4]), 1, style);
    }
}

pub(super) fn scrollbar_cells(
    viewport: usize,
    content_height: usize,
    offset: usize,
    background: Color,
) -> impl Iterator<Item = (char, Style)> {
    crate::ui::terminal::ScrollThumb::new(viewport, content_height, offset)
        .cells(viewport, background)
}

pub(super) fn startup_relabels(
    rows: &Rows,
    left: usize,
    sheet: usize,
    screen_width: usize,
    screen_height: usize,
) -> Vec<(usize, Range<usize>)> {
    let mut dirty = vec![(0, 8..screen_width)];
    let bounds = left..left + sheet;
    for (index, row) in rows
        .iter()
        .take(screen_height.saturating_sub(1))
        .enumerate()
    {
        let y = index + 1;
        if index == 0 || row.iter().any(|c| c.control == Some(Control::Start)) {
            dirty.push((y, bounds.clone()));
            continue;
        }
        if row
            .first()
            .is_some_and(|c| matches!(c.control, Some(Control::Writers)))
            && let Some(label) = row.iter().find(|c| c.x == 2 && !c.text.is_empty())
        {
            dirty.push((y, left + 1..left + 3 + label.max));
        }
    }
    dirty
}
