//! Terminal colors, Unicode cell measurements and the alternate screen for the run watcher.

pub(crate) mod text;

use crossterm::{
    style::{Color, SetBackgroundColor, SetForegroundColor},
    terminal,
};
use std::io::{self, Write as _};
pub(crate) use text::cell_prefix;

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

/// A scroll thumb positioned in eighths of a character cell; partial cells get end caps.
pub(crate) enum ScrollRow {
    Track,
    Leading,
    Thumb,
    Trailing,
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
        if row == self.start / 8 && !self.start.is_multiple_of(8) {
            ScrollRow::Leading
        } else if (self.start / 8..self.end / 8).contains(&row) {
            ScrollRow::Thumb
        } else if row == self.end / 8 && !self.end.is_multiple_of(8) {
            ScrollRow::Trailing
        } else {
            ScrollRow::Track
        }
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
pub(crate) const ERROR: Color = rgb(247, 152, 151);

const ENTER_SCREEN: &str = concat!(
    "\x1b[?1049h",                       // alternate screen
    "\x1b[?1000h\x1b[?1015h\x1b[?1006h", // mouse clicks and wheel
    "\x1b[?25l\x1b[?1004h",              // hide the cursor, enable focus reports
    "\x1b[>25u",                         // keyboard protocol
    "\x1b[?2004h\x1b[?7l",               // bracketed paste, disable line wrapping
);
const EXIT_SCREEN: &str = concat!(
    "\x1b[?2026l",
    "\x1b[?2004l\x1b[?7h",
    "\x1b[?1000l\x1b[?1015l\x1b[?1006l",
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

    #[test]
    fn watcher_colors_keep_contrast_at_every_color_depth() {
        let pairs = [
            (LIGHT, BACKGROUND),
            (LIGHT, SURFACE),
            (MUTED, SURFACE),
            (MUTED, FOCUS),
            (MINT, BACKGROUND),
            (MINT, FOCUS),
            (AMBER, SURFACE),
            (ERROR, BACKGROUND),
            (ERROR, SURFACE),
            (ERROR, FOCUS),
            (INK, PAPER),
            (PAPER_MUTED, PAPER),
        ];
        for depth in [
            ColorDepth::True,
            ColorDepth::Indexed,
            ColorDepth::Standard,
            ColorDepth::Windows,
        ] {
            for monochrome in [false, true] {
                let colors = Palette { depth, monochrome };
                for (foreground, background) in pairs {
                    let (ink, surface) = colors.resolve(foreground, background);
                    let ratio = contrast(
                        colors.channels(ink).unwrap(),
                        colors.channels(surface).unwrap(),
                    );
                    assert!(
                        ratio >= 4.5,
                        "{depth:?} grayscale={monochrome}: {foreground:?} on {background:?} ({ratio:.2}:1)"
                    );
                }
                let [ink, surface] = colors.parameters(LIGHT, BACKGROUND);
                assert!(ink.is_some() && surface.is_some());
            }
        }
    }
}
