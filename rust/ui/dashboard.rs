//! Run dashboard panels, score display, and navigation.

fn parameter_name<'a>(id: &str, label: &'a str) -> &'a str {
    match id {
        "rule_of_three" => "No filler to make groups of three",
        "list_overuse" => "Keep connected ideas together",
        "paragraph_uniformity" => "Varied paragraph structure",
        "bold_leadin" => "No added bold labels",
        "bold_emphasis" => "Bold and italics serve a purpose",
        "heading_style" => "Simple headings where needed",
        "format_mismatch" => "Formatting fits the type of text",
        "stock" => "Specific words that fit the text",
        "plain" => "Clear and precise words",
        "copula_avoid" => "Use simple words like is, are or has",
        "participle" => "Sentence endings add useful information",
        "both_sides" => "No invented counterpoints",
        "challenges_formula" => "No filler about overcoming challenges",
        "enumeration_scaffold" => "Sequence words mark a real sequence",
        "transition_overuse" => "Transitions connect ideas",
        "urgency_frame" => "No invented urgency",
        "reader_address" => "No scripted comments to readers",
        "positive_skew" => "Keep the original risks and limits",
        "generic_content" => "Keep specific details",
        "chatbot" => "No chatbot filler",
        "meta" => "Guide the reader when needed",
        "throat" => "Start with the point",
        "closer" => "End with useful information",
        "section_summary" => "No repeated points within the text",
        "paragraph_wrapup" => "No repeated points at paragraph ends",
        "puffery" => "Support claims of importance",
        "pep" => "Tone fits the reader and the text",
        "voice" => "Keep a consistent voice",
        "faithful" => "Keep the original meaning",
        _ => label,
    }
}

use super::dialog::Menu;
use super::policy::{Parameter, parameters as active_parameters};
use super::terminal::{
    BACKGROUND, Frame, GREEN, LIGHT, MUTED, NORMAL, RED, Style, YELLOW, width, wrap,
};
use crate::preservation::word_count;
use crate::{
    engine::{Candidate, RunState, Snapshot},
    providers,
};
use crossterm::event::{KeyCode, KeyEvent};
use crossterm::style::Color;
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;
use std::time::{SystemTime, UNIX_EPOCH};
use unicode_width::UnicodeWidthChar;

const RICH_WHITE: Color = Color::Rgb {
    r: 196,
    g: 197,
    b: 181,
};
const RICH_LINK: Color = Color::Rgb {
    r: 175,
    g: 199,
    b: 222,
};
const RICH_GOOD: Color = Color::Rgb {
    r: 135,
    g: 215,
    b: 135,
};
const RICH_WARN: Color = Color::Rgb {
    r: 255,
    g: 215,
    b: 95,
};
const RICH_BAD: Color = Color::Rgb {
    r: 255,
    g: 107,
    b: 107,
};
const RICH_CYAN: Color = Color::Rgb {
    r: 88,
    g: 209,
    b: 235,
};
const ACCENT: Color = Color::Rgb {
    r: 229,
    g: 81,
    b: 186,
};
const GREY_50: Color = Color::Rgb {
    r: 128,
    g: 128,
    b: 128,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Result,
    Overview,
    Summary,
    Units,
    Text,
    Parameters,
    Lanes,
    Funnel,
    Writers,
    Log,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::Result => "Run result",
            Self::Overview => "Overview",
            Self::Summary => "Run summary",
            Self::Units => "Units",
            Self::Text => "Text and changes",
            Self::Parameters => "Parameters",
            Self::Lanes => "Writers at work",
            Self::Funnel => "Try progress",
            Self::Writers => "Writer statistics",
            Self::Log => "Log",
        }
    }
}

const SECTIONS: &[Section] = &[
    Section::Result,
    Section::Overview,
    Section::Summary,
    Section::Units,
    Section::Text,
    Section::Parameters,
    Section::Lanes,
    Section::Funnel,
    Section::Writers,
    Section::Log,
];

#[derive(Clone, Copy)]
pub enum Action {
    None,
    Sections,
    Guide,
    Copy,
    Save,
    Reuse,
    Back,
    Stop,
    Abort,
    Best,
    Compare,
    Spotlight(isize),
    Unit(usize),
    Section(Section),
}

type Line = Vec<(String, Style)>;

fn text(text: impl Into<String>, style: Style) -> Line {
    vec![(text.into(), style)]
}

#[derive(Default)]
pub struct Dashboard {
    section: Option<Section>,
    scroll: usize,
    hits: Vec<(usize, Range<usize>, Action)>,
    log_rows: Vec<Option<LogLocation>>,
}

impl Dashboard {
    pub fn finish(&mut self) -> bool {
        if self.section.is_none() && self.scroll == 0 {
            self.open(Section::Result);
            true
        } else {
            false
        }
    }

    pub fn open(&mut self, section: Section) {
        self.section = (section != Section::Overview).then_some(section);
        self.scroll = 0;
        self.log_rows.clear();
    }

    pub fn scroll(&mut self, count: isize) {
        self.scroll = self.scroll.saturating_add_signed(count);
    }

    pub fn click(&self, x: usize, y: usize) -> Action {
        self.hits
            .iter()
            .find_map(|(row, range, action)| (*row == y && range.contains(&x)).then_some(*action))
            .unwrap_or(Action::None)
    }

    pub fn key(&mut self, key: KeyEvent, height: usize, state: &RunState, alive: bool) -> Action {
        let snapshot = state.snapshot();
        match key.code {
            KeyCode::Esc => self.open(Section::Overview),
            KeyCode::Up => self.scroll(-1),
            KeyCode::Down => self.scroll(1),
            KeyCode::PageUp => self.scroll(-(height.saturating_sub(3) as isize)),
            KeyCode::PageDown => self.scroll(height.saturating_sub(3) as isize),
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = usize::MAX,
            KeyCode::F(1) => return Action::Guide,
            KeyCode::Char('g') => return Action::Sections,
            KeyCode::Char('s' | 'q') if !alive => return Action::Back,
            KeyCode::Char('s' | 'q') if snapshot.stop_requested => return Action::Abort,
            KeyCode::Char('s' | 'q') => return Action::Stop,
            KeyCode::Char('x') if alive => return Action::Abort,
            KeyCode::Char('c') if !alive => return Action::Copy,
            KeyCode::Char('w') if !alive => return Action::Save,
            KeyCode::Char('u') if !alive => return Action::Reuse,
            KeyCode::Char('b') if !alive => return Action::Back,
            KeyCode::Char('t') => return Action::Best,
            KeyCode::Char('v') => return Action::Compare,
            KeyCode::Right => return Action::Spotlight(1),
            KeyCode::Left => return Action::Spotlight(-1),
            KeyCode::Char(key @ ('[' | ']')) if snapshot.units.len() > 1 => {
                let n = snapshot.units.len();
                let current = current_unit(&snapshot).map_or(snapshot.lead, |(i, _)| i);
                let delta = if key == '[' { n - 1 } else { 1 };
                state.set_view(Some((current + delta) % n));
                state.set_spotlight(None);
                self.open(Section::Text);
            }
            KeyCode::Char(digit) if digit.is_ascii_digit() => {
                let n = digit.to_digit(10).unwrap_or_default() as usize;
                if n <= snapshot.units.len() {
                    state.set_view(n.checked_sub(1));
                    state.set_spotlight(None);
                    self.open(Section::Text);
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn apply(&mut self, action: Action, state: &RunState, alive: bool) {
        let snapshot = state.snapshot();
        match action {
            Action::Section(section) => self.open(section),
            Action::Unit(index) if index < snapshot.units.len() => {
                state.set_view(Some(index));
                state.set_spotlight(None);
                self.open(Section::Text);
            }
            Action::Best if alive => {
                state.set_spotlight(None);
                state.set_diff_mode("clean");
                self.open(Section::Text);
            }
            Action::Best => self.open(Section::Result),
            Action::Compare
                if self.section == Some(Section::Result) || snapshot.spotlight.is_none() =>
            {
                let mode = match snapshot.diff_mode.as_str() {
                    "source" => "latest",
                    "latest" if self.section != Some(Section::Result) => "clean",
                    _ => "source",
                };
                if self.section == Some(Section::Result) {
                    state.set_spotlight(None);
                }
                state.set_diff_mode(mode);
                self.open(Section::Text);
            }
            Action::Spotlight(step) if !snapshot.cands.is_empty() => {
                let current = snapshot
                    .spotlight
                    .filter(|&i| i < snapshot.cands.len())
                    .map_or(0, |i| i + 1);
                let next = (current as isize + step).rem_euclid(snapshot.cands.len() as isize + 1)
                    as usize;
                state.set_spotlight(next.checked_sub(1));
                self.open(Section::Text);
            }
            Action::Stop if alive && !snapshot.stop_requested => {
                state.request_stop();
                state.log(
                    "The app will finish this round and then stop. Press x to stop now.",
                    "yellow",
                );
            }
            Action::Abort if alive && !snapshot.abort_requested => {
                state.request_abort();
                state.log("Stopping now. The app discards tries that have not finished and then writes the report.", "yellow");
            }
            _ => {}
        }
    }

    pub fn menu(&self, snapshot: &Snapshot, alive: bool) -> Menu<Action> {
        let selected = self.section.unwrap_or(Section::Overview);
        let mut rows = Vec::new();
        let mut cursor = 0;
        for &section in SECTIONS {
            if (section == Section::Result && alive)
                || (section == Section::Units && snapshot.units.len() < 2)
            {
                continue;
            }
            if section == selected {
                cursor = rows.len();
            }
            rows.push((section.label().into(), Some(Action::Section(section))));
        }
        rows.push(("F1  How to use the app".into(), Some(Action::Guide)));
        rows.push(("Actions".into(), None));
        if selected == Section::Log {
            rows.push((
                "Home  Latest events".into(),
                Some(Action::Section(Section::Log)),
            ));
        }
        if alive {
            if !snapshot.stop_requested {
                rows.push(("s  Stop after this round".into(), Some(Action::Stop)));
            }
            if !snapshot.abort_requested {
                rows.push(("x  Stop now".into(), Some(Action::Abort)));
            }
        } else {
            rows.extend([
                ("c  Copy result".into(), Some(Action::Copy)),
                ("w  Save result".into(), Some(Action::Save)),
                ("u  Use result as input".into(), Some(Action::Reuse)),
                ("b  Back to setup".into(), Some(Action::Back)),
            ]);
        }
        rows.push((
            if alive {
                "t  Read best text".into()
            } else {
                "t  View result".into()
            },
            Some(Action::Best),
        ));
        if selected == Section::Result || snapshot.spotlight.is_none() {
            rows.push((
                if selected == Section::Result {
                    "v  Compare text".into()
                } else {
                    "v  Change text view".into()
                },
                Some(Action::Compare),
            ));
        }
        if !snapshot.cands.is_empty() {
            rows.push(("→  Next try".into(), Some(Action::Spotlight(1))));
            rows.push(("←  Previous try".into(), Some(Action::Spotlight(-1))));
        }
        Menu::new("Sections and keys", rows, cursor)
    }

    pub fn render(&mut self, frame: &mut Frame, st: &Snapshot, alive: bool, result: &str) {
        let header = usize::from(frame.height >= 8);
        let foot = frame.height.saturating_sub(1);
        if header > 0 {
            super::setup::setup_layout::header(frame, "Run dashboard");
        }
        let width = frame.width.saturating_sub(1);
        let available = foot.saturating_sub(header);
        self.hits.clear();
        for y in header..foot {
            frame.fill(width, y, 1, 1, Style::new(Color::Reset, BACKGROUND));
            frame.widget_boundary(width, y);
        }
        if self.section == Some(Section::Log) {
            let position = (self.scroll > 0)
                .then(|| self.log_rows.get(self.scroll).cloned().flatten())
                .flatten();
            let mut lines = vec![None];
            let inner = if width < 28 {
                width
            } else {
                width.saturating_sub(4)
            };
            lines.extend(
                log_content(st, inner, false)
                    .into_iter()
                    .map(|(_, anchor)| anchor),
            );
            if width >= 28 {
                lines.push(None);
            }
            if let Some(position) = position {
                self.scroll = lines
                    .iter()
                    .position(|item| item.as_ref() == Some(&position))
                    .unwrap_or_else(|| lines.len().saturating_sub(available));
            }
            self.log_rows = lines;
        }
        let (top, columns) = if let Some(section) = self.section {
            (
                Vec::new(),
                vec![(width, panel(section, st, result, width, false, alive))],
            )
        } else if width < 28 || available < 6 {
            (Vec::new(), vec![(width, compact(st, width, alive))])
        } else {
            let short = available < 36 || width < 110;
            let mut top = if short {
                compact(st, width, alive)
            } else {
                let mut rows = Vec::new();
                summary(&mut rows, st, width, true);
                if let Some((_, action)) = rows.first_mut() {
                    *action = Some(Action::Section(Section::Summary));
                }
                rows
            };
            let fit = available >= 36 && (width >= 190 || (st.units.len() > 1 && width >= 160));
            if st.units.len() > 1 {
                let mut cards = panel(Section::Units, st, result, width, true, alive);
                if fit && cards.len() > available / 5 {
                    cards.truncate(available / 5 - 1);
                    cards.push((
                        text(
                            format!("All {} parts ↗", st.units.len()),
                            NORMAL.underline(),
                        ),
                        Some(Action::Section(Section::Units)),
                    ));
                }
                top.extend(cards);
            }
            push(&mut top, "", NORMAL);
            let block_height = available.saturating_sub(top.len() + 1);
            let tracks = overview_tracks(width);
            let anchor_outcomes = tracks.len() == 3 && available < 48;
            let columns = tracks
                .into_iter()
                .map(|(w, sections)| {
                    let mut blocks: Vec<_> = sections
                        .iter()
                        .map(|&section| (section, panel(section, st, result, w, true, alive)))
                        .collect();
                    let n_panels = blocks.len();
                    let mut pad = 0;
                    if fit {
                        pad = fit_panels(
                            &mut blocks,
                            st,
                            w,
                            block_height.saturating_sub(n_panels.saturating_sub(1)),
                        );
                    }
                    let mut column = Vec::new();
                    for (section, block) in blocks {
                        if !column.is_empty() {
                            push(&mut column, "", NORMAL);
                        }
                        if anchor_outcomes && section == Section::Funnel {
                            for _ in 0..pad {
                                push(&mut column, "", NORMAL);
                            }
                        }
                        column.extend(block);
                    }
                    (w, column)
                })
                .collect();
            (top, columns)
        };
        let max_height = top.len()
            + columns
                .iter()
                .map(|(_, column)| column.len())
                .max()
                .unwrap_or(0);
        self.scroll = self.scroll.min(max_height.saturating_sub(available));
        for (row, entry) in top.iter().skip(self.scroll).take(available).enumerate() {
            self.draw_line(frame, header + row, 0, width, entry);
        }
        let rows_above = top.len().saturating_sub(self.scroll);
        let skip = self.scroll.saturating_sub(top.len());
        let mut left = 0;
        for (w, rows) in columns {
            for (row, entry) in rows
                .iter()
                .skip(skip)
                .take(available.saturating_sub(rows_above))
                .enumerate()
            {
                self.draw_line(frame, header + rows_above + row, left, w, entry);
            }
            left += w + 2;
        }
        if frame.height > 0 {
            self.footer(frame, st, alive, foot);
        }
    }

    fn draw_line(
        &mut self,
        frame: &mut Frame,
        y: usize,
        left: usize,
        w: usize,
        entry: &(Line, Option<Action>),
    ) {
        let (line, action) = entry;
        let mut x = left;
        for (segment, style) in line {
            let remaining = (left + w).saturating_sub(x);
            if remaining == 0 {
                break;
            }
            frame.text(x, y, segment, remaining, *style);
            frame.segment(x, y);
            let len = width(segment);
            if self.section == Some(Section::Result) && style.underline {
                let action = match segment.as_str() {
                    "c Copy result" => Some(Action::Copy),
                    "w Save result" => Some(Action::Save),
                    "u Use result as input" => Some(Action::Reuse),
                    "b Back to setup" => Some(Action::Back),
                    "v Compare text" => Some(Action::Compare),
                    "Run summary and reason" => Some(Action::Section(Section::Summary)),
                    _ => None,
                };
                if let Some(action) = action {
                    self.hits.push((y, x..x + len, action));
                }
            }
            x += len;
        }
        if let Some(action) = action {
            self.hits.push((y, left..left + w, *action));
        }
    }

    fn footer(&mut self, frame: &mut Frame, st: &Snapshot, alive: bool, foot: usize) {
        let width = frame.width;
        let footer = Style::new(
            Color::Rgb {
                r: 225,
                g: 225,
                b: 225,
            },
            super::terminal::SURFACE,
        );
        frame.fill(0, foot, width, 1, Style::new(Color::Reset, footer.bg));
        let wide = width >= 66;
        let mut keys = vec![(
            if wide {
                "g Sections and keys"
            } else if width >= 6 {
                "g Menu"
            } else {
                "g"
            },
            Some(Action::Sections),
        )];
        if !alive {
            if self.section != Some(Section::Result) {
                keys.push((
                    if wide { "t View result" } else { "t Result" },
                    Some(Action::Best),
                ));
            }
            keys.push((
                if wide { "c Copy result" } else { "c Copy" },
                Some(Action::Copy),
            ));
            keys.push((
                if wide { "w Save result" } else { "w Save" },
                Some(Action::Save),
            ));
        }
        if self.section.is_some() {
            keys.push((
                if width >= 20 {
                    "Esc Overview"
                } else {
                    "Esc Back"
                },
                Some(Action::Section(Section::Overview)),
            ));
        }
        keys.push(("↑↓ Scroll", None));
        if self.section == Some(Section::Log) {
            keys.push((
                if wide {
                    "Home Latest events"
                } else {
                    "Home Latest"
                },
                Some(Action::Section(Section::Log)),
            ));
        }
        if alive && !st.abort_requested {
            keys.push(if st.stop_requested {
                ("x Stop now", Some(Action::Abort))
            } else {
                ("s Stop after round", Some(Action::Stop))
            });
        }
        if width >= 72 && alive {
            keys.push(("t Read best text", Some(Action::Best)));
        }
        let mut x = 0;
        for (label, action) in keys {
            let len = super::terminal::width(label);
            if x + len > width {
                continue;
            }
            if x > 0 {
                frame.text(x - 2, foot, "  ", 2, footer);
            }
            frame.text(
                x,
                foot,
                label,
                len,
                if action.is_some() {
                    footer.underline()
                } else {
                    footer
                },
            );
            if let Some(action) = action {
                self.hits.push((foot, x..x + len, action));
            }
            x += len + 2;
        }
    }
}

type Panel = Vec<(Line, Option<Action>)>;

fn push(rows: &mut Panel, value: impl Into<String>, style: Style) {
    rows.push((text(value, style), None));
}

fn add_wrapped(rows: &mut Panel, value: &str, columns: usize, style: Style) {
    for line in wrap(value, columns) {
        push(rows, line, style);
    }
}

fn overview_tracks(w: usize) -> Vec<(usize, &'static [Section])> {
    use Section::{Funnel, Lanes, Log, Parameters, Text, Writers};
    if w >= 335 {
        let usable = w - 6;
        let read = 78;
        let checks = 114.min((usable - read) / 3);
        let events = 100.min((usable - read - checks) / 2);
        vec![
            (read, &[Text]),
            (checks, &[Parameters]),
            (usable - read - checks - events, &[Lanes, Writers]),
            (events, &[Funnel, Log]),
        ]
    } else if w >= 200 {
        let usable = w - 4;
        let read = 78.min(usable / 3);
        let checks = 108.min((usable - read) / 2);
        vec![
            (read, &[Text, Log]),
            (checks, &[Parameters]),
            (usable - read - checks, &[Lanes, Writers, Funnel]),
        ]
    } else if w >= 102 {
        let usable = w - 2;
        let read = 78.min(usable / 2);
        vec![
            (read, &[Text, Funnel, Log]),
            (usable - read, &[Parameters, Lanes, Writers]),
        ]
    } else {
        vec![(w, &[Text, Parameters, Lanes, Funnel, Writers, Log])]
    }
}

fn fit_panels(panels: &mut [(Section, Panel)], st: &Snapshot, w: usize, room: usize) -> usize {
    let mut sizes: Vec<_> = panels.iter().map(|(_, rows)| rows.len().min(4)).collect();
    let mut left = room.saturating_sub(sizes.iter().sum());
    let mut order: Vec<_> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| panels[i].1.len() - sizes[i]);
    for index in order {
        let grab = left.min(panels[index].1.len() - sizes[index]);
        sizes[index] += grab;
        left -= grab;
    }
    for ((section, rows), size) in panels.iter_mut().zip(sizes) {
        if rows.len() <= size {
            continue;
        }
        let label = match section {
            Section::Parameters => format!("All {} scores", active_parameters(st).len()),
            Section::Lanes => format!("All {} tries", st.cands.len()),
            Section::Log => format!("All {} events", st.logq.len()),
            Section::Writers => format!("All {} writers", st.model_stats.len()),
            Section::Text => "Full text and changes".into(),
            Section::Funnel => "Full try progress".into(),
            _ => section.label().into(),
        };
        rows.truncate(size.saturating_sub(1));
        for line in wrap(&format!("{label} ↗"), w).into_iter().take(1) {
            rows.push((
                text(line, NORMAL.underline()),
                Some(Action::Section(*section)),
            ));
        }
    }
    left
}

fn panel(
    section: Section,
    st: &Snapshot,
    result: &str,
    w: usize,
    overview: bool,
    alive: bool,
) -> Panel {
    let narrow = w < 28;
    let inner = if overview || narrow {
        w
    } else {
        w.saturating_sub(4)
    };
    let mut rows = Vec::new();
    match section {
        Section::Summary => summary(&mut rows, st, inner, overview),
        Section::Units => units(&mut rows, st, inner, overview),
        Section::Text => draft(&mut rows, st, inner, overview),
        Section::Parameters => parameters(&mut rows, st, inner, overview && w < 105),
        Section::Lanes => lanes(&mut rows, st, inner, overview),
        Section::Funnel => funnel(&mut rows, st, inner, overview),
        Section::Writers => writers(&mut rows, st, inner, overview),
        Section::Log => logs(&mut rows, st, inner, overview),
        Section::Result => returned(&mut rows, st, result, inner, alive),
        Section::Overview => {}
    }
    let label = panel_label(section, st);
    if overview || narrow {
        let mut header = text(&label, NORMAL.bold().underline());
        let rule = w.saturating_sub(width(&label) + 2);
        if overview && rule > 3 {
            header.push(("  ".into(), NORMAL));
            header.push((
                "─".repeat(rule),
                Style::new(
                    crossterm::style::Color::Rgb {
                        r: 65,
                        g: 74,
                        b: 81,
                    },
                    BACKGROUND,
                ),
            ));
        }
        rows.insert(0, (header, Some(Action::Section(section))));
        return rows;
    }
    let foreground = match section {
        Section::Result if st.status == "error" || st.outcome_code == "FAIL" => RICH_BAD,
        Section::Result if st.success => RICH_GOOD,
        Section::Result if st.outcome_code == "NO_EDITABLE_CONTENT" => RICH_WHITE,
        Section::Result => RICH_WARN,
        Section::Lanes | Section::Funnel => ACCENT,
        Section::Parameters | Section::Log => GREY_50,
        _ => RICH_CYAN,
    };
    let border = Style::new(foreground, BACKGROUND);
    let title_style = Style::new(RICH_WHITE, BACKGROUND).bold();
    let mut top = Vec::new();
    if width(&label) <= w - 6 {
        let title = format!(" {label} ");
        let fill = w.saturating_sub(4 + width(&title));
        top.push(("╭─".into(), border));
        top.push((title, title_style));
        top.push(("─".repeat(fill), border));
        top.push(("─╮".into(), border));
    } else {
        top.push((format!("╭{}╮", "─".repeat(w - 2)), border));
        for title in wrap(&label, inner).into_iter().rev() {
            rows.insert(0, (text(title, title_style), None));
        }
    }
    let mut bordered = vec![(top, Some(Action::Section(section)))];
    for (line, action) in rows {
        let used = line.iter().map(|(s, _)| width(s)).sum::<usize>();
        let mut pieces = vec![("│".into(), border), (" ".into(), NORMAL)];
        pieces.extend(line);
        let remaining = inner.saturating_sub(used);
        if remaining > 0 {
            pieces.push((" ".repeat(remaining), NORMAL));
        }
        pieces.push((" ".into(), NORMAL));
        pieces.push(("│".into(), border));
        bordered.push((pieces, action));
    }
    push(&mut bordered, format!("╰{}╯", "─".repeat(w - 2)), border);
    bordered
}

fn compact(st: &Snapshot, w: usize, alive: bool) -> Panel {
    let mut rows = Vec::new();
    let (status, ink) = status(st);
    let color = Style::new(ink, BACKGROUND);
    push(
        &mut rows,
        format!("{}  ·  Round {}", status, st.iteration),
        color.bold(),
    );
    let label = if alive {
        activity(st)
    } else {
        outcome(st).to_owned()
    };
    add_wrapped(&mut rows, &label, w, NORMAL);
    let mut draft_rows = Vec::new();
    draft(&mut draft_rows, st, w, true);
    let budget = 5;
    if draft_rows.len() > budget {
        let end = draft_rows.split_off(draft_rows.len() - 2);
        draft_rows.truncate(budget - 3);
        draft_rows.push((text("…", NORMAL), None));
        draft_rows.extend(end);
    }
    rows.push((
        text("Text and changes", NORMAL.underline().bold()),
        Some(Action::Section(Section::Text)),
    ));
    rows.extend(draft_rows);
    let values = selected_scores(st);
    let (passing, needed) = score_count(st, &values);
    rows.push((
        text(
            format!("Parameters · {passing}/{needed} pass"),
            NORMAL.underline().bold(),
        ),
        Some(Action::Section(Section::Parameters)),
    ));
    if let Some(try_) = st.cands.last() {
        let label = format!(
            "Try {} · {} · {}",
            try_.k + 1,
            providers::short(&try_.model),
            try_status(&try_.status)
        );
        rows.push((text(label, NORMAL), Some(Action::Section(Section::Lanes))));
    }
    if let Some((at, message, _)) = st.logq.back() {
        rows.push((
            text(format!("Log · {} {message}", mmss(*at)), NORMAL.underline()),
            Some(Action::Section(Section::Log)),
        ));
    }
    rows
}

fn status(st: &Snapshot) -> (&'static str, crossterm::style::Color) {
    match st.status.as_str() {
        "error" => ("Run ended with an error", RED),
        "stopped" => ("Run stopped", YELLOW),
        "done" => ("Run finished", if st.success { GREEN } else { YELLOW }),
        _ if st.abort_requested => ("Stopping now", YELLOW),
        _ if st.stop_requested => ("Stopping after this round", YELLOW),
        "starting" => ("Starting the run", LIGHT),
        _ => ("Run in progress", LIGHT),
    }
}

fn activity(st: &Snapshot) -> String {
    match st.phase.as_str() {
        "scoring the input" => "Scoring the input text".into(),
        "verifying the assembled document" => {
            "Running final validation on the full document".into()
        }
        "searching on after final validation" => {
            "Continuing the search after final validation".into()
        }
        "running" | "starting" => String::new(),
        activity if activity.starts_with(&format!("round {}:", st.iteration)) => {
            format!("{} tries this round", st.cands.len())
        }
        activity => capitalize(activity),
    }
}

fn outcome(st: &Snapshot) -> &str {
    match st.outcome_code.as_str() {
        "PASS" => "The document passed final validation.",
        "FAIL" => "Final validation found a problem.",
        "INCOMPLETE" => "Final validation could not confirm a pass.",
        "NO_EDITABLE_CONTENT" => "All content was protected. The text stayed the same.",
        _ => &st.outcome,
    }
}

fn summary(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    let (status, ink) = status(st);
    let mut title = status.to_owned();
    if st.iteration > 0 {
        title += &format!("  ·  Round {}", st.iteration);
        if let Some(maximum) = st.cfg["max_iters"].as_u64().filter(|&n| n > 0) {
            title += &format!(" of {maximum}");
        }
    }
    add_wrapped(rows, &title, w, Style::new(ink, BACKGROUND).bold());
    let activity = activity(st);
    if !activity.is_empty() {
        add_wrapped(rows, &activity, w, NORMAL);
    }
    let mut totals = format!(
        "Elapsed {}  ·  Spent ${:.3}",
        mmss(st.elapsed),
        st.cost_jev + st.cost_gen
    );
    if let Some(budget) = st.cfg["budget"].as_f64().filter(|&budget| budget > 0.0) {
        totals += &format!("  ·  Budget ${budget:.2}");
    }
    add_wrapped(rows, &totals, w, NORMAL);
    if matches!(st.status.as_str(), "done" | "stopped" | "error") {
        add_wrapped(
            rows,
            &format!("{}  {}", st.outcome_code, outcome(st)),
            w,
            Style::new(ink, BACKGROUND),
        );
        if !overview && st.outcome != outcome(st) && !st.outcome.is_empty() {
            add_wrapped(rows, &st.outcome, w, NORMAL);
        }
    }
    if !st.rounds.is_empty() {
        let history = st
            .rounds
            .iter()
            .filter_map(|round| round["n_fail"].as_u64())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" → ");
        add_wrapped(
            rows,
            &format!("Parameters below floor  {history}"),
            w,
            NORMAL,
        );
    }
    if !st.change.is_empty() {
        add_wrapped(
            rows,
            &format!("New best · {}", st.change),
            w,
            Style::new(GREEN, BACKGROUND),
        );
    }
    if !overview {
        if let Some(judge) = st.cfg["jev_model"].as_str() {
            add_wrapped(rows, &format!("Judge {judge}"), w, NORMAL);
        }
        if let Some(writers) = st.cfg["writers"].as_array() {
            for writer in writers.iter().filter_map(Value::as_str) {
                let copies = st.cfg["copies"][writer].as_u64().unwrap_or(1);
                add_wrapped(
                    rows,
                    &format!(
                        "{}{}",
                        writer,
                        if copies > 1 {
                            format!(" × {copies}")
                        } else {
                            String::new()
                        }
                    ),
                    w,
                    NORMAL,
                );
            }
        }
        add_wrapped(
            rows,
            "Writers propose edits. The judge checks meaning before it scores an edit.",
            w,
            NORMAL,
        );
    }
}

fn unit_state(unit: &Value) -> (&'static str, Color) {
    if unit["done"] == true {
        if unit["passed"] == true {
            ("Passed", RICH_GOOD)
        } else {
            ("Stopped", RICH_WARN)
        }
    } else if unit["confirmed"] == true && unit["n_fail"].as_u64() == Some(0) {
        ("Polishing after a pass", RICH_GOOD)
    } else {
        ("Searching", LIGHT)
    }
}

fn unit_scores(unit: &Value) -> HashMap<&str, f64> {
    unit["scores"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, value)| value.as_f64().map(|score| (id.as_str(), score)))
        .collect()
}

fn units(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    if !overview {
        add_wrapped(
            rows,
            "A unit is a part of your text. Select a unit or press [ or ] to switch.",
            w,
            Style::new(MUTED, BACKGROUND),
        );
    }
    let chosen = current_unit(st).map(|(i, _)| i);
    for (i, unit) in st.units.iter().enumerate() {
        if i > 0 && !overview {
            push(rows, "", NORMAL);
        }
        let name = unit["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("Part {}", i + 1), str::to_owned);
        let (state, color) = unit_state(unit);
        let source = unit["source"].as_str().unwrap_or_default();
        let content = unit["text"].as_str().unwrap_or_default();
        let scores = unit_scores(unit);
        let (pass, all) = score_count(st, &scores);
        let words = unit["words"]
            .as_u64()
            .unwrap_or_else(|| word_count(content) as u64);
        let n_live = st
            .cands
            .iter()
            .filter(|c| {
                c.unit == name
                    && in_progress(&c.status)
                    && c.status != "queued"
                    && c.ended.is_none()
            })
            .count();
        let live = if n_live == 0 {
            String::new()
        } else {
            format!(
                " · {n_live} active {}",
                if n_live == 1 { "try" } else { "tries" }
            )
        };
        let fresh = if unit["changed_at"]
            .as_f64()
            .is_some_and(|at| (0.0..12.0).contains(&(current_time() - at)))
        {
            " · Just improved"
        } else {
            ""
        };
        let selected = chosen == Some(i);
        let label = if selected {
            format!("{name} · Selected")
        } else {
            name
        };
        rows.push((
            text(label, NORMAL.bold().underline()),
            Some(Action::Unit(i)),
        ));
        add_wrapped(
            rows,
            &format!("{state}{live}{fresh}"),
            w,
            Style::new(color, BACKGROUND),
        );
        if scores.is_empty() {
            add_wrapped(rows, "Waiting for scores", w, NORMAL);
        } else {
            let mean = unit["mean"].as_f64().unwrap_or_default();
            add_wrapped(
                rows,
                &format!("{pass} of {all} parameters pass · Average score {mean:.3}"),
                w,
                NORMAL,
            );
        }
        add_wrapped(
            rows,
            &format!(
                "Words in your input {} · Words now {words}",
                word_count(source)
            ),
            w,
            NORMAL,
        );
        let (_, removed, count) = word_changes(source, content);
        let edited = if count > 0 {
            removed as f64 / count as f64 * 100.0
        } else {
            0.0
        };
        add_wrapped(
            rows,
            &format!("{edited:.0}% of the input edited"),
            w,
            Style::new(MUTED, BACKGROUND),
        );
        if !overview {
            let n_wins = unit["wins"].as_u64().unwrap_or_default();
            let mut win_line = format!("New best texts {n_wins}");
            if let Some(since) = unit["stagnant"]
                .as_u64()
                .filter(|&n| n > 0 && unit["done"] != true)
            {
                win_line += &format!(
                    " · {since} {} since a new best text",
                    if since == 1 { "round" } else { "rounds" }
                );
            }
            add_wrapped(rows, &win_line, w, Style::new(MUTED, BACKGROUND));
            if let Some(reason) = unit["why"]
                .as_str()
                .filter(|reason| !reason.is_empty() && unit["done"] == true)
            {
                add_wrapped(rows, reason, w, NORMAL);
            }
            if let Some(history) = unit["history"].as_array().filter(|h| h.len() > 1) {
                if let (Some(first), Some(last)) = (
                    history[0][0].as_u64(),
                    history[history.len() - 1][0].as_u64(),
                ) {
                    add_wrapped(
                        rows,
                        &format!("Parameters below their floors went from {first} to {last}"),
                        w,
                        Style::new(MUTED, BACKGROUND),
                    );
                }
            }
            push(rows, "", NORMAL);
            for part in styled_rows(&text(content, NORMAL), w) {
                rows.push((part, None));
            }
        } else {
            let preview = ending_excerpt(
                content.split_once('\n').map_or(content, |(first, _)| first),
                w,
            );
            add_wrapped(rows, &preview, w, NORMAL);
        }
    }
}

fn current_unit(st: &Snapshot) -> Option<(usize, &Value)> {
    if st.units.len() < 2
        || (matches!(st.status.as_str(), "done" | "stopped" | "error") && st.view.is_none())
    {
        return None;
    }
    let index = st
        .view
        .filter(|&i| i < st.units.len())
        .unwrap_or(st.lead)
        .min(st.units.len() - 1);
    Some((index, &st.units[index]))
}

fn panel_label(section: Section, st: &Snapshot) -> String {
    match section {
        Section::Log => "Run log".into(),
        Section::Text => {
            if let Some(c) = st.spotlight.and_then(|i| st.cands.get(i)) {
                return format!(
                    "try {} · {} · round {}",
                    c.k + 1,
                    providers::short(&c.model),
                    st.iteration
                );
            }
            let mode = match st.diff_mode.as_str() {
                "clean" => "Best text",
                "latest" => "Latest edit",
                _ => "Changes from your input",
            };
            match current_unit(st).and_then(|(_, unit)| unit["name"].as_str()) {
                Some(name) => format!("{name} · {mode}"),
                None => mode.into(),
            }
        }
        Section::Lanes if !st.cands.is_empty() => {
            format!("Writers at work · Round {}", st.iteration)
        }
        Section::Parameters => {
            let values = selected_scores(st);
            let (passing, total) = score_count(st, &values);
            let mut title = "Parameters".to_owned();
            if let Some(unit) = current_unit(st).and_then(|(_, unit)| unit["name"].as_str()) {
                title += &format!(" · {unit}");
            }
            if values.values().any(|&value| valid(value)) {
                title += &format!("   {passing} of {total} pass");
            }
            title
        }
        _ => section.label().into(),
    }
}

fn current_time() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn draft(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    if let Some(c) = st.spotlight.and_then(|i| st.cands.get(i)) {
        candidate(rows, c, st, w);
        return;
    }
    let selected = current_unit(st).map(|(_, unit)| unit);
    let fields = |field: &str| selected.and_then(|unit| unit[field].as_str());
    let current = fields("text").unwrap_or(&st.text);
    let source = fields("source").unwrap_or(&st.source_text);
    let previous = fields("prev_text").unwrap_or(&st.prev_text);
    let explanation = fields("change").unwrap_or_else(|| {
        if selected.is_none() || st.win["unit"].as_str() == fields("name") {
            &st.change
        } else {
            ""
        }
    });
    let done = matches!(st.status.as_str(), "done" | "stopped" | "error");
    let display = w.min(78);
    let muted = Style::new(MUTED, BACKGROUND);
    let clean = st.diff_mode == "clean";
    let latest = st.diff_mode == "latest";
    let base = if clean {
        ""
    } else if latest {
        previous
    } else {
        source
    };
    let changed = selected
        .and_then(|u| u["changed_at"].as_f64())
        .or(st.changed_at);
    let fresh = !previous.is_empty()
        && !clean
        && changed.is_some_and(|at| (0.0..12.0).contains(&(current_time() - at)));
    if !overview || w >= 56 {
        let mut controls = "v Change text view".to_owned();
        if !clean || done {
            controls += if done {
                " · t View result"
            } else {
                " · t Read best text"
            };
        }
        if selected.is_some() {
            controls += " · [ or ] Switch unit";
        }
        add_wrapped(rows, &controls, display, muted);
    }
    if latest && previous.is_empty() {
        add_wrapped(rows, "There is no new best text yet.", display, muted);
    }
    if !base.is_empty() && !current.is_empty() && base != current {
        comparison_legend(rows, display, fresh);
    }
    if !explanation.is_empty() && (current != source || !previous.is_empty() && current != previous)
    {
        let scope = if selected.is_none() {
            st.win["unit"]
                .as_str()
                .filter(|unit| !unit.is_empty())
                .map_or(String::new(), |unit| format!(" for {unit}"))
        } else {
            String::new()
        };
        add_wrapped(
            rows,
            &format!("Why the writer edited this{scope}  {explanation}"),
            display,
            NORMAL,
        );
    }
    push(rows, "", NORMAL);
    if current.is_empty() {
        add_wrapped(rows, "The best text will appear here.", display, muted);
    } else {
        let fresh_from = if fresh { previous } else { "" };
        for line in styled_rows(&diff(base, current, fresh_from), display) {
            rows.push((line, None));
        }
        push(rows, "", NORMAL);
        add_wrapped(
            rows,
            &format!(
                "Words in your input {} · Words now {}",
                word_count(source),
                word_count(current)
            ),
            display,
            muted,
        );
        if !source.is_empty() && current != source {
            let (added, cut, total) = word_changes(source, current);
            let share = if total == 0 {
                0.0
            } else {
                cut as f64 / total as f64 * 100.0
            };
            add_wrapped(
                rows,
                &format!(
                    "Added {added} words · Removed {cut} words · {share:.0}% of the input edited"
                ),
                display,
                muted,
            );
        }
    }
}

fn comparison_legend(rows: &mut Panel, max: usize, fresh: bool) {
    let mut style = vec![
        ("Added words are ".into(), NORMAL),
        (
            "underlined".into(),
            Style::new(GREEN, BACKGROUND).underline().bold(),
        ),
        (". Removed words are ".into(), NORMAL),
        ("crossed out".into(), Style::new(RED, BACKGROUND).strike()),
        (".".into(), NORMAL),
    ];
    if fresh {
        style.extend([
            (" Highlight shows the ".into(), NORMAL),
            (
                "latest edit".into(),
                Style::new(BACKGROUND, YELLOW).bold().underline(),
            ),
            (".".into(), NORMAL),
        ]);
    }
    rows.extend(
        styled_rows(&style, max)
            .into_iter()
            .map(|line| (line, None)),
    );
}

fn try_base<'a>(st: &'a Snapshot, c: &'a Candidate) -> &'a str {
    if !c.base.is_empty() {
        &c.base
    } else if st.units.len() > 1 {
        st.units
            .iter()
            .find(|unit| unit["name"] == c.unit)
            .and_then(|unit| unit["text"].as_str())
            .unwrap_or(&st.text)
    } else {
        &st.text
    }
}

fn in_progress(status: &str) -> bool {
    matches!(
        status,
        "queued" | "generating" | "checking" | "repairing" | "faithful?" | "scoring"
    )
}

fn try_outcome(st: &Snapshot, c: &Candidate, show_changes: bool) -> String {
    if c.ended.is_some() && in_progress(&c.status) {
        return "Stopped before it could finish".into();
    }
    if c.status == "queued" {
        return "Waiting to start".into();
    }
    if c.status == "generating" {
        let partial = partial_text(&c.raw);
        return if partial.is_empty() {
            "Writing · waiting for the first words".into()
        } else {
            let n = word_count(&partial);
            format!(
                "Writing · {n} {} so far",
                if n == 1 { "word" } else { "words" }
            )
        };
    }
    let mut out = try_status(&c.status).to_owned();
    if c.status == "scored" {
        let best = st
            .units
            .iter()
            .find(|unit| unit["name"] == c.unit)
            .and_then(|unit| unit["text"].as_str())
            .unwrap_or(&st.text);
        if !c.text.is_empty() && c.text == best {
            out = "Current best text".into();
        }
        if let Some(n) = c.n_fail {
            out += &format!(" · {n} below floor");
        }
        if let Some(mean) = c.mean.filter(|_| show_changes) {
            out += &format!(" · Average score {mean:.3}");
        }
    } else if !in_progress(&c.status) {
        if matches!(c.status.as_str(), "error" | "rejected") {
            let stage = match c.reached.as_str() {
                "generating" => "writing",
                "checking" => "the content checks",
                "repairing" => "a repair",
                "faithful?" => "the meaning audit",
                "scoring" => "scoring",
                _ => "",
            };
            if !stage.is_empty() {
                out += &format!(" during {stage}");
            }
        }
        if !c.reason.is_empty() {
            out += &format!(" · {}", c.reason);
        }
    }
    if show_changes && !c.text.is_empty() && (in_progress(&c.status) || c.status == "scored") {
        let (added, removed, _) = word_changes(try_base(st, c), &c.text);
        out += &format!(
            "
{added} words added · {removed} words removed"
        );
    }
    out
}

fn candidate(rows: &mut Panel, c: &Candidate, st: &Snapshot, w: usize) {
    let display = w.min(78);
    let muted = Style::new(MUTED, BACKGROUND);
    let best = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
        "t View result"
    } else {
        "t Read best text"
    };
    add_wrapped(
        rows,
        &format!("{best} · ← Previous · → Next"),
        display,
        muted,
    );
    add_wrapped(rows, &try_outcome(st, c, true), display, NORMAL);
    let mut details = Vec::new();
    if !c.label.is_empty() {
        details.push(format!("Edit focus  {}", c.label));
    }
    if !c.unit.is_empty() {
        details.push(c.unit.clone());
    }
    if !details.is_empty() {
        add_wrapped(rows, &details.join(" · "), display, muted);
    }
    if !c.change.is_empty() {
        add_wrapped(
            rows,
            &format!("What the writer changed  {}", c.change),
            display,
            NORMAL,
        );
    }
    let partial = partial_text(&c.raw);
    let writing = c.ended.is_none() && c.status == "generating";
    if writing && !partial.is_empty() {
        push(rows, "", NORMAL);
        for line in styled_rows(&text(format!("{partial}▌"), NORMAL), display) {
            rows.push((line, None));
        }
    } else if !c.text.is_empty() && !writing {
        let base = try_base(st, c);
        if !base.is_empty() && base != c.text {
            add_wrapped(
                rows,
                "Changes from the text this try used",
                display,
                NORMAL.bold(),
            );
            comparison_legend(rows, display, false);
        }
        push(rows, "", NORMAL);
        for line in styled_rows(&diff(base, &c.text, ""), display) {
            rows.push((line, None));
        }
    } else if !partial.is_empty() {
        add_wrapped(rows, "Partial text", display, NORMAL.bold());
        for line in styled_rows(&text(partial, NORMAL), display) {
            rows.push((line, None));
        }
    } else if !writing && c.status != "queued" {
        add_wrapped(rows, "This try has no text.", display, muted);
    }
}

fn partial_text(raw: &str) -> String {
    static PREFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#""text"\s*:\s*""#).expect("valid JSON prefix")
    });
    let Some(prefix) = PREFIX.find(raw) else {
        return String::new();
    };
    let mut input = raw[prefix.end()..].chars();
    let mut out = String::new();
    while let Some(c) = input.next() {
        match c {
            '"' => break,
            '\\' => match input.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('b' | 'r' | 'f') => {}
                Some('u') => {
                    let hex: String = input.by_ref().take(4).collect();
                    if hex.len() < 4 {
                        break;
                    }
                    if let Some(character) =
                        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                    {
                        out.push(character);
                    }
                }
                Some(c) => out.push(c),
                None => break,
            },
            c => out.push(c),
        }
    }
    out
}

fn selected_scores(st: &Snapshot) -> HashMap<&str, f64> {
    if let Some(values) = current_unit(st).and_then(|(_, unit)| unit["scores"].as_object()) {
        values
            .iter()
            .filter_map(|(k, v)| v.as_f64().map(|score| (k.as_str(), score)))
            .collect()
    } else {
        st.scores
            .iter()
            .map(|(k, &score)| (k.as_str(), score))
            .collect()
    }
}

fn score_count(st: &Snapshot, values: &HashMap<&str, f64>) -> (usize, usize) {
    let params = active_parameters(st);
    (
        params
            .iter()
            .filter(|p| {
                values
                    .get(p.id)
                    .is_some_and(|&score| valid(score) && score >= p.floor)
            })
            .count(),
        params.len(),
    )
}

fn valid(score: f64) -> bool {
    (0.0..=1.0).contains(&score)
}

fn parameters(rows: &mut Panel, st: &Snapshot, w: usize, only_exceptions: bool) {
    let values = selected_scores(st);
    let mut params = active_parameters(st);
    let total = params.len();
    let ref_scores = (st.units.len() < 2 && !st.prev_scores.is_empty()).then_some(&st.prev_scores);
    let muted = Style::new(MUTED, BACKGROUND);
    if only_exceptions && !values.values().any(|&value| valid(value)) {
        let state = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No scores are available"
        } else {
            "Scores are pending"
        };
        add_wrapped(rows, state, w, muted);
        rows.push((
            text(format!("View all {total} parameters ↗"), NORMAL.underline()),
            Some(Action::Section(Section::Parameters)),
        ));
        return;
    }
    let margin = |p: &Parameter<'_>| {
        values
            .get(p.id)
            .copied()
            .filter(|&v| valid(v))
            .map_or(f64::NEG_INFINITY, |weight| weight - p.floor)
    };
    params.sort_by(|a, b| margin(a).total_cmp(&margin(b)));
    if only_exceptions {
        params.retain(|p| {
            margin(p) < 0.0
                || ref_scores
                    .and_then(|scores| scores.get(p.id))
                    .is_some_and(|&prev| valid(prev) && prev < p.floor)
        });
    }
    let explanation = if only_exceptions {
        "The floor is the lowest passing score."
    } else {
        "A parameter is a check on the text. The floor is the lowest passing score."
    };
    add_wrapped(rows, explanation, w, muted);
    if ref_scores.is_some() {
        add_wrapped(rows, "Change is from the previous best text.", w, muted);
    }
    let ncols = (w / if ref_scores.is_some() { 70 } else { 63 })
        .max(1)
        .min(params.len().max(1));
    let per = params.len().div_ceil(ncols).max(1);
    let stacked = w < 56;
    let cols = score_columns(&params, &values, ref_scores, w, per, ncols, stacked);
    let rendered_count = cols
        .iter()
        .map(|(_, column)| column.len())
        .max()
        .unwrap_or(0);
    for row in 0..rendered_count {
        let mut content = Vec::new();
        for (i, (col, lines)) in cols.iter().enumerate() {
            if i > 0 {
                content.push(("  ".into(), NORMAL));
            }
            let pieces = lines.get(row).cloned().unwrap_or_default();
            let used = pieces.iter().map(|(text, _)| width(text)).sum::<usize>();
            content.extend(pieces);
            if (i + 1) < cols.len() && used < *col {
                content.push((" ".repeat(col - used), NORMAL));
            }
        }
        rows.push((content, None));
    }
    if params.len() < total {
        rows.push((
            text(
                format!(
                    "{} more pass · View all {total} parameters ↗",
                    total - params.len()
                ),
                NORMAL.underline(),
            ),
            Some(Action::Section(Section::Parameters)),
        ));
    }
}

fn score_columns(
    params: &[Parameter<'_>],
    values: &HashMap<&str, f64>,
    ref_scores: Option<&crate::engine::Scores>,
    width: usize,
    rows_per_column: usize,
    columns: usize,
    stacked: bool,
) -> Vec<(usize, Vec<Line>)> {
    let mut out = Vec::new();
    let available = width.saturating_sub((columns - 1) * 2);
    for (i, chunk) in params.chunks(rows_per_column).enumerate() {
        let col_width = available / columns + usize::from(i < available % columns);
        let mut lines = Vec::new();
        let change_width = if ref_scores.is_some() { 7 } else { 0 };
        let label_width = col_width.saturating_sub(26 + change_width).max(1);
        if !stacked {
            let mut header = format!(
                "{} {:>7} {:>6} {:>10}",
                pad("Parameter", label_width, false),
                "Score",
                "Floor",
                "Result"
            );
            if ref_scores.is_some() {
                header += &format!(" {:>6}", "Change");
            }
            lines.push(text(header, NORMAL));
        }
        for param in chunk {
            let score = values.get(param.id).copied().filter(|&v| valid(v));
            let old = ref_scores
                .and_then(|scores| scores.get(param.id))
                .copied()
                .filter(|&v| valid(v));
            let name = parameter_name(param.id, param.label);
            let label = if name == param.label {
                capitalize(name)
            } else {
                name.to_owned()
            };
            let (reading, floor) = formatted_score(score, param.floor);
            let (result, color) = match score {
                None => ("No score", RICH_WARN),
                Some(v) if v >= param.floor => (
                    if old.is_some_and(|before| before < param.floor) {
                        "Now passes"
                    } else {
                        "Pass"
                    },
                    RICH_GOOD,
                ),
                Some(_) => (
                    if old.is_some_and(|before| before >= param.floor) {
                        "Now fails"
                    } else {
                        "Fail"
                    },
                    RICH_BAD,
                ),
            };
            let change = score
                .zip(old)
                .map(|(current, previous)| current - previous)
                .filter(|delta| delta.abs() >= 0.015);
            let delta = change.map_or_else(String::new, |delta| format!("{delta:+.2}"));
            let delta_style = Style::new(
                if change.unwrap_or(0.0) > 0.0 {
                    RICH_GOOD
                } else {
                    RICH_BAD
                },
                BACKGROUND,
            );
            let style = Style::new(color, BACKGROUND).bold();
            if stacked {
                lines.extend(
                    wrap(&label, col_width)
                        .into_iter()
                        .map(|line| text(line, NORMAL)),
                );
                let mut line = vec![
                    (result.into(), style),
                    (format!(" · Score {reading} · Floor {floor}"), NORMAL),
                ];
                if !delta.is_empty() {
                    line.push((" · Change ".into(), NORMAL));
                    line.push((delta, delta_style));
                }
                lines.extend(styled_rows(&line, col_width));
            } else {
                for (j, label) in wrap(&label, label_width).into_iter().enumerate() {
                    let mut current = text(pad(&label, label_width, false), NORMAL);
                    if j == 0 {
                        current.push((format!(" {reading:>7} {floor:>6} "), NORMAL));
                        current.push((format!("{result:>10}"), style));
                        if ref_scores.is_some() {
                            current.push((format!(" {delta:>6}"), delta_style));
                        }
                    }
                    lines.push(current);
                }
            }
        }
        out.push((col_width, lines));
    }
    out
}

fn formatted_score(score: Option<f64>, floor: f64) -> (String, String) {
    let Some(score) = score else {
        return ("—".into(), format!("{floor:.2}"));
    };
    for places in 2..=4 {
        let shown = format!("{score:.places$}");
        let target = format!("{floor:.places$}");
        if score >= floor || shown != target {
            return (shown, target);
        }
    }
    (format!("≈{score:.4}"), format!("{floor:.4}"))
}

fn writer_names<'a>(
    models: impl IntoIterator<Item = &'a str>,
) -> indexmap::IndexMap<&'a str, String> {
    let mut names: indexmap::IndexMap<_, _> = models
        .into_iter()
        .map(|model| (model, providers::short(model)))
        .collect();
    let mut counts = HashMap::new();
    for name in names.values() {
        *counts.entry(name.clone()).or_insert(0usize) += 1;
    }
    for (model, name) in &mut names {
        if counts[name] > 1 {
            *name = (*model).to_owned();
        }
    }
    names
}

fn writer_color(st: &Snapshot, model: &str) -> Color {
    const COLORS: &[(u8, u8, u8)] = &[
        (95, 215, 255),
        (255, 175, 95),
        (135, 215, 135),
        (175, 135, 255),
        (215, 135, 215),
        (255, 215, 95),
        (255, 135, 135),
        (175, 175, 255),
        (95, 255, 175),
    ];
    let position = if st.model_stats.is_empty() {
        st.cfg["writers"]
            .as_array()
            .and_then(|rows| rows.iter().position(|writer| writer == model))
    } else {
        st.model_stats.get_index_of(model)
    };
    if let Some(i) = position {
        let (r, g, b) = COLORS[i % COLORS.len()];
        Color::Rgb { r, g, b }
    } else {
        RICH_WHITE
    }
}

fn try_elapsed(c: &Candidate, now: f64) -> String {
    c.started
        .map(|started| {
            let seconds = c.ended.unwrap_or(now) - started;
            if seconds < 100.0 {
                format!("{seconds:.1}s")
            } else {
                format!("{seconds:.0}s")
            }
        })
        .unwrap_or_default()
}

fn lanes(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    if st.cands.is_empty() {
        let text = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No tries in this run"
        } else {
            "Waiting for the first round"
        };
        add_wrapped(rows, text, w, Style::new(MUTED, BACKGROUND));
        return;
    }
    let active = st
        .cands
        .iter()
        .filter(|c| c.ended.is_none() && c.status != "queued" && in_progress(&c.status))
        .count();
    let scored = st.cands.iter().filter(|c| c.status == "scored").count();
    let mut summary = format!(
        "{} tries · {active} active · {scored} scored",
        st.cands.len()
    );
    if width(&summary) + width(" · ← / → Read tries") <= w {
        summary += " · ← / → Read tries";
    }
    add_wrapped(rows, &summary, w, Style::new(MUTED, BACKGROUND));
    if !overview && !summary.contains("Read tries") {
        add_wrapped(rows, "← / → Read tries", w, NORMAL);
    }
    let names = writer_names(
        st.cfg["writers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(st.model_stats.keys().map(String::as_str))
            .chain(st.cands.iter().map(|c| c.model.as_str())),
    );
    let mut queue = Vec::new();
    let mut tries = Vec::new();
    for (index, c) in st.cands.iter().enumerate() {
        if overview && c.status == "queued" && c.ended.is_none() && Some(index) != st.spotlight {
            queue.push((index, c));
        } else {
            tries.push((index, c));
        }
    }
    if queue.len() < 3 {
        tries.append(&mut queue);
        tries.sort_by_key(|&(index, _)| index);
    }
    let show_unit = st.units.len() > 1;
    let mut columns = vec![(
        "Try",
        tries
            .iter()
            .map(|(_, c)| (c.k + 1).to_string().len() + 1)
            .max()
            .unwrap_or(3)
            .max(3),
    )];
    if show_unit {
        columns.push((
            "Unit",
            tries
                .iter()
                .map(|(_, c)| width(&c.unit))
                .max()
                .unwrap_or(0)
                .max(4),
        ));
    }
    columns.push((
        "Writer",
        tries
            .iter()
            .map(|(_, c)| width(&names[c.model.as_str()]))
            .max()
            .unwrap_or(0)
            .max(6),
    ));
    let now = current_time();
    let elapsed_w = tries
        .iter()
        .map(|(_, c)| width(&try_elapsed(c, now)))
        .max()
        .unwrap_or(0)
        .max(7);
    let focus_w = tries
        .iter()
        .map(|(_, c)| width(&c.label))
        .max()
        .unwrap_or(0)
        .max(10);
    let used = (elapsed_w + 1) + columns.iter().map(|(_, w)| w + 1).sum::<usize>();
    let show_focus = !overview || w.saturating_sub(used + focus_w + 1) >= 32;
    if show_focus {
        columns.push(("Edit focus", focus_w));
    }
    columns.push(("Elapsed", elapsed_w));
    let activity_w = w.saturating_sub(columns.iter().map(|(_, w)| w + 1).sum::<usize>());
    let table = activity_w >= 25;
    if table && !tries.is_empty() {
        let headers = columns
            .iter()
            .map(|(label, w)| pad(label, *w, *label == "Elapsed"))
            .collect::<Vec<_>>()
            .join(" ");
        push(rows, format!("{headers} Status"), NORMAL.bold());
    }
    for (index, c) in tries {
        let spotlighted = Some(index) == st.spotlight;
        let mark = if spotlighted { "▶" } else { " " };
        let name = &names[c.model.as_str()];
        let elapsed = try_elapsed(c, now);
        let color = writer_color(st, &c.model);
        let style = Style::new(color, BACKGROUND).bold();
        let mut activity = try_outcome(st, c, !overview);
        let live = if c.status == "generating" && c.ended.is_none() {
            partial_text(&c.raw)
        } else {
            String::new()
        };
        if !live.is_empty() {
            let preview = live.split_whitespace().collect::<Vec<_>>().join(" ");
            let max = if table { activity_w } else { w }.saturating_sub(1);
            let excerpt = ending_excerpt(&preview, max);
            activity += &format!("\n{excerpt}▌");
        }
        if table {
            let mut cells = vec![format!("{mark}{}", c.k + 1)];
            if show_unit {
                cells.push(if c.unit.is_empty() {
                    "—".into()
                } else {
                    c.unit.clone()
                });
            }
            cells.push(name.clone());
            if show_focus {
                cells.push(if c.label.is_empty() {
                    "—".into()
                } else {
                    c.label.clone()
                });
            }
            cells.push(elapsed);
            let first_row = cells
                .iter()
                .zip(columns.iter())
                .map(|(text, (label, w))| {
                    (
                        pad(text, w + 1, false),
                        if *label == "Writer" { style } else { NORMAL },
                    )
                })
                .collect::<Vec<_>>();
            let prefix = columns.iter().map(|(_, w)| w + 1).sum::<usize>();
            for (row, detail) in wrap(&activity, activity_w).into_iter().enumerate() {
                let mut line = if row == 0 {
                    first_row.clone()
                } else {
                    text(" ".repeat(prefix), NORMAL)
                };
                line.push((detail, NORMAL));
                rows.push((line, None));
            }
        } else {
            let prefix = if spotlighted { "▶ " } else { "" };
            let unit = if c.unit.is_empty() {
                String::new()
            } else {
                format!(" · {}", c.unit)
            };
            let line = format!("{prefix}Try {}{unit} · {name}", c.k + 1);
            add_wrapped(rows, &line, w, style);
            let mut meta = Vec::new();
            if show_focus && !c.label.is_empty() {
                meta.push(format!("Edit focus {}", c.label));
            }
            if !elapsed.is_empty() {
                meta.push(format!("Elapsed {elapsed}"));
            }
            if !meta.is_empty() {
                let joined = meta.join(" · ");
                let detail = if width(&joined) <= w {
                    joined
                } else {
                    meta.join("\n")
                };
                add_wrapped(rows, &detail, w, Style::new(MUTED, BACKGROUND));
            }
            add_wrapped(rows, &activity, w, NORMAL);
        }
    }
    if !queue.is_empty() {
        let mut ids = queue.iter().map(|(_, c)| c.k + 1).collect::<Vec<_>>();
        add_wrapped(
            rows,
            &format!(
                "{} waiting to start · tries {}",
                queue.len(),
                ranges(&mut ids)
            ),
            w,
            NORMAL.bold(),
        );
        let mut groups: indexmap::IndexMap<_, Vec<usize>> = indexmap::IndexMap::new();
        let mut distribution: indexmap::IndexMap<&str, usize> = indexmap::IndexMap::new();
        for (_, c) in &queue {
            groups
                .entry((&c.model, &c.unit, &c.label))
                .or_default()
                .push(c.k + 1);
            *distribution.entry(&c.model).or_default() += 1;
        }
        let mut details = String::new();
        if groups.len() <= queue.len() / 2 {
            details = groups
                .into_iter()
                .map(|((model, unit, focus), mut ids)| {
                    let part = st
                        .units
                        .iter()
                        .position(|entry| entry["name"] == *unit)
                        .map_or_else(|| unit.clone(), |index| format!("part {}", index + 1));
                    let identity = [names[model.as_str()].as_str(), &part, focus]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("{identity} [{}]", ranges(&mut ids))
                })
                .collect::<Vec<_>>()
                .join(" · ");
        }
        if details.is_empty() || width(&details) > w * 3 {
            details = distribution
                .into_iter()
                .map(|(model, n)| format!("{} ×{n}", names[model]))
                .collect::<Vec<_>>()
                .join(" · ");
        }
        add_wrapped(rows, &details, w, Style::new(MUTED, BACKGROUND));
    }
    if overview {
        rows.push((
            text("All tries and stages", NORMAL.underline()),
            Some(Action::Section(Section::Lanes)),
        ));
    }
}

fn ending_excerpt(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let mut used = 1;
    let mut start = text.len();
    for (index, c) in text.char_indices().rev() {
        let cells = c.width().unwrap_or(0);
        if used + cells > max {
            break;
        }
        used += cells;
        start = index;
    }
    let tail = &text[start..];
    let rest = if start > 0 && !text[..start].ends_with(char::is_whitespace) {
        tail.split_once(char::is_whitespace)
            .map_or(tail, |(_, rest)| rest)
    } else {
        tail
    };
    format!("…{rest}")
}

fn pad(text: &str, wanted: usize, right: bool) -> String {
    let space = " ".repeat(wanted.saturating_sub(width(text)));
    if right {
        format!("{space}{text}")
    } else {
        format!("{text}{space}")
    }
}

fn try_status(status: &str) -> &str {
    match status {
        "queued" => "Waiting",
        "generating" => "Writing",
        "checking" => "Checking content gates",
        "repairing" => "Fixing content gate failures",
        "faithful?" => "Checking the meaning",
        "scoring" => "Scoring parameters",
        "scored" => "Scored",
        "rejected" => "Rejected",
        "error" => "Error",
        "skipped" => "Skipped",
        other => other,
    }
}

fn funnel(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    let planned = st.funnel.get("planned").copied();
    let no_tries = planned == Some(0) || (st.funnel.is_empty() && st.cands.is_empty());
    if no_tries && !overview {
        let label = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No tries in this run"
        } else {
            "No tries planned yet"
        };
        add_wrapped(rows, label, w, NORMAL);
    }
    let counts = [
        ("Tries planned", "planned"),
        ("Edits prepared", "written"),
        ("Passed content gates", "content_passed"),
        ("Passed meaning audit", "meaning_passed"),
        ("Scored by the judge", "scored"),
        ("Added to an archive", "elite"),
    ]
    .map(|(label, key)| {
        let value = st.funnel.get(key).copied().or_else(|| {
            (no_tries || planned.is_some() || matches!(key, "scored" | "elite")).then_some(0)
        });
        let text = match (value, planned) {
            (None, _) => "Unknown".into(),
            (Some(n), Some(total)) if total > 0 && key != "planned" => format!("{n} of {total}"),
            (Some(n), _) => n.to_string(),
        };
        (label, value, text)
    });
    let label_w = counts
        .iter()
        .map(|(label, _, _)| width(label))
        .max()
        .unwrap_or(0);
    let count_w = counts
        .iter()
        .map(|(_, _, val)| width(val))
        .max()
        .unwrap_or(0);
    let bar_w = w.saturating_sub(label_w + count_w + 2).min(28);
    for (label, n, value) in counts {
        if bar_w < 4 {
            add_wrapped(rows, &format!("{label} {value}"), w, NORMAL);
        } else {
            let mut line = text(format!("{} ", pad(label, label_w, false)), NORMAL);
            if let (Some(n), Some(total)) = (n, planned.filter(|&total| total > 0)) {
                let filled = ((n as f64 / total as f64 * bar_w as f64).round_ties_even() as usize)
                    .min(bar_w);
                line.push(("━".repeat(filled), Style::new(RICH_GOOD, BACKGROUND)));
                line.push(("·".repeat(bar_w - filled), Style::new(MUTED, BACKGROUND)));
            } else {
                line.push((" ".repeat(bar_w), NORMAL));
            }
            line.push((format!(" {}", pad(&value, count_w, true)), NORMAL.bold()));
            rows.push((line, None));
        }
    }
    let outcomes = [
        ("repaired", "passed the content gates after a repair"),
        ("gates", "failed the content gates"),
        ("duplicate", "matched earlier text"),
        ("screened", "failed the first check of one sentence"),
        ("semantic", "failed the meaning audit"),
        ("faithful", "scored below the meaning floor"),
        ("errors", "ended with an error"),
    ];
    let present = outcomes
        .iter()
        .filter_map(|(key, label)| st.funnel.get(*key).filter(|&&n| n > 0).map(|n| (n, label)));
    if overview {
        if present.count() > 0 {
            rows.push((
                text("All try outcomes", NORMAL.underline()),
                Some(Action::Section(Section::Funnel)),
            ));
        }
    } else {
        for (n, label) in present {
            add_wrapped(rows, &format!("{n} {label}"), w, NORMAL);
        }
        add_wrapped(
            rows,
            "Content gates check rules such as keeping numbers. The meaning audit checks that the edit keeps the source's meaning.",
            w,
            NORMAL,
        );
        add_wrapped(
            rows,
            "An archive holds a unit's five best texts.",
            w,
            NORMAL,
        );
    }
}

fn writers(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    if st.model_stats.is_empty() {
        add_wrapped(rows, "No writer statistics yet", w, NORMAL);
        return;
    }
    let names = writer_names(st.model_stats.keys().map(String::as_str));
    if !overview {
        add_wrapped(
            rows,
            "Totals for this run. Costs cover writer calls.",
            w,
            NORMAL,
        );
    }
    for (i, (model, stats)) in st.model_stats.iter().enumerate() {
        if i > 0 && !overview {
            push(rows, "", NORMAL);
        }
        let cost = match stats.billing.as_deref() {
            Some("flat") => "Covered by a plan".into(),
            Some("unmetered") => "Cost not counted".into(),
            _ if stats.cost > 0.0 && stats.cost < 0.0001 => "Under $0.0001".into(),
            _ => stats.cost_text(4, false),
        };
        let mut head = vec![(
            names[model.as_str()].clone(),
            Style::new(writer_color(st, model), BACKGROUND).bold(),
        )];
        if stats.tripped {
            head.push((
                " · Skipped after errors".into(),
                Style::new(RICH_BAD, BACKGROUND).bold(),
            ));
        }
        head.push((format!(" · {cost}"), NORMAL));
        rows.extend(styled_rows(&head, w).into_iter().map(|line| (line, None)));
        add_wrapped(
            rows,
            &format!(
                "Calls {} · Scored edits {} · New best {} · Errors {}",
                stats.tries, stats.valid, stats.wins, stats.errors
            ),
            w,
            NORMAL,
        );
        if overview {
            continue;
        }
        let timing = if stats.timed == 0 {
            "No reply times recorded yet".into()
        } else {
            let ttft = stats.ttft_s / stats.timed as f64;
            let latency = stats.lat_s / stats.timed as f64;
            let mut line =
                format!("Average reply start {ttft:.1}s · Average full reply {latency:.1}s");
            if stats.tok > 0 && stats.gen_s > 0.0 {
                line += &format!(" · {:.0} tokens per second", stats.tok as f64 / stats.gen_s);
            }
            line
        };
        add_wrapped(rows, &timing, w, NORMAL);
        let mut round: indexmap::IndexMap<&str, usize> = indexmap::IndexMap::new();
        for c in st.cands.iter().filter(|c| c.model == *model) {
            let status = if c.ended.is_some() && in_progress(&c.status) {
                "Stopped"
            } else {
                try_status(&c.status)
            };
            *round.entry(status).or_default() += 1;
        }
        if !round.is_empty() {
            let details = round
                .into_iter()
                .map(|(status, n)| format!("{status} {n}"))
                .collect::<Vec<_>>()
                .join(" · ");
            add_wrapped(rows, &format!("This round · {details}"), w, NORMAL);
        }
    }
    if overview {
        rows.push((
            text("Full writer statistics", NORMAL.underline()),
            Some(Action::Section(Section::Writers)),
        ));
    }
}

#[derive(Clone, Eq, PartialEq)]
struct LogLocation {
    time: u64,
    message: String,
    appearance: usize,
    line: usize,
}

fn logs(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    rows.extend(
        log_content(st, w, overview)
            .into_iter()
            .map(|(line, _)| (line, None)),
    );
}

fn log_content(st: &Snapshot, w: usize, overview: bool) -> Vec<(Line, Option<LogLocation>)> {
    static TRY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^try ([0-9]+) (.+)$").expect("valid try log pattern")
    });
    let mut rows = Vec::new();
    if matches!(st.status.as_str(), "done" | "stopped" | "error") && !st.outcome.is_empty() {
        let verdict = Style::new(if st.success { GREEN } else { YELLOW }, BACKGROUND).bold();
        rows.extend(
            wrap(&st.outcome, w)
                .into_iter()
                .map(|line| (text(line, verdict), None)),
        );
    }
    if st.logq.is_empty() {
        rows.push((
            text(
                "The run has no log messages.",
                Style::new(MUTED, BACKGROUND),
            ),
            None,
        ));
        return rows;
    }
    rows.extend(
        wrap("Time since the run started · newest first", w)
            .into_iter()
            .map(|line| (text(line, Style::new(MUTED, BACKGROUND)), None)),
    );
    let events: Vec<_> = st.logq.iter().rev().collect();
    let mut appearances = HashMap::new();
    let mut i = 0;
    let mut folded = false;
    let mut messages = Vec::new();
    while i < events.len() {
        let (time, message, ink) = events[i];
        let trimmed = message.trim();
        let ink_style = Style::new(
            match ink.as_str() {
                "red" => RED,
                "yellow" => YELLOW,
                "green" => GREEN,
                "cyan" => crossterm::style::Color::Rgb {
                    r: 141,
                    g: 216,
                    b: 248,
                },
                "dim" => MUTED,
                _ => LIGHT,
            },
            BACKGROUND,
        );
        let mut end = i + 1;
        if let Some(try_) = overview.then(|| TRY.captures(trimmed)).flatten() {
            let mut ids = vec![try_[1].parse::<usize>().unwrap_or_default()];
            let desc = &try_[2];
            while let Some((_, next, next_ink)) = events.get(end) {
                let Some(following) = TRY.captures(next.trim()) else {
                    break;
                };
                if ink != next_ink || desc != &following[2] {
                    break;
                }
                ids.push(following[1].parse::<usize>().unwrap_or_default());
                end += 1;
            }
            if ids.len() >= 3 {
                let from = mmss(events[end - 1].0);
                let until = mmss(*time);
                let stamp = if from == until {
                    from
                } else {
                    format!("{from}–{until}")
                };
                messages.push((
                    stamp,
                    format!("Tries {} · {desc}", ranges(&mut ids)),
                    ink_style,
                    None,
                ));
                folded = true;
                i = end;
                continue;
            }
        }
        let occurrence = appearances
            .entry((time.to_bits(), message.as_str()))
            .or_insert(0usize);
        let anchor = (!overview).then(|| LogLocation {
            time: time.to_bits(),
            message: message.clone(),
            appearance: *occurrence,
            line: 0,
        });
        *occurrence += 1;
        messages.push((mmss(*time), trimmed.to_owned(), ink_style, anchor));
        i += 1;
    }
    let gutter = messages
        .iter()
        .map(|(stamp, _, _, _)| width(stamp))
        .max()
        .unwrap_or(0)
        + 2;
    let columns = w.min(90);
    for (stamp, message, ink, anchor) in messages {
        let stamp_style = Style::new(MUTED, BACKGROUND);
        if columns < 24 {
            rows.push((text(stamp, stamp_style), anchor.clone()));
            for (i, line) in wrap(&message, columns).into_iter().enumerate() {
                rows.push((
                    text(line, ink),
                    anchor.clone().map(|anchor| LogLocation {
                        line: i + 1,
                        ..anchor
                    }),
                ));
            }
            continue;
        }
        for (i, part) in crate::observe::rich_wrap(&message, columns - gutter)
            .into_iter()
            .enumerate()
        {
            let mut line = if i == 0 {
                let padding = " ".repeat(gutter.saturating_sub(width(&stamp)));
                vec![(stamp.clone(), stamp_style), (padding, NORMAL)]
            } else {
                text(" ".repeat(gutter), NORMAL)
            };
            line.push((part.trim_end().to_owned(), ink));
            rows.push((
                line,
                anchor
                    .clone()
                    .map(|anchor| LogLocation { line: i, ..anchor }),
            ));
        }
    }
    if folded {
        rows.push((
            text(
                format!("View all {} recent messages ↗", st.logq.len()),
                NORMAL.underline(),
            ),
            None,
        ));
    } else if !overview && st.logq.len() == 300 {
        rows.extend(
            wrap(
                "See events.jsonl in the run folder for earlier messages.",
                w,
            )
            .into_iter()
            .map(|line| (text(line, NORMAL), None)),
        );
    }
    rows
}

fn ranges(ids: &mut [usize]) -> String {
    ids.sort_unstable();
    let mut ranges = Vec::new();
    let Some(&first) = ids.first() else {
        return String::new();
    };
    let mut start = first;
    let mut end = first;
    for &id in ids.iter().skip(1) {
        if id == end {
            continue;
        }
        if id == end + 1 {
            end = id;
            continue;
        }
        ranges.push(if start == end {
            start.to_string()
        } else {
            format!("{start}–{end}")
        });
        start = id;
        end = id;
    }
    ranges.push(if start == end {
        start.to_string()
    } else {
        format!("{start}–{end}")
    });
    ranges.join(", ")
}

fn returned(rows: &mut Panel, st: &Snapshot, result: &str, w: usize, alive: bool) {
    if alive {
        return;
    }
    let display = w.min(78);
    let color = if st.status == "error" || st.outcome_code == "FAIL" {
        RICH_BAD
    } else if st.success {
        RICH_GOOD
    } else if st.outcome_code == "NO_EDITABLE_CONTENT" {
        RICH_WHITE
    } else {
        RICH_WARN
    };
    let line = vec![
        (
            st.outcome_code.clone(),
            Style::new(color, BACKGROUND).bold(),
        ),
        (
            format!("  {}", outcome(st)),
            Style::new(RICH_WHITE, BACKGROUND).bold(),
        ),
    ];
    rows.extend(
        styled_rows(&line, display)
            .into_iter()
            .map(|line| (line, None)),
    );
    if st.status == "error" {
        add_wrapped(
            rows,
            "The run ended with an error.",
            display,
            Style::new(RICH_BAD, BACKGROUND),
        );
    } else if st.status == "stopped" && st.stop_requested {
        add_wrapped(rows, "You stopped the run.", display, NORMAL);
    }
    let description = if result.is_empty() {
        "The run has no result text."
    } else if result == st.source_text {
        "This is your original text."
    } else {
        "This is the full edited document."
    };
    add_wrapped(rows, description, display, NORMAL);
    let link = Style::new(RICH_LINK, BACKGROUND).underline();
    for (left, right) in [
        ("c Copy result", "w Save result"),
        ("u Use result as input", "b Back to setup"),
        ("v Compare text", "Run summary and reason"),
    ] {
        let actions = vec![
            (left.into(), link),
            ("  ·  ".into(), NORMAL),
            (right.into(), link),
        ];
        rows.extend(
            styled_rows(&actions, display)
                .into_iter()
                .map(|line| (line, None)),
        );
    }
    push(rows, "", NORMAL);
    for line in styled_rows(&text(result, Style::new(RICH_WHITE, BACKGROUND)), display) {
        rows.push((line, None));
    }
}

pub(super) fn mmss(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    })
}

fn word_changes(base: &str, draft: &str) -> (usize, usize, usize) {
    let source: Vec<_> = base.split_whitespace().collect();
    let target: Vec<_> = draft.split_whitespace().collect();
    let mut added = 0;
    let mut removed = 0;
    for (op, i1, i2, j1, j2) in crate::engine::opcodes(&source, &target) {
        if op != "equal" {
            added += j2 - j1;
            removed += i2 - i1;
        }
    }
    (added, removed, source.len())
}

fn diff(base: &str, draft: &str, fresh_from: &str) -> Line {
    if base.is_empty() || base == draft {
        return text(draft, NORMAL);
    }
    static TOKENS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\s+|\S+").expect("valid token regex"));
    let source: Vec<_> = TOKENS
        .find_iter(base)
        .map(|m| m.as_str())
        .filter(|s| !s.starts_with(char::is_whitespace))
        .collect();
    let tokens: Vec<_> = TOKENS.find_iter(draft).map(|m| m.as_str()).collect();
    let targets: Vec<_> = tokens
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.starts_with(char::is_whitespace))
        .collect();
    let words: Vec<_> = targets.iter().map(|item| *item.1).collect();
    let mut added = vec![false; tokens.len()];
    let mut removed = HashMap::new();
    let mut pending = Vec::new();
    for (operation, i1, i2, j1, j2) in crate::engine::opcodes(&source, &words) {
        if matches!(operation, "delete" | "replace") {
            pending.extend_from_slice(&source[i1..i2]);
        }
        if j1 < j2 && !pending.is_empty() {
            removed.insert(targets[j1].0, pending.join(" "));
            pending.clear();
        }
        if matches!(operation, "insert" | "replace") {
            for &(index, _) in &targets[j1..j2] {
                added[index] = true;
            }
        }
    }
    if !pending.is_empty() {
        removed.insert(tokens.len(), pending.join(" "));
    }
    let mut fresh = vec![false; tokens.len()];
    if !fresh_from.is_empty() {
        let before: Vec<_> = fresh_from.split_whitespace().collect();
        for (op, _, _, start, end) in crate::engine::opcodes(&before, &words) {
            if matches!(op, "insert" | "replace") {
                for &(index, _) in &targets[start..end] {
                    fresh[index] = true;
                }
            }
        }
    }
    let fresh_style = Style::new(BACKGROUND, YELLOW).bold().underline();
    let insert = Style::new(GREEN, BACKGROUND).bold().underline();
    let remove = Style::new(RED, BACKGROUND).strike();
    let mut out: Line = Vec::new();
    for (i, token) in tokens
        .iter()
        .copied()
        .chain(std::iter::once(""))
        .enumerate()
    {
        if let Some(cut) = removed.remove(&i) {
            if out
                .last()
                .is_some_and(|(last, _)| !last.ends_with(char::is_whitespace))
            {
                out.push((" ".into(), NORMAL));
            }
            out.push((cut, remove));
            if !token.is_empty() && !token.starts_with(char::is_whitespace) {
                out.push((" ".into(), NORMAL));
            }
        }
        if !token.is_empty() {
            let between = token.starts_with(char::is_whitespace)
                && i > 0
                && fresh[i - 1]
                && fresh.get(i + 1) == Some(&true)
                && !removed.contains_key(&(i + 1));
            let style = if fresh[i] || between {
                fresh_style
            } else if added[i] {
                insert
            } else {
                NORMAL
            };
            out.push((token.into(), style));
        }
    }
    out
}

fn styled_rows(parts: &Line, columns: usize) -> Vec<Line> {
    let mut rows = Vec::new();
    let mut line: Line = Vec::new();
    let mut used = 0;
    for (chunk, style) in parts {
        for c in chunk.chars() {
            let w = UnicodeWidthChar::width(c).unwrap_or(0);
            if c == '\n' || (used > 0 && used + w > columns.max(1)) {
                rows.push(std::mem::take(&mut line));
                used = 0;
            }
            if c == '\n' {
                continue;
            }
            if let Some((text, _)) = line.last_mut().filter(|(_, previous)| previous == style) {
                text.push(c);
            } else {
                line.push((c.to_string(), *style));
            }
            used += w;
        }
    }
    rows.push(line);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_policy_changes_the_label_and_floor_shown_in_the_scorecard() {
        let st = super::super::policy::custom_snapshot();
        let mut rows = Vec::new();
        parameters(&mut rows, &st, 120, false);
        let seen = rows
            .into_iter()
            .map(|(line, _)| line.into_iter().map(|(text, _)| text).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let failure = seen
            .lines()
            .find(|line| line.contains("Synthetic custom opener label"))
            .unwrap_or_default();
        assert!(
            failure
                .split_whitespace()
                .collect::<Vec<_>>()
                .ends_with(&["0.94", "0.96", "Fail"]),
            "{seen}"
        );
        assert_eq!(score_count(&st, &selected_scores(&st)), (30, 31));
    }
}

#[cfg(test)]
mod dashboard_fixture {
    use super::*;
    use crate::engine::WriterStats;
    use serde_json::json;
    use std::path::PathBuf;

    const SOURCE: &str = "In today's landscape, our robust platform seamlessly empowers teams. Moreover, it leverages AI.";
    const PREVIOUS: &str = "Our robust platform helps teams. Moreover, it uses AI.";
    const BEST: &str = "Our platform helps teams. It uses AI.";
    const MODELS: [&str; 3] = [
        "openrouter:deepseek/deepseek-v4-flash",
        "groq:openai/gpt-oss-20b",
        "openrouter:mistralai/mistral-nemo",
    ];

    fn busy(now: f64) -> Snapshot {
        let state = RunState::with_clock(
            json!({"writers": MODELS, "jev_model": "typesafe/jev-1.14", "copies": {}}),
            None,
            SOURCE,
            move || now - 100.0,
        );
        let mut st = state.lock();
        st.elapsed = 100.0;
        st.status = "running".into();
        st.iteration = 4;
        st.phase = "round 4: 9 tries".into();
        st.text = BEST.into();
        st.prev_text = PREVIOUS.into();
        st.changed_at = Some(now - 2.0);
        st.change = "Cut the stacked buzzwords in the opener.".into();
        st.win =
            json!({"model": MODELS[0], "label": "cut filler", "unit": "", "before": 8, "after": 6});
        let floors: Vec<_> = active_parameters(&st).into_iter().map(|parameter| (parameter.id.to_owned(), parameter.floor)).collect();
        for (i, (id, floor)) in floors.into_iter().enumerate() {
            let above = (floor + 0.05).min(1.0);
            let below = floor - 0.10;
            st.prev_scores
                .insert(id.clone(), if i < 8 { below } else { above });
            st.scores
                .insert(id, if i < 6 { below } else { above });
        }
        st.baseline = st.prev_scores.clone();
        st.cost_gen = 0.009;
        st.cost_jev = 0.014;
        st.funnel.extend(
            [
                ("planned", 36),
                ("written", 31),
                ("content_passed", 28),
                ("meaning_passed", 17),
                ("scored", 16),
                ("elite", 5),
                ("duplicate", 3),
                ("semantic", 6),
                ("gates", 2),
                ("errors", 3),
            ]
            .map(|(k, v)| (k.to_owned(), v)),
        );
        for (i, model) in MODELS.iter().enumerate() {
            st.model_stats.insert(
                (*model).to_owned(),
                WriterStats {
                    tries: [12, 12, 11][i],
                    valid: [6, 5, 5][i],
                    wins: [2, 1, 1][i],
                    errors: 1,
                    cost: 0.003,
                    ..WriterStats::default()
                },
            );
        }
        st.rounds.extend(
            [14, 11, 8, 6]
                .into_iter()
                .enumerate()
                .map(|(i, n)| json!({"iteration":i+1,"n_fail":n})),
        );
        st.logq.extend(
            [
                (92.0, "Round 4 started with 9 tries.", ""),
                (96.0, "Try 4 removed a claim from the input.", "yellow"),
                (
                    98.0,
                    "The best text now has 6 parameters below their floors.",
                    "green",
                ),
            ]
            .map(|(time, text, ink)| (time, text.to_owned(), ink.to_owned())),
        );
        for (k, status) in [
            "generating",
            "scored",
            "faithful?",
            "rejected",
            "scoring",
            "scored",
            "checking",
            "error",
            "queued",
        ]
        .into_iter()
        .enumerate()
        {
            let mut try_ = Candidate::new(k, "", MODELS[k % 3], "cut filler", 0, "");
            if status != "queued" {
                try_.started = Some(now - 5.0 - k as f64);
            }
            if status == "rejected" {
                try_.change_status("faithful?");
            } else if status == "error" {
                try_.change_status("generating");
            }
            try_.change_status(status);
            if status == "generating" {
                try_.raw = r#"{"text": "Our platform helps teams. It is not just a too"#.into();
            }
            if matches!(
                status,
                "scored" | "faithful?" | "scoring" | "checking" | "rejected"
            ) {
                try_.text = BEST.replace("helps", "lets");
                try_.change = "Swapped a verb.".into();
            }
            if status == "scored" {
                try_.n_fail = Some(4);
                try_.mean = Some(0.82);
            }
            if matches!(status, "rejected" | "error") {
                try_.reason = if status == "rejected" {
                    "The edit removed a claim from the input."
                } else {
                    "The writer did not reply in time."
                }
                .into();
                try_.ended = Some(now - 1.0);
            }
            st.cands.push(try_);
        }
        st.clone()
    }

    #[test]
    #[ignore = "write dashboard renderings for the Python differential probe"]
    fn export_dashboard_fixture() {
        let output = PathBuf::from(std::env::var_os("DESLOP_DASHBOARD_FIXTURE").unwrap());
        let st = busy(current_time());
        for (w, h) in [(190, 60), (102, 24), (48, 18), (24, 15)] {
            for (key, section) in [
                ("overview", None),
                ("header", Some(Section::Summary)),
                ("text", Some(Section::Text)),
                ("params", Some(Section::Parameters)),
                ("lanes", Some(Section::Lanes)),
                ("funnel", Some(Section::Funnel)),
                ("writers", Some(Section::Writers)),
                ("log", Some(Section::Log)),
                ("result", Some(Section::Result)),
            ] {
                let mut snapshot = st.clone();
                let alive = key != "result";
                if !alive {
                    snapshot.status = "done".into();
                    snapshot.phase = "finished".into();
                    snapshot.finished_at = Some(snapshot.started + snapshot.elapsed);
                    snapshot.success = true;
                    snapshot.outcome = "PASS: synthetic result".into();
                    snapshot.outcome_code = "PASS".into();
                }
                let mut screen = Dashboard::default();
                if let Some(section) = section {
                    screen.open(section);
                }
                let mut frame = Frame::new(w, h);
                screen.render(&mut frame, &snapshot, alive, BEST);
                let label = if alive { "busy" } else { "done" };
                std::fs::write(
                    output.join(format!("rs-{label}-{w}x{h}-{key}.ansi")),
                    frame.fixture_ansi(),
                )
                .unwrap();
            }
        }
    }
}
