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

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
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
        let track = rgb(0, 0, 0);
        let grip = rgb(0, 48, 84);
        (0..rows).map(move |row| match self.row(row) {
            ScrollRow::Track => (' ', Style::new(LIGHT, track)),
            ScrollRow::Leading(glyph) => (glyph, Style::new(grip, track)),
            ScrollRow::Thumb => (' ', Style::new(grip, background).reverse()),
            ScrollRow::Trailing(glyph) => (glyph, Style::new(grip, track).reverse()),
        })
    }
}

pub const BACKGROUND: Color = rgb(18, 18, 18);
pub const SURFACE: Color = rgb(30, 30, 30);
pub const LIGHT: Color = rgb(224, 224, 224);
pub const FOCUS: Color = rgb(19, 68, 107);
pub const RED: Color = rgb(238, 100, 115);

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
    pub validation_update: bool,
    pub draft: String,
    pub count: usize,
    pub readiness: Range<usize>,
    pub price_refresh: Vec<DamageRegion>,
}

impl SetupGeometry {
    fn sheet_columns(&self, width: usize) -> Range<usize> {
        self.sheet.start.saturating_sub(1)..(self.sheet.end + 1).min(width)
    }

    fn paint_columns(&self, width: usize) -> Range<usize> {
        if self.outer_scrollbar {
            0..width
        } else {
            self.sheet_columns(width)
        }
    }
}

pub struct SetupMount {
    #[cfg(target_os = "linux")]
    pub fallback: Frame,
    pub initial: Frame,
    pub without_header: Option<Frame>,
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
pub struct ReadingGeometry {
    pub frame: GuideGeometry,
    pub footer_ink: Style,
}

#[derive(Clone)]
pub struct MenuGeometry {
    pub list: DamageRegion,
    pub footer: Option<DamageRegion>,
    pub footer_ink: Style,
}

#[derive(Clone)]
pub struct PromptMount {
    pub first: DamageRegion,
    pub input: DamageRegion,
    pub buttons: Vec<Range<usize>>,
    pub button_rows: Range<usize>,
    pub unfocused: Box<Frame>,
    pub dashboard: bool,
}

#[derive(Clone)]
pub struct Frame {
    rows: Vec<Vec<Cell>>,
    empty_segments: Vec<Vec<(usize, Style)>>,
    widget_boundaries: Vec<Vec<usize>>,
    setup_geometry: Option<SetupGeometry>,
    guide_geometry: Option<GuideGeometry>,
    reading_geometry: Option<ReadingGeometry>,
    menu_geometry: Option<MenuGeometry>,
    dashboard: bool,
    picker_geometry: Option<super::picker::Paint>,
    picker_setup_press: Option<Box<Frame>>,
    picker_price: bool,
    accepted_picker_price: bool,
    notices: Vec<DamageRegion>,
    before_notices: Option<Box<Frame>>,
    reused_result: bool,
    resize_underlay: Option<Box<Frame>>,
    prompt_input: Option<DamageRegion>,
    prompt_blink_at: Option<Instant>,
    prompt_bounds: Option<DamageRegion>,
    prompt_refresh: Option<DamageRegion>,
    prompt_caret_underlay: Option<(usize, usize, Vec<Cell>)>,
    prompt_mount: Option<PromptMount>,
    background_cursor: Option<(usize, usize)>,
    background_setup: Option<SetupGeometry>,
    cursor: Option<(usize, usize)>,
    pub width: usize,
    pub height: usize,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            rows: vec![vec![Cell::blank(NORMAL); width]; height],
            empty_segments: vec![Vec::new(); height],
            widget_boundaries: vec![Vec::new(); height],
            setup_geometry: None,
            guide_geometry: None,
            reading_geometry: None,
            menu_geometry: None,
            dashboard: false,
            picker_geometry: None,
            picker_setup_press: None,
            picker_price: false,
            accepted_picker_price: false,
            notices: Vec::new(),
            before_notices: None,
            reused_result: false,
            resize_underlay: None,
            prompt_input: None,
            prompt_blink_at: None,
            prompt_bounds: None,
            prompt_refresh: None,
            prompt_caret_underlay: None,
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
            self.empty_segments[y].retain(|(column, _)| {
                let boundary = boundaries.partition_point(|x| x <= column);
                let left = boundary.checked_sub(1).map_or(0, |i| boundaries[i]);
                let right = boundaries.get(boundary).copied().unwrap_or(self.width);
                right <= region.columns.start || left >= region.columns.end
            });
            boundaries.retain(|column| !region.columns.contains(column));
            self.widget_boundary(region.columns.start, y);
            self.widget_boundary(region.columns.end, y);
        }
    }

    pub fn guide_geometry(&mut self, geometry: GuideGeometry) {
        self.guide_geometry = Some(geometry);
        self.cursor = self.background_cursor;
    }

    pub fn reading_geometry(&mut self, geometry: ReadingGeometry) {
        self.reading_geometry = Some(geometry);
    }

    pub(super) fn press_fallback_button(&mut self, row: usize, columns: Range<usize>) {
        if let Some(cells) = self.rows.get_mut(row) {
            for cell in cells.iter_mut().skip(columns.start).take(columns.len()) {
                cell.style.fg = rgb(162, 162, 162);
                cell.style.bg = rgb(32, 32, 32);
            }
        }
    }

    pub(super) fn picker_setup_press(&mut self, frame: Frame) {
        self.picker_setup_press = Some(Box::new(frame));
    }

    pub(super) fn mark_picker_price(&mut self) {
        self.picker_price = true;
    }

    pub(super) fn mark_accepted_picker_price(&mut self) {
        self.accepted_picker_price = true;
    }

    pub(super) fn picker_geometry(&mut self, geometry: super::picker::Paint) {
        self.picker_geometry = Some(geometry);
    }

    pub fn menu_geometry(&mut self, geometry: MenuGeometry) {
        self.menu_geometry = Some(geometry);
    }

    pub fn dashboard(&mut self, setup: Option<&Frame>) {
        self.dashboard = true;
        if let Some(setup) = setup {
            self.cursor = setup.cursor;
        }
    }

    pub fn notice_geometry(&mut self, region: DamageRegion) {
        if let Some(mount) = &mut self.prompt_mount {
            for y in region.rows.clone() {
                let columns = region.columns.clone();
                mount.unfocused.rows[y][columns.clone()].clone_from_slice(&self.rows[y][columns]);
            }
            mount.unfocused.dim_region(&region);
        }
        self.notices.push(region);
    }

    pub fn before_notices(&mut self, frame: Self) {
        self.before_notices = Some(Box::new(frame));
    }

    pub fn mark_reused_result(&mut self) {
        self.before_notices(self.clone());
        self.reused_result = true;
    }

    pub fn resize_underlay(&mut self, mut frame: Self) {
        if let Some(bounds) = &self.prompt_bounds {
            frame.dim_for_modal();
            frame.copy_region_from(self, bounds);
        }
        self.resize_underlay = Some(Box::new(frame));
    }

    pub fn prompt_input(&mut self, area: DamageRegion) {
        self.prompt_input = Some(area);
    }

    pub fn prompt_blink_at(&mut self, next: Instant) {
        self.prompt_blink_at = Some(next);
    }

    pub fn prompt_bounds(&mut self, area: DamageRegion) {
        self.prompt_bounds = Some(area);
    }

    fn copy_region_from(&mut self, source: &Frame, area: &DamageRegion) {
        for y in area.rows.clone() {
            let columns = area.columns.clone();
            self.rows[y][columns.clone()].clone_from_slice(&source.rows[y][columns.clone()]);
            self.empty_segments[y].retain(|(column, _)| !columns.contains(column));
            self.empty_segments[y].extend(
                source.empty_segments[y]
                    .iter()
                    .copied()
                    .filter(|(column, _)| columns.contains(column)),
            );
        }
    }

    fn crop_previous(&mut self, width: usize, height: usize) {
        self.rows.truncate(height);
        self.widget_boundaries.truncate(height);
        self.empty_segments.truncate(height);
        for row in &mut self.rows {
            row.truncate(width);
        }
        for row in &mut self.widget_boundaries {
            row.retain(|&column| column < width);
        }
        for row in &mut self.empty_segments {
            row.retain(|&(column, _)| column < width);
        }
        self.width = width;
        self.height = height;
    }

    pub fn prompt_refresh(&mut self, area: DamageRegion) {
        self.prompt_refresh = Some(area);
    }

    pub fn save_prompt_caret_underlay(&mut self, x: usize, y: usize, width: usize) {
        if let Some(row) = self.rows.get(y).filter(|row| x < row.len()) {
            let end = (x + width + 1).min(row.len());
            self.prompt_caret_underlay = Some((x, y, row[x..end].to_vec()));
        }
    }

    fn erase_prompt_caret(&mut self) {
        if let Some((x, y, cells)) = self.prompt_caret_underlay.take() {
            self.rows[y][x..x + cells.len()].clone_from_slice(&cells);
        }
    }

    pub fn prompt_mount(&mut self, mount: PromptMount) {
        self.prompt_mount = Some(mount);
    }

    pub fn dim_for_modal(&mut self) {
        self.dim_region(&DamageRegion {
            rows: 0..self.height,
            columns: 0..self.width,
        });
    }

    fn dim_region(&mut self, area: &DamageRegion) {
        for y in area.rows.clone() {
            for cell in &mut self.rows[y][area.columns.clone()] {
                dim_style(&mut cell.style);
            }
            for (column, style) in &mut self.empty_segments[y] {
                if area.columns.contains(column) {
                    dim_style(style);
                }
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

fn dim_style(style: &mut Style) {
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
    style.fg = blend(style.fg, LIGHT);
    style.bg = blend(style.bg, BACKGROUND);
}

pub(crate) const ENTER_SCREEN: &str = concat!(
    "\x1b[?1049h",                                  // alternate screen
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h", // mouse events
    "\x1b[?25l\x1b[?1004h",                         // hide the cursor, enable focus reports
    "\x1b[>25u\x1b[?2026$p\x1b[?2048$p",            // keyboard protocol and capability queries
    "\x1b[?2004h\x1b[?7l",                          // bracketed paste, disable line wrapping
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h",
    "\x1b]22;default\x07", // pointer shape
);
const EXIT_SCREEN: &str = concat!(
    "\x1b[?2004l\x1b[?7h",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
    "\x1b[<u\x1b[?1049l\x1b[?25h\x1b[?1004l",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
);
#[cfg(unix)]
pub(crate) fn tty_attributes(fd: libc::c_int) -> io::Result<libc::termios> {
    let mut value = std::mem::MaybeUninit::<libc::termios>::uninit();
    // The kernel initializes the termios record on success.
    if unsafe { libc::tcgetattr(fd, value.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { value.assume_init() })
}

#[cfg(unix)]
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
    out: io::Stderr,
    previous: Vec<Vec<Cell>>,
    previous_cursor: Option<(usize, usize)>,
    previous_setup: Option<SetupGeometry>,
    previous_guide: bool,
    previous_reading: bool,
    previous_menu: Option<DamageRegion>,
    previous_picker: Option<super::picker::Paint>,
    previous_picker_frame: Option<Frame>,
    last_picker_cursor: Option<(usize, usize)>,
    last_input_cursor: Option<(usize, usize)>,
    next_dashboard_redraw: Option<Instant>,
    previous_prompt_input: Option<DamageRegion>,
    prompt_blink_at: Option<Instant>,
    previous_prompt_frame: Option<Frame>,
    prompt_cursor: Option<(usize, usize)>,
    started: bool,
    next_blink: Option<Instant>,
    setup_suspended: bool,
    resumed_setup_cursor: Option<(usize, usize)>,
    restart_setup_blink: bool,
    caret_drawn: bool,
    color: Palette,
    dumb: bool,
    output_crlf: bool,
    #[cfg(unix)]
    raw_output_flags: Option<libc::tcflag_t>,
    #[cfg(unix)]
    original_output_flags: libc::tcflag_t,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        #[cfg(unix)]
        let original_flags = tty_attributes(libc::STDIN_FILENO)?.c_oflag;
        #[cfg(unix)]
        let output_crlf = tty_attributes(libc::STDERR_FILENO).is_ok_and(|attributes| {
            let conversion = libc::OPOST | libc::ONLCR;
            attributes.c_oflag & conversion == conversion
        });
        #[cfg(not(unix))]
        let output_crlf = true;
        terminal::enable_raw_mode()?;
        let mut terminal = Self {
            out: io::stderr(),
            previous: Vec::new(),
            previous_cursor: None,
            previous_setup: None,
            previous_guide: false,
            previous_reading: false,
            previous_menu: None,
            previous_picker: None,
            previous_picker_frame: None,
            last_picker_cursor: None,
            last_input_cursor: None,
            next_dashboard_redraw: None,
            previous_prompt_input: None,
            prompt_blink_at: None,
            previous_prompt_frame: None,
            prompt_cursor: None,
            started: false,
            next_blink: None,
            setup_suspended: false,
            resumed_setup_cursor: None,
            restart_setup_blink: false,
            caret_drawn: true,
            color: Palette::from_environment(),
            dumb: std::env::var("TERM").is_ok_and(|term| {
                term.eq_ignore_ascii_case("dumb") || term.eq_ignore_ascii_case("unknown")
            }),
            output_crlf,
            #[cfg(unix)]
            raw_output_flags: None,
            #[cfg(unix)]
            original_output_flags: original_flags,
        };
        #[cfg(unix)]
        {
            let raw_flags = tty_attributes(libc::STDIN_FILENO)?.c_oflag;
            set_tty_output_flags(original_flags)?;
            terminal.raw_output_flags = Some(raw_flags);
        }
        terminal.out.write_all(ENTER_SCREEN.as_bytes())?;
        terminal.out.write_all(b"\x1b]22;default\x07")?;
        terminal.out.flush()?;
        Ok(terminal)
    }

    pub fn time_until_refresh(&self) -> Option<std::time::Duration> {
        [
            self.next_blink.filter(|_| !self.setup_suspended),
            self.previous_picker
                .as_ref()
                .and_then(|picker| picker.blink_at),
            self.next_dashboard_redraw,
            self.prompt_blink_at,
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|tick| tick.saturating_duration_since(Instant::now()))
    }

    pub fn reveal_setup_caret_before_modal(&mut self) -> bool {
        if self.previous_setup.is_none() || self.previous_cursor.is_none() {
            return false;
        }
        if self.caret_drawn {
            self.next_blink = Some(Instant::now() + std::time::Duration::from_millis(500));
            return false;
        }
        self.restart_setup_blink = true;
        true
    }

    pub fn needs_initial_layout(&self, fallback_dimensions: bool, size: (u16, u16)) -> bool {
        (self.dumb || fallback_dimensions) && size != (80, 25) && !self.started
    }

    pub fn draw(
        &mut self,
        mut frame: Frame,
        initial_layout: Option<&SetupMount>,
    ) -> io::Result<()> {
        let resize_cursor = self.resumed_setup_cursor.or(self.previous_cursor);
        match frame.cursor {
            Some(cursor) => self.last_input_cursor = Some(cursor),
            None if frame.dashboard
                || frame.menu_geometry.is_some()
                || self.previous_menu.is_some() =>
            {
                frame.cursor = self.last_input_cursor;
            }
            None => {}
        }
        let resized = frame.height != self.previous.len()
            || frame.width != self.previous.first().map_or(0, Vec::len);
        if resized {
            self.previous.clear();
        }

        let changed_draft = matches!((&self.previous_setup, &frame.setup_geometry),
            (Some(before), Some(after)) if before.draft != after.draft);
        let prompt_cursor_changed = self
            .previous_prompt_frame
            .as_ref()
            .is_none_or(|before| before.cursor != frame.cursor);
        let interval = std::time::Duration::from_millis(500);
        let now = Instant::now();
        let restart_setup_blink = std::mem::take(&mut self.restart_setup_blink);
        let dashboard_redraw =
            frame.dashboard && self.next_dashboard_redraw.is_some_and(|tick| tick <= now);
        if frame.dashboard {
            if self.next_dashboard_redraw.is_none() || dashboard_redraw {
                self.next_dashboard_redraw = Some(now + std::time::Duration::from_millis(200));
            }
        } else {
            self.next_dashboard_redraw = None;
        }
        let mut caret_visible = self.caret_drawn;
        let validation_update = frame
            .setup_geometry
            .as_ref()
            .is_some_and(|setup| setup.validation_update);
        if let (Some(_), Some(geometry)) = (frame.cursor, frame.setup_geometry.as_ref()) {
            if self.setup_suspended {
                caret_visible = true;
            }
            if self.next_blink.is_none()
                || (!self.setup_suspended
                    && (frame.cursor != self.previous_cursor || changed_draft))
                || validation_update
                || restart_setup_blink
            {
                self.next_blink = Some(now + interval);
                caret_visible = true;
                if !restart_setup_blink {
                    self.resumed_setup_cursor = None;
                }
            }
            while self.next_blink.is_some_and(|tick| tick <= now) {
                self.next_blink = self.next_blink.map(|tick| tick + interval);
                caret_visible = !caret_visible;
            }
            if !caret_visible {
                let underlay = geometry.caret_underlay;
                let at_line_end = geometry.caret_at_line_end;
                hide_setup_caret(&mut frame, underlay, at_line_end);
            }
        } else if frame.background_setup.is_some() {
            // The covered TextArea keeps the timer's cadence and skips ticks
            // on the inactive screen.
            while self.next_blink.is_some_and(|tick| tick <= now) {
                self.next_blink = self.next_blink.map(|tick| tick + interval);
            }
        } else {
            self.next_blink = None;
            caret_visible = true;
        }
        let mut output = String::new();
        let mut writes = Vec::new();
        let mut picker_damage = None;
        if !self.started
            && let Some(geometry) = &frame.setup_geometry
        {
            if let Some(initial) = initial_layout {
                paint_provisional_setup_mount(
                    &mut output,
                    &mut writes,
                    &frame,
                    initial,
                    geometry,
                    self.color,
                );
            } else {
                paint_setup_mount(&mut output, &mut writes, &frame, geometry, self.color);
            }
        } else if !self.started && frame.dashboard {
            paint_dashboard_mount(&mut output, &frame, self.color);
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
            paint_modal_mount(&mut output, &frame, &frame, guide, self.color);
        } else if self.previous_guide && frame.guide_geometry.is_none() {
            for _ in 0..2 {
                paint_full(&mut output, &frame, self.color);
                frame_cursor(&mut output, &frame);
            }
        } else if !self.previous_reading
            && let Some(reading) = &frame.reading_geometry
        {
            let mut initial = frame.clone();
            let footer = &reading.frame.footer_region;
            initial.fill(
                footer.columns.start,
                footer.rows.start,
                footer.columns.len(),
                1,
                Style::new(Color::Reset, reading.footer_ink.bg),
            );
            initial.empty_segment(footer.columns.start, footer.rows.start, reading.footer_ink);
            paint_modal_mount(&mut output, &frame, &initial, &reading.frame, self.color);
        } else if self.previous_reading && frame.reading_geometry.is_none() {
            for _ in 0..2 {
                paint_full(&mut output, &frame, self.color);
                frame_cursor(&mut output, &frame);
            }
        } else if paint_picker_transition(
            &mut output,
            &mut writes,
            &mut picker_damage,
            &frame,
            self.previous_picker.as_ref(),
            self.last_picker_cursor,
            self.color,
        ) {
        } else if (self.previous_menu.is_none()
            || picker_changed_menu(
                self.previous_picker.as_ref(),
                frame.picker_geometry.as_ref(),
            ))
            && let Some(menu) = &frame.menu_geometry
        {
            paint_menu_mount(&mut output, &frame, menu, self.color);
        } else if resized
            && let (Some(before), Some(bounds)) =
                (&self.previous_prompt_frame, &frame.prompt_bounds)
            && frame.width < before.width
            && frame.height < before.height
        {
            let mut clipped = before.clone();
            clipped.crop_previous(frame.width, frame.height);
            clipped.copy_region_from(&frame, bounds);
            let cursor = self
                .prompt_cursor
                .map(|(x, y)| (x.min(frame.width - 1), y.min(frame.height - 1)));
            paint_full(&mut output, &clipped, self.color);
            if let Some((x, y)) = cursor {
                move_to(&mut output, x, y);
            }
            if let Some(underlay) = &frame.resize_underlay {
                paint_full(&mut output, underlay, self.color);
                if let Some((x, y)) = cursor {
                    move_to(&mut output, x, y);
                }
                paint_region(&mut output, &frame, bounds, self.color);
                if let Some((x, y)) = cursor {
                    move_to(&mut output, x, y);
                }
            }
            for _ in 0..2 {
                paint_full(&mut output, &frame, self.color);
                if let Some((x, y)) = cursor {
                    move_to(&mut output, x, y);
                }
            }
        } else if resized
            && let (Some(initial), Some(setup)) = (&frame.resize_underlay, &frame.setup_geometry)
            && let Some(original_setup) = &initial.setup_geometry
            && original_setup.top < setup.top
            && let Some(cursor) = resize_cursor
        {
            let had_scrollbar = self
                .previous_setup
                .as_ref()
                .is_some_and(|setup| setup.outer_scrollbar);
            writes = paint_setup_resize(
                &mut output,
                &frame,
                initial,
                setup,
                cursor,
                had_scrollbar,
                self.color,
            );
            #[cfg(unix)]
            {
                let raw_flags = tty_attributes(libc::STDIN_FILENO)?.c_oflag;
                set_tty_output_flags(self.original_output_flags)?;
                self.raw_output_flags = Some(raw_flags);
            }
        } else if frame.accepted_picker_price
            && let Some(setup) = &frame.setup_geometry
        {
            paint_picker_price_acceptance(
                &mut output,
                &frame,
                setup,
                self.prompt_cursor,
                self.color,
            );
            self.resumed_setup_cursor = self.prompt_cursor;
        } else if let (Some(previous), Some(after)) =
            (&self.previous_prompt_frame, &frame.setup_geometry)
        {
            let before = previous.background_setup.as_ref();
            let file_loaded = before.is_some_and(|before| before.draft != after.draft);
            if !file_loaded {
                if let Some(input) = &previous.prompt_input {
                    let mut blurred = previous.clone();
                    blurred.erase_prompt_caret();
                    paint_region(&mut output, &blurred, input, self.color);
                }
            }
            let cursor = if file_loaded {
                frame.cursor
            } else {
                self.prompt_cursor.map(|(x, y)| {
                    (
                        x.min(frame.width.saturating_sub(1)),
                        y.min(frame.height.saturating_sub(1)),
                    )
                })
            };
            self.resumed_setup_cursor = if file_loaded {
                frame.cursor
            } else {
                self.prompt_cursor
            };
            if !output.is_empty()
                && let Some((x, y)) = cursor
            {
                move_to(&mut output, x, y);
            }
            paint_full(&mut output, &frame, self.color);
            if let Some((x, y)) = cursor {
                move_to(&mut output, x, y);
            }
            if let Some(before) = before.filter(|_| file_loaded) {
                paint_setup_edit(&mut output, &frame, before, after, self.color, true);
            }
            paint_full(&mut output, &frame, self.color);
            if let Some((x, y)) = cursor {
                move_to(&mut output, x, y);
            }
        } else if let Some(mount) = &frame.prompt_mount {
            if frame.picker_price
                && let Some(picker) = &self.previous_picker_frame
                && let Some(selected) = self
                    .previous_picker
                    .as_ref()
                    .and_then(|geometry| geometry.selected.as_ref())
            {
                paint_region(&mut output, picker, selected, self.color);
                frame_cursor(&mut output, picker);
            }
            output.push_str("\x1b]22;default\x07");
            paint_full(&mut output, &mount.unfocused, self.color);
            let cursor_x = if mount.dashboard { 19 } else { 4 };
            let cursor_x = cursor_x.min(frame.width - 1);
            let cursor_y = 1.min(frame.height - 1);
            move_to(&mut output, cursor_x, cursor_y);
            paint_region(&mut output, &mount.unfocused, &mount.first, self.color);
            move_to(&mut output, cursor_x, cursor_y);
            paint_region(&mut output, &frame, &mount.input, self.color);
            for y in mount.button_rows.clone() {
                output.push_str("\r\n");
                for (index, columns) in mount.buttons.iter().enumerate() {
                    if index > 0 && (y + 1 < mount.button_rows.end || !frame.notices.is_empty()) {
                        output.push_str("\r\n");
                    }
                    paint_widgets(&mut output, &frame, y, columns.clone(), self.color);
                }
            }
            for notice in frame.notices.iter().rev() {
                output.push_str("\r\n");
                paint_region(&mut output, &frame, notice, self.color);
            }
            frame_cursor(&mut output, &frame);
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
            if !frame.notices.is_empty() {
                paint_notices(&mut output, &frame, self.color);
                frame_cursor(&mut output, &frame);
            }
        } else if let Some(area) = &frame.prompt_refresh {
            for _ in 0..2 {
                paint_region(&mut output, &frame, area, self.color);
                if let Some((x, y)) = self.prompt_cursor {
                    move_to(&mut output, x, y);
                }
            }
        } else if frame.reused_result
            && let (Some(before), Some(setup)) = (&frame.before_notices, &frame.setup_geometry)
        {
            paint_reused_result(&mut output, &frame, before, setup, self.color);
        } else if let Some(before) = &frame.before_notices
            && (self.previous_prompt_input.is_some() || self.previous_menu.is_some())
        {
            if frame.cursor.is_none() {
                frame.cursor = self.last_input_cursor;
            }
            paint_full(&mut output, before, self.color);
            frame_cursor(&mut output, &frame);
            paint_notices(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
            if self.previous_menu.is_some() {
                paint_dashboard_resume(&mut output, &frame, self.color);
            } else {
                paint_notices(&mut output, &frame, self.color);
            }
            frame_cursor(&mut output, &frame);
        } else if let Some(area) = &frame.prompt_input
            && Some(area) == self.previous_prompt_input.as_ref()
            && only_region_changed(&frame, &self.previous, area)
        {
            paint_region(&mut output, &frame, area, self.color);
            let cursor = if prompt_cursor_changed {
                frame.cursor
            } else {
                self.prompt_cursor.or(frame.cursor)
            };
            if let Some((x, y)) = cursor {
                move_to(&mut output, x.min(frame.width - 1), y.min(frame.height - 1));
            }
        } else if let Some(menu) = &frame.menu_geometry
            && Some(&menu.list) == self.previous_menu.as_ref()
            && only_region_changed(&frame, &self.previous, &menu.list)
        {
            paint_region(&mut output, &frame, &menu.list, self.color);
            frame_cursor(&mut output, &frame);
        } else if (self.previous_menu.is_some() && frame.menu_geometry.is_none())
            || (self.previous_prompt_input.is_some() && frame.prompt_input.is_none())
        {
            if frame.cursor.is_none() {
                frame.cursor = self.last_input_cursor;
            }
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
            if self.previous_menu.is_some()
                && frame.background_setup.is_none()
                && !frame.notices.is_empty()
            {
                paint_dashboard_resume(&mut output, &frame, self.color);
                frame_cursor(&mut output, &frame);
            }
            paint_full(&mut output, &frame, self.color);
            frame_cursor(&mut output, &frame);
        } else if paint_picker_update(
            &mut output,
            &mut writes,
            &mut picker_damage,
            &frame,
            self.previous_picker.as_ref(),
            self.color,
        ) {
        } else if validation_update && let Some(setup) = &frame.setup_geometry {
            if !self.caret_drawn
                && let Some((_, row)) = frame.cursor
            {
                paint_widgets(
                    &mut output,
                    &frame,
                    row,
                    setup.sheet.start + 2..setup.sheet.end.saturating_sub(2),
                    self.color,
                );
                frame_cursor(&mut output, &frame);
            }
            let area = DamageRegion {
                rows: setup.top..(setup.top + setup.occupied_rows).min(frame.height),
                columns: setup.sheet_columns(frame.width),
            };
            for _ in 0..2 {
                paint_region(&mut output, &frame, &area, self.color);
                frame_cursor(&mut output, &frame);
            }
        } else if !self.previous.is_empty()
            && let (Some(before), Some(after)) = (&self.previous_setup, &frame.setup_geometry)
            && changed_draft
        {
            paint_setup_edit(&mut output, &frame, before, after, self.color, false);
        } else if !self.previous.is_empty()
            && caret_visible != self.caret_drawn
            && frame.cursor == self.previous_cursor
            && let (Some((x, y)), Some(geometry)) = (
                self.resumed_setup_cursor.or(frame.cursor),
                &frame.setup_geometry,
            )
        {
            let inner = geometry.sheet.start + 2..geometry.sheet.end.saturating_sub(2);
            if let Some((_, caret_y)) = frame.cursor {
                paint_widgets(&mut output, &frame, caret_y, inner, self.color);
            }
            move_to(&mut output, x.min(frame.width - 1), y.min(frame.height - 1));
        } else if dashboard_redraw {
            if frame.menu_geometry.is_some()
                || frame.prompt_bounds.is_some()
                || frame.guide_geometry.is_some()
            {
                paint_full(&mut output, &frame, self.color);
            } else {
                paint_dashboard_resume(&mut output, &frame, self.color);
            }
            frame_cursor(&mut output, &frame);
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
        let write_result = (|| -> io::Result<()> {
            if output.is_empty() {
                return Ok(());
            }
            #[cfg(unix)]
            let translate_newlines = self.output_crlf && self.raw_output_flags.is_none();
            #[cfg(not(unix))]
            let translate_newlines = self.output_crlf;
            let mut start = 0;
            for end in writes.into_iter().chain([output.len()]) {
                let chunk = &output[start..end];
                #[cfg(unix)]
                if picker_damage
                    .as_ref()
                    .is_some_and(|range| *range == (start..end))
                {
                    self.write_picker_damage(chunk)?;
                    start = end;
                    continue;
                }
                if translate_newlines {
                    self.out.write_all(chunk.as_bytes())?;
                } else {
                    self.out.write_all(chunk.replace("\r\n", "\n").as_bytes())?;
                }
                start = end;
            }
            self.out.flush()
        })();
        // Layout changes use the driver's original output settings and separate
        // compositor writes. Ordinary row updates already combine the rows.
        #[cfg(unix)]
        if let Some(flags) = self.raw_output_flags.take() {
            set_tty_output_flags(flags)?;
        }
        write_result?;
        frame.prompt_mount = None;
        frame.before_notices = None;
        frame.resize_underlay = None;
        if frame.prompt_input.is_none() {
            self.previous_prompt_frame = None;
            self.prompt_cursor = None;
        } else if !output.is_empty() || self.previous_prompt_frame.is_none() {
            if frame.prompt_refresh.is_none()
                && (self.prompt_cursor.is_none() || (!resized && prompt_cursor_changed))
            {
                self.prompt_cursor = frame.cursor;
            }
            self.previous_prompt_frame = Some(frame.clone());
        }
        frame.picker_setup_press = None;
        if let Some(geometry) = &mut frame.picker_geometry {
            geometry.mount = None;
            self.last_picker_cursor = frame.cursor;
            if self.previous_picker_frame.is_none() || !output.is_empty() {
                self.previous_picker_frame = Some(frame.clone());
            }
        } else {
            self.previous_picker_frame = None;
        }
        self.previous = frame.rows;
        self.previous_cursor = frame.cursor;
        self.previous_setup = frame.setup_geometry;
        self.previous_guide = frame.guide_geometry.is_some();
        self.previous_reading = frame.reading_geometry.is_some();
        self.previous_menu = frame.menu_geometry.map(|menu| menu.list);
        self.previous_picker = frame.picker_geometry;
        self.previous_prompt_input = frame.prompt_input;
        self.prompt_blink_at = frame.prompt_blink_at;
        self.started = true;
        self.caret_drawn = caret_visible;
        self.setup_suspended = frame.background_setup.is_some();
        Ok(())
    }

    #[cfg(unix)]
    fn write_picker_damage(&mut self, sequence: &str) -> io::Result<()> {
        // Send the multi-region update as a separate LF-delimited write.
        // Let the tty apply the shell's output processing.
        let raw_flags = tty_attributes(libc::STDIN_FILENO)?.c_oflag;
        set_tty_output_flags(self.original_output_flags)?;
        let result = self
            .out
            .write_all(sequence.replace("\r\n", "\n").as_bytes());
        set_tty_output_flags(raw_flags)?;
        result
    }
}

fn only_region_changed(frame: &Frame, previous: &[Vec<Cell>], area: &DamageRegion) -> bool {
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

fn paint_menu_mount(output: &mut String, frame: &Frame, menu: &MenuGeometry, colors: Palette) {
    let mut initial = frame.clone();
    if let Some(footer) = &menu.footer {
        let x = footer.columns.start;
        let y = footer.rows.start;
        initial.fill(
            x,
            y,
            footer.columns.len(),
            1,
            Style::new(Color::Reset, menu.footer_ink.bg),
        );
        initial.segment(x, y);
        initial.empty_segment(x + footer.columns.len() / 2, y, menu.footer_ink);
    }
    for notice in &frame.notices {
        initial.dim_region(notice);
    }
    output.push_str("\x1b]22;default\x07");
    paint_full(output, &initial, colors);
    frame_cursor(output, frame);
    for attempt in 0..2 {
        paint_region(output, frame, &menu.list, colors);
        if let Some(footer) = &menu.footer {
            output.push_str("\r\n");
            paint_region(output, frame, footer, colors);
        }
        if attempt == 1 {
            for notice in &frame.notices {
                output.push_str("\r\n");
                paint_region(output, frame, notice, colors);
            }
        }
        frame_cursor(output, frame);
    }
    paint_full(output, frame, colors);
    frame_cursor(output, frame);
    if !frame.notices.is_empty() {
        for (index, notice) in frame.notices.iter().enumerate() {
            if index > 0 {
                output.push_str("\r\n");
            }
            paint_region(output, frame, notice, colors);
        }
        frame_cursor(output, frame);
        if !frame.dashboard {
            paint_full(output, frame, colors);
            frame_cursor(output, frame);
        }
    }
}

fn paint_notices(output: &mut String, frame: &Frame, colors: Palette) {
    for (index, notice) in frame.notices.iter().rev().enumerate() {
        if index > 0 {
            output.push_str("\r\n");
        }
        paint_region(output, frame, notice, colors);
    }
}

fn paint_dashboard_resume(output: &mut String, frame: &Frame, colors: Palette) {
    let start = usize::from(frame.height >= 8);
    let end = frame.height.saturating_sub(1);
    for row in start..end {
        move_to(output, 0, row);
        if let Some(notice) = frame
            .notices
            .iter()
            .find(|notice| notice.rows.contains(&row))
        {
            let columns = &notice.columns;
            paint_chunk(output, frame, row, 0..columns.start, colors);
            move_to(output, columns.start, row);
            paint_chunk(output, frame, row, columns.clone(), colors);
            move_to(output, columns.end, row);
            paint_chunk(output, frame, row, columns.end..frame.width, colors);
        } else {
            paint_chunk(output, frame, row, 0..frame.width, colors);
        }
        if row + 1 < end {
            output.push_str("\r\n");
        }
    }
}

fn paint_dashboard_mount(output: &mut String, frame: &Frame, colors: Palette) {
    output.push_str("\x1b]22;default\x07");
    let header = usize::from(frame.height >= 8);
    if header > 0 {
        paint_widgets(output, frame, 0, 8.min(frame.width)..frame.width, colors);
        output.push_str("\r\n");
    }
    for row in header..frame.height {
        move_to(output, 0, row);
        paint_chunk(output, frame, row, 0..frame.width, colors);
        if row + 1 < frame.height {
            output.push_str("\r\n");
        }
    }
    frame_cursor(output, frame);
    for _ in 0..2 {
        paint_full(output, frame, colors);
        frame_cursor(output, frame);
    }
}

fn paint_reused_result(
    output: &mut String,
    frame: &Frame,
    before: &Frame,
    setup: &SetupGeometry,
    colors: Palette,
) {
    paint_full(output, before, colors);
    frame_cursor(output, frame);
    let editor = DamageRegion {
        rows: setup.editor.clone(),
        columns: setup.sheet.clone(),
    };
    paint_region(output, frame, &editor, colors);
    for row in [setup.count]
        .into_iter()
        .chain(setup.readiness.clone())
        .filter(|&row| row < frame.height)
    {
        output.push_str("\r\n");
        paint_widgets(output, frame, row, setup.sheet.clone(), colors);
    }
    if !frame.notices.is_empty() {
        output.push_str("\r\n");
        paint_notices(output, frame, colors);
    }
    frame_cursor(output, frame);
    paint_full(output, frame, colors);
    frame_cursor(output, frame);
    if !frame.notices.is_empty() {
        paint_notices(output, frame, colors);
        frame_cursor(output, frame);
    }
}

fn paint_setup_resize(
    output: &mut String,
    frame: &Frame,
    initial: &Frame,
    setup: &SetupGeometry,
    cursor: (usize, usize),
    had_scrollbar: bool,
    colors: Palette,
) -> Vec<usize> {
    let x = cursor.0.min(frame.width - 1);
    let y = cursor.1.min(frame.height - 1);
    let position = |output: &mut String| move_to(output, x, y);
    let mut writes = Vec::with_capacity(5);
    let mut initial = initial.clone();
    hide_setup_caret(&mut initial, setup.caret_underlay, setup.caret_at_line_end);
    let mut with_header = frame.clone();
    let content = frame.height - setup.top;
    with_header.rows[setup.top..].clone_from_slice(&initial.rows[..content]);
    with_header.empty_segments[setup.top..].clone_from_slice(&initial.empty_segments[..content]);
    if let Some(old) = &initial.setup_geometry
        && let Some(start_border) = frame.rows.get(setup.readiness.end)
        && let Some(row) = with_header.rows.get_mut(old.readiness.end + setup.top)
    {
        row.clone_from(start_border);
    }
    if had_scrollbar
        && !initial
            .setup_geometry
            .as_ref()
            .is_some_and(|setup| setup.outer_scrollbar)
    {
        let track = Style::new(LIGHT, rgb(0, 0, 0));
        initial.fill(frame.width - 1, 0, 1, frame.height, track);
    }
    paint_full(output, &initial, colors);
    position(output);
    writes.push(output.len());
    paint_full(output, &with_header, colors);
    position(output);
    writes.push(output.len());
    let mut resized = frame.clone();
    hide_setup_caret(&mut resized, setup.caret_underlay, setup.caret_at_line_end);
    paint_region(
        output,
        &resized,
        &DamageRegion {
            rows: setup.top..(setup.top + setup.occupied_rows).min(frame.height),
            columns: setup.sheet_columns(frame.width),
        },
        colors,
    );
    position(output);
    writes.push(output.len());
    paint_full(output, &resized, colors);
    position(output);
    writes.push(output.len());
    paint_region(
        output,
        frame,
        &DamageRegion {
            rows: 0..frame.height,
            columns: 0..frame.width,
        },
        colors,
    );
    position(output);
    writes.push(output.len());
    paint_full(output, frame, colors);
    position(output);
    writes
}

fn frame_cursor(output: &mut String, frame: &Frame) {
    if let Some((x, y)) = frame.cursor {
        move_to(output, x, y);
    }
}

fn paint_picker_transition(
    output: &mut String,
    writes: &mut Vec<usize>,
    damage_write: &mut Option<Range<usize>>,
    frame: &Frame,
    before: Option<&super::picker::Paint>,
    setup_cursor: Option<(usize, usize)>,
    colors: Palette,
) -> bool {
    let Some(after) = &frame.picker_geometry else {
        return false;
    };
    if let Some(mount) = &after.mount {
        if let Some(pressed) = &frame.picker_setup_press {
            paint_full(output, pressed, colors);
            if let Some((x, y)) = setup_cursor.or(frame.background_cursor) {
                move_to(output, x, y);
            }
            writes.push(output.len());
        }
        output.push_str("\x1b]22;default\x07");
        writes.push(output.len());
        for stage in [&mount.unfetched, &mount.loading] {
            paint_full(output, stage, colors);
            // Focus the input before computing its final screen region.
            move_to(
                output,
                4.min(frame.width.saturating_sub(1)),
                1.min(frame.height.saturating_sub(1)),
            );
            writes.push(output.len());
        }
        if !after.loading {
            *damage_write = Some(paint_picker_catalog(output, writes, frame, after, colors));
        }
        return true;
    }
    let Some(before) = before else {
        return false;
    };
    if before.input != after.input || after.menu.is_some() {
        return false;
    }
    if before.provider != after.provider && before.menu.is_some() && after.loading {
        paint_full(output, frame, colors);
        frame_cursor(output, frame);
        true
    } else if before.provider == after.provider && before.loading && !after.loading {
        *damage_write = Some(paint_picker_catalog(output, writes, frame, after, colors));
        true
    } else {
        false
    }
}

fn paint_picker_catalog(
    output: &mut String,
    writes: &mut Vec<usize>,
    frame: &Frame,
    picker: &super::picker::Paint,
    colors: Palette,
) -> Range<usize> {
    let start = output.len();
    let regions = [
        picker.first_catalog.then_some(&picker.title),
        Some(&picker.providers),
        Some(&picker.status),
        picker.first_catalog.then_some(&picker.input),
        Some(&picker.table),
        Some(&picker.shortcuts),
    ];
    let mut first = true;
    for y in 0..frame.height {
        for region in regions.iter().flatten() {
            if region.rows.contains(&y) && !region.columns.is_empty() {
                if !std::mem::replace(&mut first, false) {
                    output.push_str("\r\n");
                }
                paint_widgets(output, frame, y, region.columns.clone(), colors);
            }
        }
    }
    frame_cursor(output, frame);
    let damage = start..output.len();
    writes.push(damage.end);
    paint_full(output, frame, colors);
    frame_cursor(output, frame);
    if picker.pointer_mount && picker.first_catalog {
        writes.push(output.len());
        paint_full(output, frame, colors);
        frame_cursor(output, frame);
    }
    damage
}

fn paint_picker_price_acceptance(
    output: &mut String,
    frame: &Frame,
    setup: &SetupGeometry,
    cursor: Option<(usize, usize)>,
    colors: Palette,
) {
    let position = |output: &mut String| {
        if let Some((x, y)) = cursor.or(frame.cursor) {
            move_to(output, x, y);
        }
    };
    paint_full(output, frame, colors);
    position(output);
    let mut regions = setup
        .price_refresh
        .iter()
        .filter(|area| !area.rows.is_empty());
    if let Some(area) = regions.next() {
        paint_region(output, frame, area, colors);
        for area in regions {
            output.push_str("\r\n");
            paint_region(output, frame, area, colors);
        }
        position(output);
    }
    paint_full(output, frame, colors);
    position(output);
}

fn picker_changed_menu(
    before: Option<&super::picker::Paint>,
    after: Option<&super::picker::Paint>,
) -> bool {
    matches!((before, after), (Some(before), Some(after)) if after.menu.is_some()
        && before.menu != after.menu)
}

fn paint_picker_update(
    output: &mut String,
    writes: &mut Vec<usize>,
    damage_write: &mut Option<Range<usize>>,
    frame: &Frame,
    before: Option<&super::picker::Paint>,
    colors: Palette,
) -> bool {
    let (Some(before), Some(after)) = (before, frame.picker_geometry.as_ref()) else {
        return false;
    };
    if before.input != after.input
        || before.provider != after.provider
        || before.menu.is_some()
        || after.menu.is_some()
        || before.loading != after.loading
    {
        return false;
    }
    if before.filter != after.filter {
        paint_region(output, frame, &after.input, colors);
        frame_cursor(output, frame);
        let start = output.len();
        writes.push(start);
        for (index, region) in [&after.status, &after.table, &after.shortcuts]
            .into_iter()
            .filter(|area| !area.rows.is_empty())
            .enumerate()
        {
            if index > 0 {
                output.push_str("\r\n");
            }
            paint_region(output, frame, region, colors);
        }
        frame_cursor(output, frame);
        *damage_write = Some(start..output.len());
        true
    } else if before.results_focus != after.results_focus {
        paint_full(output, frame, colors);
        frame_cursor(output, frame);
        let area = DamageRegion {
            rows: after.input.rows.start..after.table.rows.end,
            columns: after.input.columns.clone(),
        };
        paint_region(output, frame, &area, colors);
        frame_cursor(output, frame);
        true
    } else if before.cursor_visible != after.cursor_visible && after.blink_at.is_some() {
        paint_region(output, frame, &after.input, colors);
        frame_cursor(output, frame);
        true
    } else {
        false
    }
}

fn paint_modal_mount(
    output: &mut String,
    frame: &Frame,
    initial: &Frame,
    geometry: &GuideGeometry,
    colors: Palette,
) {
    output.push_str("\x1b]22;default\x07");
    paint_full(output, initial, colors);
    frame_cursor(output, frame);
    paint_region(output, frame, &geometry.box_region, colors);
    frame_cursor(output, frame);
    if !geometry.content_region.rows.is_empty() {
        paint_region(output, frame, &geometry.content_region, colors);
        output.push_str("\r\n");
    }
    paint_region(output, frame, &geometry.footer_region, colors);
    frame_cursor(output, frame);
    paint_full(output, frame, colors);
    frame_cursor(output, frame);
}

fn paint_region(output: &mut String, frame: &Frame, region: &DamageRegion, colors: Palette) {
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

fn paint_chunk(
    output: &mut String,
    frame: &Frame,
    row: usize,
    range: Range<usize>,
    colors: Palette,
) {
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

fn paint_full(output: &mut String, frame: &Frame, colors: Palette) {
    for y in 0..frame.height {
        move_to(output, 0, y);
        paint_chunk(output, frame, y, 0..frame.width, colors);
        if y + 1 < frame.height {
            output.push_str("\r\n");
        }
    }
}

fn paint_widgets(
    output: &mut String,
    frame: &Frame,
    y: usize,
    dirty: Range<usize>,
    colors: Palette,
) {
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
fn paint_setup_mount(
    output: &mut String,
    writes: &mut Vec<usize>,
    frame: &Frame,
    geometry: &SetupGeometry,
    colors: Palette,
) {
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
        writes.push(output.len());
        for y in geometry.top..frame.height {
            paint_widgets(output, frame, y, 0..frame.width, colors);
            if y + 1 < frame.height {
                output.push_str("\r\n");
            }
        }
    } else {
        paint_full(output, &mounting, colors);
        move_to(output, 4, 1);
        writes.push(output.len());
        paint_full(output, frame, colors);
    }
    if let Some((x, y)) = frame.cursor {
        move_to(output, x, y);
    }
    writes.push(output.len());
    for _ in 0..2 {
        paint_full(output, frame, colors);
        if let Some((x, y)) = frame.cursor {
            move_to(output, x, y);
        }
        writes.push(output.len());
    }
}

// Paint the provisional layout before the driver measures and refreshes
// the viewport.
fn paint_provisional_setup_mount(
    output: &mut String,
    writes: &mut Vec<usize>,
    frame: &Frame,
    mount: &SetupMount,
    geometry: &SetupGeometry,
    colors: Palette,
) {
    #[cfg(target_os = "linux")]
    {
        // Refresh at fallback dimensions while Linux queues its measured terminal size.
        let fallback = &mount.fallback;
        for y in 0..fallback.height {
            let start = if y == 0 { 8 } else { 0 };
            paint_widgets(output, fallback, y, start..fallback.width, colors);
            if y + 1 < fallback.height {
                output.push_str("\r\n");
            }
        }
        frame_cursor(output, fallback);
        writes.push(output.len());
        paint_full(output, fallback, colors);
        frame_cursor(output, fallback);
        writes.push(output.len());
    }
    let initial = &mount.initial;
    let cursor = (
        3.min(frame.width.saturating_sub(1)),
        3.min(frame.height.saturating_sub(1)),
    );
    let mut finish_update = |output: &mut String| {
        move_to(output, cursor.0, cursor.1);
        writes.push(output.len());
    };
    let initial_geometry = initial.setup_geometry.as_ref().unwrap();
    let resized_editor = initial_geometry.editor.len() != geometry.editor.len();
    let scroll_damage =
        geometry.outer_scrollbar && initial_geometry.outer_scrollbar && resized_editor;
    let column = frame.width.saturating_sub(1);
    if scroll_damage || mount.without_header.is_some() && initial_geometry.outer_scrollbar {
        let mut before_scroll = initial.clone();
        for y in initial_geometry.top..frame.height {
            before_scroll.rows[y][column] = Cell::blank(Style::new(Color::Reset, BACKGROUND));
            if initial_geometry.sheet.end + 1 == column {
                before_scroll.segment(column, y);
            }
        }
        paint_full(output, &before_scroll, colors);
        finish_update(output);
    } else {
        paint_full(output, initial, colors);
        finish_update(output);
    }
    if let Some(without_header) = &mount.without_header {
        paint_full(output, without_header, colors);
        finish_update(output);
        for _ in 0..4 {
            paint_full(output, frame, colors);
            finish_update(output);
        }
        return;
    }
    if scroll_damage {
        for y in geometry.top..frame.height {
            move_to(output, column, y);
            paint_chunk(output, initial, y, column..frame.width, colors);
            if y + 1 < frame.height {
                output.push_str("\r\n");
            }
        }
        finish_update(output);
    }
    // Start with 80 columns in dumb terminals. If the driver confirms that
    // width, the header title's geometry is already correct.
    let refresh_top = if frame.width == 80 { geometry.top } else { 0 };
    for y in refresh_top..frame.height {
        paint_widgets(output, frame, y, 0..frame.width, colors);
        if y + 1 < frame.height {
            output.push_str("\r\n");
        }
    }
    finish_update(output);
    paint_full(output, frame, colors);
    finish_update(output);
    if resized_editor {
        let bottom = (geometry.top + geometry.occupied_rows).min(frame.height);
        for y in geometry.top..bottom {
            let dirty = geometry.paint_columns(frame.width);
            paint_widgets(output, frame, y, dirty, colors);
            if y + 1 < bottom {
                output.push_str("\r\n");
            }
        }
        finish_update(output);
    }
    paint_full(output, frame, colors);
    finish_update(output);
}

fn paint_unfocused_setup(
    output: &mut String,
    frame: &Frame,
    geometry: &SetupGeometry,
    colors: Palette,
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
        } else {
            geometry.paint_columns(frame.width)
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
    colors: Palette,
    coalesced: bool,
) {
    let editor_end = after.editor.end.min(frame.height);
    for y in after.editor.start..editor_end {
        paint_widgets(output, frame, y, after.sheet.clone(), colors);
        if y + 1 < editor_end {
            output.push_str("\r\n");
        }
    }
    if !coalesced || before.occupied_rows != after.occupied_rows {
        frame_cursor(output, frame);
    } else if after.count < frame.height {
        output.push_str("\r\n");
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

#[derive(Clone, Copy)]
enum ColorDepth {
    True,
    Indexed,
    Standard,
    Windows,
}

#[derive(Clone, Copy)]
struct Palette {
    depth: ColorDepth,
    monochrome: bool,
}

impl Palette {
    fn from_environment() -> Self {
        let term = std::env::var("TERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let colorterm = std::env::var("COLORTERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let depth = match std::env::var("TEXTUAL_COLOR_SYSTEM").as_deref() {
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
            monochrome: std::env::var_os("NO_COLOR").is_some()
                && std::env::var("TERM_PROGRAM").as_deref() != Ok("ghostty"),
        }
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

fn palette_index(red: u8, green: u8, blue: u8) -> u8 {
    let high = f64::from(red.max(green).max(blue)) / 255.0;
    let low = f64::from(red.min(green).min(blue)) / 255.0;
    let lightness = (high + low) / 2.0;
    let saturation = if high == low {
        0.0
    } else if lightness <= 0.5 {
        (high - low) / (high + low)
    } else {
        (high - low) / (2.0 - high - low)
    };
    if saturation < 0.15 {
        return match (lightness * 25.0).round_ties_even() as u8 {
            0 => 16,
            25 => 231,
            gray => 231 + gray,
        };
    }
    let cube = |component: u8| {
        let component = f64::from(component);
        (if component < 95.0 {
            component / 95.0
        } else {
            1.0 + (component - 95.0) / 40.0
        })
        .round_ties_even() as u8
    };
    16 + 36 * cube(red) + 6 * cube(green) + cube(blue)
}

fn standard_index(red: u8, green: u8, blue: u8, palette: &[[u8; 3]; 16]) -> u8 {
    let red = i32::from(red);
    let green = i32::from(green);
    let blue = i32::from(blue);
    palette
        .iter()
        .enumerate()
        .min_by_key(|(_, [r, g, b])| {
            let mean = (red + i32::from(*r)) / 2;
            let delta_red = red - i32::from(*r);
            let delta_green = green - i32::from(*g);
            let delta_blue = blue - i32::from(*b);
            (((512 + mean) * delta_red * delta_red) >> 8)
                + 4 * delta_green * delta_green
                + (((767 - mean) * delta_blue * delta_blue) >> 8)
        })
        .map_or(0, |(index, _)| index as u8)
}

fn color_parameter(color: Color, foreground: bool, palette: Palette) -> Option<String> {
    if color == Color::Reset {
        return None;
    }
    if let Color::Rgb {
        mut r,
        mut g,
        mut b,
    } = color
    {
        if palette.monochrome {
            let gray = (f64::from(r) * 0.2126 + f64::from(g) * 0.7152 + f64::from(b) * 0.0722)
                .round_ties_even() as u8;
            (r, g, b) = (gray, gray, gray);
        }
        let channel = if foreground { 38 } else { 48 };
        return Some(match palette.depth {
            ColorDepth::True => format!("{channel};2;{r};{g};{b}"),
            ColorDepth::Indexed => format!("{channel};5;{}", palette_index(r, g, b)),
            ColorDepth::Standard | ColorDepth::Windows => {
                let colors = if matches!(palette.depth, ColorDepth::Windows) {
                    &WINDOWS_PALETTE
                } else {
                    &STANDARD_PALETTE
                };
                let index = standard_index(r, g, b, colors);
                let prefix = if foreground { 30 } else { 40 };
                (prefix + index + if index < 8 { 0 } else { 52 }).to_string()
            }
        });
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

fn paint(output: &mut String, text: &str, style: Style, colors: Palette) {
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
    parameters.extend(
        [
            color_parameter(style.fg, true, colors),
            color_parameter(style.bg, false, colors),
        ]
        .into_iter()
        .flatten(),
    );
    if parameters.is_empty() {
        output.push_str(text);
    } else {
        let _ = write!(output, "\x1b[{}m{text}\x1b[0m", parameters.join(";"));
    }
}

pub(crate) fn leave_screen(output: &mut io::Stderr) {
    let _ = output.write_all(EXIT_SCREEN.as_bytes());
    let _ = output.flush();
    let _ = terminal::disable_raw_mode();
}

impl Drop for Terminal {
    fn drop(&mut self) {
        leave_screen(&mut self.out);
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
