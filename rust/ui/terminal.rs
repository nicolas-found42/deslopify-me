//! Terminal lifetime, Unicode cell measurements, and incremental row rendering.

pub(crate) use super::text::cell_prefix;
pub(super) use super::text::{width, wrap};
use crossterm::{
    style::{Color, SetBackgroundColor, SetForegroundColor},
    terminal,
};
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{self, Write as _},
    ops::Range,
    time::Instant,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) const CARET_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

pub(super) fn blend_color(from: Color, to: Color, toward: f32) -> Color {
    let (
        Color::Rgb { r, g, b },
        Color::Rgb {
            r: tr,
            g: tg,
            b: tb,
        },
    ) = (from, to)
    else {
        return from;
    };
    let toward = toward.clamp(0.0, 1.0);
    let channel = |start: u8, end: u8| {
        (f32::from(start) + (f32::from(end) - f32::from(start)) * toward).round() as u8
    };
    rgb(channel(r, tr), channel(g, tg), channel(b, tb))
}

/// Terminal scroll thumbs are positioned in eighths of a character cell.
pub(crate) enum ScrollRow {
    Track,
    Leading(char),
    Thumb,
    Trailing(char),
}

pub(crate) struct ScrollThumb {
    start: usize,
    end: usize,
}

impl ScrollThumb {
    pub(crate) fn new(viewport: usize, content: usize, offset: usize) -> Self {
        let size = (viewport as f64 / (content as f64 / viewport as f64)).max(1.0);
        let relative = offset as f64 / (content - viewport) as f64;
        Self::at((viewport as f64 - size) * relative, size)
    }

    pub(super) fn at(position: f64, size: f64) -> Self {
        let start = (position * 8.0) as usize;
        Self {
            start,
            end: start + (size * 8.0).ceil() as usize,
        }
    }

    pub(crate) fn row(&self, row: usize) -> ScrollRow {
        const PARTS: [char; 8] = [' ', '▇', '▆', '▅', '▄', '▃', '▂', '▁'];
        if row == self.start / 8 && !self.start.is_multiple_of(8) {
            ScrollRow::Leading(PARTS[self.start % 8])
        } else if (self.start / 8..self.end / 8).contains(&row) {
            ScrollRow::Thumb
        } else if row == self.end / 8 && !self.end.is_multiple_of(8) {
            ScrollRow::Trailing(PARTS[self.end % 8])
        } else {
            ScrollRow::Track
        }
    }

    pub(super) fn cells(
        self,
        rows: usize,
        background: Color,
    ) -> impl Iterator<Item = (char, Style)> {
        let track = background;
        let grip = MUTED;
        (0..rows).map(move |row| match self.row(row) {
            ScrollRow::Track => (' ', Style::new(LIGHT, track)),
            ScrollRow::Leading(glyph) => (glyph, Style::new(grip, track)),
            ScrollRow::Thumb => (' ', Style::new(grip, background).reverse()),
            ScrollRow::Trailing(glyph) => (glyph, Style::new(grip, track).reverse()),
        })
    }
}

pub(crate) const BACKGROUND: Color = rgb(18, 25, 29);
pub(crate) const SURFACE: Color = rgb(28, 39, 44);
pub(crate) const LIGHT: Color = rgb(239, 233, 220);
pub(crate) const FOCUS: Color = rgb(33, 76, 72);
pub(crate) const MINT: Color = rgb(146, 223, 190);
pub(crate) const MUTED: Color = rgb(166, 182, 182);
pub(crate) const RULE: Color = rgb(80, 102, 108);
pub(crate) const PAPER: Color = rgb(229, 223, 207);
pub(crate) const INK: Color = rgb(37, 44, 42);
pub(crate) const PAPER_MUTED: Color = rgb(85, 94, 84);
pub(crate) const PAPER_RULE: Color = rgb(164, 159, 144);
pub(crate) const AMBER: Color = rgb(244, 196, 124);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub reverse: bool,
}

impl Style {
    pub(super) const fn on_canvas(fg: Color) -> Self {
        Self::new(fg, BACKGROUND)
    }

    pub const fn new(fg: Color, bg: Color) -> Self {
        Self {
            fg,
            bg,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            reverse: false,
        }
    }

    pub const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    pub const fn italic(self) -> Self {
        Self {
            italic: true,
            ..self
        }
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

pub(super) fn table_header(focused: bool) -> Style {
    Style::new(if focused { MINT } else { MUTED }, SURFACE).bold()
}

pub(super) fn table_row(index: usize, selected: usize, focused: bool) -> Style {
    match (index == selected, focused) {
        (true, true) => Style::new(LIGHT, FOCUS).bold(),
        (true, false) => Style::new(MINT, SURFACE).underline(),
        _ => Style::new(LIGHT, SURFACE),
    }
}

pub const NORMAL: Style = Style::on_canvas(LIGHT);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Cell {
    text: String,
    style: Style,
    wide: bool,
}

impl Cell {
    fn blank(style: Style) -> Self {
        Self {
            text: " ".into(),
            style,
            wide: false,
        }
    }
}

#[derive(Clone)]
pub struct SetupGeometry {
    pub caret_underlay: Style,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamageRegion {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

impl DamageRegion {
    pub(super) fn new(columns: Range<usize>, rows: Range<usize>) -> Self {
        Self { rows, columns }
    }
}

pub(super) fn centered_box(
    width: usize,
    height: usize,
    max_width: usize,
    max_height: usize,
) -> (usize, usize, usize, usize) {
    let w = width.min(max_width);
    let h = height.min(max_height);
    ((width - w) / 2, (height - h) / 2, w, h)
}

#[derive(Clone, Default)]
pub struct Frame {
    rows: Vec<Vec<Cell>>,
    pub(super) setup_geometry: Option<SetupGeometry>,
    pub(super) caret_deadline: Option<Instant>,
    cursor: Option<(usize, usize)>,
    pub width: usize,
    pub height: usize,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            rows: vec![vec![Cell::blank(NORMAL); width]; height],
            width,
            height,
            ..Self::default()
        }
    }

    pub fn cursor_to(&mut self, x: usize, y: usize) {
        if x < self.width && y < self.height {
            self.cursor = Some((x, y));
        }
    }

    pub fn hide_cursor(&mut self) {
        self.cursor = None;
        self.caret_deadline = None;
    }

    pub fn cover_cursor_in(&mut self, area: &DamageRegion) {
        if self
            .cursor
            .is_some_and(|(x, y)| area.columns.contains(&x) && area.rows.contains(&y))
        {
            self.cover_setup();
        }
    }

    pub fn cover_setup(&mut self) {
        if let (Some(geometry), Some((x, y))) = (self.setup_geometry.take(), self.cursor) {
            let row = &mut self.rows[y];
            let end = x + 1 + row[x + 1..].iter().take_while(|cell| cell.wide).count();
            for cell in &mut row[x..end] {
                cell.style = geometry.caret_underlay;
            }
        }
        self.hide_cursor();
    }

    pub fn shade_for_modal(&mut self, amount: f32) {
        let amount = 0.58 * amount.clamp(0.0, 1.0);
        let shade = |color| blend_color(color, BACKGROUND, amount);
        for cell in self.rows.iter_mut().flatten() {
            cell.style.fg = shade(cell.style.fg);
            cell.style.bg = shade(cell.style.bg);
        }
    }

    pub fn fill(&mut self, x: usize, y: usize, width: usize, height: usize, style: Style) {
        for row in self.rows.iter_mut().skip(y).take(height) {
            let start = x.min(row.len());
            let end = x.saturating_add(width).min(row.len());
            if start < end {
                clear_split_glyphs(row, start, end);
                row[start..end].fill(Cell::blank(style));
            }
        }
    }

    pub fn text(&mut self, x: usize, y: usize, value: &str, width: usize, style: Style) {
        let Some(row) = self.rows.get_mut(y) else {
            return;
        };
        let end = x.saturating_add(width).min(row.len());
        let mut column = x;
        for glyph in value.graphemes(true) {
            let glyph = if glyph == "\t" { " " } else { glyph };
            if glyph.chars().any(char::is_control) {
                continue;
            }
            let cells = UnicodeWidthStr::width(glyph);
            if cells == 0 {
                continue;
            }
            if column.saturating_add(cells) > end {
                break;
            }
            clear_split_glyphs(row, column, column + cells);
            row[column] = Cell {
                text: glyph.to_owned(),
                style,
                wide: false,
            };
            for cell in &mut row[column + 1..column + cells] {
                *cell = Cell {
                    text: String::new(),
                    style,
                    wide: true,
                };
            }
            column += cells;
        }
    }

    pub fn centered(&mut self, x: usize, y: usize, value: &str, width: usize, style: Style) {
        let offset = width.saturating_sub(UnicodeWidthStr::width(value)) / 2;
        self.text(x + offset, y, value, width.saturating_sub(offset), style);
    }
}

// If an overlay covers only part of a wide grapheme, blank the exposed fragment.
fn clear_split_glyphs(row: &mut [Cell], start: usize, end: usize) {
    let mut left = start;
    while left > 0 && row[left].wide {
        left -= 1;
    }
    for cell in &mut row[left..start] {
        *cell = Cell::blank(cell.style);
    }
    let mut right = end;
    while row.get(right).is_some_and(|cell| cell.wide) {
        row[right] = Cell::blank(row[right].style);
        right += 1;
    }
}

const ENTER_SCREEN: &str = concat!(
    "\x1b[?1049h",                                  // alternate screen
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h", // mouse events
    "\x1b[?25l\x1b[?1004h",                         // hide the cursor, enable focus reports
    "\x1b[>25u",                                    // keyboard protocol
    "\x1b[?2004h\x1b[?7l",                          // bracketed paste, disable line wrapping
);
const EXIT_SCREEN: &str = concat!(
    "\x1b[?2026l",
    "\x1b[?2004l\x1b[?7h",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
    "\x1b[<u\x1b[?1049l\x1b[?25h\x1b[?1004l",
);
pub(crate) fn tty_attributes(fd: libc::c_int) -> io::Result<libc::termios> {
    let mut value = std::mem::MaybeUninit::<libc::termios>::uninit();
    // The kernel initializes the termios record on success.
    if unsafe { libc::tcgetattr(fd, value.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { value.assume_init() })
}

pub(crate) fn set_tty_output_flags(flags: libc::tcflag_t) -> io::Result<()> {
    let mut attributes = tty_attributes(libc::STDIN_FILENO)?;
    attributes.c_oflag = flags;
    // Only output flags changed in the initialized termios record.
    if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &attributes) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub struct Terminal {
    screen: Screen,
    previous: Option<Frame>,
    colors: Palette,
    sync: bool,
    blink: Option<Instant>,
    caret_visible: bool,
    reduced_motion: bool,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            screen: Screen::enter(|| Ok(()))?,
            previous: None,
            colors: Palette::from_environment(),
            sync: !std::env::var("TERM")
                .is_ok_and(|term| matches!(term.as_str(), "dumb" | "unknown")),
            blink: None,
            caret_visible: true,
            reduced_motion: super::reduced_motion(),
        })
    }

    pub fn time_until_refresh(&self) -> Option<std::time::Duration> {
        [
            self.blink,
            self.previous.as_ref().and_then(|f| f.caret_deadline),
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|t| t.saturating_duration_since(Instant::now()))
    }

    pub(super) fn supports_color_motion(&self) -> bool {
        self.colors.has_full_color()
    }

    pub fn draw(&mut self, mut frame: Frame) -> io::Result<()> {
        if let (Some(geometry), Some((x, y))) = (&frame.setup_geometry, frame.cursor)
            && !self.reduced_motion
        {
            let now = Instant::now();
            if self.blink.is_none()
                || self
                    .previous
                    .as_ref()
                    .is_none_or(|f| f.cursor != frame.cursor)
            {
                self.caret_visible = true;
                self.blink = Some(now + CARET_INTERVAL);
            } else if self.blink.is_some_and(|deadline| deadline <= now) {
                self.caret_visible = !self.caret_visible;
                self.blink = Some(now + CARET_INTERVAL);
            }
            if !self.caret_visible {
                let row = &mut frame.rows[y];
                let end = x + 1 + row[x + 1..].iter().take_while(|cell| cell.wide).count();
                for cell in &mut row[x..end] {
                    cell.style = geometry.caret_underlay;
                }
            }
        } else {
            self.blink = None;
        }
        let bytes = PaintBatch::between(self.previous.as_ref(), &frame, self.colors, self.sync);
        if !bytes.is_empty() {
            let mut out = self.screen.output.lock();
            out.write_all(bytes.as_bytes())?;
            out.flush()?;
        }
        self.previous = Some(frame);
        Ok(())
    }
}

/// Diff final screen cells, so every layer shares the same update and resize path.
struct PaintBatch {
    output: String,
    colors: Palette,
    resolved: HashMap<(Color, Color), (Color, Color)>,
}

impl PaintBatch {
    fn between(previous: Option<&Frame>, frame: &Frame, colors: Palette, sync: bool) -> String {
        let previous = previous.filter(|p| (p.width, p.height) == (frame.width, frame.height));
        let mut batch = Self {
            output: String::new(),
            colors,
            resolved: HashMap::new(),
        };
        for (y, row) in frame.rows.iter().enumerate() {
            let before = previous.map(|p| p.rows[y].as_slice());
            let mut x = 0;
            while x < row.len() {
                if before.is_some_and(|old| batch.same_cell(&old[x], &row[x])) {
                    x += 1;
                    continue;
                }
                let mut start = x;
                while start > 0 && row[start].wide {
                    start -= 1;
                }
                x += 1;
                while x < row.len()
                    && (row[x].wide || before.is_none_or(|old| !batch.same_cell(&old[x], &row[x])))
                {
                    x += 1;
                }
                let _ = write!(batch.output, "\x1b[{};{}H", y + 1, start + 1);
                batch.cells(&row[start..x]);
            }
        }
        if let Some((x, y)) = frame.cursor
            && (!batch.output.is_empty() || previous.is_none_or(|p| p.cursor != frame.cursor))
        {
            let _ = write!(batch.output, "\x1b[{};{}H", y + 1, x + 1);
        }
        if sync && !batch.output.is_empty() {
            format!("\x1b[?2026h{}\x1b[?2026l", batch.output)
        } else {
            batch.output
        }
    }

    fn resolved_colors(&mut self, style: Style) -> (Color, Color) {
        if self.colors.has_full_color() {
            return (style.fg, style.bg);
        }
        *self
            .resolved
            .entry((style.fg, style.bg))
            .or_insert_with(|| self.colors.resolve(style.fg, style.bg))
    }

    fn same_cell(&mut self, before: &Cell, after: &Cell) -> bool {
        if before == after {
            return true;
        }
        if self.colors.has_full_color() {
            return false;
        }
        let previous_attributes = Style {
            fg: after.style.fg,
            bg: after.style.bg,
            ..before.style
        };
        before.text == after.text
            && before.wide == after.wide
            && previous_attributes == after.style
            && self.resolved_colors(before.style) == self.resolved_colors(after.style)
    }

    fn cells(&mut self, cells: &[Cell]) {
        for group in cells.chunk_by(|a, b| a.style == b.style) {
            let mut text = String::new();
            for cell in group.iter().filter(|c| !c.wide) {
                text.push_str(&cell.text);
            }
            if !text.is_empty() {
                self.styled_text(&text, group[0].style);
            }
        }
    }

    fn styled_text(&mut self, text: &str, style: Style) {
        let mut parameters = Vec::new();
        for (enabled, code) in [
            (style.bold, "1"),
            (style.italic, "3"),
            (style.underline, "4"),
            (style.reverse, "7"),
            (style.strike, "9"),
        ] {
            if enabled {
                parameters.push(code.to_owned());
            }
        }
        let (foreground, background) = self.resolved_colors(style);
        parameters.extend(
            [
                color_parameter(foreground, true, self.colors.depth),
                color_parameter(background, false, self.colors.depth),
            ]
            .into_iter()
            .flatten(),
        );
        if parameters.is_empty() {
            self.output.push_str(text);
        } else {
            let _ = write!(self.output, "\x1b[{}m{text}\x1b[0m", parameters.join(";"));
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ColorDepth {
    True,
    Indexed,
    Standard,
    Windows,
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    depth: ColorDepth,
    monochrome: bool,
}

impl Palette {
    pub(crate) fn from_environment() -> Self {
        let term = std::env::var("TERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let colorterm = std::env::var("COLORTERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let color_system = std::env::var("TEXTUAL_COLOR_SYSTEM");
        let depth = match color_system.as_deref() {
            Ok("truecolor") => ColorDepth::True,
            Ok("256") => ColorDepth::Indexed,
            Ok("standard") => ColorDepth::Standard,
            Ok("windows") => ColorDepth::Windows,
            _ if matches!(colorterm.trim(), "truecolor" | "24bit")
                || matches!(term.as_str(), "dumb" | "unknown") =>
            {
                ColorDepth::True
            }
            _ if matches!(
                term.trim().rsplit_once('-'),
                Some((_, "256color" | "kitty"))
            ) =>
            {
                ColorDepth::Indexed
            }
            _ => ColorDepth::Standard,
        };
        Self {
            depth,
            monochrome: color_system.as_deref() == Ok("monochrome"),
        }
    }

    pub(crate) fn parameters(self, foreground: Color, background: Color) -> [Option<String>; 2] {
        let (foreground, background) = self.resolve(foreground, background);
        [
            color_parameter(foreground, true, self.depth),
            color_parameter(background, false, self.depth),
        ]
    }

    fn has_full_color(self) -> bool {
        matches!(self.depth, ColorDepth::True) && !self.monochrome
    }

    fn resolve(self, foreground: Color, background: Color) -> (Color, Color) {
        if self.has_full_color() {
            return (foreground, background);
        }
        let mut ink = self.quantize(foreground);
        let surface = match (self.depth, self.monochrome, background) {
            (ColorDepth::Standard | ColorDepth::Windows, false, FOCUS) => Color::AnsiValue(6),
            (ColorDepth::Standard | ColorDepth::Windows, true, FOCUS) => Color::AnsiValue(7),
            (ColorDepth::Windows, _, PAPER) => Color::AnsiValue(15),
            _ => self.quantize(background),
        };
        // Preserve existing text contrast when reducing the palette. Intentionally
        // quiet rules keep their weight, and callers retain underline/strike/markers.
        if let (
            Some(original_ink),
            Some(original_surface),
            Some(physical_ink),
            Some(physical_surface),
        ) = (
            rgb_channels(foreground),
            rgb_channels(background),
            self.channels(ink),
            self.channels(surface),
        ) && contrast(original_ink, original_surface) >= 4.5
            && contrast(physical_ink, physical_surface) < 4.5
        {
            let neutral_ink = background == FOCUS || near_gray(original_ink);
            ink = self
                .contrast_colors()
                .filter_map(|color| self.channels(color).map(|sample| (color, sample)))
                .filter(|(_, sample)| contrast(*sample, physical_surface) >= 4.5)
                .min_by_key(|(_, sample)| {
                    (
                        neutral_ink && !near_gray(*sample),
                        color_distance(original_ink, *sample),
                    )
                })
                .map_or(ink, |(color, _)| color);
        }
        (ink, surface)
    }

    fn quantize(self, color: Color) -> Color {
        let Some(mut channels) = rgb_channels(color) else {
            return color;
        };
        if self.monochrome {
            let [r, g, b] = channels.map(f64::from);
            let gray = (r * 0.2126 + g * 0.7152 + b * 0.0722).round_ties_even() as u8;
            channels = [gray; 3];
        }
        let [r, g, b] = channels;
        match self.depth {
            ColorDepth::True => rgb(r, g, b),
            ColorDepth::Indexed => Color::AnsiValue(palette_index(r, g, b)),
            ColorDepth::Standard | ColorDepth::Windows => {
                Color::AnsiValue(standard_index(channels, self.standard_colors()))
            }
        }
    }

    fn channels(self, color: Color) -> Option<[u8; 3]> {
        match color {
            Color::AnsiValue(index @ 0..=15) => Some(self.standard_colors()[usize::from(index)]),
            Color::AnsiValue(index @ 232..=255) => Some([8 + 10 * (index - 232); 3]),
            Color::AnsiValue(index) => {
                let cube = usize::from(index - 16);
                Some([
                    CUBE_LEVELS[cube / 36],
                    CUBE_LEVELS[cube / 6 % 6],
                    CUBE_LEVELS[cube % 6],
                ])
            }
            color => rgb_channels(color),
        }
    }

    fn standard_colors(self) -> &'static [[u8; 3]; 16] {
        match self.depth {
            ColorDepth::Windows => &WINDOWS_PALETTE,
            _ => &STANDARD_PALETTE,
        }
    }

    fn contrast_colors(self) -> impl Iterator<Item = Color> {
        let range = match (self.depth, self.monochrome) {
            (ColorDepth::True, _) => 0..=255,
            (ColorDepth::Indexed, true) => 232..=255,
            (ColorDepth::Indexed, false) => 16..=255,
            (ColorDepth::Standard | ColorDepth::Windows, _) => 0..=15,
        };
        range.filter_map(move |index| match (self.depth, self.monochrome) {
            (ColorDepth::True, _) => Some(rgb(index, index, index)),
            (ColorDepth::Standard | ColorDepth::Windows, true)
                if !matches!(index, 0 | 7 | 8 | 15) =>
            {
                None
            }
            _ => Some(Color::AnsiValue(index)),
        })
    }
}

const STANDARD_PALETTE: [[u8; 3]; 16] = [
    [0, 0, 0],
    [170, 0, 0],
    [0, 170, 0],
    [170, 85, 0],
    [0, 0, 170],
    [170, 0, 170],
    [0, 170, 170],
    [170, 170, 170],
    [85, 85, 85],
    [255, 85, 85],
    [85, 255, 85],
    [255, 255, 85],
    [85, 85, 255],
    [255, 85, 255],
    [85, 255, 255],
    [255, 255, 255],
];
const WINDOWS_PALETTE: [[u8; 3]; 16] = [
    [12, 12, 12],
    [197, 15, 31],
    [19, 161, 14],
    [193, 156, 0],
    [0, 55, 218],
    [136, 23, 152],
    [58, 150, 221],
    [204, 204, 204],
    [118, 118, 118],
    [231, 72, 86],
    [22, 198, 12],
    [249, 241, 165],
    [59, 120, 255],
    [180, 0, 158],
    [97, 214, 214],
    [242, 242, 242],
];

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn palette_index(red: u8, green: u8, blue: u8) -> u8 {
    fn distance(color: [u8; 3], sample: [u8; 3]) -> u32 {
        color
            .into_iter()
            .zip(sample)
            .zip([3, 6, 2])
            .map(|((a, b), weight)| weight * u32::from(a.abs_diff(b)).pow(2))
            .sum()
    }
    let color = [red, green, blue];
    let [ri, gi, bi] = color.map(|v| {
        CUBE_LEVELS
            .iter()
            .enumerate()
            .min_by_key(|(_, step)| step.abs_diff(v))
            .unwrap()
            .0
    });
    let cube = [CUBE_LEVELS[ri], CUBE_LEVELS[gi], CUBE_LEVELS[bi]];
    let mean = (3 * u16::from(red) + 6 * u16::from(green) + 2 * u16::from(blue)) / 11;
    let gray_index = (mean.saturating_sub(8) + 5).div_euclid(10).min(23) as u8;
    let gray = 8 + 10 * gray_index;
    if distance(color, [gray; 3]) < distance(color, cube) {
        232 + gray_index
    } else {
        (16 + 36 * ri + 6 * gi + bi) as u8
    }
}

fn standard_index(color: [u8; 3], palette: &[[u8; 3]; 16]) -> u8 {
    palette
        .iter()
        .enumerate()
        .min_by_key(|(_, sample)| color_distance(color, **sample))
        .map_or(0, |(index, _)| index as u8)
}

fn color_distance(color: [u8; 3], sample: [u8; 3]) -> i32 {
    let [red, green, blue] = color.map(i32::from);
    let [r, g, b] = sample.map(i32::from);
    let mean = (red + r) / 2;
    let delta_red = red - r;
    let delta_green = green - g;
    let delta_blue = blue - b;
    (((512 + mean) * delta_red * delta_red) >> 8)
        + 4 * delta_green * delta_green
        + (((767 - mean) * delta_blue * delta_blue) >> 8)
}

fn rgb_channels(color: Color) -> Option<[u8; 3]> {
    match color {
        Color::Rgb { r, g, b } => Some([r, g, b]),
        _ => None,
    }
}

fn near_gray([r, g, b]: [u8; 3]) -> bool {
    r.max(g).max(b) - r.min(g).min(b) <= 24
}

fn luminance([r, g, b]: [u8; 3]) -> f64 {
    let linear = |value: u8| {
        let normalized = f64::from(value) / 255.0;
        if normalized <= 0.04045 {
            normalized / 12.92
        } else {
            ((normalized + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast(first: [u8; 3], second: [u8; 3]) -> f64 {
    let (a, b) = (luminance(first), luminance(second));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn color_parameter(color: Color, foreground: bool, depth: ColorDepth) -> Option<String> {
    if color == Color::Reset {
        return None;
    }
    let channel = if foreground { 38 } else { 48 };
    match color {
        Color::Rgb { r, g, b } => return Some(format!("{channel};2;{r};{g};{b}")),
        Color::AnsiValue(index @ 0..=15)
            if matches!(depth, ColorDepth::Standard | ColorDepth::Windows) =>
        {
            let prefix = if foreground { 30 } else { 40 };
            return Some((prefix + index + if index < 8 { 0 } else { 52 }).to_string());
        }
        Color::AnsiValue(index) => return Some(format!("{channel};5;{index}")),
        _ => {}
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

/// Owns the alternate screen and restores the terminal on every exit path.
pub(crate) struct Screen {
    pub(crate) output: io::Stderr,
}

impl Screen {
    pub(crate) fn enter(prepare: impl FnOnce() -> io::Result<()>) -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut screen = Self {
            output: io::stderr(),
        };
        prepare()?;
        screen.output.write_all(ENTER_SCREEN.as_bytes())?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.output.write_all(EXIT_SCREEN.as_bytes());
        let _ = self.output.flush();
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn truecolor() -> Palette {
        Palette {
            depth: ColorDepth::True,
            monochrome: false,
        }
    }

    #[test]
    fn identical_frame_is_silent_and_one_cell_is_one_synchronized_update() {
        let first = Frame::new(108, 31);
        assert!(PaintBatch::between(Some(&first), &first, truecolor(), true).is_empty());
        let mut next = first.clone();
        next.text(55, 11, "a", 1, NORMAL);
        let delta = PaintBatch::between(Some(&first), &next, truecolor(), true);
        assert!(delta.starts_with("\x1b[?2026h\x1b[12;56H"));
        assert!(delta.ends_with("\x1b[?2026l"));
        assert_eq!(delta.matches('H').count(), 1);
        assert!(!delta.contains("  "));
        assert!(
            PaintBatch::between(Some(&first), &next, truecolor(), false).starts_with("\x1b[12;56H")
        );
    }

    #[test]
    fn overlay_clipping_and_damage_preserve_wide_cells() {
        let mut old = Frame::new(12, 2);
        old.text(0, 0, "A界BC", 12, NORMAL);
        old.text(0, 1, "e\u{301}👩‍💻!", 12, NORMAL);
        assert_eq!(old.rows[1][0].text, "e\u{301}");
        assert_eq!(old.rows[1][1].text, "👩‍💻");
        assert!(old.rows[1][2].wide);
        assert_eq!(old.rows[1][3].text, "!");
        let mut overlay = old.clone();
        overlay.text(2, 0, "X", 1, NORMAL);
        assert_eq!(overlay.rows[0][1].text, " ");
        let colors = truecolor();
        let mut terminal = vt100::Parser::new(2, 12, 0);
        terminal.process(PaintBatch::between(None, &old, colors, false).as_bytes());
        terminal.process(PaintBatch::between(Some(&old), &overlay, colors, false).as_bytes());
        assert_eq!(terminal.screen().cell(0, 1).unwrap().contents(), " ");
        assert_eq!(terminal.screen().cell(0, 2).unwrap().contents(), "X");
        terminal.process(PaintBatch::between(Some(&overlay), &old, colors, false).as_bytes());
        assert_eq!(terminal.screen().cell(0, 1).unwrap().contents(), "界");
        assert!(terminal.screen().cell(0, 2).unwrap().is_wide_continuation());
    }

    #[test]
    fn focus_labels_and_secondary_text_retain_contrast() {
        fn rendered_color(color: vt100::Color) -> Color {
            match color {
                vt100::Color::Idx(index) => Color::AnsiValue(index),
                vt100::Color::Rgb(r, g, b) => rgb(r, g, b),
                vt100::Color::Default => panic!("the theme should specify its ink and surface"),
            }
        }
        for depth in [
            ColorDepth::True,
            ColorDepth::Indexed,
            ColorDepth::Standard,
            ColorDepth::Windows,
        ] {
            for monochrome in [false, true] {
                let colors = Palette { depth, monochrome };
                let styles = [
                    table_row(2, 2, true),
                    table_header(false),
                    Style::new(MUTED, SURFACE),
                    Style::new(MUTED, FOCUS),
                    Style::new(MINT, BACKGROUND),
                    Style::new(MINT, FOCUS).bold(),
                    Style::new(AMBER, SURFACE),
                    Style::new(INK, PAPER),
                    Style::new(PAPER_MUTED, PAPER),
                    // The latest-edit highlight and the removed text on the result sheet.
                    Style::new(rgb(121, 72, 12), rgb(245, 205, 133)).underline(),
                    Style::new(rgb(138, 36, 43), PAPER).strike(),
                ];
                let mut frame = Frame::new(styles.len(), 1);
                for (column, style) in styles.into_iter().enumerate() {
                    frame.text(column, 0, "X", 1, style);
                }
                let mut terminal = vt100::Parser::new(1, styles.len() as u16, 0);
                terminal.process(PaintBatch::between(None, &frame, colors, false).as_bytes());
                for (column, style) in styles.into_iter().enumerate() {
                    let cell = terminal.screen().cell(0, column as u16).unwrap();
                    let foreground = colors.channels(rendered_color(cell.fgcolor())).unwrap();
                    let background = colors.channels(rendered_color(cell.bgcolor())).unwrap();
                    let actual = contrast(foreground, background);
                    assert!(
                        actual >= 4.5,
                        "{depth:?} grayscale={monochrome}: {style:?} maps to {foreground:?} on {background:?} ({actual:.2}:1)"
                    );
                    if style.fg == PAPER_MUTED
                        || (matches!(depth, ColorDepth::Standard | ColorDepth::Windows)
                            && style.bg == FOCUS)
                    {
                        assert!(near_gray(foreground), "paper and focus ink stay neutral");
                    }
                }
                if matches!(depth, ColorDepth::Standard | ColorDepth::Windows) {
                    let (_, focus) = colors.resolve(MINT, FOCUS);
                    let (_, surface) = colors.resolve(MINT, SURFACE);
                    assert!(
                        contrast(
                            colors.channels(focus).unwrap(),
                            colors.channels(surface).unwrap()
                        ) >= 3.0,
                        "{depth:?} grayscale={monochrome}: focus fill must distinguish the selected row"
                    );
                }
            }
        }
    }

    #[test]
    fn equivalent_palette_colors_are_silent_until_visible_cells_change() {
        let mut original = Frame::new(5, 1);
        original.text(0, 0, "界x", 3, NORMAL);
        let mut shaded = original.clone();
        let close = Style::on_canvas(rgb(238, 233, 220));
        shaded.text(0, 0, "界x", 3, close);
        assert_ne!(original.rows[0], shaded.rows[0]);
        for depth in [
            ColorDepth::Indexed,
            ColorDepth::Standard,
            ColorDepth::Windows,
        ] {
            let colors = Palette {
                depth,
                monochrome: false,
            };
            assert!(PaintBatch::between(Some(&original), &shaded, colors, true).is_empty());

            let mut underline = shaded.clone();
            underline.text(0, 0, "界", 2, close.underline());
            let delta = PaintBatch::between(Some(&original), &underline, colors, false);
            assert!(delta.starts_with("\x1b[1;1H"));
            assert!(delta.contains("界"));
            assert!(!delta.contains('x'));

            let mut new_ink = shaded.clone();
            new_ink.text(0, 0, "界", 2, Style::on_canvas(AMBER));
            assert!(!PaintBatch::between(Some(&shaded), &new_ink, colors, true).is_empty());
        }
        assert!(!PaintBatch::between(Some(&original), &shaded, truecolor(), true).is_empty());
    }
}
