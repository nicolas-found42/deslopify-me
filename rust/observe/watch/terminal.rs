//! Compose one terminal frame for the watcher, then write only the changed rows.

use crate::terminal::{
    AMBER, BACKGROUND, ERROR, FOCUS, INK, LIGHT, MINT, MUTED, PAPER, PAPER_MUTED, PAPER_RULE,
    Palette, RULE, SURFACE, Screen, ScrollRow, ScrollThumb, cell_prefix, set_tty_output_flags,
    tty_attributes,
};
use crossterm::SynchronizedUpdate;
use crossterm::style::Color;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

use super::super::report::{Lines, Style, wrap};
use super::{DraftPreview, TextRun, Watcher};

const RESET: &str = "\x1b[0m";
const NOTICE_DURATION: Duration = Duration::from_secs(5);

struct Painter(Option<Palette>);

impl Painter {
    fn from_environment() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self((!no_color).then(Palette::from_environment))
    }

    fn styled(&self, text: &str, bold: bool, fg: Color, bg: Color) -> String {
        if text.is_empty() {
            return String::new();
        }
        let Some(palette) = self.0 else {
            return if bold {
                format!("\x1b[1m{text}{RESET}")
            } else {
                text.to_owned()
            };
        };
        let [foreground, background] = palette.parameters(fg, bg);
        let foreground = foreground.as_deref().unwrap_or("39");
        let background = background.as_deref().unwrap_or("49");
        let weight = if bold { "1;" } else { "" };
        format!("\x1b[{weight}{foreground};{background}m{text}{RESET}")
    }

    fn fill(&self, count: usize, background: Color) -> String {
        self.styled(&" ".repeat(count), false, LIGHT, background)
    }

    fn line(&self, text: &str, width: usize, foreground: Color, background: Color) -> String {
        let text = clipped(text, width);
        self.styled(&text, false, foreground, background)
            + &self.fill(width.saturating_sub(text.width()), background)
    }

    fn thumb(&self, grip: &ScrollThumb, row: usize, background: Color) -> String {
        let (glyph, foreground) = match grip.row(row) {
            ScrollRow::Track => ('│', RULE),
            ScrollRow::Thumb => ('┃', MUTED),
            ScrollRow::Leading => ('╷', MUTED),
            ScrollRow::Trailing => ('╵', MUTED),
        };
        self.styled(
            glyph.encode_utf8(&mut [0; 4]),
            false,
            foreground,
            background,
        )
    }
}

fn foreground(style: Style) -> Color {
    match style {
        Style::BrightGreen | Style::Green | Style::BrightCyan => MINT,
        Style::BrightRed | Style::Red => ERROR,
        Style::BrightYellow | Style::Yellow => AMBER,
        Style::White => MUTED,
        _ => LIGHT,
    }
}

fn screen_text(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_control()).collect()
}

fn clipped(text: &str, width: usize) -> Cow<'_, str> {
    let prefix = cell_prefix(text, width);
    if prefix.len() == text.len() || width == 0 {
        Cow::Borrowed(prefix)
    } else {
        Cow::Owned(format!("{}…", cell_prefix(text, width - 1)))
    }
}

#[derive(Default, Clone, Copy)]
struct RunList {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl RunList {
    fn row_at(self, column: usize, row: usize) -> Option<usize> {
        (column >= self.x && column < self.x + self.width && row < self.y + self.height)
            .then(|| row.checked_sub(self.y))
            .flatten()
    }
}

pub(super) struct Layout {
    width: usize,
    height: usize,
    header: usize,
    footer: usize,
    inset: usize,
    split: Option<usize>,
    list: RunList,
    detail_start: usize,
    detail_height: usize,
    detail_width: usize,
    preview_width: usize,
}

impl Layout {
    pub(super) fn new((width, height): (usize, usize), runs: usize) -> Self {
        let inset = usize::from(width >= 16);
        let header = if height >= 9 && width >= 24 { 2 } else { 1 };
        let footer = usize::from(height >= 3);
        let body = height.saturating_sub(header + footer);
        let split = (width >= 96 && height >= 9 && runs > 0).then(|| (width / 4).clamp(24, 34));
        let section_labels = usize::from(body >= 5 && width >= 18 && runs > 0);
        let preview_width = if split.is_some() && width >= 116 && height >= 16 {
            (width * 38 / 100).clamp(42, 67)
        } else {
            0
        };
        let (list, detail_start, detail_width) = if let Some(rail) = split {
            (
                RunList {
                    x: 0,
                    y: header + section_labels,
                    width: rail,
                    height: runs.min(body.saturating_sub(section_labels)),
                },
                header + section_labels,
                width - rail - 1 - preview_width - usize::from(preview_width > 0),
            )
        } else {
            // A shallow stack gives details the last body row. Keep one selectable
            // run whenever the list and the details can both fit.
            let count = runs
                .min((body / 3).max(1))
                .min(body.saturating_sub(1 + section_labels));
            (
                RunList {
                    x: 0,
                    y: header,
                    width,
                    height: count,
                },
                header + count + section_labels,
                width,
            )
        };
        Self {
            width,
            height,
            header,
            footer,
            inset,
            split,
            list,
            detail_start,
            detail_height: (height - footer).saturating_sub(detail_start),
            detail_width,
            preview_width,
        }
    }

    pub(super) fn list_height(&self) -> usize {
        self.list.height
    }

    fn list_offset(&self, watcher: &Watcher<'_>) -> usize {
        list_offset(
            watcher.list_scroll,
            watcher.selected.filter(|_| !watcher.list_scrolled),
            watcher.data.len(),
            self.list.height,
        )
    }

    pub(super) fn run_at(&self, x: usize, y: usize, watcher: &Watcher<'_>) -> Option<usize> {
        self.list
            .row_at(x, y)
            .map(|row| self.list_offset(watcher) + row)
    }

    pub(super) fn contains_details(&self, column: usize, row: usize) -> bool {
        let x = self.split.map_or(0, |rail| rail + 1);
        (x..x + self.detail_width).contains(&column)
            && (self.detail_start..self.detail_start + self.detail_height).contains(&row)
    }
}

struct Draw {
    layout: Layout,
    rows: Vec<String>,
}

impl Draw {
    fn measure(
        width: usize,
        height: usize,
        watcher: &mut Watcher<'_>,
        painter: &Painter,
        notice: bool,
    ) -> io::Result<Self> {
        let layout = Layout::new((width, height), watcher.data.len());
        let preview = (layout.preview_width > 0).then(|| {
            draft_preview(
                painter,
                watcher.preview.as_ref(),
                layout.preview_width,
                layout.height - layout.header - layout.footer,
            )
        });
        let list_offset = layout.list_offset(watcher);
        watcher.list_scroll = list_offset;
        let list_grip = (layout.list.height > 0
            && layout.list.height < watcher.data.len()
            && layout.list.width >= 16)
            .then(|| ScrollThumb::new(layout.list.height, watcher.data.len(), list_offset));
        let detail_has_gutter = layout.detail_width >= 16;
        let detail_inner =
            (layout.detail_width - 2 * layout.inset - usize::from(detail_has_gutter)).min(84);
        let detail_padding =
            layout.detail_width - detail_inner - layout.inset - usize::from(detail_has_gutter);
        let details = detail_lines(&watcher.detail()?, detail_inner);
        let round = watcher.round_progress();
        watcher.detail_scroll = watcher
            .detail_scroll
            .min(details.len().saturating_sub(layout.detail_height));
        let detail_grip = (layout.detail_height > 0
            && layout.detail_height < details.len()
            && detail_has_gutter)
            .then(|| ScrollThumb::new(layout.detail_height, details.len(), watcher.detail_scroll));

        let mut rows = header_rows(painter, &layout, watcher);
        for y in layout.header..layout.height - layout.footer {
            let list_row = layout.list.row_at(0, y);
            let detail_row = y.checked_sub(layout.detail_start);
            let list_cells = || {
                if let Some(row) = list_row {
                    let index = list_offset + row;
                    let selected = watcher.selected == Some(index);
                    let mut cells = run_option(
                        painter,
                        &watcher.data[index],
                        layout.list.width - usize::from(list_grip.is_some()),
                        selected,
                    );
                    if let Some(grip) = &list_grip {
                        cells.push_str(&painter.thumb(grip, row, SURFACE));
                    }
                    cells
                } else {
                    painter.fill(layout.list.width, SURFACE)
                }
            };
            let detail_cells = |row: usize| {
                let (style, text) = details
                    .get(watcher.detail_scroll + row)
                    .map(|(style, text)| (*style, text.as_str()))
                    .unwrap_or((Style::Plain, ""));
                let text = clipped(text.trim_end(), detail_inner);
                let mut cells = painter.fill(layout.inset, BACKGROUND)
                    + &painter.styled(&text, style == Style::Bold, foreground(style), BACKGROUND);
                let mut remaining = detail_inner.saturating_sub(text.width());
                if let Some((label, finished, planned)) = &round
                    && label == &text
                    && remaining >= 9
                {
                    let bar = (remaining - 3).min(14);
                    cells.push_str(&painter.fill(3, BACKGROUND));
                    cells.push_str(&progress_bar(painter, bar, *finished, *planned, BACKGROUND));
                    remaining -= bar + 3;
                }
                cells.push_str(&painter.fill(remaining + detail_padding, BACKGROUND));
                if detail_has_gutter {
                    cells.push_str(&detail_grip.as_ref().map_or_else(
                        || painter.fill(1, BACKGROUND),
                        |grip| painter.thumb(grip, row, BACKGROUND),
                    ));
                }
                cells
            };

            let row = if let Some(rail) = layout.split {
                let (left, right) = if let Some(detail_row) = detail_row {
                    (list_cells(), detail_cells(detail_row))
                } else {
                    (
                        section_rule(painter, "Run queue", rail, SURFACE),
                        section_rule(painter, "Run details", layout.detail_width, BACKGROUND),
                    )
                };
                left + &painter.styled("│", false, RULE, BACKGROUND) + &right
            } else if list_row.is_some() {
                list_cells()
            } else if let Some(detail_row) = detail_row {
                detail_cells(detail_row)
            } else {
                section_rule(painter, "Run details", layout.width, BACKGROUND)
            };
            rows.push(if let Some(preview) = &preview {
                row + &painter.fill(1, BACKGROUND) + &preview[y - layout.header]
            } else {
                row
            });
        }
        if layout.footer > 0 {
            rows.push(footer_row(painter, width, notice));
        } else if notice && let Some(row) = rows.last_mut() {
            *row = footer_row(painter, width, true);
        }
        Ok(Self { layout, rows })
    }

    fn delta(&self, previous: Option<&Self>) -> String {
        let mut output = String::new();
        let previous = previous.filter(|draw| {
            draw.layout.width == self.layout.width && draw.layout.height == self.layout.height
        });
        for (y, row) in self.rows.iter().enumerate() {
            if previous.and_then(|draw| draw.rows.get(y)) != Some(row) {
                let _ = write!(output, "\x1b[{};1H{row}", y + 1);
            }
        }
        output
    }
}

fn list_offset(offset: usize, selected: Option<usize>, total: usize, height: usize) -> usize {
    if let Some(selected) = selected.filter(|_| height > 0) {
        offset
            .min(selected)
            .max((selected + 1).saturating_sub(height))
            .min(total.saturating_sub(height))
    } else {
        offset.min(total.saturating_sub(height))
    }
}

fn header_rows(painter: &Painter, layout: &Layout, watcher: &Watcher<'_>) -> Vec<String> {
    let available = layout.width - 2 * layout.inset;
    let title = if available >= 18 {
        "Run watcher"
    } else {
        "Watch"
    };
    let mode = if watcher.follow {
        "Following"
    } else {
        "Selected"
    };
    let show_mode = title.width() + mode.width() + 2 <= available;
    let (finished, passed) = watcher.counts();
    let status = format!(
        "{finished}/{} finished  ·  {passed} passed",
        watcher.data.len()
    );
    let one_line_status = layout.header == 1
        && show_mode
        && title.width() + status.width() + mode.width() + 6 <= available
        && !watcher.data.is_empty();
    let title = clipped(title, available);
    let mut row =
        painter.fill(layout.inset, SURFACE) + &painter.styled(&title, true, LIGHT, SURFACE);
    let mut used = title.width();
    if one_line_status {
        row.push_str(&painter.styled("   ", false, MUTED, SURFACE));
        row.push_str(&painter.styled(&status, false, MUTED, SURFACE));
        used += status.width() + 3;
    }
    if show_mode {
        row.push_str(&painter.fill(available - used - mode.width(), SURFACE));
        row.push_str(&painter.styled(
            mode,
            true,
            if watcher.follow { MINT } else { AMBER },
            SURFACE,
        ));
        used = available;
    }
    row.push_str(&painter.fill(available - used + layout.inset, SURFACE));
    if layout.header == 1 {
        return vec![row];
    }

    let status = if watcher.data.is_empty() {
        "Waiting for runs"
    } else {
        &status
    };
    let status = clipped(status, available);
    let mut state =
        painter.fill(layout.inset, SURFACE) + &painter.styled(&status, false, MUTED, SURFACE);
    let remaining = available - status.width();
    if remaining >= 18 && !watcher.data.is_empty() {
        let bar = remaining.min(26) - 3;
        state.push_str(&painter.fill(3, SURFACE));
        state.push_str(&progress_bar(
            painter,
            bar,
            finished as u64,
            watcher.data.len() as u64,
            SURFACE,
        ));
        state.push_str(&painter.fill(remaining - bar - 3 + layout.inset, SURFACE));
    } else {
        state.push_str(&painter.fill(remaining + layout.inset, SURFACE));
    }
    vec![row, state]
}

fn progress_bar(
    painter: &Painter,
    width: usize,
    done: u64,
    total: u64,
    background: Color,
) -> String {
    let filled = (u128::from(done.min(total)) * width as u128 / u128::from(total.max(1))) as usize;
    painter.styled(&"━".repeat(filled), false, MINT, background)
        + &painter.styled(&"─".repeat(width - filled), false, RULE, background)
}

fn draft_preview(
    painter: &Painter,
    draft: Option<&DraftPreview>,
    width: usize,
    height: usize,
) -> Vec<String> {
    let gutter = 3;
    let inner = width - 2 * gutter;
    let viewport = height.saturating_sub(6);
    let (label, text) = match draft {
        Some(draft) if !draft.text.trim().is_empty() => (draft.label, draft.text.trim()),
        Some(draft) => (draft.label, "Empty draft"),
        None => ("Draft preview", "No draft text was saved with this run."),
    };
    let mut lines = detail_lines(&[(Style::Plain, text.to_owned())], inner);
    let excerpt = draft.is_some_and(|draft| draft.truncated) || lines.len() > viewport;
    lines.truncate(viewport);
    let paper_row = |text: &str, bold, color| {
        let text = clipped(text, inner);
        painter.fill(gutter, PAPER)
            + &painter.styled(&text, bold, color, PAPER)
            + &painter.fill(inner - text.width() + gutter, PAPER)
    };
    (0..height)
        .map(|row| match row {
            1 => paper_row(label, true, INK),
            2 => paper_row(&"─".repeat(inner), false, PAPER_RULE),
            row if row + 2 == height
                && let Some(draft) = draft =>
            {
                let file = draft
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let note = if excerpt {
                    format!("Excerpt from {file}")
                } else {
                    file.to_owned()
                };
                paper_row(&note, false, PAPER_MUTED)
            }
            row if row >= 4 && row < 4 + lines.len() => {
                paper_row(lines[row - 4].1.trim_end(), false, INK)
            }
            _ => painter.fill(width, PAPER),
        })
        .collect()
}

fn section_rule(painter: &Painter, label: &str, width: usize, bg: Color) -> String {
    let text = format!(" {label} ");
    let prefix = cell_prefix(&text, width);
    painter.styled(prefix, true, MUTED, bg)
        + &painter.styled(
            &"─".repeat(width.saturating_sub(prefix.width())),
            false,
            RULE,
            bg,
        )
}

fn footer_row(painter: &Painter, width: usize, notice: bool) -> String {
    if notice {
        let hint = if width >= 21 {
            " Ctrl+Q  Close watcher"
        } else if width >= 6 {
            "Ctrl+Q"
        } else {
            "q"
        };
        return painter.line(hint, width, AMBER, SURFACE);
    }
    let expanded = [
        ("↑↓", "Choose run"),
        ("j/k", "Scroll details"),
        ("f", "Follow active"),
        ("r", "Refresh now"),
        ("q", "Close"),
    ];
    let compact = [
        ("↑↓", "Run"),
        ("j/k", "View"),
        ("f", "Follow"),
        ("r", "Refresh"),
        ("q", "Close"),
    ];
    let narrow = [
        ("↑↓", ""),
        ("j/k", ""),
        ("f", ""),
        ("r", ""),
        ("q", "Close"),
    ];
    let width_of = |(key, label): (&str, &str)| {
        key.width()
            + if label.is_empty() {
                0
            } else {
                label.width() + 1
            }
    };
    let Some((hints, pad)) =
        [(expanded, 2), (compact, 0), (narrow, 0)]
            .into_iter()
            .find(|(hints, pad)| {
                hints.iter().copied().map(width_of).sum::<usize>() + hints.len() * (pad + 1) < width
            })
    else {
        return painter.line("q Close", width, MINT, SURFACE);
    };
    let mut row = painter.fill(1, SURFACE);
    let mut used = 1;
    for (key, label) in hints {
        let key = if pad > 0 {
            Cow::Owned(format!(" {key} "))
        } else {
            Cow::Borrowed(key)
        };
        row.push_str(&painter.styled(&key, true, LIGHT, FOCUS));
        if !label.is_empty() {
            row.push_str(&painter.styled(&format!(" {label}"), false, LIGHT, SURFACE));
        }
        row.push_str(&painter.fill(1, SURFACE));
        used += 1 + width_of((&key, label));
    }
    row + &painter.fill(width - used, SURFACE)
}

fn detail_lines(content: &[(Style, String)], width: usize) -> Lines {
    content
        .iter()
        .flat_map(|(style, row)| {
            wrap(row, width)
                .into_iter()
                .map(|line| (*style, screen_text(&line)))
        })
        .collect()
}

fn run_option(painter: &Painter, run: &TextRun, width: usize, selected: bool) -> String {
    let (status, _, style) = run.status();
    let name = screen_text(&run.name);
    let background = if selected { FOCUS } else { SURFACE };
    let marker = if selected { "› " } else { "  " };
    let marker = cell_prefix(marker, width);
    let inner = width - marker.width();
    let show_status = status.width() + 5 <= inner;
    let name = clipped(
        &name,
        inner - if show_status { status.width() + 3 } else { 0 },
    );
    let mut row = painter.styled(marker, selected, MINT, background)
        + &painter.styled(&name, selected, LIGHT, background);
    let rest = inner - name.width();
    if show_status {
        row.push_str(&painter.fill(rest - status.width() - 1, background));
        let status_color = if selected && style == Style::White {
            LIGHT
        } else {
            foreground(style)
        };
        row.push_str(&painter.styled(status, false, status_color, background));
        row.push_str(&painter.fill(1, background));
    } else {
        row.push_str(&painter.fill(rest, background));
    }
    row
}

pub(super) struct Terminal {
    screen: Screen,
    painter: Painter,
    previous: Option<Draw>,
    quit_notice: Option<Instant>,
}

impl Terminal {
    pub(super) fn open() -> io::Result<Self> {
        let attributes = tty_attributes(libc::STDIN_FILENO);
        let screen = Screen::enter(|| {
            // Keep the shell's output translation when available.
            if let Ok(attributes) = attributes {
                let _ = set_tty_output_flags(attributes.c_oflag);
            }
            Ok(())
        })?;
        Ok(Self {
            screen,
            painter: Painter::from_environment(),
            previous: None,
            quit_notice: None,
        })
    }

    pub(super) fn repaint(
        &mut self,
        watcher: &mut Watcher<'_>,
        (width, height): (usize, usize),
    ) -> io::Result<()> {
        let draw = Draw::measure(
            width,
            height,
            watcher,
            &self.painter,
            self.quit_notice.is_some(),
        )?;
        let delta = draw.delta(self.previous.as_ref());
        if !delta.is_empty() {
            self.screen
                .output
                .lock()
                .sync_update(|out| out.write_all(delta.as_bytes()))??;
        }
        self.previous = Some(draw);
        Ok(())
    }

    pub(super) fn notify_exit(&mut self) {
        self.quit_notice = Some(Instant::now());
    }

    pub(super) fn time_until_notice_expires(&self) -> Option<Duration> {
        self.quit_notice
            .map(|shown| NOTICE_DURATION.saturating_sub(shown.elapsed()))
    }

    pub(super) fn expire_notice(&mut self) -> bool {
        if self
            .time_until_notice_expires()
            .is_some_and(|duration| duration.is_zero())
        {
            self.quit_notice = None;
            return true;
        }
        false
    }
}

pub(super) fn dimensions(reported: (usize, usize)) -> (usize, usize) {
    let terminal_size = super::super::terminal_size;
    let (measured_width, measured_height) = terminal_size(libc::STDERR_FILENO)
        .filter(|&(width, height)| width > 0 && height > 0)
        .or_else(|| terminal_size(libc::STDOUT_FILENO))
        .unwrap_or_default();
    (
        dimension(measured_width, reported.0, "COLUMNS", 80),
        dimension(measured_height, reported.1, "LINES", 25),
    )
}

fn dimension(measured: usize, reported: usize, environment: &str, fallback: usize) -> usize {
    if measured > 0 {
        return measured;
    }
    if reported > 0 {
        return reported;
    }
    std::env::var(environment)
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|&value| value > 0)
        .map_or(fallback, usize::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(row: &str) -> Cow<'_, str> {
        crate::regexes! { SGR = r"\x1b\[[0-9;]+m"; }
        SGR.replace_all(row, "")
    }

    #[test]
    fn watcher_preserves_visible_rows_at_tiny_and_wide_sizes() {
        let scratch = crate::test_support::Scratch::new("watch-layout");
        for name in ["00-first", "01-second", "02-構築長い名前の原稿"] {
            std::fs::create_dir(scratch.0.join(name)).unwrap();
        }
        std::fs::write(
            scratch.0.join("02-構築長い名前の原稿/input.txt"),
            "A draft from the archive.",
        )
        .unwrap();
        let mut watcher = Watcher::new(&scratch.0).unwrap();
        watcher.select(2);
        let painter = Painter::from_environment();

        for width in [1, 2, 3, 16, 24, 35, 80, 95, 96, 116, 132] {
            for height in [1, 2, 3, 5, 8, 9, 16, 24] {
                let draw = Draw::measure(width, height, &mut watcher, &painter, false).unwrap();
                assert_eq!(draw.rows.len(), height, "{width}×{height}");
                for row in &draw.rows {
                    let row = plain(row);
                    assert_eq!(row.width(), width, "{width}×{height} {row:?}");
                }
                if draw.layout.list.height > 0 {
                    assert!(watcher.list_scroll + draw.layout.list.height > 2);
                }
            }
        }
        let wide = Draw::measure(96, 14, &mut watcher, &painter, false).unwrap();
        let rail = wide.layout.list;
        assert_eq!(rail.row_at(rail.width, rail.y), None);
        assert_eq!(rail.row_at(rail.width - 1, rail.y), Some(0));
        let row = plain(&wide.rows[rail.y + 2]);
        assert!(row.contains("› 02-"));
        assert!(row.contains("Queued"), "{row}");
    }

    #[test]
    fn watcher_repaints_only_changed_rows_and_reflows_once_on_resize() {
        let scratch = crate::test_support::Scratch::new("watch-delta");
        let mut watcher = Watcher::new(&scratch.0).unwrap();
        let painter = Painter::from_environment();
        let first = Draw::measure(84, 20, &mut watcher, &painter, false).unwrap();
        let idle = Draw::measure(84, 20, &mut watcher, &painter, false).unwrap();
        assert!(idle.delta(Some(&first)).is_empty());
        let notice = Draw::measure(84, 20, &mut watcher, &painter, true).unwrap();
        assert!(notice.delta(Some(&idle)).starts_with("\x1b[20;1H"));
        assert!(idle.delta(Some(&notice)).starts_with("\x1b[20;1H"));
        let resized = Draw::measure(32, 7, &mut watcher, &painter, false).unwrap();
        let delta = resized.delta(Some(&first));
        assert!(delta.contains("\x1b[7;1H"));
        assert!(!delta.contains("\x1b[8;1H"));
        assert_eq!(delta.matches(";1H").count(), 7);
        assert_eq!(dimension(32, 84, "COLUMNS", 80), 32);
        assert_eq!(dimension(0, 7, "LINES", 25), 7);
    }
}
