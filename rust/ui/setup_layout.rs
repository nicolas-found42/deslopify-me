//! Textual setup widget geometry and default theme colors.

use super::{Control, Fragment, Rows};
use crate::ui::terminal::{BACKGROUND, Frame, LIGHT, NORMAL, SURFACE, Style, width};
use crossterm::style::Color;
use fancy_regex::Regex;
use std::{ops::Range, sync::LazyLock};

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

pub(super) const DEFAULT_FG: Color = Color::Reset;
pub(super) const CANVAS: Style = Style::new(DEFAULT_FG, BACKGROUND);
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
const SCROLLBAR_TRACK: Color = rgb(0, 0, 0);
const SCROLLBAR_THUMB: Color = rgb(0, 48, 84);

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

pub(super) fn mount_focus_scroll(sheet: usize, viewport: usize, rows: usize) -> usize {
    // Focus is requested before the narrow sheet rearranges its heading and help
    // button vertically. Center the old editor region, then clamp to the new sheet.
    let help_width = width("How to use the app") + 2;
    let title_height = text_lines("Text to edit", sheet.saturating_sub(help_width)).len();
    let editor_end = title_height + DEFAULT_EDITOR_HEIGHT;
    if editor_end <= viewport {
        0
    } else {
        let delta = (title_height * 2 + DEFAULT_EDITOR_HEIGHT + 1).saturating_sub(viewport) / 2;
        delta.min(title_height).min(rows.saturating_sub(viewport))
    }
}

pub(super) fn text_lines(text: &str, columns: usize) -> Vec<&str> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| crate::preservation::compile(r"\s*\S+\s*"));
    let columns = columns.max(1);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut begin = 0;
        let mut filled = 0;
        for word in WORD.find_iter(paragraph).map(Result::unwrap) {
            let word_width = width(
                word.as_str()
                    .trim_end_matches(crate::preservation::is_space),
            );
            if word_width <= columns.saturating_sub(filled) {
                filled += width(word.as_str());
                continue;
            }
            if word.start() > begin {
                lines.push(
                    paragraph[begin..word.start()].trim_end_matches(crate::preservation::is_space),
                );
                begin = word.start();
            }
            if word_width <= columns {
                filled = width(word.as_str());
                continue;
            }
            filled = 0;
            for (offset, character) in word.as_str().char_indices() {
                let cells = unicode_width::UnicodeWidthChar::width(character).unwrap_or(0);
                let at = word.start() + offset;
                if filled + cells > columns && at > begin {
                    lines
                        .push(paragraph[begin..at].trim_end_matches(crate::preservation::is_space));
                    begin = at;
                    filled = 0;
                }
                filled += cells;
            }
        }
        lines.push(paragraph[begin..].trim_end_matches(crate::preservation::is_space));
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
        frame.widget_boundary(7, 0);
        frame.widget_boundary(8, 0);
        frame.segment(7, 0);
        frame.segment(8, 0);
        frame.segment(frame.width.saturating_sub(1), 0);
        return;
    }
    let clock = frame.width - 10;
    frame.widget_boundary(8, 0);
    frame.widget_boundary(clock, 0);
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
        frame.segment(start, 0);
        frame.segment(start + width(title) + 3, 0);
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

pub(super) fn body_heading(
    rows: &mut Rows,
    sheet: usize,
    screen_width: usize,
    measured_width: usize,
    provisional: bool,
) {
    let title = Fragment::new("Text to edit", 0, sheet, NORMAL.bold(), None);
    let label_for_width = |columns| {
        if columns < 46 {
            "Help (F1)"
        } else {
            "How to use the app"
        }
    };
    let label = label_for_width(screen_width);
    if provisional && screen_width < 32 {
        let button_width = (width(label) + 2).min(sheet);
        let label_start = sheet - button_width;
        for (index, text) in text_lines(&title.text, label_start).into_iter().enumerate() {
            let mut row = vec![Fragment::new(text, 0, label_start, NORMAL.bold(), None)];
            if index == 0 {
                row.push(small_button(
                    label,
                    label_start,
                    button_width,
                    Control::Help,
                ));
            }
            rows.push(row);
        }
        return;
    }
    if screen_width >= 32 && label != label_for_width(measured_width) {
        let measured = (width(label_for_width(measured_width)) + 2).min(sheet);
        let button_start = sheet - measured;
        for (row, text) in text_lines(&title.text, button_start)
            .into_iter()
            .enumerate()
        {
            let mut fragments = vec![Fragment::new(text, 0, button_start, NORMAL.bold(), None)];
            if row == 0 {
                retained_button(
                    &mut fragments,
                    label,
                    button_start,
                    measured,
                    sheet,
                    Control::Help,
                );
            }
            rows.push(fragments);
        }
        return;
    }
    let button_width = (width(label) + 2).min(sheet);
    let button = small_button(
        label,
        if screen_width < 32 {
            0
        } else {
            sheet - button_width
        },
        button_width,
        Control::Help,
    );
    if screen_width < 32 {
        rows.push(vec![title]);
        rows.push(vec![button]);
    } else {
        // The title may share a row with help at small sizes, but its clip ends at the button.
        rows.push(vec![
            Fragment {
                max: sheet - button_width,
                ..title
            },
            button,
        ]);
    }
}

pub(super) fn text_tools(
    rows: &mut Rows,
    sheet: usize,
    screen_width: usize,
    measured_width: usize,
    provisional: bool,
) {
    let labels_for_width = |columns| {
        [
            ("Load file", Control::Load),
            (
                if columns < 46 {
                    "Paste"
                } else {
                    "Paste clipboard"
                },
                Control::Paste,
            ),
            (
                if columns < 46 { "Clear" } else { "Clear text" },
                Control::Clear,
            ),
        ]
    };
    let labels = labels_for_width(screen_width);
    if screen_width < 32 && !provisional {
        for (label, control) in labels {
            let size = sheet.saturating_sub(1);
            let padded_label = (width(label) + 2).min(size);
            let left = (size - padded_label) / 2;
            let right = size - padded_label - left;
            let style = Style::new(LIGHT, SURFACE).underline();
            rows.push(vec![
                Fragment::new("", 0, left, style, Some(control)),
                small_button(label, left, padded_label, control),
                Fragment::new("", left + padded_label, right, style, Some(control)),
            ]);
        }
    } else {
        let mut x = 0;
        let mut row = Vec::new();
        for ((label, control), (measured, _)) in
            labels.into_iter().zip(labels_for_width(measured_width))
        {
            let measured = width(measured) + 2;
            if measured == width(label) + 2 {
                row.push(small_button(
                    label,
                    x,
                    measured.min(sheet.saturating_sub(x)),
                    control,
                ));
            } else {
                retained_button(&mut row, label, x, measured, sheet, control);
            }
            x += measured + 1;
        }
        rows.push(row);
    }
}

fn retained_button(
    row: &mut Vec<Fragment>,
    label: &str,
    x: usize,
    measured: usize,
    end: usize,
    control: Control,
) {
    let background = Style::new(DEFAULT_FG, SURFACE);
    let content = Style::new(LIGHT, SURFACE).underline();
    let label_width = (width(label) + 2).min(measured);
    let left = (measured - label_width) / 2;
    let right = measured - left - label_width;
    for (start, available, text, style) in [
        (x, left, String::new(), background),
        (x + left, label_width, format!(" {label} "), content),
        (x + left + label_width, right, String::new(), background),
    ] {
        let available = available.min(end.saturating_sub(start));
        if available > 0 {
            row.push(Fragment::new(text, start, available, style, Some(control)));
        }
    }
}

fn centered_label(label: &str, available: usize) -> String {
    let label = format!(" {label} ");
    let left = available.saturating_sub(width(&label)) / 2;
    let right = available.saturating_sub(width(&label) + left);
    format!("{}{label}{}", " ".repeat(left), " ".repeat(right))
}

fn small_button(label: &str, x: usize, width: usize, control: Control) -> Fragment {
    Fragment::new(
        centered_label(label, width),
        x,
        width,
        Style::new(LIGHT, SURFACE).underline(),
        Some(control),
    )
}

pub(super) fn start_button(
    rows: &mut Rows,
    sheet: usize,
    screen_width: usize,
    screen_height: usize,
) {
    let control = Some(Control::Start);
    let label = if screen_width < 25 {
        "Start run"
    } else {
        "Start run (Ctrl+R)"
    };
    if screen_height >= 14 {
        rows.push(vec![Fragment::new(
            "▔".repeat(sheet),
            0,
            sheet,
            Style::new(TOP_BORDER, BUTTON_BG),
            control,
        )]);
    }
    let padded = format!(" {label} ");
    let label_width = width(&padded);
    let left = sheet.max(16).saturating_sub(label_width) / 2;
    rows.push(vec![
        Fragment::new("", 0, sheet, Style::new(DEFAULT_FG, BUTTON_BG), control),
        Fragment::new(
            padded,
            left,
            label_width.min(sheet.saturating_sub(left)),
            Style::new(BUTTON_WHITE, BUTTON_BG).bold(),
            None,
        ),
    ]);
    if screen_height >= 14 {
        rows.push(vec![Fragment::new(
            "▁".repeat(sheet),
            0,
            sheet,
            Style::new(BOTTOM_BORDER, BUTTON_BG),
            control,
        )]);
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
    const PARTS: [char; 8] = [' ', '▇', '▆', '▅', '▄', '▃', '▂', '▁'];
    let thumb = (viewport as f64 / (content_height as f64 / viewport as f64)).max(1.0);
    let ratio = offset as f64 / (content_height - viewport) as f64;
    let start = (((viewport as f64 - thumb) * ratio) * 8.0) as usize;
    let end = start + (thumb * 8.0).ceil() as usize;
    (0..viewport).map(move |row| {
        if row == start / 8 && start % 8 != 0 {
            (
                PARTS[start % 8],
                Style::new(SCROLLBAR_THUMB, SCROLLBAR_TRACK),
            )
        } else if row >= start / 8 && row < end / 8 {
            (' ', Style::new(SCROLLBAR_THUMB, background).reverse())
        } else if row == end / 8 && end % 8 != 0 {
            (
                PARTS[end % 8],
                Style::new(SCROLLBAR_THUMB, SCROLLBAR_TRACK).reverse(),
            )
        } else {
            (' ', Style::new(LIGHT, SCROLLBAR_TRACK))
        }
    })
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
    let shortcut_lines = text_lines("Tab moves between controls.", sheet).len();
    let shortcuts_start = rows.len().saturating_sub(shortcut_lines + 1);
    for (index, row) in rows
        .iter()
        .take(screen_height.saturating_sub(1))
        .enumerate()
    {
        let y = index + 1;
        if index == 0
            || row.iter().any(|c| c.control == Some(Control::Start))
            || index >= shortcuts_start && index + 1 < rows.len()
        {
            dirty.push((y, bounds.clone()));
            continue;
        }
        if row
            .first()
            .is_some_and(|c| c.control == Some(Control::Load))
        {
            if screen_width < 46 {
                // The original labels reflow because the resize shortens two of the buttons.
                dirty.push((y, bounds.clone()));
            } else {
                dirty.extend(
                    row.iter()
                        .filter(|c| {
                            matches!(
                                c.control,
                                Some(Control::Load | Control::Paste | Control::Clear)
                            )
                        })
                        .map(|c| (y, left + c.x..left + c.x + c.max)),
                );
            }
        }
        if row
            .first()
            .is_some_and(|c| matches!(c.control, Some(Control::Writers | Control::Settings)))
            && let Some(label) = row.iter().find(|c| c.x == 2 && !c.text.is_empty())
        {
            dirty.push((y, left + 1..left + 3 + label.max));
        }
    }
    dirty
}
