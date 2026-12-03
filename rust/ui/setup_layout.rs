//! Setup sheet geometry and shared workspace header.

use super::{Control, Fragment, Rows};
use crate::ui::terminal::{
    AMBER, BACKGROUND, FOCUS, Frame, INK, LIGHT, MINT, MUTED, PAPER, PAPER_MUTED, SURFACE,
    ScrollThumb, Style, rgb, width,
};
use crossterm::style::Color;

pub(super) const EDITOR_TEXT: Style = Style::new(INK, PAPER);
pub(super) const EDITOR_PLACEHOLDER: Style = Style::new(PAPER_MUTED, PAPER);
pub(super) const EDITOR_CURRENT_LINE: Style = Style::new(INK, rgb(214, 220, 199));
pub(super) const EDITOR_CARET: Style = Style::new(PAPER, INK);
pub(super) const EDITOR_SELECTION: Style = Style::new(LIGHT, FOCUS);

const TITLE: &str = "deslopify-me";
const HELP: &str = "F1 Help";

pub(super) fn sheet_width(width: usize) -> usize {
    let margin = if width >= 54 {
        3
    } else {
        usize::from(width >= 5)
    };
    width
        .saturating_sub(margin * 2 + usize::from(width > 1))
        .min(100)
}

pub(super) fn sheet_left(width: usize) -> usize {
    (width.saturating_sub(sheet_width(width))) / 2
}

pub(super) fn manuscript_width(columns: usize) -> usize {
    let margin = if columns >= 48 {
        3
    } else {
        usize::from(columns >= 10)
    };
    columns.saturating_sub(margin * 2).min(87)
}

pub(in crate::ui) fn header(frame: &mut Frame, subtitle: &str) {
    let left = 2.min(frame.width.saturating_sub(1));
    frame.fill(0, 0, frame.width, 1, Style::new(LIGHT, SURFACE));
    let title_end = if header_help_fits(frame.width) {
        let x = frame.width - 2 - width(HELP);
        frame.text(x, 0, HELP, width(HELP), Style::new(MINT, SURFACE));
        x - 2
    } else {
        frame.width
    };
    frame.text(
        left,
        0,
        TITLE,
        width(TITLE).min(title_end.saturating_sub(left)),
        Style::new(LIGHT, SURFACE).bold(),
    );
    let section = format!("  /  {subtitle}");
    let section_x = left + width(TITLE);
    let available = title_end.saturating_sub(section_x);
    if available >= width(&section) {
        frame.text(
            section_x,
            0,
            &section,
            available,
            Style::new(MUTED, SURFACE),
        );
    }
}

pub(super) fn header_help_fits(columns: usize) -> bool {
    columns >= 7 + width(TITLE) + width(HELP)
}

pub(super) fn masthead(frame: &mut Frame, left: usize, right: usize) {
    let mark = Style::on_canvas(MINT).bold();
    frame.text(left, 0, " ╱╲", 3, mark);
    frame.text(left, 1, "╱─╯", 3, mark);
    frame.text(
        left + 5,
        0,
        TITLE,
        width(TITLE),
        Style::on_canvas(LIGHT).bold(),
    );
    frame.text(left + 5, 1, "Set up a run", 12, Style::on_canvas(MUTED));
    let actions = "F8 Writing desk  ·  F2 Actions  ·  F1 Help";
    frame.text(
        right - width(actions),
        0,
        actions,
        width(actions),
        Style::on_canvas(MINT),
    );
}

pub(super) fn writing_status(
    frame: &mut Frame,
    x: usize,
    y: usize,
    columns: usize,
    words: usize,
    line: usize,
    column: usize,
) {
    let style = Style::new(INK, PAPER);
    frame.fill(x, y, columns, 1, style);
    let padding = usize::from(columns >= 20);
    let available = columns.saturating_sub(padding * 2);
    let word_unit = if words == 1 { "word" } else { "words" };
    let full = format!("{words} {word_unit}  ·  Ln {line}, Col {column}");
    let compact = format!("{words}w {line}:{column}");
    let action = ["F8 Back to setup", "F8 Back", "F8"]
        .into_iter()
        .find(|action| width(action) + width(&compact) < available)
        .unwrap_or("F8");
    let hint_start = available.saturating_sub(width(action));
    let hint_width = available - hint_start;
    let x = x + padding;
    frame.text(x + hint_start, y, action, hint_width, style.bold());
    let status_width = hint_start.saturating_sub(1);
    let status = if width(&full) <= status_width {
        &full
    } else {
        &compact
    };
    if width(status) <= status_width {
        frame.text(x, y, status, status_width, Style::new(PAPER_MUTED, PAPER));
    }
    let menu = "F2 Actions";
    if width(status) + width(menu) + 4 <= hint_start {
        frame.text(
            x + hint_start - width(menu) - 2,
            y,
            menu,
            width(menu),
            style,
        );
    }
}

pub(super) fn start_button(
    rows: &mut Rows,
    sheet: usize,
    focused: bool,
    docked: bool,
    ready: bool,
) {
    let style = if focused {
        Style::new(BACKGROUND, LIGHT)
    } else if ready {
        Style::new(BACKGROUND, MINT)
    } else {
        Style::new(MUTED, SURFACE)
    };
    let control = Some(Control::Start);
    let label = if sheet >= 13 {
        if focused {
            " › Start run"
        } else {
            "   Start run"
        }
    } else {
        "Start run"
    };
    let len = width(label).min(sheet);
    let key = "Ctrl+R";
    let with_key = sheet >= len + width(key) + 4;
    let hit_width = if docked {
        sheet
    } else if with_key {
        len + width(key) + 4
    } else {
        (len + 1).min(sheet)
    };
    let mut row = vec![
        Fragment::new("", 0, hit_width, style, control),
        Fragment::new(label, 0, len, style.bold(), None),
    ];
    if with_key {
        row.push(Fragment::new(
            key,
            hit_width - width(key) - 2,
            width(key),
            style,
            None,
        ));
    }
    rows.push(row);
}

pub(super) fn collapse_row(
    rows: &mut Rows,
    sheet: usize,
    expanded: bool,
    title: &str,
    detail: &str,
    control: Control,
    focused: bool,
) {
    let label = format!(" {} {title}", if expanded { "▾" } else { "▸" });
    let background = if focused { FOCUS } else { SURFACE };
    let color = if focused { MINT } else { LIGHT };
    let len = width(&label).min(sheet);
    let mut row = vec![
        Fragment::new("", 0, sheet, Style::new(color, background), Some(control)),
        Fragment::new(label, 0, len, Style::new(color, background).bold(), None),
    ];
    let hint = if focused {
        if expanded {
            "Enter Close"
        } else {
            "Enter Open"
        }
    } else {
        detail
    };
    let hint_width = width(hint);
    if !hint.is_empty() && sheet >= len + hint_width + 3 {
        row.push(Fragment::new(
            hint,
            sheet - hint_width - 1,
            hint_width,
            Style::new(if focused { MINT } else { AMBER }, background),
            None,
        ));
    }
    rows.push(row);
}

pub(in crate::ui) fn scrollbar(
    frame: &mut Frame,
    top: usize,
    viewport: usize,
    content_height: usize,
    offset: usize,
) {
    scrollbar_at(
        frame,
        frame.width.saturating_sub(1),
        top,
        viewport,
        content_height,
        offset,
        BACKGROUND,
    );
}

pub(super) fn scrollbar_at(
    frame: &mut Frame,
    x: usize,
    top: usize,
    viewport: usize,
    content_height: usize,
    offset: usize,
    background: Color,
) {
    if viewport == 0 || content_height <= viewport {
        return;
    }
    for (row, (glyph, style)) in ScrollThumb::new(viewport, content_height, offset)
        .cells(viewport, background)
        .enumerate()
    {
        frame.text(x, top + row, glyph.encode_utf8(&mut [0; 4]), 1, style);
    }
}
