//! Terminal lifetime, Unicode cell measurements, and incremental row rendering.

use crossterm::{
    style::{Color, SetBackgroundColor, SetForegroundColor},
    terminal,
};
use std::{
    fmt::Write as _,
    io::{self, Write as _},
    ops::Range,
    time::Instant,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

pub const BACKGROUND: Color = rgb(18, 18, 18);
pub const SURFACE: Color = rgb(30, 30, 30);
pub const PANEL: Color = rgb(41, 41, 41);
pub const LIGHT: Color = rgb(224, 224, 224);
pub const MUTED: Color = rgb(163, 163, 163);
pub const FOCUS: Color = rgb(19, 68, 107);
pub const YELLOW: Color = rgb(255, 211, 102);
pub const RED: Color = rgb(238, 100, 115);
pub const GREEN: Color = rgb(118, 199, 150);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub underline: bool,
    pub strike: bool,
    pub reverse: bool,
}

impl Style {
    pub const fn new(fg: Color, bg: Color) -> Self {
        Self {
            fg,
            bg,
            bold: false,
            underline: false,
            strike: false,
            reverse: false,
        }
    }

    pub const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    pub const fn underline(self) -> Self {
        Self {
            underline: true,
            ..self
        }
    }

    pub const fn strike(self) -> Self {
        Self {
            strike: true,
            ..self
        }
    }

    pub const fn reverse(self) -> Self {
        Self {
            reverse: true,
            ..self
        }
    }
}

pub const NORMAL: Style = Style::new(LIGHT, BACKGROUND);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Cell {
    text: String,
    style: Style,
    wide: bool,
    split: bool,
}

impl Cell {
    fn blank(style: Style) -> Self {
        Self {
            text: " ".into(),
            style,
            wide: false,
            split: false,
        }
    }
}

#[derive(Clone)]
pub struct SetupGeometry {
    pub top: usize,
    pub occupied_rows: usize,
    pub default_editor_rows: usize,
    pub relabeled_regions: Vec<(usize, Range<usize>)>,
    pub mounted_scroll: bool,
    pub sheet: Range<usize>,
    pub editor: Range<usize>,
    pub outer_scrollbar: bool,
    pub editor_border: (Color, Color),
    pub caret_underlay: Style,
    pub caret_at_line_end: bool,
    pub draft: String,
    pub count: usize,
    pub readiness: Range<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamageRegion {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

#[derive(Clone)]
pub struct GuideGeometry {
    pub box_region: DamageRegion,
    pub content_region: DamageRegion,
    pub footer_region: DamageRegion,
}

#[derive(Clone)]
pub struct PromptMount {
    pub first: DamageRegion,
    pub second: Vec<DamageRegion>,
    pub unfocused: Box<Frame>,
}

#[derive(Clone)]
pub struct Frame {
    rows: Vec<Vec<Cell>>,
    empty_segments: Vec<Vec<(usize, Style)>>,
    widget_boundaries: Vec<Vec<usize>>,
    setup_geometry: Option<SetupGeometry>,
    guide_geometry: Option<GuideGeometry>,
    prompt_input: Option<DamageRegion>,
    prompt_mount: Option<PromptMount>,
    background_cursor: Option<(usize, usize)>,
    background_setup: Option<SetupGeometry>,
    cursor: Option<(usize, usize)>,
    pub width: usize,
    pub height: usize,
}

impl Frame {
    #[cfg(test)]
    pub fn fixture_ansi(&self) -> String {
        let mut ansi = String::new();
        paint_full(&mut ansi, self, true);
        ansi
    }

    pub fn new(width: usize, height: usize) -> Self {
        Self {
            rows: vec![vec![Cell::blank(NORMAL); width]; height],
            empty_segments: vec![Vec::new(); height],
            widget_boundaries: vec![Vec::new(); height],
            setup_geometry: None,
            guide_geometry: None,
            prompt_input: None,
            prompt_mount: None,
            background_cursor: None,
            background_setup: None,
            cursor: None,
            width,
            height,
        }
    }

    pub fn cursor_to(&mut self, x: usize, y: usize) {
        if x < self.width && y < self.height {
            self.cursor = Some((x, y));
        }
    }

    pub fn segment(&mut self, x: usize, y: usize) {
        if let Some(cell) = self.rows.get_mut(y).and_then(|row| row.get_mut(x)) {
            cell.split = true;
        }
    }

    pub fn empty_segment(&mut self, x: usize, y: usize, style: Style) {
        if let Some(row) = self.empty_segments.get_mut(y) {
            row.push((x, style));
            self.segment(x, y);
        }
    }

    pub fn setup_geometry(&mut self, geometry: SetupGeometry) {
        self.setup_geometry = Some(geometry);
    }

    pub fn cover_setup(&mut self) {
        self.background_setup = self.setup_geometry.take();
        self.background_cursor = self.cursor;
        self.cursor = None;
    }

    pub fn modal_box(&mut self, region: &DamageRegion) {
        for y in region.rows.start..region.rows.end.min(self.height) {
            let boundaries = &mut self.widget_boundaries[y];
            boundaries.retain(|column| !region.columns.contains(column));
            self.empty_segments[y].retain(|(column, _)| !region.columns.contains(column));
            self.widget_boundary(region.columns.start, y);
            self.widget_boundary(region.columns.end, y);
        }
    }

    pub fn guide_geometry(&mut self, geometry: GuideGeometry) {
        self.guide_geometry = Some(geometry);
        self.cursor = self.background_cursor;
    }

    pub fn prompt_input(&mut self, area: DamageRegion) {
        self.prompt_input = Some(area);
    }

    pub fn prompt_mount(&mut self, mount: PromptMount) {
        self.prompt_mount = Some(mount);
    }

    pub fn dim_for_modal(&mut self) {
        fn blend(color: Color, default: Color) -> Color {
            if color == Color::Reset {
                return default;
            }
            if let Color::Rgb { r, g, b } = color {
                let channel = |component| ((u16::from(component) * 2 + 18 * 3) / 5) as u8;
                return rgb(channel(r), channel(g), channel(b));
            }
            color
        }
        let dim = |style: &mut Style| {
            style.fg = blend(style.fg, LIGHT);
            style.bg = blend(style.bg, BACKGROUND);
        };
        for row in &mut self.rows {
            for cell in row {
                dim(&mut cell.style);
            }
        }
        for row in &mut self.empty_segments {
            for (_, style) in row {
                dim(style);
            }
        }
    }

    pub fn widget_boundary(&mut self, x: usize, y: usize) {
        if x > 0
            && x < self.width
            && let Some(row) = self.widget_boundaries.get_mut(y)
        {
            match row.binary_search(&x) {
                Ok(_) => {}
                Err(at) => row.insert(at, x),
            }
        }
    }

    pub fn fill(&mut self, x: usize, y: usize, width: usize, height: usize, style: Style) {
        for row in self.rows.iter_mut().skip(y).take(height) {
            row.iter_mut()
                .skip(x)
                .take(width)
                .for_each(|cell| *cell = Cell::blank(style));
        }
    }

    pub fn text(&mut self, x: usize, y: usize, value: &str, width: usize, style: Style) {
        let Some(row) = self.rows.get_mut(y) else {
            return;
        };
        let end = x.saturating_add(width).min(row.len());
        let mut column = x;
        let mut last: Option<usize> = None;
        for character in value.chars() {
            if character.is_control() {
                if character != '\t' {
                    continue;
                }
            }
            let character = if character == '\t' { ' ' } else { character };
            let cells = UnicodeWidthChar::width(character).unwrap_or(0);
            if cells == 0 {
                if let Some(previous) = last {
                    row[previous].text.push(character);
                }
                continue;
            }
            if column + cells > end {
                break;
            }
            row[column] = Cell {
                text: character.to_string(),
                style,
                wide: false,
                split: false,
            };
            for continuation in 1..cells {
                row[column + continuation] = Cell {
                    text: String::new(),
                    style,
                    wide: true,
                    split: false,
                };
            }
            last = Some(column);
            column += cells;
        }
    }

    pub fn centered(&mut self, x: usize, y: usize, value: &str, width: usize, style: Style) {
        let offset = width.saturating_sub(UnicodeWidthStr::width(value)) / 2;
        self.text(x + offset, y, value, width.saturating_sub(offset), style);
    }
}

const STARTUP: &str = concat!(
    "\x1b[?1049h",
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h",
    "\x1b[?25l\x1b[?1004h",
    "\x1b[>25u\x1b[?2026$p\x1b[?2048$p",
    "\x1b[?2004h\x1b[?7l",
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h",
    "\x1b]22;default\x07\x1b]22;default\x07",
);
const TEARDOWN: &str = concat!(
    "\x1b[?2004l\x1b[?7h",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
    "\x1b[<u\x1b[?1049l\x1b[?25h\x1b[?1004l",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
);

pub struct Terminal {
    out: io::Stderr,
    previous: Vec<Vec<Cell>>,
    previous_cursor: Option<(usize, usize)>,
    previous_setup: Option<SetupGeometry>,
    previous_guide: bool,
    previous_prompt_input: Option<DamageRegion>,
    previous_prompt_frame: Option<Frame>,
    started: bool,
    blink_from: Option<Instant>,
    caret_drawn: bool,
    color: bool,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut terminal = Self {
            out: io::stderr(),
            previous: Vec::new(),
            previous_cursor: None,
            previous_setup: None,
            previous_guide: false,
            previous_prompt_input: None,
            previous_prompt_frame: None,
            started: false,
            blink_from: None,
            caret_drawn: true,
            color: std::env::var("TERM_PROGRAM").as_deref() == Ok("ghostty")
                || std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()),
        };
        terminal.out.write_all(STARTUP.as_bytes())?;
        terminal.out.flush()?;
        Ok(terminal)
    }

    pub fn draw(&mut self, mut frame: Frame) -> io::Result<()> {
        if frame.height != self.previous.len()
            || frame.width != self.previous.first().map_or(0, Vec::len)
        {
            self.previous.clear();
        }

        let changed_draft = matches!((&self.previous_setup, &frame.setup_geometry),
            (Some(before), Some(after)) if before.draft != after.draft);
        let mut caret_visible = true;
        if let (Some(_), Some(geometry)) = (frame.cursor, frame.setup_geometry.as_ref()) {
            if self.blink_from.is_none() || frame.cursor != self.previous_cursor || changed_draft {
                self.blink_from = Some(Instant::now());
            }
            caret_visible = self.blink_from.unwrap().elapsed().as_millis() / 500 % 2 == 0;
            if !caret_visible {
                let underlay = geometry.caret_underlay;
                let at_line_end = geometry.caret_at_line_end;
                hide_setup_caret(&mut frame, underlay, at_line_end);
            }
        } else {
            self.blink_from = None;
        }
        let mut output = String::new();
        if !self.started
            && let Some(geometry) = &frame.setup_geometry
        {
            paint_setup_mount(&mut output, &frame, geometry, self.color);
        } else if frame
            .setup_geometry
            .as_ref()
            .is_some_and(|setup| setup.mounted_scroll)
        {
            paint_full(&mut output, &frame, self.color);
            if let Some((x, y)) = frame.cursor.or(self.previous_cursor) {
                move_to(&mut output, x, y);
            }
        } else if !self.previous_guide
            && let Some(guide) = &frame.guide_geometry
        {
            output.push_str("\x1b]22;default\x07");
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
            paint_region(&mut output, &frame, &guide.box_region, self.color);
            frame_cursor(&mut output, &frame);
            paint_region(&mut output, &frame, &guide.content_region, self.color);
            output.push_str("\r\n");
            paint_region(&mut output, &frame, &guide.footer_region, self.color);
            frame_cursor(&mut output, &frame);
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
        } else if self.previous_guide && frame.guide_geometry.is_none() {
            for _ in 0..2 {
                paint_full(&mut output, &frame, self.color);
                frame_cursor(&mut output, &frame);
            }
        } else if let (Some(previous), Some(after)) =
            (&self.previous_prompt_frame, &frame.setup_geometry)
        {
            let before = previous.background_setup.as_ref();
            let file_loaded = before.is_some_and(|before| before.draft != after.draft);
            if !file_loaded {
                if let Some(input) = &previous.prompt_input {
                    paint_region(&mut output, previous, input, self.color);
                    frame_cursor(&mut output, previous);
                }
            }
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, if file_loaded { &frame } else { previous });
            if let Some(before) = before.filter(|_| file_loaded) {
                paint_setup_edit(&mut output, &frame, before, after, self.color);
            }
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, if file_loaded { &frame } else { previous });
        } else if self.previous_prompt_input.is_none()
            && let Some(mount) = &frame.prompt_mount
        {
            output.push_str("\x1b]22;default\x07");
            paint_full(&mut output, &mount.unfocused, self.color);
            move_to(&mut output, 4.min(frame.width - 1), 1.min(frame.height - 1));
            paint_region(&mut output, &mount.unfocused, &mount.first, self.color);
            move_to(&mut output, 4.min(frame.width - 1), 1.min(frame.height - 1));
            for (index, region) in mount.second.iter().enumerate() {
                if index > 0 {
                    output.push_str("\r\n");
                }
                paint_region(&mut output, &frame, region, self.color);
            }
            frame_cursor(&mut output, &frame);
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
        } else if let Some(area) = &frame.prompt_input
            && Some(area) == self.previous_prompt_input.as_ref()
            && only_prompt_input_changed(&frame, &self.previous, area)
        {
            paint_region(&mut output, &frame, area, self.color);
            frame_cursor(&mut output, &frame);
        } else if !self.previous.is_empty()
            && let (Some(before), Some(after)) = (&self.previous_setup, &frame.setup_geometry)
            && changed_draft
        {
            paint_setup_edit(&mut output, &frame, before, after, self.color);
        } else if !self.previous.is_empty()
            && caret_visible != self.caret_drawn
            && frame.cursor == self.previous_cursor
            && let (Some((x, y)), Some(geometry)) = (frame.cursor, &frame.setup_geometry)
        {
            let inner = geometry.sheet.start + 2..geometry.sheet.end.saturating_sub(2);
            paint_widgets(&mut output, &frame, y, inner, self.color);
            move_to(&mut output, x, y);
        } else {
            for (row_index, row) in frame.rows.iter().enumerate() {
                if Some(row) == self.previous.get(row_index) {
                    continue;
                }
                move_to(&mut output, 0, row_index);
                paint_chunk(&mut output, &frame, row_index, 0..frame.width, self.color);
                if row_index + 1 < frame.height {
                    output.push_str("\r\n");
                }
            }
            if (!output.is_empty() || frame.cursor != self.previous_cursor)
                && let Some((x, y)) = frame.cursor
            {
                move_to(&mut output, x, y);
            }
        }
        if !output.is_empty() {
            self.out.write_all(output.as_bytes())?;
            self.out.flush()?;
        }
        frame.prompt_mount = None;
        self.previous_prompt_frame = frame.prompt_input.as_ref().map(|_| frame.clone());
        self.previous = frame.rows;
        self.previous_cursor = frame.cursor;
        self.previous_setup = frame.setup_geometry;
        self.previous_guide = frame.guide_geometry.is_some();
        self.previous_prompt_input = frame.prompt_input;
        self.started = true;
        self.caret_drawn = caret_visible;
        Ok(())
    }
}

fn only_prompt_input_changed(frame: &Frame, previous: &[Vec<Cell>], area: &DamageRegion) -> bool {
    if previous.len() != frame.height {
        return false;
    }
    let mut modified = false;
    for (y, (before, after)) in previous.iter().zip(&frame.rows).enumerate() {
        if before == after {
            continue;
        }
        if !area.rows.contains(&y)
            || before[..area.columns.start] != after[..area.columns.start]
            || before[area.columns.end..] != after[area.columns.end..]
        {
            return false;
        }
        modified = true;
    }
    modified
}

fn frame_cursor(output: &mut String, frame: &Frame) {
    if let Some((x, y)) = frame.cursor {
        move_to(output, x, y);
    }
}

fn paint_region(output: &mut String, frame: &Frame, region: &DamageRegion, colors: bool) {
    let end = region.rows.end.min(frame.height);
    for y in region.rows.start..end {
        paint_widgets(output, frame, y, region.columns.clone(), colors);
        if y + 1 < end {
            output.push_str("\r\n");
        }
    }
}

fn move_to(output: &mut String, x: usize, y: usize) {
    let _ = write!(output, "\x1b[{};{}H", y + 1, x + 1);
}

fn paint_chunk(output: &mut String, frame: &Frame, row: usize, range: Range<usize>, colors: bool) {
    let mut style = None;
    let mut run = String::new();
    for (offset, cell) in frame.rows[row][range.clone()].iter().enumerate() {
        if cell.wide {
            continue;
        }
        let column = range.start + offset;
        if style != Some(cell.style) || cell.split {
            if let Some(style) = style {
                paint(output, &run, style, colors);
                run.clear();
            }
            for &(_, style) in frame.empty_segments[row]
                .iter()
                .filter(|(x, _)| *x == column)
            {
                paint(output, "", style, colors);
            }
            style = Some(cell.style);
        }
        run.push_str(&cell.text);
    }
    if let Some(style) = style {
        paint(output, &run, style, colors);
    }
}

fn paint_full(output: &mut String, frame: &Frame, colors: bool) {
    for y in 0..frame.height {
        move_to(output, 0, y);
        paint_chunk(output, frame, y, 0..frame.width, colors);
        if y + 1 < frame.height {
            output.push_str("\r\n");
        }
    }
}

fn paint_widgets(output: &mut String, frame: &Frame, y: usize, dirty: Range<usize>, colors: bool) {
    let mut start = 0;
    for end in frame.widget_boundaries[y]
        .iter()
        .copied()
        .chain([frame.width])
    {
        if start <= dirty.end && end > dirty.start {
            move_to(output, start, y);
            paint_chunk(output, frame, y, start..end.min(dirty.end), colors);
        }
        start = end;
    }
}

// The setup sheet mounts before the editor acquires focus. With the Header
// docked, those initial updates affect widget regions, then the focused sheet
// expands its dirty area to the entire scroll view. Two layout invalidations
// complete the mount and make the Header icon and editor visible together.
fn paint_setup_mount(output: &mut String, frame: &Frame, geometry: &SetupGeometry, colors: bool) {
    let mut mounting = frame.clone();
    let (active, inactive) = geometry.editor_border;
    for y in geometry.editor.clone().filter(|y| *y < mounting.height) {
        for cell in &mut mounting.rows[y][geometry.sheet.clone()] {
            if cell.style.fg == active {
                cell.style.fg = inactive;
            }
        }
    }
    hide_setup_caret(
        &mut mounting,
        geometry.caret_underlay,
        geometry.caret_at_line_end,
    );
    if geometry.top > 0 {
        paint_unfocused_setup(output, &mounting, geometry, colors);
        move_to(output, 4, 1);
        for y in geometry.top..frame.height {
            paint_widgets(output, frame, y, 0..frame.width, colors);
            if y + 1 < frame.height {
                output.push_str("\r\n");
            }
        }
    } else {
        paint_full(output, &mounting, colors);
        move_to(output, 4, 1);
        paint_full(output, frame, colors);
    }
    if let Some((x, y)) = frame.cursor {
        move_to(output, x, y);
    }
    for _ in 0..2 {
        paint_full(output, frame, colors);
        if let Some((x, y)) = frame.cursor {
            move_to(output, x, y);
        }
    }
}

fn paint_unfocused_setup(
    output: &mut String,
    frame: &Frame,
    geometry: &SetupGeometry,
    colors: bool,
) {
    if let Some((last_row, _)) = geometry.relabeled_regions.last() {
        for (y, region) in &geometry.relabeled_regions {
            paint_widgets(output, frame, *y, region.clone(), colors);
            if y != last_row {
                output.push_str("\r\n");
            }
        }
        return;
    }
    let dirty_bottom =
        (geometry.top + geometry.occupied_rows.max(geometry.default_editor_rows)).min(frame.height);
    for y in 0..dirty_bottom {
        let dirty = if y == 0 {
            8.min(frame.width)..frame.width
        } else if geometry.outer_scrollbar {
            0..frame.width
        } else {
            geometry.sheet.start.saturating_sub(1)..(geometry.sheet.end + 1).min(frame.width)
        };
        paint_widgets(output, frame, y, dirty, colors);
        if y + 1 < dirty_bottom {
            output.push_str("\r\n");
        }
    }
}

fn hide_setup_caret(frame: &mut Frame, underlay: Style, at_line_end: bool) {
    let Some((x, y)) = frame.cursor else {
        return;
    };
    let row = &mut frame.rows[y];
    let end = x + 1 + row[x + 1..].iter().take_while(|cell| cell.wide).count();
    for cell in &mut row[x..end] {
        cell.style = underlay;
    }
    if x > 0 && row[x - 1].style == underlay {
        row[x].split = false;
    }
    if let Some(next) = row.get_mut(end)
        && next.style == underlay
        && !at_line_end
    {
        next.split = false;
    }
}

fn paint_setup_edit(
    output: &mut String,
    frame: &Frame,
    before: &SetupGeometry,
    after: &SetupGeometry,
    colors: bool,
) {
    let editor_end = after.editor.end.min(frame.height);
    for y in after.editor.start..editor_end {
        paint_widgets(output, frame, y, after.sheet.clone(), colors);
        if y + 1 < editor_end {
            output.push_str("\r\n");
        }
    }
    if let Some((x, y)) = frame.cursor {
        move_to(output, x, y);
    }

    // A draft change refreshes the editor first, then the screen handles the
    // TextArea.Changed message. A taller readiness label reflows the sheet.
    if before.occupied_rows != after.occupied_rows {
        for _ in 0..2 {
            if after.top == 0 {
                paint_full(output, frame, colors);
            } else {
                for y in after.top..frame.height {
                    paint_widgets(output, frame, y, 0..frame.width, colors);
                    if y + 1 < frame.height {
                        output.push_str("\r\n");
                    }
                }
            }
            if let Some((x, y)) = frame.cursor {
                move_to(output, x, y);
            }
        }
    } else {
        let updates: Vec<_> = [after.count]
            .into_iter()
            .chain(after.readiness.clone())
            .filter(|&y| y < frame.height)
            .collect();
        for (index, y) in updates.iter().copied().enumerate() {
            paint_widgets(output, frame, y, after.sheet.clone(), colors);
            if index + 1 < updates.len() {
                output.push_str("\r\n");
            }
        }
        if !updates.is_empty()
            && let Some((x, y)) = frame.cursor
        {
            move_to(output, x, y);
        }
    }
}

fn color_parameter(color: Color, foreground: bool) -> Option<String> {
    if color == Color::Reset {
        return None;
    }
    if let Color::Rgb { r, g, b } = color {
        let channel = if foreground { 38 } else { 48 };
        return Some(format!("{channel};2;{r};{g};{b}"));
    }
    let sequence = if foreground {
        SetForegroundColor(color).to_string()
    } else {
        SetBackgroundColor(color).to_string()
    };
    sequence
        .strip_prefix("\x1b[")?
        .strip_suffix('m')
        .map(str::to_owned)
}

fn paint(output: &mut String, text: &str, style: Style, colors: bool) {
    let mut parameters = Vec::new();
    for (enabled, code) in [
        (style.bold, "1"),
        (style.underline, "4"),
        (style.reverse, "7"),
        (style.strike, "9"),
    ] {
        if enabled {
            parameters.push(code.to_owned());
        }
    }
    if colors {
        parameters.extend(
            [
                color_parameter(style.fg, true),
                color_parameter(style.bg, false),
            ]
            .into_iter()
            .flatten(),
        );
    }
    if parameters.is_empty() {
        output.push_str(text);
    } else {
        let _ = write!(output, "\x1b[{}m{text}\x1b[0m", parameters.join(";"));
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.out.write_all(TEARDOWN.as_bytes());
        let _ = self.out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Break paragraphs on words and split a single long word by its display cells.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    if columns == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && width(&line) + 1 + width(word) > columns {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for character in word.chars() {
                let cells = UnicodeWidthChar::width(character).unwrap_or(0);
                if width(&line) + cells > columns && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(character);
            }
        }
        lines.push(line);
    }
    lines
}
