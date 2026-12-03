//! Terminal drawing for the watcher. The list, status panel, and scrollable details
//! invalidate independently so changing the selected run does not clear the screen.

use std::io::{self, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use crossterm::terminal;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::super::report::{Style, wrap};
use super::{KEYS, TextRun, Watcher};

const ENTER: &str = concat!(
    "\x1b[?1049h",                                  // alternate screen
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h", // mouse events
    "\x1b[?25l\x1b[?1004h",                         // hide the cursor, enable focus reports
    "\x1b[>25u\x1b[?2026$p\x1b[?2048$p",            // keyboard protocol and capability queries
    "\x1b[?2004h\x1b[?7l",                          // bracketed paste, disable line wrapping
    "\x1b[?1000h\x1b[?1003h\x1b[?1015h\x1b[?1006h",
    "\x1b]22;default\x07", // pointer shape
);
const EXIT: &str = concat!(
    "\x1b[?2004l\x1b[?7h",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
    "\x1b[<u\x1b[?1049l\x1b[?25h\x1b[?1004l",
    "\x1b[?1000l\x1b[?1003l\x1b[?1015l\x1b[?1006l",
);
const HOME: &str = "\x1b[1;1H";
const RESET: &str = "\x1b[0m";
const BASE: &str = "18;18;18";
const PANEL: &str = "36;47;56";
const TEXT: &str = "224;224;224";
const BORDER: &str = "69;80;90";
const OPTION: &str = "39;39;39";
const SELECTED: &str = "1;120;212";
const SELECTED_TEXT: &str = "221;237;249";

fn foreground(style: Style) -> &'static str {
    match style {
        Style::BrightGreen => "152;224;36",
        Style::BrightRed => "244;0;95",
        Style::BrightYellow => "224;213;97",
        Style::BrightCyan => "88;209;235",
        Style::White => "196;197;181",
        _ => TEXT,
    }
}

fn attribute(text: &str, bold: bool, fg: Option<&str>, bg: &str) -> String {
    let weight = if bold { "1;" } else { "" };
    if let Some(fg) = fg {
        format!("\x1b[{weight}38;2;{fg};48;2;{bg}m{text}{RESET}")
    } else {
        format!("\x1b[{weight}48;2;{bg}m{text}{RESET}")
    }
}

fn blanks(count: usize, bg: &str) -> String {
    if count == 0 {
        return String::new();
    }
    attribute(&" ".repeat(count), false, None, bg)
}

fn position(y: usize, x: usize) -> String {
    format!("\x1b[{};{}H", y + 1, x + 1)
}

fn screen_text(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_control()).collect()
}

fn clip(text: &str, width: usize) -> &str {
    let mut remaining = width;
    for (index, grapheme) in text.grapheme_indices(true) {
        let cells = grapheme.width();
        if cells > remaining {
            return &text[..index];
        }
        remaining -= cells;
    }
    text
}

const BAR_WIDTH: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Render {
    Initial,
    Full,
    Split,
}

#[derive(Clone, PartialEq, Eq)]
struct ScrollBar {
    rows: Vec<String>,
}

impl ScrollBar {
    fn new(viewport: usize, content: usize, offset: usize, background: &str) -> Option<Self> {
        if viewport == 0 || content <= viewport {
            return None;
        }
        let track = "0;0;0";
        let thumb = "0;48;84";
        let ratio = content as f64 / viewport as f64;
        let thumb_size = (viewport as f64 / ratio).max(1.0);
        let relative = offset as f64 / (content - viewport) as f64;
        let start = ((viewport as f64 - thumb_size) * relative * 8.0) as usize;
        let end = start + (thumb_size * 8.0).ceil() as usize;
        let blocks = [' ', '▇', '▆', '▅', '▄', '▃', '▂', '▁'];
        let rows = (0..viewport)
            .map(|row| {
                if row == start / 8 && !start.is_multiple_of(8) {
                    let glyphs = blocks[start % 8].to_string().repeat(BAR_WIDTH);
                    attribute(&glyphs, false, Some(thumb), track)
                } else if row >= start / 8 && row < end / 8 {
                    format!(
                        "\x1b[7;38;2;{thumb};48;2;{background}m{}{RESET}",
                        " ".repeat(BAR_WIDTH)
                    )
                } else if row == end / 8 && !end.is_multiple_of(8) {
                    let glyphs = blocks[end % 8].to_string().repeat(BAR_WIDTH);
                    format!("\x1b[7;38;2;{thumb};48;2;{track}m{glyphs}{RESET}")
                } else {
                    attribute(&" ".repeat(BAR_WIDTH), false, Some(TEXT), track)
                }
            })
            .collect();
        Some(Self { rows })
    }
}

struct Draw {
    width: usize,
    height: usize,
    top: Vec<String>,
    list: Vec<String>,
    list_bar: Option<ScrollBar>,
    details: Vec<(Style, String)>,
    initial_details: Vec<(Style, String)>,
    detail_bar: Option<ScrollBar>,
    footer: Vec<String>,
}

impl Draw {
    fn measure(width: usize, height: usize, watcher: &mut Watcher<'_>) -> io::Result<Self> {
        let inner = width.saturating_sub(2);
        let top = [watcher.top(), watcher.follow_text().to_owned()]
            .iter()
            .flat_map(|line| wrap(line, inner))
            .take(height)
            .collect::<Vec<_>>();
        let footer = wrap(KEYS, inner)
            .into_iter()
            .take(height.saturating_sub(top.len()))
            .map(|line| line.trim_end().to_owned())
            .collect::<Vec<_>>();
        let list_height = watcher
            .data
            .len()
            .min(height.saturating_mul(35) / 100)
            .min(height.saturating_sub(top.len() + footer.len() + 1));

        if let Some(selected) = watcher.selected {
            watcher.list_scroll = watcher.list_scroll.min(selected);
            if selected >= watcher.list_scroll + list_height && list_height > 0 {
                watcher.list_scroll = selected.saturating_sub(list_height - 1);
            }
        }
        let list_bar = ScrollBar::new(list_height, watcher.data.len(), watcher.list_scroll, OPTION);
        let list_width = width.saturating_sub(if list_bar.is_some() { BAR_WIDTH } else { 0 });
        let list = watcher
            .data
            .iter()
            .enumerate()
            .skip(watcher.list_scroll)
            .take(list_height)
            .map(|(index, run)| option(run, list_width, watcher.selected == Some(index)))
            .collect::<Vec<_>>();

        let detail_height = height.saturating_sub(list.len() + top.len() + footer.len() + 1);
        let content = watcher.detail()?;
        let lines = |width| {
            content
                .iter()
                .flat_map(|(style, row)| {
                    wrap(row, width)
                        .into_iter()
                        .map(|line| (*style, screen_text(&line)))
                })
                .collect::<Vec<_>>()
        };
        let mut initial_details = lines(inner);
        let details = if initial_details.len() > detail_height && width > 4 {
            lines(inner - BAR_WIDTH)
        } else {
            initial_details.clone()
        };
        watcher.detail_scroll = watcher
            .detail_scroll
            .min(details.len().saturating_sub(detail_height));
        let detail_bar = ScrollBar::new(detail_height, details.len(), watcher.detail_scroll, BASE);
        initial_details.truncate(detail_height);
        let details = details
            .into_iter()
            .skip(watcher.detail_scroll)
            .take(detail_height)
            .collect();
        Ok(Self {
            width,
            height,
            top,
            list,
            list_bar,
            details,
            initial_details,
            detail_bar,
            footer,
        })
    }

    fn list_start(&self) -> usize {
        self.top.len()
    }
    fn border_row(&self) -> usize {
        self.list_start() + self.list.len()
    }
    fn detail_start(&self) -> usize {
        self.border_row() + 1
    }
    fn footer_start(&self) -> usize {
        self.height - self.footer.len()
    }

    fn padded(&self, text: &str, bg: &str, style: Style) -> String {
        blanks(1, bg) + &self.inner(text, bg, style, self.width - 2) + &blanks(1, bg)
    }

    fn inner(&self, text: &str, bg: &str, style: Style, width: usize) -> String {
        let text = clip(text, width);
        attribute(
            text,
            matches!(style, Style::Bold),
            Some(foreground(style)),
            bg,
        ) + &blanks(width.saturating_sub(text.width()), bg)
    }

    fn top_region(&self) -> Vec<String> {
        self.top
            .iter()
            .enumerate()
            .map(|(y, row)| position(y, 0) + &self.padded(row, PANEL, Style::Bold))
            .collect()
    }

    fn list_region(&self, render: Render) -> Vec<String> {
        self.list
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let y = self.list_start() + index;
                let mut result = position(y, 0) + row;
                if let Some(bar) = &self.list_bar {
                    match render {
                        Render::Initial => result.push_str(&blanks(BAR_WIDTH, OPTION)),
                        Render::Full => result.push_str(&bar.rows[index]),
                        Render::Split => {
                            result.push_str(&position(y, self.width - BAR_WIDTH));
                            result.push_str(&bar.rows[index]);
                        }
                    }
                }
                result
            })
            .collect()
    }

    fn list_bar_region(&self) -> Vec<String> {
        self.list_bar
            .iter()
            .flat_map(|bar| {
                bar.rows.iter().enumerate().map(|(index, row)| {
                    position(self.list_start() + index, self.width - BAR_WIDTH) + row
                })
            })
            .collect()
    }

    fn footer_region(&self) -> Vec<String> {
        self.footer
            .iter()
            .enumerate()
            .map(|(y, row)| {
                position(self.footer_start() + y, 0) + &self.padded(row, PANEL, Style::Plain)
            })
            .collect()
    }

    fn border(&self) -> Vec<String> {
        if self.border_row() < self.footer_start() {
            vec![
                position(self.border_row(), 0)
                    + &attribute(&"─".repeat(self.width), false, Some(BORDER), BASE),
            ]
        } else {
            Vec::new()
        }
    }

    fn detail_region(
        &self,
        render: Render,
        inner_only: bool,
        minimum_height: usize,
    ) -> Vec<String> {
        self.draw_details(
            render,
            inner_only,
            minimum_height,
            self.detail_bar.as_ref(),
            &self.details,
        )
    }

    fn draw_details(
        &self,
        render: Render,
        inner_only: bool,
        minimum_height: usize,
        bar: Option<&ScrollBar>,
        content: &[(Style, String)],
    ) -> Vec<String> {
        let first = self.detail_start();
        let initial = render == Render::Initial;
        let details = if initial {
            &self.initial_details
        } else {
            content
        };
        let bar = (!initial).then_some(bar).flatten();
        let width = self.width - 2 - bar.map_or(0, |_| BAR_WIDTH);
        let result_height = details
            .len()
            .max(minimum_height)
            .min(self.footer_start().saturating_sub(first));
        (0..result_height)
            .map(|index| {
                let y = first + index;
                if let Some((style, row)) = details.get(index) {
                    let mut result = if inner_only {
                        position(y, 1)
                    } else {
                        position(y, 0) + &blanks(1, BASE)
                    };
                    if !inner_only && render == Render::Split {
                        result.push_str(&position(y, 1));
                    }
                    result.push_str(&self.inner(row, BASE, *style, width));
                    if let Some(bar) = bar {
                        if render == Render::Split || inner_only {
                            result.push_str(&position(y, width + 1));
                        }
                        if !inner_only || render == Render::Full {
                            result.push_str(&bar.rows[index]);
                        }
                    }
                    if (inner_only && (bar.is_none() || render == Render::Full))
                        || (!inner_only && render == Render::Split)
                    {
                        result.push_str(&position(y, self.width - 1));
                    }
                    if !inner_only {
                        result.push_str(&blanks(1, BASE));
                    }
                    result
                } else {
                    let mut result = position(y, 0) + &blanks(1, BASE) + &blanks(width, BASE);
                    if !inner_only {
                        result.push_str(&blanks(1, BASE));
                    }
                    result
                }
            })
            .collect()
    }

    fn full_body(&self, render: Render) -> Vec<String> {
        let mut body = self.list_region(render);
        body.extend(self.border());
        body.extend(self.detail_region(
            render,
            false,
            self.footer_start().saturating_sub(self.detail_start()),
        ));
        body
    }

    fn full(&self, render: Render) -> Vec<String> {
        let mut screen = self.top_region();
        screen.extend(self.full_body(render));
        screen.extend(self.footer_region());
        screen
    }
}

fn option(run: &TextRun, width: usize, selected: bool) -> String {
    let (status, style) = run.status();
    let original = screen_text(&run.name);
    let label = format!(" · {status}");
    let (name, label) = if original.width() + label.width() > width && width > 0 {
        if original.width() >= width {
            (format!("{}…", clip(&original, width - 1)), String::new())
        } else {
            let max = width - original.width() - 1;
            (original, format!("{}…", clip(&label, max)))
        }
    } else {
        (original, label)
    };
    let bg = if selected { SELECTED } else { OPTION };
    let fg = if selected { SELECTED_TEXT } else { TEXT };
    let mut row = attribute(&name, selected, Some(fg), bg);
    if !label.is_empty() {
        row.push_str(&attribute(&label, selected, Some(foreground(style)), bg));
    }
    let rest = width.saturating_sub(name.width() + label.width());
    if rest > 0 {
        row.push_str(&attribute(&" ".repeat(rest), selected, Some(fg), bg));
    }
    row
}

pub(super) struct Terminal {
    out: io::Stderr,
    pub(super) top_height: usize,
    pub(super) list_height: usize,
    previous: Option<Draw>,
    has_scrolled: bool,
    quit_notice: Option<Instant>,
}

impl Terminal {
    pub(super) fn open() -> io::Result<Self> {
        let input = io::stdin().as_raw_fd();
        let output_flags = terminal_attributes(input).map(|attrs| attrs.c_oflag);
        terminal::enable_raw_mode()?;
        let mut terminal = Self {
            out: io::stderr(),
            top_height: 0,
            list_height: 0,
            previous: None,
            has_scrolled: false,
            quit_notice: None,
        };
        // Keep the terminal's existing output translation (usually LF to
        // CRLF). The watcher changes input and cursor handling only.
        if let Some(flags) = output_flags
            && let Some(mut raw) = terminal_attributes(input)
        {
            raw.c_oflag = flags;
            // SAFETY: input is borrowed from stdin and raw is initialized by
            // tcgetattr. Crossterm restores the original settings on drop.
            unsafe { libc::tcsetattr(input, libc::TCSANOW, &raw) };
        }
        terminal.out.write_all(ENTER.as_bytes())?;
        Ok(terminal)
    }

    fn layout(&self, watcher: &mut Watcher<'_>) -> io::Result<Draw> {
        let (width, height) = super::super::terminal_size(libc::STDOUT_FILENO).unwrap_or_default();
        let dimension = |name, measured, fallback| {
            let value = std::env::var(name)
                .ok()
                .and_then(|value| value.trim().parse::<usize>().ok())
                .filter(|&value| value > 0)
                .unwrap_or(measured);
            if value == 0 { fallback } else { value }
        };
        let width = dimension("COLUMNS", width, 80).max(2);
        let height = dimension("LINES", height, 25);
        Draw::measure(width, height, watcher)
    }

    fn emit(&mut self, output: Vec<String>) -> io::Result<()> {
        if !output.is_empty() {
            self.out.write_all(output.join("\n").as_bytes())?;
            self.out.write_all(HOME.as_bytes())?;
        }
        Ok(())
    }

    fn remember(&mut self, draw: Draw) -> io::Result<()> {
        self.top_height = draw.top.len();
        self.list_height = draw.list.len();
        self.previous = Some(draw);
        self.out.flush()
    }

    pub(super) fn mount(&mut self, watcher: &mut Watcher<'_>) -> io::Result<()> {
        let draw = self.layout(watcher)?;
        self.emit(draw.full(Render::Initial))?;
        // Mount paints the scroll container, the status/detail content, and the
        // focused list before the initial screen-wide resize repaint.
        self.emit(draw.full_body(Render::Split))?;
        let mut content = draw.top_region();
        content.extend(draw.detail_region(Render::Split, true, 0));
        self.emit(content)?;
        let mut controls = draw.list_region(Render::Split);
        if draw.detail_bar.is_some() {
            controls.extend(draw.border());
            controls.extend(draw.detail_region(Render::Split, false, 0));
        }
        controls.extend(draw.footer_region());
        self.emit(controls)?;
        self.emit(draw.full(Render::Full))?;
        self.emit(draw.list_bar_region())?;
        self.remember(draw)
    }

    pub(super) fn resize(&mut self, watcher: &mut Watcher<'_>) -> io::Result<()> {
        let draw = self.layout(watcher)?;
        if let Some(previous) = &self.previous {
            let mut before_reflow = draw.full(Render::Full);
            if previous.width < draw.width && previous.list_bar.is_none() && draw.list_bar.is_none()
            {
                for (index, row) in previous.list.iter().take(draw.list.len()).enumerate() {
                    let y = draw.list_start() + index;
                    before_reflow[y] =
                        position(y, 0) + row + &blanks(draw.width - previous.width, OPTION);
                }
            }
            self.emit(before_reflow)?;
        }
        self.emit(draw.full(Render::Full))?;
        self.emit(draw.full(Render::Split))?;
        self.remember(draw)
    }

    pub(super) fn refresh(&mut self, watcher: &mut Watcher<'_>, _manual: bool) -> io::Result<()> {
        let draw = self.layout(watcher)?;
        let previous = self.previous.as_ref().expect("watcher has mounted");
        let old_details = previous.details.len();
        let relayout = draw.detail_start() != previous.detail_start()
            || draw.footer_start() != previous.footer_start();
        if relayout {
            self.emit(draw.full(Render::Full))?;
        } else {
            let mut rows = draw.top_region();
            if previous.list != draw.list {
                rows.extend(draw.list_region(Render::Split));
            }
            rows.extend(draw.detail_region(Render::Split, true, old_details));
            self.emit(rows)?;
        }
        self.remember(draw)
    }

    pub(super) fn select(
        &mut self,
        watcher: &mut Watcher<'_>,
        selection_changed: bool,
    ) -> io::Result<()> {
        let draw = self.layout(watcher)?;
        let previous = self.previous.as_ref().expect("watcher has mounted");
        let old_details = previous.details.len();
        let changing_scroll_bar = previous.detail_bar.is_some() != draw.detail_bar.is_some();
        let mut rows = draw.top_region();
        let separate_repaint = if changing_scroll_bar {
            rows.extend(draw.border());
            let updated_content = if previous.detail_bar.is_some() {
                let width = draw.width.saturating_sub(2 + BAR_WIDTH);
                watcher
                    .detail()?
                    .into_iter()
                    .flat_map(move |(style, row)| {
                        wrap(&row, width)
                            .into_iter()
                            .map(move |line| (style, screen_text(&line)))
                    })
                    .collect::<Vec<_>>()
            } else {
                draw.initial_details.clone()
            };
            rows.extend(draw.draw_details(
                Render::Split,
                false,
                old_details,
                previous.detail_bar.as_ref(),
                &updated_content,
            ));
            let mut body = draw.border();
            body.extend(draw.detail_region(Render::Split, false, old_details));
            body
        } else {
            rows.extend(draw.detail_region(Render::Split, true, old_details));
            draw.detail_region(Render::Split, true, 0)
        };
        if selection_changed {
            self.emit(draw.list_region(Render::Split))?;
        }
        self.emit(rows)?;
        if selection_changed {
            self.emit(separate_repaint.clone())?;
            if changing_scroll_bar {
                self.emit(separate_repaint)?;
            }
        }
        self.remember(draw)
    }

    pub(super) fn scroll(&mut self, watcher: &mut Watcher<'_>) -> io::Result<()> {
        let draw = self.layout(watcher)?;
        let previous = self.previous.as_ref().expect("watcher has mounted");
        if previous.details != draw.details {
            let rows = if self.has_scrolled {
                draw.detail_region(Render::Full, true, previous.details.len())
            } else {
                self.has_scrolled = true;
                draw.full(Render::Full)
            };
            self.emit(rows)?;
        }
        self.remember(draw)
    }

    pub(super) fn notify_exit(&mut self) -> io::Result<()> {
        let draw = self.previous.as_ref().expect("watcher has mounted");
        let width = 60.min(draw.width.saturating_sub(2) / 2);
        if width < 4 {
            return Ok(());
        }
        let x = draw.width - 2 - width;
        let bg = "52;63;73";
        let border = attribute("▌", false, Some("78;191;113"), bg);
        let inner = width - 3;
        let empty = border.clone() + &blanks(width - 1, bg);
        let mut toast = vec![empty.clone()];
        for row in wrap("Do you want to quit?", inner) {
            let row = row.trim_end();
            toast.push(
                border.clone()
                    + &blanks(1, bg)
                    + &attribute(row, true, Some("138;212;161"), bg)
                    + &blanks(inner.saturating_sub(row.width()), bg)
                    + &blanks(1, bg),
            );
        }
        for row in wrap("Press ctrl+q to quit the app", inner) {
            let row = row.trim_end();
            let body = if let Some((before, after)) = row.split_once("ctrl+q") {
                attribute(before, false, Some(TEXT), bg)
                    + &attribute("ctrl+q", true, Some(TEXT), bg)
                    + &attribute(after, false, Some(TEXT), bg)
            } else {
                attribute(row, false, Some(TEXT), bg)
            };
            toast.push(
                border.clone()
                    + &blanks(1, bg)
                    + &body
                    + &blanks(inner.saturating_sub(row.width()), bg)
                    + &blanks(1, bg),
            );
        }
        toast.push(empty);
        let y = draw.height.saturating_sub(1 + toast.len());
        let rows: Vec<_> = toast
            .into_iter()
            .take(draw.height.saturating_sub(1))
            .enumerate()
            .map(|(row, text)| position(y + row, x) + &text + &position(y + row, x + width))
            .collect();
        self.emit(rows.clone())?;
        self.emit(rows)?;
        self.quit_notice = Some(Instant::now());
        self.out.flush()
    }

    pub(super) fn expire_notice(&mut self) -> io::Result<()> {
        if self
            .quit_notice
            .is_some_and(|shown| shown.elapsed() >= Duration::from_secs(5))
        {
            self.quit_notice = None;
            if let Some(draw) = &self.previous {
                self.emit(draw.full(Render::Full))?;
                self.out.flush()?;
            }
        }
        Ok(())
    }
}

fn terminal_attributes(fd: std::os::fd::RawFd) -> Option<libc::termios> {
    let mut attributes = MaybeUninit::uninit();
    // SAFETY: tcgetattr writes exactly one termios value when it succeeds.
    unsafe { (libc::tcgetattr(fd, attributes.as_mut_ptr()) == 0).then(|| attributes.assume_init()) }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.out.write_all(EXIT.as_bytes());
        let _ = self.out.flush();
        let _ = terminal::disable_raw_mode();
    }
}
