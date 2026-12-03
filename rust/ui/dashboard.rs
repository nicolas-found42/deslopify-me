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
use super::policy::{ParameterScore, Scorecard, parameters as active_parameters, valid_score};
use super::terminal::{BACKGROUND, Frame, LIGHT, NORMAL, Style, rgb, width, wrap};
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

const COLOR_WHITE: Color = rgb(196, 197, 181);
const COLOR_LINK: Color = rgb(175, 199, 222);
const COLOR_GOOD: Color = rgb(135, 215, 135);
const COLOR_WARN: Color = rgb(255, 215, 95);
const COLOR_BAD: Color = rgb(255, 107, 107);
const COLOR_CYAN: Color = rgb(88, 209, 235);
const ACCENT: Color = rgb(229, 81, 186);
const GREY_50: Color = rgb(128, 128, 128);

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

type Line<T = Style> = Vec<(String, T)>;

fn text(text: impl Into<String>, style: Style) -> Line {
    vec![(text.into(), style)]
}

#[derive(Default)]
pub struct Dashboard {
    section: Option<Section>,
    scroll: usize,
    hits: Vec<(usize, Range<usize>, Action)>,
    log_rows: Vec<Option<LogLocation>>,
    viewport: (usize, usize),
    scrollbar_visible: bool,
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

    fn reveal_text(&mut self) {
        let (width, height) = self.viewport;
        if self.section.is_some() || self.scroll != 0 || width < 110 || height < 44 {
            self.open(Section::Text);
        }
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
                self.reveal_text();
            }
            KeyCode::Char(digit) if digit.is_ascii_digit() => {
                let n = digit.to_digit(10).unwrap_or_default() as usize;
                if n <= snapshot.units.len() {
                    state.set_view(n.checked_sub(1));
                    state.set_spotlight(None);
                    self.reveal_text();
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
                self.reveal_text();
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
                self.reveal_text();
            }
            Action::Spotlight(step) if !snapshot.cands.is_empty() => {
                let current = snapshot
                    .spotlight
                    .filter(|&i| i < snapshot.cands.len())
                    .map_or(0, |i| i + 1);
                let next = (current as isize + step).rem_euclid(snapshot.cands.len() as isize + 1)
                    as usize;
                state.set_spotlight(next.checked_sub(1));
                self.reveal_text();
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
        self.viewport = (frame.width, available);
        self.hits.clear();
        for y in header..foot {
            frame.fill(width, y, 1, 1, Style::new(Color::Reset, BACKGROUND));
            frame.widget_boundary(width, y);
        }
        let position = if self.section == Some(Section::Log) && self.scroll > 0 {
            self.log_rows.get(self.scroll).cloned().flatten()
        } else {
            None
        };
        if self.section == Some(Section::Log) {
            self.log_rows.clear();
        }
        let grids = dashboard_flow(
            st,
            result,
            width,
            available,
            self.section,
            alive,
            |anchor| self.log_rows.push(anchor),
        );
        if let Some(position) = position {
            self.scroll = self
                .log_rows
                .iter()
                .position(|item| item.as_ref() == Some(&position))
                .unwrap_or_else(|| self.log_rows.len().saturating_sub(available));
        }
        let max_height = grids.iter().map(DashboardGrid::height).sum::<usize>();
        self.scroll = self.scroll.min(max_height.saturating_sub(available));
        self.scrollbar_visible =
            max_height > available || (max_height == available && self.scrollbar_visible);
        if self.scrollbar_visible && max_height == available {
            let track = Style::new(LIGHT, rgb(0, 0, 0));
            frame.fill(width, header, 1, available, track);
        } else {
            super::setup::setup_layout::scrollbar(
                frame,
                header,
                available,
                max_height,
                self.scroll,
            );
        }
        let mut offset = 0;
        for grid in grids {
            let height = grid.height();
            let visible = self.scroll.saturating_sub(offset)
                ..height.min(self.scroll.saturating_add(available).saturating_sub(offset));
            let mut left = 0;
            let tracks = grid.columns.len();
            for (index, (w, rows)) in grid.columns.into_iter().enumerate() {
                for item in visible.clone() {
                    let y = header + offset + item - self.scroll;
                    if let Some(entry) = rows.get(item) {
                        self.draw_line(frame, y, left, w, entry);
                        if index + 1 < tracks {
                            frame.segment(left + w, y);
                        }
                    } else {
                        frame.segment(left, y);
                    }
                }
                left += w + grid.gap;
            }
            offset += height;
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
        entry: &(Line, Option<RowActions>),
    ) {
        let (line, actions) = entry;
        let mut x = left;
        for (segment, style) in line {
            let remaining = (left + w).saturating_sub(x);
            if remaining == 0 {
                break;
            }
            if segment.is_empty() {
                if w >= 28 && (!self.scrollbar_visible || self.section.is_none()) {
                    frame.empty_segment(x, y, *style);
                }
            } else {
                frame.text(x, y, segment, remaining, *style);
                frame.segment(x, y);
            }
            x += width(segment);
        }
        if x < left + w && (w < 28 || self.section.is_none()) {
            frame.segment(x, y);
        }
        if let Some(actions) = actions {
            let visible_width = w.min(frame.width.saturating_sub(left));
            for (span, action) in &actions.spans {
                let end = span.end.min(visible_width);
                if span.start < end {
                    self.hits.push((y, left + span.start..left + end, *action));
                }
            }
            if let Some(action) = actions.row {
                self.hits.push((y, left..left + w, action));
            }
        }
    }

    fn footer(&mut self, frame: &mut Frame, st: &Snapshot, alive: bool, foot: usize) {
        let width = frame.width;
        let footer = Style::new(rgb(225, 225, 225), super::terminal::SURFACE);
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

type Panel = Vec<(Line, Option<RowActions>)>;

#[derive(Default)]
struct RowActions {
    row: Option<Action>,
    spans: Vec<(Range<usize>, Action)>,
}

impl RowActions {
    fn entire_row(action: Action) -> Self {
        Self {
            row: Some(action),
            spans: Vec::new(),
        }
    }
}

fn push(rows: &mut Panel, value: impl Into<String>, style: Style) {
    rows.push((text(value, style), None));
}

fn add_wrapped(rows: &mut Panel, value: &str, columns: usize, style: Style) {
    for line in wrap(value, columns) {
        push(rows, line, style);
    }
}

struct DashboardGrid {
    columns: Vec<(usize, Panel)>,
    gap: usize,
}

impl DashboardGrid {
    fn single(width: usize, rows: Panel) -> Self {
        Self {
            columns: vec![(width, rows)],
            gap: 0,
        }
    }

    fn height(&self) -> usize {
        self.columns
            .iter()
            .map(|(_, rows)| rows.len())
            .max()
            .unwrap_or(0)
    }
}

fn dashboard_flow(
    st: &Snapshot,
    result: &str,
    width: usize,
    height: usize,
    section: Option<Section>,
    alive: bool,
    log_anchor: impl FnMut(Option<LogLocation>),
) -> Vec<DashboardGrid> {
    if section == Some(Section::Units) && st.units.len() > 1 {
        let mut instruction = Vec::new();
        push_wrapped_line(
            &mut instruction,
            &text(
                "A unit is a part of your text. Select a unit or press [ or ] to switch.",
                Style::new(GREY_78, BACKGROUND),
            ),
            width,
        );
        return vec![
            DashboardGrid::single(width, instruction),
            unit_cards(st, width, None),
        ];
    }
    if let Some(section) = section.filter(|s| *s != Section::Units) {
        let rows = panel(
            section,
            st,
            result,
            width,
            PanelMode::default(),
            alive,
            log_anchor,
        );
        return vec![DashboardGrid::single(width, rows)];
    }
    if width < 28 || height < 6 {
        return vec![DashboardGrid::single(width, compact(st, width, height))];
    }
    let multipart = st.units.len() > 1;
    let short = height < 36 || width < 110;
    let mut top = if short {
        compact(st, width, height)
    } else {
        let mut rows = Vec::new();
        summary(&mut rows, st, width, true);
        if let Some((_, action)) = rows.first_mut() {
            *action = Some(RowActions::entire_row(Action::Section(Section::Summary)));
        }
        rows
    };
    let roomy = width >= 200 && height >= 48;
    let full_scorecard =
        (200..335).contains(&width) && height >= 36 && !selected_scores(st).is_empty();
    let only_exceptions = !roomy && !full_scorecard;
    let tracks = overview_tracks(width);
    let fit_available = height >= 36 && (width >= 190 || (multipart && width >= 160));
    let anchor_outcomes = tracks.len() == 3 && height < 48;
    let blocks = |pad_content| {
        tracks
            .iter()
            .map(|&(w, sections)| {
                let mode = PanelMode {
                    overview: true,
                    only_exceptions,
                    pad_content,
                };
                let blocks = sections
                    .iter()
                    .map(|&section| (section, panel(section, st, result, w, mode, alive, |_| {})))
                    .collect::<Vec<_>>();
                (w, blocks)
            })
            .collect::<Vec<_>>()
    };
    let natural_blocks = blocks(true);
    let natural_height = natural_blocks
        .iter()
        .map(|(_, blocks)| {
            blocks.iter().map(|(_, panel)| panel.len()).sum::<usize>()
                + blocks.len().saturating_sub(1)
        })
        .max()
        .unwrap_or(0);
    let blank = |short| {
        if short {
            (Vec::new(), None)
        } else {
            (text("", NORMAL), None)
        }
    };
    let mut register = multipart.then(|| part_register(st, width));
    let space_for_cards = height.saturating_sub(top.len() + natural_height + 2);
    let mut cards = None;
    if multipart && space_for_cards >= 7 && !(fit_available && anchor_outcomes) {
        let baseline = unit_cards(st, width, Some(1));
        if baseline.height() <= space_for_cards {
            let groups = st.units.len().div_ceil(baseline.columns.len());
            let extra = (space_for_cards - baseline.height()) / groups;
            cards = Some(if extra > 0 {
                unit_cards(st, width, Some(1 + extra))
            } else {
                baseline
            });
        }
    }
    let part_height = cards
        .as_ref()
        .or(register.as_ref())
        .map_or(0, |area| area.height() + 1);
    let needs_fit =
        fit_available && (anchor_outcomes || top.len() + natural_height + part_height + 1 > height);

    if needs_fit {
        let mut grids = vec![DashboardGrid::single(width, top)];
        let mut top_height = grids[0].height();
        if let Some(mut register) = register.take() {
            let limit = height / 5;
            if register.height() > limit {
                for (_, rows) in &mut register.columns {
                    rows.truncate(limit.saturating_sub(1));
                }
                grids.push(register);
                let mut all = Vec::new();
                for row in wrap_styled_rows(
                    &text(
                        format!("All {} parts ↗", st.units.len()),
                        Style::new(COLOR_LINK, BACKGROUND).underline(),
                    ),
                    width,
                ) {
                    all.push((
                        row,
                        Some(RowActions::entire_row(Action::Section(Section::Units))),
                    ));
                }
                grids.push(DashboardGrid::single(width, all));
            } else {
                grids.push(register);
            }
            top_height = grids.iter().map(DashboardGrid::height).sum();
        }
        grids.push(DashboardGrid::single(width, vec![blank(false)]));
        let available = height.saturating_sub(top_height + 2).max(1);
        grids.push(dashboard_columns(
            blocks(false),
            st,
            Some(available),
            anchor_outcomes,
        ));
        return grids;
    }
    top.push(blank(short));
    let summary = DashboardGrid::single(width, top);
    let details = dashboard_columns(natural_blocks, st, None, false);
    let separator = || DashboardGrid::single(width, vec![blank(false)]);
    if let Some(cards) = cards {
        vec![summary, details, separator(), cards]
    } else if let Some(register) = register {
        if height >= 36 && st.units.len() <= 4 {
            vec![summary, register, separator(), details]
        } else {
            vec![summary, details, separator(), register]
        }
    } else {
        vec![summary, details]
    }
}

fn dashboard_columns(
    columns: Vec<(usize, Vec<(Section, Panel)>)>,
    st: &Snapshot,
    available: Option<usize>,
    anchor_outcomes: bool,
) -> DashboardGrid {
    let columns = columns
        .into_iter()
        .map(|(w, mut blocks)| {
            let dividers = blocks.len().saturating_sub(1);
            let mut rest = available.map_or(0, |h| {
                fit_panels(&mut blocks, st, w, h.saturating_sub(dividers))
            });
            let mut column = Vec::new();
            for (section, block) in blocks {
                if !column.is_empty() {
                    column.push((Vec::new(), None));
                }
                if anchor_outcomes && section == Section::Funnel {
                    column.resize_with(column.len() + rest, || (Vec::new(), None));
                    rest = 0;
                }
                column.extend(block);
            }
            (w, column)
        })
        .collect();
    DashboardGrid { columns, gap: 2 }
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
    if panels.iter().map(|(_, rows)| rows.len()).sum::<usize>() > room {
        for (section, rows) in panels.iter_mut() {
            if *section == Section::Lanes && rows.len() > room / 2 {
                *rows = activity_statuses(st, w);
            }
        }
    }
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
        for line in wrap_styled_rows(
            &text(
                format!("{label} ↗"),
                Style::new(COLOR_LINK, BACKGROUND).underline(),
            ),
            w,
        ) {
            rows.push((
                line,
                Some(RowActions::entire_row(Action::Section(*section))),
            ));
        }
    }
    left
}

fn activity_statuses(st: &Snapshot, width: usize) -> Panel {
    let mut groups = indexmap::IndexMap::<_, Vec<_>>::new();
    for cand in &st.cands {
        let status = if in_progress(&cand.status) && cand.ended.is_some() {
            "Stopped"
        } else {
            try_status(&cand.status)
        };
        groups.entry(status).or_default().push(cand.k + 1);
    }
    let mut rows = Vec::new();
    let title = format!(
        "Writers at work · Round {} · {} tries",
        st.iteration,
        st.cands.len()
    );
    push_wrapped_line(
        &mut rows,
        &text(title, Style::new(COLOR_WHITE, BACKGROUND).bold()),
        width,
    );
    for (status, mut ids) in groups {
        let color = match status {
            "Rejected" | "Error" => COLOR_BAD,
            "Scored" => COLOR_GOOD,
            _ => FACT_BLUE,
        };
        let line = vec![
            (
                format!("{:>2} {}", ids.len(), status.to_lowercase()),
                Style::new(color, BACKGROUND).bold(),
            ),
            (
                format!(" · tries {}", ranges(&mut ids)),
                Style::new(GREY_82, BACKGROUND).bold(),
            ),
        ];
        push_wrapped_line(&mut rows, &line, width);
    }
    for line in wrap_styled_rows(
        &text(
            "All tries and writer activity ↗",
            Style::new(COLOR_LINK, BACKGROUND).underline(),
        ),
        width,
    ) {
        rows.push((
            line,
            Some(RowActions::entire_row(Action::Section(Section::Lanes))),
        ));
    }
    rows
}

fn panel_title(section: Section, label: &str, bordered: bool) -> (Line, Style) {
    let ink = match section {
        Section::Text => COLOR_CYAN,
        Section::Summary if bordered => COLOR_CYAN,
        Section::Log | Section::Parameters if bordered => GREY_50,
        Section::Summary | Section::Log | Section::Parameters => LIGHT,
        _ => COLOR_WHITE,
    };
    let base = Style::new(ink, BACKGROUND).bold();
    let split = match section {
        Section::Parameters => label
            .rsplit_once("   ")
            .map(|(label, pass)| (label, format!("   {pass}"))),
        Section::Lanes => label
            .rsplit_once(" · Round ")
            .map(|(label, round)| (label, format!(" · Round {round}"))),
        _ => None,
    };
    let mut line = if let Some((label, detail)) = split {
        let color = if bordered && section == Section::Lanes {
            COLOR_WHITE
        } else if section == Section::Parameters
            && detail
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(3)
                .any(|parts| parts[1] == "of" && parts[0] == parts[2])
        {
            COLOR_GOOD
        } else {
            GREY_82
        };
        vec![
            (label.into(), base),
            (detail, Style::new(color, BACKGROUND).bold()),
        ]
    } else {
        text(label, base)
    };
    if section == Section::Text && !bordered {
        line[0].1.fg = COLOR_WHITE;
    }
    (line, base)
}

#[derive(Clone, Copy, Default)]
struct PanelMode {
    overview: bool,
    only_exceptions: bool,
    pad_content: bool,
}

fn panel(
    section: Section,
    st: &Snapshot,
    result: &str,
    w: usize,
    mode: PanelMode,
    alive: bool,
    mut log_anchor: impl FnMut(Option<LogLocation>),
) -> Panel {
    let overview = mode.overview;
    let narrow = w < 28;
    let inner = if overview || narrow {
        w
    } else {
        w.saturating_sub(4)
    };
    let mut rows = Vec::new();
    match section {
        Section::Summary => summary(&mut rows, st, inner, overview),
        Section::Units | Section::Overview => {}
        Section::Text => draft(&mut rows, st, inner, mode),
        Section::Parameters => parameters(&mut rows, st, inner, mode, overview || narrow),
        Section::Lanes => lanes(&mut rows, st, inner, mode),
        Section::Funnel => funnel(&mut rows, st, inner, overview),
        Section::Writers => writers(&mut rows, st, inner, mode),
        Section::Log => {
            log_anchor(None); // Title row.
            for (line, anchor) in log_content(st, inner, mode) {
                rows.push((line, None));
                log_anchor(anchor);
            }
            if !narrow {
                log_anchor(None); // Bottom border.
            }
        }
        Section::Result => returned(&mut rows, st, result, inner, alive),
    }
    let label = panel_label(section, st);
    let (mut title, mut base) = panel_title(section, &label, !overview && !narrow);
    if section == Section::Text {
        if let Some(candidate) = st.spotlight.and_then(|index| st.cands.get(index)) {
            base.fg = writer_color(st, &candidate.model);
            title[0].1 = base;
        } else if let Some((_, unit)) = current_unit(st) {
            let name = unit["name"].as_str().unwrap_or_default();
            base.fg = unit_ink(st, name);
            if let Some((part, mode)) = label.rsplit_once(" · ") {
                title = vec![
                    (format!("{part} · "), base),
                    (mode.into(), Style::new(COLOR_WHITE, BACKGROUND).bold()),
                ];
            }
        }
    }
    if overview || narrow {
        if overview {
            for (_, style) in &mut title {
                style.underline = true;
            }
            let rule = w.saturating_sub(width(&label) + 2);
            if rule > 3 {
                title.push(("  ".into(), base));
                title.push((
                    "─".repeat(rule),
                    Style::new(rgb(65, 74, 81), BACKGROUND).bold(),
                ));
            }
        }
        for line in wrap_styled_rows(&title, w).into_iter().rev() {
            rows.insert(
                0,
                (line, Some(RowActions::entire_row(Action::Section(section)))),
            );
        }
        return rows;
    }
    let foreground = match section {
        Section::Result if st.status == "error" || st.outcome_code == "FAIL" => COLOR_BAD,
        Section::Result if st.success => COLOR_GOOD,
        Section::Result if st.outcome_code == "NO_EDITABLE_CONTENT" => COLOR_WHITE,
        Section::Result => COLOR_WARN,
        Section::Lanes | Section::Funnel => ACCENT,
        Section::Text => match st.spotlight.and_then(|index| st.cands.get(index)) {
            Some(candidate) => writer_color(st, &candidate.model),
            None if recent_draft(st) => COLOR_GOOD,
            None => current_unit(st)
                .and_then(|(_, unit)| unit["name"].as_str())
                .map_or(COLOR_CYAN, |name| unit_ink(st, name)),
        },
        Section::Parameters | Section::Log => GREY_50,
        _ => COLOR_CYAN,
    };
    let border = Style::new(foreground, BACKGROUND);
    let mut top = Vec::new();
    if width(&label) <= w - 6 {
        let fill = w.saturating_sub(6 + width(&label));
        top.push(("╭─".into(), border));
        if title.len() == 1 && (section != Section::Text || st.spotlight.is_some()) {
            top.push((format!(" {} ", title[0].0), title[0].1));
        } else if section == Section::Text && title.len() == 1 && st.spotlight.is_none() {
            top.push((" ".into(), base));
            top.extend(title);
            top.push((" ".into(), base));
        } else {
            title[0].0.insert(0, ' ');
            title.push((" ".into(), base));
            top.extend(title);
        }
        top.push(("─".repeat(fill), border));
        top.push(("─╮".into(), border));
    } else {
        top.push((format!("╭{}╮", "─".repeat(w - 2)), border));
        for line in wrap_styled_rows(&title, inner).into_iter().rev() {
            rows.insert(0, (line, None));
        }
    }
    let mut bordered = vec![(top, Some(RowActions::entire_row(Action::Section(section))))];
    for (line, mut actions) in rows {
        let used = line.iter().map(|(s, _)| width(s)).sum::<usize>();
        let mut pieces = vec![("│".into(), border), (" ".into(), NORMAL)];
        pieces.extend(line);
        let remaining = inner.saturating_sub(used);
        if remaining > 0 {
            pieces.push((" ".repeat(remaining), NORMAL));
        }
        pieces.push((" ".into(), NORMAL));
        pieces.push(("│".into(), border));
        if let Some(actions) = &mut actions {
            for (span, _) in &mut actions.spans {
                *span = span.start + 2..span.end + 2;
            }
        }
        bordered.push((pieces, actions));
    }
    push(&mut bordered, format!("╰{}╯", "─".repeat(w - 2)), border);
    bordered
}

const INSERTED: Color = rgb(178, 219, 190);
const DELETED: Color = rgb(226, 168, 172);
const SPOTLIGHT_BG: Color = rgb(38, 38, 48);
const LANES_LINK: Color = rgb(183, 187, 255);
const RECENT: Color = rgb(21, 21, 21);

const RUN_HELP: &str = "Writers propose edits. The judge checks meaning before it scores an edit.";
const SCORE_INK: Color = rgb(228, 228, 228);
const GREY_78: Color = rgb(198, 198, 198);
const GREY_70: Color = rgb(178, 178, 178);
const GREY_74: Color = rgb(188, 188, 188);

const GREY_82: Color = rgb(208, 208, 208);
const FACT_BLUE: Color = rgb(180, 214, 231);

fn run_title(st: &Snapshot, linked: bool) -> Line {
    let (status, color) = status(st);
    let style = |color| {
        let mut style = Style::new(color, BACKGROUND).bold();
        style.underline = linked;
        style
    };
    let mut title = text(status, style(color));
    if st.iteration > 0 {
        title.push((format!("  ·  Round {}", st.iteration), style(COLOR_WHITE)));
        let maximum = &st.cfg["max_iters"];
        if let Some(wide) = crate::json::wide_count(maximum) {
            title.push((format!(" of {wide}"), style(GREY_82)));
        } else if let Some(maximum) = maximum.as_u64().filter(|&n| n > 0) {
            title.push((format!(" of {maximum}"), style(GREY_82)));
        }
    }
    title
}

fn run_totals(st: &Snapshot) -> Vec<(&'static str, String)> {
    let mut totals = vec![
        ("Elapsed", mmss(st.elapsed)),
        ("Spent", format!("${:.3}", st.cost_jev + st.cost_gen)),
    ];
    if let Some(budget) = st.cfg["budget"].as_f64().filter(|&n| n != 0.0) {
        totals.push(("Budget", format!("${budget:.2}")));
    }
    totals
}

fn line_width(line: &Line) -> usize {
    line.iter().map(|(s, _)| width(s)).sum()
}

/// Wrap styled spans on word boundaries and retain each word's trailing spaces.
fn wrap_styled_rows<T: Copy>(parts: &Line<T>, columns: usize) -> Vec<Line<T>> {
    static WORD: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\s*\S+\s*").unwrap());
    let sanitized = parts
        .iter()
        .any(|(value, _)| value.chars().any(needs_cell_sanitizing))
        .then(|| sanitize_styled_cells(parts));
    let parts = sanitized.as_ref().unwrap_or(parts);
    let columns = columns.max(1);
    let plain: String = parts.iter().map(|(text, _)| text.as_str()).collect();
    let (mut paragraph_start, mut output) = (0, Vec::new());
    for paragraph in plain.split('\n') {
        let mut cuts = vec![0];
        let mut used = 0;
        for word in WORD.find_iter(paragraph) {
            let body = word.as_str();
            let nonspace = width(body.trim_end());
            if used + nonspace <= columns {
                used += width(body);
            } else if nonspace > columns {
                if word.start() > 0 {
                    cuts.push(word.start());
                }
                used = 0;
                for (i, grapheme) in
                    unicode_segmentation::UnicodeSegmentation::grapheme_indices(body, true)
                {
                    let cells = width(grapheme);
                    if used > 0 && used + cells > columns {
                        cuts.push(word.start() + i);
                        used = 0;
                    }
                    used += cells;
                }
            } else if used > 0 && word.start() > 0 {
                cuts.push(word.start());
                used = width(body);
            }
        }
        cuts.push(paragraph.len());
        for slice in cuts.windows(2) {
            let lo = paragraph_start + slice[0];
            let value = &paragraph[slice[0]..slice[1]];
            let hi = lo + cell_prefix(value, columns).len();
            let mut position = 0;
            let mut row = Vec::new();
            for (s, style) in parts {
                let next = position + s.len();
                let (l, r) = (lo.max(position), hi.min(next));
                if l < r {
                    row.push((s[l - position..r - position].to_owned(), *style));
                }
                position = next;
            }
            output.push(row);
        }
        paragraph_start += paragraph.len() + 1;
    }
    output
}

fn needs_cell_sanitizing(c: char) -> bool {
    matches!(c, '\t' | '\u{7}' | '\u{8}' | '\u{b}' | '\u{c}' | '\r')
}

fn sanitize_styled_cells<T: Copy>(parts: &Line<T>) -> Line<T> {
    let mut column = 0;
    let mut sanitized = Vec::with_capacity(parts.len());
    for (value, style) in parts {
        let mut text = String::new();
        for cell in unicode_segmentation::UnicodeSegmentation::graphemes(value.as_str(), true) {
            match cell {
                "\t" => {
                    let tab = 8 - column % 8;
                    text.push_str(&" ".repeat(tab));
                    column += tab;
                }
                "\n" | "\r\n" => {
                    text.push('\n');
                    column = 0;
                }
                _ if cell.starts_with(needs_cell_sanitizing) => {}
                _ => {
                    text.push_str(cell);
                    column += width(cell);
                }
            }
        }
        sanitized.push((text, *style));
    }
    sanitized
}

fn cell_prefix(s: &str, cells: usize) -> &str {
    let mut used = 0;
    for (at, g) in unicode_segmentation::UnicodeSegmentation::grapheme_indices(s, true) {
        used += width(g);
        if used > cells {
            return &s[..at];
        }
    }
    s
}

fn excerpt(value: &str, limit: usize) -> String {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if width(&value) <= limit {
        return value;
    }
    let prefix = cell_prefix(&value, limit.saturating_sub(1));
    let prefix = prefix
        .rsplit_once(' ')
        .filter(|(_, tail)| tail.chars().count() < 14)
        .map_or(prefix, |(head, _)| head);
    format!("{}…", prefix.trim_end())
}

fn ending_excerpt(value: &str, limit: usize) -> String {
    if width(value) <= limit {
        return value.into();
    }
    let mut space = limit.saturating_sub(1);
    let mut offset = value.len();
    for (i, g) in unicode_segmentation::UnicodeSegmentation::grapheme_indices(value, true).rev() {
        let cells = width(g);
        if cells > space {
            break;
        }
        space -= cells;
        offset = i;
    }
    let mut tail = &value[offset..];
    if value[..offset]
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_whitespace())
    {
        if let Some((_, rest)) = tail.split_once(' ') {
            tail = rest;
        }
    }
    format!("…{}", tail.trim_start())
}

fn draft_edges(draft: &str) -> (String, String) {
    static BREAK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\n\s*\n").unwrap());
    static ABBR: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(r"\b(?:[A-Za-z]\.){2,}(?=\s+[a-z])").unwrap()
    });
    static EAST_ASIAN: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(r"(?<=[。！？])\s*(?=[^。！？」「』”’\s])").unwrap()
    });
    let mut blocks = BREAK.split(draft.trim());
    let first = blocks.next().unwrap_or_default();
    let last = blocks.last().unwrap_or(first);
    let spans = |block| {
        let view = ABBR.replace_all(block, |m: &fancy_regex::Captures<str>| {
            m[0].replace('.', "·")
        });
        crate::preservation::sentence_spans(&view, true)
    };
    let at = |raw: &str, chars| {
        raw.char_indices()
            .nth(chars)
            .map_or(raw.len(), |(byte, _)| byte)
    };
    let start_spans = spans(first);
    let end_spans = if first == last {
        start_spans.clone()
    } else {
        spans(last)
    };
    let first = start_spans
        .get(1)
        .map_or(first, |s| first[..at(first, s.start)].trim_end());
    let last = end_spans
        .last()
        .filter(|s| s.end == last.chars().count())
        .map_or(last, |s| &last[at(last, s.start)..]);
    let first = EAST_ASIAN
        .find(first)
        .ok()
        .flatten()
        .map_or(first, |m| &first[..m.start()]);
    let last = EAST_ASIAN
        .find_iter(last)
        .filter_map(Result::ok)
        .last()
        .map_or(last, |m| &last[m.end()..]);
    (
        first.split_whitespace().collect::<Vec<_>>().join(" "),
        last.split_whitespace().collect::<Vec<_>>().join(" "),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Excerpt {
    Whole,
    Head,
    Tail,
    Both,
}

struct Fact {
    section: Section,
    label: String,
    value: String,
    color: Color,
    excerpt: Excerpt,
}

impl Fact {
    fn new(section: Section, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            section,
            label: label.into(),
            value: value.into(),
            color: FACT_BLUE,
            excerpt: Excerpt::Whole,
        }
    }

    fn prose(mut self, mode: Excerpt, color: Color) -> Self {
        self.excerpt = mode;
        self.color = color;
        self
    }

    fn line(&self, value: &str, w: usize) -> Line {
        let label_width = width(&self.label) + 2;
        let value = if !value.contains(' ')
            && width(value) > value.chars().count()
            && w > label_width + 2
        {
            let head = cell_prefix(value, w - label_width);
            if head.len() < value.len() {
                format!("{head}\n{}", &value[head.len()..])
            } else {
                value.into()
            }
        } else {
            value.into()
        };
        vec![
            (
                self.label.clone(),
                Style::new(self.color, BACKGROUND).bold().underline(),
            ),
            (format!("  {value}"), NORMAL),
        ]
    }

    fn clipped(&self, w: usize, rows: usize) -> Line {
        static TRACE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)\b(?:trace|request|correlation)[ _-]?id\s*[:=]\s*[\w./:-]{16,}")
                .unwrap()
        });
        let message = if self.excerpt == Excerpt::Both {
            TRACE.replace_all(&self.value, "…")
        } else {
            std::borrow::Cow::Borrowed(self.value.as_str())
        };
        let mut budget = (w * rows).saturating_sub(width(&self.label) + 2);
        while budget > 0 {
            let value = match self.excerpt {
                Excerpt::Head => excerpt(&message, budget),
                Excerpt::Tail => ending_excerpt(&message, budget),
                _ if width(&message) <= budget => message.to_string(),
                _ => {
                    let prefix = excerpt(&message, (budget / 3).max(1));
                    let prefix = prefix.trim_end_matches('…').trim_end();
                    let suffix =
                        ending_excerpt(&message, budget.saturating_sub(width(prefix) + 1).max(1));
                    format!("{prefix} {suffix}")
                }
            };
            let line = self.line(&value, w);
            let wrapped = wrap_styled_rows(&line, w);
            if wrapped.len() <= rows {
                return line;
            }
            budget = budget.saturating_sub(wrapped.last().map_or(1, line_width).max(1));
        }
        self.line("…", w)
    }
}

fn compact(st: &Snapshot, w: usize, height: usize) -> Panel {
    use Excerpt::*;
    use Section::*;
    let mut title = run_title(st, true);
    let totals = run_totals(st);
    let totals_line = totals
        .iter()
        .map(|(label, value)| format!("{label} {value}"))
        .collect::<Vec<_>>()
        .join("  ·  ");
    let totals_fit = line_width(&title) + 5 + width(&totals_line) <= w;
    if totals_fit {
        title.push((
            format!("  ·  {totals_line}"),
            Style::new(GREY_82, BACKGROUND).bold(),
        ));
    }
    let outcome = outcome(st);
    let activity = activity(st);
    let mut facts = Vec::new();
    if !outcome.is_empty() {
        facts.push(Fact::new(Summary, "Outcome", outcome));
    } else if !activity.is_empty() && !st.phase.starts_with(&format!("round {}:", st.iteration)) {
        facts.push(Fact::new(Summary, "Now", activity));
    }
    if st.iteration == 0 && outcome.is_empty() {
        facts.push(Fact::new(Summary, "How it works", RUN_HELP).prose(Head, FACT_BLUE));
    }
    let unit = current_unit(st).map(|(_, unit)| unit);
    let field = |key: &str| unit.and_then(|u| u[key].as_str());
    let draft = field("text").unwrap_or(&st.text);
    let (opening, ending) = draft_edges(draft);
    let label =
        field("name").map_or_else(|| "Best text".into(), |name| format!("Best text in {name}"));
    let all = draft.split_whitespace().collect::<Vec<_>>().join(" ");
    let show_ending = !ending.is_empty() && (opening != all || width(&opening) > w * 2);
    facts.push(
        Fact::new(
            Text,
            label,
            if opening.is_empty() {
                "No draft yet".into()
            } else {
                opening
            },
        )
        .prose(Head, FACT_BLUE),
    );
    if show_ending {
        facts.push(Fact::new(Text, "Last words", ending).prose(Tail, FACT_BLUE));
    }
    let scores = selected_scores(st);
    let card = Scorecard::from_values(st, &scores);
    let (passed, total) = card.pass_count();
    let check = if scores.is_empty() {
        if outcome.is_empty() {
            "Waiting for scores".into()
        } else {
            "No parameter scores".into()
        }
    } else if let Some(worst) = card.rows.into_iter().min_by(ParameterScore::by_margin) {
        let label = capitalize(parameter_name(worst.parameter.id, worst.parameter.label));
        match worst.value {
            None => format!("{passed} of {total} pass · {label} has no score"),
            Some(v) if passed < total => {
                let (value, floor) = formatted_score(Some(v), worst.parameter.floor);
                format!("{passed} of {total} pass · {label} · score {value} (floor {floor})")
            }
            _ => format!("All {total} pass"),
        }
    } else {
        format!("All {total} pass")
    };
    facts.push(Fact::new(Parameters, "Parameters", check));
    let problem = st
        .cands
        .iter()
        .filter(|c| matches!(c.status.as_str(), "error" | "rejected") && !c.reason.is_empty())
        .max_by(|a, b| {
            (a.status == "error")
                .cmp(&(b.status == "error"))
                .then_with(|| a.ended.unwrap_or(0.0).total_cmp(&b.ended.unwrap_or(0.0)))
                .then(a.k.cmp(&b.k))
        });
    if let Some(problem) = problem {
        let label = if problem.status == "error" {
            "Error in try"
        } else {
            "Rejected try"
        };
        facts.push(
            Fact::new(
                Lanes,
                format!("{label} {}", problem.k + 1),
                problem
                    .reason
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .prose(Both, COLOR_BAD),
        );
    } else {
        let active = st
            .cands
            .iter()
            .filter(|c| {
                c.ended.is_none()
                    && matches!(
                        c.status.as_str(),
                        "generating" | "checking" | "repairing" | "faithful?" | "scoring"
                    )
            })
            .count();
        let queued = st
            .cands
            .iter()
            .filter(|c| c.ended.is_none() && c.status == "queued")
            .count();
        facts.push(Fact::new(
            Lanes,
            "Tries",
            format!("{active} in progress · {queued} waiting to start"),
        ));
    }
    let count = |name| st.funnel.get(name).copied().unwrap_or(0);
    let tries = |n| if n == 1 { "try" } else { "tries" };
    let planned = count("planned");
    let scored = count("scored");
    let stage = facts.len();
    if planned > 0 {
        facts.push(Fact::new(
            Funnel,
            "Meaning check",
            format!(
                "{} passed · {planned} {} planned",
                count("meaning_passed"),
                tries(planned)
            ),
        ));
    } else if !st.cands.is_empty() || count("tries") > 0 {
        facts.push(Fact::new(
            Funnel,
            "Try progress",
            format!("{scored} {} scored", tries(scored)),
        ));
    } else {
        facts.push(Fact::new(Funnel, "Try progress", "No tries yet"));
    }
    static REVIEW: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\s*try (\d+)\b.*?\bneeds (?:semantic )?review:\s*").unwrap()
    });
    let mut reviewing = None;
    for (index, (_, message, _)) in st.logq.iter().enumerate().rev() {
        if let Some(found) = REVIEW.captures(message) {
            reviewing = Some(index);
            let reason = message[found.get(0).unwrap().end()..]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            facts.push(
                Fact::new(Log, format!("Try {} review", &found[1]), reason).prose(Tail, COLOR_WARN),
            );
            break;
        }
    }
    let writers = writer_team(st);
    let size = writers
        .iter()
        .map(|name| st.cfg["copies"][name.as_str()].as_u64().unwrap_or(1))
        .sum::<u64>();
    let mut extra = vec![Fact::new(
        Writers,
        "Writer team",
        format!("{size} {}", if size == 1 { "writer" } else { "writers" }),
    )];
    if !totals_fit {
        extra.extend(
            totals
                .into_iter()
                .map(|(label, value)| Fact::new(Summary, label, value)),
        );
    }
    let explanation = field("change").unwrap_or_else(|| {
        if unit.is_none() || st.win["unit"].as_str() == field("name") {
            &st.change
        } else {
            ""
        }
    });
    if !explanation.is_empty() && draft != field("source").unwrap_or(&st.source_text) {
        extra.insert(
            0,
            Fact::new(Text, "Why this edit", explanation).prose(Whole, ACCENT),
        );
    }
    if st.units.len() > 1 {
        let name = field("name").map_or_else(String::new, |name| format!("{name} · "));
        let finished = st.units.iter().filter(|u| u["done"] == true).count();
        extra.push(Fact::new(
            Units,
            "Units",
            format!("{name}{finished} of {} finished", st.units.len()),
        ));
    }
    if let Some((t, msg, _)) = st.logq.back() {
        if reviewing != Some(st.logq.len() - 1) {
            extra.push(Fact::new(
                Log,
                if reviewing.is_some() { "Latest" } else { "Log" },
                format!("{}  {}", mmss(*t), msg.trim()),
            ));
        }
    } else {
        extra.push(Fact::new(Log, "Log", "No events yet"));
    }

    let room = height
        .saturating_sub(wrap_styled_rows(&title, w).len())
        .max(1);
    let heights = |facts: &[Fact], span| {
        facts
            .iter()
            .map(|f| wrap_styled_rows(&f.line(&f.value, span), span).len())
            .collect::<Vec<_>>()
    };
    let mut needed = heights(&facts, w);
    if needed.iter().sum::<usize>() > room {
        let link = facts[stage].line(&facts[stage].value, w);
        if line_width(&title) + 3 + line_width(&link) <= w {
            title.push(("   ".into(), NORMAL));
            title.extend(link);
            facts.remove(stage);
            needed.remove(stage);
        }
    }
    let mut rows: Panel = wrap_styled_rows(&title, w)
        .into_iter()
        .map(|line| (line, Some(RowActions::entire_row(Action::Section(Summary)))))
        .collect();
    let mut split = facts.len();
    let mut span = w;
    if w >= 124 && facts.len() > 1 {
        let half = (w - 3) / 2;
        let sizes = heights(&facts, half);
        let height_at = |i| {
            sizes[..i]
                .iter()
                .sum::<usize>()
                .max(sizes[i..].iter().sum())
        };
        let index = (1..facts.len()).min_by_key(|&i| height_at(i)).unwrap();
        if height_at(index) <= room || height_at(index) < needed.iter().sum() {
            split = index;
            span = half;
            needed = sizes;
        }
    }
    let fit = |begin: usize, end: usize| {
        let mut allocated = (begin..end)
            .map(|i| {
                if facts[i].excerpt == Whole {
                    needed[i]
                } else {
                    1
                }
            })
            .collect::<Vec<_>>();
        let mut spare = room.saturating_sub(allocated.iter().sum());
        let mut pending = (begin..end)
            .filter(|&i| allocated[i - begin] < needed[i])
            .collect::<Vec<_>>();
        pending.sort_by_key(|&i| needed[i]);
        for i in &pending {
            if spare > 0 {
                allocated[i - begin] += 1;
                spare -= 1;
            }
        }
        for i in pending {
            let grant = spare.min(needed[i] - allocated[i - begin]);
            allocated[i - begin] += grant;
            spare -= grant;
        }
        (begin..end)
            .flat_map(|i| {
                let f = &facts[i];
                let grant = allocated[i - begin];
                let line = if needed[i] <= grant {
                    f.line(&f.value, span)
                } else {
                    f.clipped(span, grant)
                };
                wrap_styled_rows(&line, span)
                    .into_iter()
                    .map(|l| (l, Some(RowActions::entire_row(Action::Section(f.section)))))
            })
            .collect::<Panel>()
    };
    let mut left = fit(0, split);
    if split < facts.len() {
        let right = fit(split, facts.len());
        left.resize_with(left.len().max(right.len()), || (Vec::new(), None));
        for ((l, action), (r, alt)) in left.iter_mut().zip(right) {
            l.push((" ".repeat((span + 3).saturating_sub(line_width(l))), NORMAL));
            l.extend(r);
            *action = action.take().or(alt);
        }
    }
    rows.extend(left);
    let (mut line, mut action) = (Vec::new(), None);
    for f in extra {
        let next = f.line(
            &excerpt(&f.value, w.saturating_sub(width(&f.label) + 2).max(1)),
            w,
        );
        if !line.is_empty() && line_width(&line) + 3 + line_width(&next) > w {
            rows.push((std::mem::take(&mut line), action.take()));
        }
        if !line.is_empty() {
            line.push(("   ".into(), NORMAL));
        }
        line.extend(next);
        action.get_or_insert_with(|| RowActions::entire_row(Action::Section(f.section)));
    }
    if !line.is_empty() {
        rows.push((line, action));
    }
    rows
}

fn writer_team(st: &Snapshot) -> Vec<String> {
    st.cfg["writers"]
        .as_array()
        .filter(|writers| !writers.is_empty())
        .map_or_else(
            || st.model_stats.keys().cloned().collect(),
            |writers| {
                writers
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            },
        )
}

fn status(st: &Snapshot) -> (&'static str, crossterm::style::Color) {
    match st.status.as_str() {
        "error" => ("Run ended with an error", COLOR_BAD),
        "stopped" => ("Run stopped", COLOR_WARN),
        "done" => (
            "Run finished",
            if st.success { COLOR_GOOD } else { COLOR_WARN },
        ),
        _ if st.abort_requested => ("Stopping now", COLOR_WARN),
        _ if st.stop_requested => ("Stopping after this round", COLOR_WARN),
        "starting" => ("Starting the run", COLOR_WHITE),
        _ => ("Run in progress", COLOR_WHITE),
    }
}

fn activity(st: &Snapshot) -> String {
    if st.status != "running" {
        return String::new();
    }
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
    if !matches!(st.status.as_str(), "done" | "stopped" | "error") {
        return "";
    }
    match st.outcome_code.as_str() {
        "PASS" => "The document passed final validation.",
        "FAIL" => "Final validation found a problem.",
        "INCOMPLETE" => "Final validation could not confirm a pass.",
        "NO_EDITABLE_CONTENT" => "All content was protected. The text stayed the same.",
        _ => &st.outcome,
    }
}

fn summary(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    let mut title = run_title(st, overview);
    let totals = run_totals(st);
    let result = outcome(st);
    let activity = activity(st);
    let writers = writer_team(st);
    let winning_model = st.win["model"].as_str().filter(|name| !name.is_empty());
    let names = writer_names(writers.iter().map(String::as_str).chain(winning_model));
    let mut points = Vec::new();
    if !result.is_empty() {
        points.push(text(result, NORMAL.bold()));
    } else if !activity.is_empty() {
        points.push(text(activity, NORMAL));
    }
    if st.iteration == 0 && result.is_empty() && overview {
        points.push(text(RUN_HELP, NORMAL));
    }
    let card = (!st.scores.is_empty()).then(|| Scorecard::document(st));
    if let Some(card) = &card {
        let (passing, total) = card.pass_count();
        points.push(text(
            format!("{passing} of {total} document parameters pass"),
            NORMAL,
        ));
    }
    if st.units.len() > 1 {
        let finished = st.units.iter().filter(|u| u["done"] == true).count();
        points.push(text(
            format!("{finished} of {} units finished", st.units.len()),
            NORMAL,
        ));
    }
    if st.win.as_object().is_some_and(|win| !win.is_empty())
        && st
            .changed_at
            .is_some_and(|at| (0.0..8.0).contains(&(current_time() - at)))
        && result.is_empty()
    {
        let mut best = String::from("New best text");
        if let Some(unit) = st.win["unit"].as_str().filter(|unit| !unit.is_empty()) {
            best.push_str(&format!(" in {unit}"));
        }
        if !overview {
            if let Some(name) = winning_model.and_then(|model| names.get(model)) {
                best.push_str(&format!(" from {name}"));
            }
        }
        best.push('.');
        if let (Some(before), Some(after)) = (st.win["before"].as_i64(), st.win["after"].as_i64()) {
            best.push_str(&format!(
                " {before} to {after} parameters below their floors."
            ));
        }
        if !overview {
            if let Some(focus) = st.win["label"].as_str().filter(|label| !label.is_empty()) {
                best.push_str(&format!(" Edit focus  {focus}."));
            }
        }
        points.push(text(best, Style::new(COLOR_GOOD, BACKGROUND)));
    }
    let grey = Style::new(GREY_82, BACKGROUND);
    let totals_line = |start| {
        totals
            .iter()
            .skip(start)
            .map(|(label, value)| format!("{label} {value}"))
            .collect::<Vec<_>>()
            .join("  ·  ")
    };
    if overview {
        title.push((format!("  ·  {}", totals_line(0)), grey.bold()));
        push_wrapped_line(rows, &title, w);
        if !points.is_empty() {
            let mut line = Vec::new();
            for point in points {
                if !line.is_empty() {
                    line.push(("  ·  ".into(), NORMAL));
                }
                line.extend(point);
            }
            push_wrapped_line(rows, &coalesce_style(line, NORMAL), w);
        }
        return;
    }
    push_wrapped_line(rows, &title, w);
    push_wrapped_line(
        rows,
        &text(
            format!("Elapsed {} (minutes and seconds)", totals[0].1),
            NORMAL,
        ),
        w,
    );
    push_wrapped_line(rows, &text(totals_line(1), NORMAL), w);
    if let Some(limit) = st.cfg["time_limit"].as_f64().filter(|&limit| limit != 0.0) {
        push_wrapped_line(
            rows,
            &text(format!("Time limit {}", mmss(limit)), NORMAL),
            w,
        );
    }
    for point in points {
        push_wrapped_line(rows, &point, w);
    }
    if !result.is_empty() {
        push_wrapped_line(
            rows,
            &text(format!("Outcome code {}", st.outcome_code), grey),
            w,
        );
        static CODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^(?:PASS|FAIL|INCOMPLETE|NO EDITABLE CONTENT|ERROR|STOPPED):\s*")
                .unwrap()
        });
        let reason = CODE.replace(&st.outcome, "");
        if !reason.is_empty() {
            push_wrapped_line(rows, &text(reason, NORMAL), w);
        }
    }
    if let Some(card) = card {
        let mean = card
            .diagnostic_mean()
            .map_or_else(|| "unavailable".into(), |mean| format!("{mean:.3}"));
        push_wrapped_line(
            rows,
            &text(
                format!("Average parameter score (for reference) {mean}"),
                grey,
            ),
            w,
        );
    }
    let mut history = st
        .rounds
        .iter()
        .filter_map(|round| round["n_fail"].as_number());
    if let Some(first) = history.next() {
        if let Some(last) = history.last() {
            let scope = if st.units.len() > 1 {
                " across all units"
            } else {
                ""
            };
            push_wrapped_line(
                rows,
                &text(
                    format!(
                        "Parameters below their floors{scope}. First round {first}. Latest round {last}."
                    ),
                    NORMAL,
                ),
                w,
            );
        }
    }
    if !st.source_text.is_empty() && !st.text.is_empty() && st.source_text != st.text {
        let (_, removed, original) = word_changes(&st.source_text, &st.text);
        let percent = if original == 0 {
            0.0
        } else {
            100.0 * (removed as f64 / original as f64).min(1.0)
        };
        push_wrapped_line(
            rows,
            &text(format!("{percent:.0}% of the input edited"), NORMAL),
            w,
        );
    }
    if !writers.is_empty() {
        let team = writers
            .iter()
            .map(|writer| {
                let count = st.cfg["copies"][writer].as_u64().unwrap_or(1);
                if count > 1 {
                    format!("{} ×{count}", names[writer.as_str()])
                } else {
                    names[writer.as_str()].clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        push_wrapped_line(rows, &text(format!("Writer team  {team}"), NORMAL), w);
    }
    if let Some(judge) = st.cfg["jev_model"]
        .as_str()
        .filter(|judge| !judge.is_empty())
    {
        push_wrapped_line(
            rows,
            &text(format!("Judge  TypeSafe Jev ({judge})"), NORMAL),
            w,
        );
    }
    push(rows, "", NORMAL);
    push_wrapped_line(rows, &text(RUN_HELP, NORMAL), w);
    push_wrapped_line(
        rows,
        &text(
            "Each try asks one writer for an edit. One batch of tries is a round.",
            NORMAL,
        ),
        w,
    );
    if st.units.len() > 1 {
        push_wrapped_line(
            rows,
            &text(
                "A unit is a part of the document that the app edits on its own.",
                NORMAL,
            ),
            w,
        );
    }
    if st.cfg["budget"].as_f64().is_some_and(|v| v != 0.0) {
        push_wrapped_line(
            rows,
            &text("The app checks the budget after each round.", NORMAL),
            w,
        );
    }
}

fn push_wrapped_line(rows: &mut Panel, line: &Line, width: usize) {
    rows.extend(
        wrap_styled_rows(line, width)
            .into_iter()
            .map(|line| (line, None)),
    );
}

fn push_wrapped_links(rows: &mut Panel, parts: &[(&str, Style, Option<Action>)], columns: usize) {
    let parts = parts
        .iter()
        .map(|&(label, style, action)| (label.to_owned(), (style, action)))
        .collect();
    for wrapped in wrap_styled_rows(&parts, columns) {
        let mut line = Vec::with_capacity(wrapped.len());
        let mut col = 0;
        let mut actions = RowActions::default();
        for (label, (style, action)) in wrapped {
            let end = col + width(&label);
            if let Some(action) = action {
                actions.spans.push((col..end, action));
            }
            col = end;
            line.push((label, style));
        }
        rows.push((line, (!actions.spans.is_empty()).then_some(actions)));
    }
}

fn pad_rows<A>(rows: &mut [(Line, Option<A>)], width: usize, style: Style) {
    for (line, _) in rows {
        let width = width.saturating_sub(line_width(line));
        if width > 0 {
            if let Some((last, _)) = line.last_mut().filter(|(_, current)| *current == style) {
                last.push_str(&" ".repeat(width));
            } else {
                line.push((" ".repeat(width), style));
            }
        }
    }
}

fn unit_ink(st: &Snapshot, name: &str) -> Color {
    const COLORS: [Color; 6] = [
        rgb(175, 135, 255),
        rgb(95, 215, 255),
        rgb(255, 175, 95),
        COLOR_GOOD,
        rgb(215, 135, 215),
        COLOR_WARN,
    ];
    st.units
        .iter()
        .position(|u| u["name"] == name)
        .map_or(GREY_82, |i| COLORS[i % COLORS.len()])
}

fn unit_state(unit: &Value) -> (&'static str, Color) {
    if unit["done"] == true {
        if unit["passed"] == true {
            ("Passed", COLOR_GOOD)
        } else {
            ("Stopped", COLOR_WARN)
        }
    } else if unit["confirmed"] == true && unit["n_fail"].as_u64() == Some(0) {
        ("Polishing after a pass", COLOR_GOOD)
    } else {
        ("Searching", COLOR_WHITE)
    }
}

fn unit_scores(unit: &Value) -> Option<HashMap<&str, f64>> {
    let values = unit["scores"].as_object()?;
    Some(
        values
            .iter()
            .filter_map(|(id, value)| value.as_f64().map(|score| (id.as_str(), score)))
            .collect(),
    )
}

fn unit_card(st: &Snapshot, i: usize, columns: usize, preview_rows: Option<usize>) -> Panel {
    let unit = &st.units[i];
    let name = unit["name"].as_str().unwrap_or_default();
    let selected = current_unit(st).is_some_and(|(selected, _)| selected == i);
    let fresh = unit_is_fresh(unit);
    let (status, color) = unit_state(unit);
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    let grey = Style::new(GREY_78, BACKGROUND);
    let good = Style::new(COLOR_GOOD, BACKGROUND);
    let state_style = Style::new(color, BACKGROUND);
    let mut status_line = text(status, state_style);
    let active = live_for_unit(st, name);
    if active > 0 {
        status_line.push((format!(" · {active} active {}", try_noun(active)), white));
    }
    if fresh {
        status_line.push((" · Just improved".into(), good.bold()));
    }
    let narrow = columns < 28;
    let inner = if narrow {
        columns
    } else {
        columns.saturating_sub(4)
    };
    let mut body = Vec::new();
    push_wrapped_line(&mut body, &status_line, inner);
    let status_height = body.len();
    let scores = unit_scores(unit).unwrap_or_default();
    let words = unit["words"].as_u64().unwrap_or_default();
    let source = unit["source"].as_str().unwrap_or_default();
    let value = unit["text"].as_str().unwrap_or_default();
    if scores.is_empty() {
        push_wrapped_line(&mut body, &text("Waiting for scores", white), inner);
    } else {
        let (passing, total) = Scorecard::from_values(st, &scores).pass_count();
        let mean = unit["mean"].as_f64().unwrap_or_default();
        let line = vec![
            (
                format!("{passing} of {total} parameters pass"),
                if passing == total {
                    good.bold()
                } else {
                    white.bold()
                },
            ),
            (format!(" · Average score {mean:.3}"), white),
        ];
        push_wrapped_line(&mut body, &line, inner);
    }
    push_wrapped_line(
        &mut body,
        &text(
            format!(
                "Words in your input {} · Words now {words}",
                word_count(source)
            ),
            white,
        ),
        inner,
    );
    let (_, removed, count) = word_changes(source, value);
    let edited = if count == 0 {
        0.0
    } else {
        100.0 * (removed as f64 / count as f64).min(1.0)
    };
    push_wrapped_line(
        &mut body,
        &text(format!("{edited:.0}% of the input edited"), grey),
        inner,
    );
    if preview_rows.is_none() {
        let wins = unit["wins"].as_u64().unwrap_or_default();
        let mut line = text(format!("New best texts {wins}"), grey);
        if let Some(since) = unit["stagnant"]
            .as_u64()
            .filter(|&n| n > 0 && unit["done"] != true)
        {
            let noun = if since == 1 { "round" } else { "rounds" };
            line.push((format!(" · {since} {noun} since a new best text"), grey));
        }
        push_wrapped_line(&mut body, &line, inner);
        if let Some(reason) = unit["why"]
            .as_str()
            .filter(|reason| !reason.is_empty() && unit["done"] == true)
        {
            push_wrapped_line(&mut body, &text(reason, white), inner);
        }
        if let Some(history) = unit["history"].as_array().filter(|h| h.len() > 1) {
            if let (Some(first), Some(last)) = (
                history[0][0].as_number(),
                history[history.len() - 1][0].as_number(),
            ) {
                push_wrapped_line(
                    &mut body,
                    &text(
                        format!("Parameters below their floors went from {first} to {last}"),
                        grey,
                    ),
                    inner,
                );
            }
        }
    }
    let padding_starts = if status_line.len() == 1 {
        pad_rows(&mut body[..status_height], inner, state_style);
        status_height
    } else {
        0
    };
    for (line, _) in &mut body[padding_starts..] {
        let spaces = inner.saturating_sub(line_width(line));
        if spaces > 0 {
            line.push((" ".repeat(spaces), state_style));
        }
    }
    body.push((Vec::new(), None));
    let mut preview = wrap_styled_rows(&text(value, white), inner);
    if let Some(limit) = preview_rows.filter(|&limit| preview.len() > limit) {
        preview.truncate(limit);
        if let Some(line) = preview.last_mut() {
            if let Some((last, _)) = line.last_mut() {
                *last = cell_prefix(last, columns.saturating_sub(5))
                    .trim_end()
                    .into();
            }
            line.push(("…".into(), grey));
        }
    }
    let start = body.len();
    body.extend(preview.into_iter().map(|row| (row, None)));
    pad_rows(&mut body[start..], inner, white);
    let mut name = name.to_owned();
    if selected {
        name.push_str(" · Selected");
    }
    let ink = unit_ink(st, unit["name"].as_str().unwrap_or_default());
    let title_style = Style::new(ink, BACKGROUND).bold();
    let border = Style::new(
        if fresh {
            COLOR_GOOD
        } else if selected {
            ink
        } else {
            GREY_50
        },
        BACKGROUND,
    );
    let action = || Some(RowActions::entire_row(Action::Unit(i)));
    if narrow {
        let mut heading: Panel = wrap_styled_rows(&text(name, title_style), columns)
            .into_iter()
            .map(|row| (row, action()))
            .collect();
        pad_rows(&mut heading, columns, title_style);
        heading.extend(body);
        return heading;
    }
    let mut frame = Vec::new();
    if columns.saturating_sub(6) >= width(&name) {
        let fill = "─".repeat(columns.saturating_sub(6 + width(&name)));
        frame.push((
            vec![
                ("╭─".into(), border),
                (format!(" {name} "), title_style),
                (fill, border),
                ("─╮".into(), border),
            ],
            action(),
        ));
    } else {
        push(&mut frame, format!("╭{}╮", "─".repeat(columns - 2)), border);
        for line in wrap_styled_rows(&text(name, title_style), inner)
            .into_iter()
            .rev()
        {
            body.insert(0, (line, action()));
        }
    }
    for (line, action) in body {
        let room = inner.saturating_sub(line_width(&line));
        let mut cell = vec![("│".into(), border), (" ".into(), NORMAL)];
        cell.extend(line);
        if room > 0 {
            cell.push((" ".repeat(room), NORMAL));
        }
        cell.extend([(" ".into(), NORMAL), ("│".into(), border)]);
        frame.push((cell, action));
    }
    push(&mut frame, format!("╰{}╯", "─".repeat(columns - 2)), border);
    frame
}

fn try_noun(n: usize) -> &'static str {
    if n == 1 { "try" } else { "tries" }
}

fn live_for_unit(st: &Snapshot, name: &str) -> usize {
    st.cands
        .iter()
        .filter(|c| {
            c.unit == name && in_progress(&c.status) && c.status != "queued" && c.ended.is_none()
        })
        .count()
}

fn unit_is_fresh(unit: &Value) -> bool {
    unit["changed_at"]
        .as_f64()
        .is_some_and(|at| (0.0..12.0).contains(&(current_time() - at)))
}

fn unit_grid(
    units: usize,
    width: usize,
    columns: usize,
    gap: usize,
    render: impl Fn(usize, usize) -> Panel,
) -> DashboardGrid {
    let content = width.saturating_sub(gap * columns.saturating_sub(1));
    let mut tracks = (0..columns)
        .map(|i| {
            let remainder = content % columns;
            let extra = if gap == 0 {
                i < remainder
            } else {
                i >= columns - remainder
            };
            let w = content / columns + usize::from(extra);
            (w, Vec::new())
        })
        .collect::<Vec<_>>();
    for begin in (0..units).step_by(columns) {
        let mut cells = tracks
            .iter()
            .enumerate()
            .map(|(column, (w, _))| {
                if begin + column < units {
                    render(begin + column, *w)
                } else {
                    Vec::new()
                }
            })
            .collect::<Vec<_>>();
        let height = cells.iter().map(Vec::len).max().unwrap_or(0);
        for ((_, track), rows) in tracks.iter_mut().zip(&mut cells) {
            rows.resize_with(height, || (Vec::new(), None));
            track.append(rows);
        }
    }
    DashboardGrid {
        columns: tracks,
        gap,
    }
}

fn unit_cards(st: &Snapshot, width: usize, preview_rows: Option<usize>) -> DashboardGrid {
    let columns = st.units.len().min((width / 48).max(1)).max(1);
    unit_grid(st.units.len(), width, columns, 0, |index, width| {
        unit_card(st, index, width, preview_rows)
    })
}

fn part_register(st: &Snapshot, width: usize) -> DashboardGrid {
    let columns = st.units.len().min(width / 78).max(1);
    let grey = Style::new(GREY_78, BACKGROUND);
    unit_grid(st.units.len(), width, columns, 1, |index, width| {
        let current = current_unit(st).is_some_and(|(active, _)| index == active);
        let unit = &st.units[index];
        let name = unit["name"].as_str().unwrap_or_default();
        let marker = if current { "▸ " } else { "  " };
        let ink = if current {
            Style::new(COLOR_WHITE, BACKGROUND).bold()
        } else {
            grey
        };
        let mut line = text(format!("{marker}{name}"), ink);
        let scores = unit_scores(unit).unwrap_or_default();
        if scores.is_empty() {
            line.push((" · Waiting for scores".into(), grey));
        } else {
            let (passing, total) = Scorecard::from_values(st, &scores).pass_count();
            line.push((format!(" · {passing}/{total} parameters pass"), grey));
        }
        let words = unit["words"].as_u64().unwrap_or_default();
        line.push((format!(" · {words} words"), grey));
        let (status, ink) = unit_state(unit);
        line.push((format!(" · {status}"), Style::new(ink, BACKGROUND)));
        if unit_is_fresh(unit) {
            line.push((
                " · Just improved".into(),
                Style::new(COLOR_GOOD, BACKGROUND),
            ));
        }
        let active = live_for_unit(st, name);
        if active > 0 {
            line.push((format!(" · {active} active {}", try_noun(active)), grey));
        }
        wrap_styled_rows(&line, width)
            .into_iter()
            .map(|row| (row, Some(RowActions::entire_row(Action::Unit(index)))))
            .collect()
    })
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
                    writer_names(
                        writer_team(st)
                            .iter()
                            .map(String::as_str)
                            .chain(st.cands.iter().map(|candidate| candidate.model.as_str()))
                            .chain(std::iter::once(c.model.as_str())),
                    )[c.model.as_str()],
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
            let (passing, total) = Scorecard::from_values(st, &values).pass_count();
            let mut title = "Parameters".to_owned();
            if let Some(unit) = current_unit(st).and_then(|(_, unit)| unit["name"].as_str()) {
                title += &format!(" · {unit}");
            }
            if values.values().any(valid_score) {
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

fn recent_draft(st: &Snapshot) -> bool {
    if st.diff_mode == "clean" || st.spotlight.is_some() {
        return false;
    }
    let unit = current_unit(st).map(|(_, unit)| unit);
    let previous = unit
        .and_then(|u| u["prev_text"].as_str())
        .unwrap_or(&st.prev_text);
    let changed = unit.map_or(st.changed_at, |u| u["changed_at"].as_f64());
    !previous.is_empty() && changed.is_some_and(|at| (0.0..12.0).contains(&(current_time() - at)))
}

fn draft(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode) {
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
    let muted = Style::new(GREY_82, BACKGROUND);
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
    let mut controls = vec![(
        if !clean || done {
            "v Change text view · "
        } else {
            "v Change text view"
        },
        muted,
        None,
    )];
    if !clean || done {
        let link = if done {
            "t View result"
        } else {
            "t Read best text"
        };
        controls.push((
            link,
            Style::new(COLOR_LINK, BACKGROUND).underline(),
            Some(Action::Best),
        ));
    }
    if selected.is_some() {
        controls.push((" · [ or ] Switch unit", muted, None));
    }
    let start = rows.len();
    push_wrapped_links(rows, &controls, display);
    if latest && previous.is_empty() {
        add_wrapped(rows, "There is no new best text yet.", display, muted);
    }
    if !base.is_empty() && !current.is_empty() && base != current {
        comparison_legend(rows, display, fresh);
    }
    if mode.pad_content {
        pad_rows(&mut rows[start..], display, muted);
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
        let why = vec![
            (
                format!("Why the writer edited this{scope}  "),
                Style::new(ACCENT, BACKGROUND).bold(),
            ),
            (
                explanation.into(),
                Style::new(COLOR_WHITE, BACKGROUND).bold(),
            ),
        ];
        let start = rows.len();
        push_wrapped_line(rows, &why, display);
        if mode.pad_content {
            pad_rows(&mut rows[start..], display, why[0].1);
        }
    }
    draft_separator(rows, display, mode.pad_content);
    if current.is_empty() {
        let start = rows.len();
        add_wrapped(rows, "The best text will appear here.", display, muted);
        if mode.pad_content {
            pad_rows(&mut rows[start..], display, muted);
        }
    } else {
        let fresh_from = if fresh { previous } else { "" };
        let start = rows.len();
        push_wrapped_line(rows, &diff(base, current, fresh_from), display);
        if mode.pad_content {
            pad_rows(
                &mut rows[start..],
                display,
                Style::new(COLOR_WHITE, BACKGROUND),
            );
        }
        draft_separator(rows, display, mode.pad_content);
        let foot = format!(
            "Words in your input {} · Words now {}",
            word_count(source),
            word_count(current)
        );
        let start = rows.len();
        push_wrapped_line(rows, &text(foot, muted), display);
        if !source.is_empty() && current != source {
            let (added, cut, total) = word_changes(source, current);
            let share = if total == 0 {
                0.0
            } else {
                cut as f64 / total as f64 * 100.0
            };
            let edits = vec![
                (
                    format!("Added {added} words"),
                    Style::new(INSERTED, BACKGROUND),
                ),
                (
                    format!(" · Removed {cut} words"),
                    Style::new(DELETED, BACKGROUND),
                ),
                (format!(" · {share:.0}% of the input edited"), muted),
            ];
            push_wrapped_line(rows, &edits, display);
        }
        if mode.pad_content {
            pad_rows(&mut rows[start..], display, muted);
        }
    }
}

fn draft_separator(rows: &mut Panel, display: usize, in_grid: bool) {
    if in_grid {
        push(rows, " ".repeat(display), NORMAL);
    } else {
        push(rows, "", NORMAL);
    }
}

fn comparison_legend(rows: &mut Panel, max: usize, fresh: bool) {
    let muted = Style::new(GREY_82, BACKGROUND);
    let mut style = vec![
        ("Added words are ".into(), muted),
        (
            "underlined".into(),
            Style::new(INSERTED, BACKGROUND).underline().bold(),
        ),
        (". Removed words are ".into(), muted),
        (
            "crossed out".into(),
            Style::new(DELETED, BACKGROUND).strike(),
        ),
        (
            (if fresh { ". Highlight shows the " } else { "." }).into(),
            muted,
        ),
    ];
    if fresh {
        style.extend([
            (
                "latest edit".into(),
                Style::new(RECENT, COLOR_WARN).bold().underline(),
            ),
            (".".into(), muted),
        ]);
    }
    push_wrapped_line(rows, &style, max);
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

fn try_outcome(st: &Snapshot, c: &Candidate, show_changes: bool) -> Line {
    if c.ended.is_some() && in_progress(&c.status) {
        return text(
            "Stopped before it could finish",
            Style::new(GREY_82, BACKGROUND),
        );
    }
    if c.status == "queued" {
        return text("Waiting to start", Style::new(GREY_82, BACKGROUND));
    }
    if c.status == "generating" {
        let partial = partial_text(&c.raw);
        let message = if partial.is_empty() {
            "Writing · waiting for the first words".into()
        } else {
            let n = word_count(&partial);
            format!(
                "Writing · {n} {} so far",
                if n == 1 { "word" } else { "words" }
            )
        };
        return text(message, Style::new(writer_color(st, &c.model), BACKGROUND));
    }
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    let mut style = Style::new(ACCENT, BACKGROUND);
    let mut out = try_status(&c.status).to_owned();
    if c.status == "scored" {
        style = white;
        let best = st
            .units
            .iter()
            .find(|unit| unit["name"] == c.unit)
            .and_then(|unit| unit["text"].as_str())
            .unwrap_or(&st.text);
        if !c.text.is_empty() && c.text == best {
            out = "Current best text".into();
            style = Style::new(COLOR_GOOD, BACKGROUND).bold();
        }
        if let Some(n) = c.n_fail {
            out += &format!(" · {n} below floor");
        }
        if let Some(mean) = c.mean.filter(|_| show_changes) {
            out += &format!(" · Average score {mean:.3}");
        }
    } else if !in_progress(&c.status) {
        style = Style::new(COLOR_BAD, BACKGROUND).bold();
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
    }
    let mut line = text(out, style);
    if !in_progress(&c.status) && c.status != "scored" && !c.reason.is_empty() {
        line.push((format!(" · {}", c.reason), white.bold()));
    }
    if show_changes && !c.text.is_empty() && (in_progress(&c.status) || c.status == "scored") {
        let (added, removed, _) = word_changes(try_base(st, c), &c.text);
        line.extend([
            (
                format!("\n{added} words added"),
                Style::new(INSERTED, BACKGROUND),
            ),
            (" · ".into(), style),
            (
                format!("{removed} words removed"),
                Style::new(DELETED, BACKGROUND),
            ),
        ]);
    }
    line
}

fn candidate(rows: &mut Panel, c: &Candidate, st: &Snapshot, w: usize) {
    let display = w.min(78);
    let grey = Style::new(GREY_82, BACKGROUND);
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    let best = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
        "t View result"
    } else {
        "t Read best text"
    };
    let controls = [
        (
            best,
            Style::new(COLOR_LINK, BACKGROUND).underline(),
            Some(Action::Best),
        ),
        (" · ← Previous · → Next", grey, None),
    ];
    push_wrapped_links(rows, &controls, display);
    push_wrapped_line(rows, &try_outcome(st, c, true), display);
    let mut details = Vec::new();
    if !c.label.is_empty() {
        details.push(format!("Edit focus  {}", c.label));
    }
    if !c.unit.is_empty() {
        details.push(c.unit.clone());
    }
    if !details.is_empty() {
        push_wrapped_line(rows, &text(details.join(" · "), grey), display);
    }
    if !c.change.is_empty() {
        push_wrapped_line(
            rows,
            &text(
                format!("What the writer changed  {}", c.change),
                NORMAL.bold(),
            ),
            display,
        );
    }
    let partial = partial_text(&c.raw);
    let writing = c.ended.is_none() && c.status == "generating";
    if writing && !partial.is_empty() {
        push(rows, "", NORMAL);
        let content = vec![
            (partial, white),
            (
                writer_cursor(current_time()).into(),
                Style::new(writer_color(st, &c.model), BACKGROUND).bold(),
            ),
        ];
        push_wrapped_line(rows, &content, display);
    } else if !c.text.is_empty() && !writing {
        let base = try_base(st, c);
        if !base.is_empty() && base != c.text {
            push_wrapped_line(
                rows,
                &text("Changes from the text this try used", NORMAL.bold()),
                display,
            );
            comparison_legend(rows, display, false);
        }
        push(rows, "", NORMAL);
        push_wrapped_line(rows, &diff(base, &c.text, ""), display);
    } else if !partial.is_empty() {
        push_wrapped_line(rows, &text("Partial text", NORMAL.bold()), display);
        push_wrapped_line(rows, &text(partial, NORMAL), display);
    } else if !writing && c.status != "queued" {
        push_wrapped_line(rows, &text("This try has no text.", grey), display);
    }
}

fn writer_cursor(now: f64) -> &'static str {
    let animations = std::env::var("TEXTUAL_ANIMATIONS")
        .map_or(true, |value| !value.trim().eq_ignore_ascii_case("none"));
    if !animations || (now * 2.0) as u64 % 2 == 0 {
        "▌"
    } else {
        " "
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
    current_unit(st)
        .and_then(|(_, unit)| unit_scores(unit))
        .unwrap_or_else(|| {
            st.scores
                .iter()
                .map(|(id, &score)| (id.as_str(), score))
                .collect()
        })
}

fn parameters(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode, borderless: bool) {
    let only_exceptions = mode.only_exceptions;
    let values = selected_scores(st);
    let mut params = Scorecard::from_values(st, &values).rows;
    let total = params.len();
    let ref_scores = (st.units.len() < 2 && !st.prev_scores.is_empty()).then_some(&st.prev_scores);
    let muted = Style::new(GREY_82, BACKGROUND);
    if only_exceptions && !values.values().any(valid_score) {
        let state = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No scores are available"
        } else {
            "Scores are pending"
        };
        let start = rows.len();
        add_wrapped(rows, state, w, muted);
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, muted);
        }
        rows.push((
            text(
                format!("View all {total} parameters ↗"),
                Style::new(COLOR_LINK, BACKGROUND).underline(),
            ),
            Some(RowActions::entire_row(Action::Section(Section::Parameters))),
        ));
        return;
    }
    params.sort_by(ParameterScore::by_margin);
    if only_exceptions {
        params.retain(|row| {
            !row.passes()
                || ref_scores
                    .and_then(|scores| scores.get(row.parameter.id))
                    .is_some_and(|prev| valid_score(prev) && *prev < row.parameter.floor)
        });
    }
    let start = rows.len();
    let explanation = if only_exceptions {
        "The floor is the lowest passing score."
    } else {
        "A parameter is a check on the text. The floor is the lowest passing score."
    };
    push_wrapped_line(rows, &text(explanation, muted), w);
    if mode.pad_content {
        pad_rows(&mut rows[start..], w, muted);
    }
    if ref_scores.is_some() {
        let start = rows.len();
        push_wrapped_line(
            rows,
            &text(
                "Change is from the previous best text.",
                Style::new(GREY_78, BACKGROUND),
            ),
            w,
        );
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, Style::new(GREY_78, BACKGROUND));
        }
    }
    let inner = if borderless { w.saturating_sub(4) } else { w };
    let ncols = (inner / if ref_scores.is_some() { 70 } else { 63 })
        .max(1)
        .min(params.len().max(1));
    let per = params.len().div_ceil(ncols).max(1);
    let stacked = inner < 56;
    let cols = score_columns(&params, ref_scores, w, per, ncols, stacked);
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
                Style::new(COLOR_LINK, BACKGROUND).underline(),
            ),
            Some(RowActions::entire_row(Action::Section(Section::Parameters))),
        ));
    }
}

fn score_columns(
    params: &[ParameterScore<'_>],
    ref_scores: Option<&crate::engine::Scores>,
    width: usize,
    rows_per_column: usize,
    columns: usize,
    stacked: bool,
) -> Vec<(usize, Vec<Line>)> {
    let mut out = Vec::new();
    let available = width.saturating_sub((columns - 1) * 2);
    for (i, chunk) in params.chunks(rows_per_column).enumerate() {
        let col_width = available / columns + usize::from(i >= columns - available % columns);
        let mut lines = Vec::new();
        let change_width = if ref_scores.is_some() { 7 } else { 0 };
        let label_width = col_width.saturating_sub(26 + change_width).max(1);
        if !stacked {
            let header = Style::new(SCORE_INK, BACKGROUND);
            let mut line = text(pad("Parameter", label_width, false), header);
            for (name, len) in [("Score", 7), ("Floor", 6), ("Result", 10)] {
                line.push((" ".into(), header));
                line.push((pad(name, len, true), header));
            }
            if ref_scores.is_some() {
                line.push((" ".into(), header));
                line.push(("Change".into(), header));
            }
            lines.push(line);
        }
        for row in chunk {
            let param = row.parameter;
            let score = row.value;
            let old = ref_scores
                .and_then(|scores| scores.get(param.id))
                .copied()
                .filter(valid_score);
            let name = parameter_name(param.id, param.label);
            let label = if name == param.label {
                capitalize(name)
            } else {
                name.to_owned()
            };
            let (reading, floor) = formatted_score(score, param.floor);
            let (result, color) = match score {
                None => ("No score", COLOR_WARN),
                Some(_) if row.passes() => (
                    if old.is_some_and(|before| before < param.floor) {
                        "Now passes"
                    } else {
                        "Pass"
                    },
                    COLOR_GOOD,
                ),
                Some(_) => (
                    if old.is_some_and(|before| before >= param.floor) {
                        "Now fails"
                    } else {
                        "Fail"
                    },
                    COLOR_BAD,
                ),
            };
            let change = score
                .zip(old)
                .map(|(current, previous)| current - previous)
                .filter(|delta| delta.abs() >= 0.015);
            let delta = change.map_or_else(String::new, |delta| format!("{delta:+.2}"));
            let delta_style = Style::new(
                if change.unwrap_or(0.0) > 0.0 {
                    COLOR_GOOD
                } else {
                    COLOR_BAD
                },
                BACKGROUND,
            );
            let style = Style::new(color, BACKGROUND).bold();
            if stacked {
                lines.extend(wrap_styled_rows(
                    &text(&label, Style::new(GREY_78, BACKGROUND)),
                    col_width,
                ));
                let mut line = vec![
                    (result.into(), style),
                    (" · Score ".into(), NORMAL),
                    (reading, Style::new(SCORE_INK, BACKGROUND)),
                    (" · Floor ".into(), NORMAL),
                    (floor, Style::new(GREY_74, BACKGROUND)),
                ];
                if !delta.is_empty() {
                    line.push((" · Change ".into(), NORMAL));
                    line.push((delta, delta_style));
                }
                for mut line in wrap_styled_rows(&line, col_width) {
                    let remaining = col_width.saturating_sub(line_width(&line));
                    if remaining > 0 {
                        let padding = " ".repeat(remaining);
                        if let Some((last, _)) =
                            line.last_mut().filter(|(_, style)| *style == NORMAL)
                        {
                            last.push_str(&padding);
                        } else {
                            line.push((padding, NORMAL));
                        }
                    }
                    lines.push(line);
                }
            } else {
                for (j, label) in
                    wrap_styled_rows(&text(&label, Style::new(GREY_78, BACKGROUND)), label_width)
                        .into_iter()
                        .enumerate()
                {
                    let used = line_width(&label);
                    let mut current = label;
                    let padding = " ".repeat(label_width.saturating_sub(used));
                    if let Some((last, _)) = current.last_mut() {
                        last.push_str(&padding);
                    } else {
                        current.push((padding, Style::new(GREY_78, BACKGROUND)));
                    }
                    current.push((" ".into(), NORMAL));
                    if j == 0 {
                        current.push((format!("{reading:>7}"), Style::new(SCORE_INK, BACKGROUND)));
                        current.push((" ".into(), NORMAL));
                        current.push((format!("{floor:>6}"), Style::new(GREY_74, BACKGROUND)));
                        current.push((" ".into(), NORMAL));
                        current.push((format!("{result:>10}"), style));
                        if ref_scores.is_some() {
                            current.push((" ".into(), NORMAL));
                            current.push((format!("{delta:>6}"), delta_style));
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
        COLOR_WHITE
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

fn lanes(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode) {
    let overview = mode.overview;
    let grey = Style::new(GREY_82, BACKGROUND);
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    let inner = if overview || w < 28 {
        w.saturating_sub(4).max(1)
    } else {
        w
    };
    if st.cands.is_empty() {
        let text = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No tries in this run"
        } else {
            "Waiting for the first round"
        };
        let start = rows.len();
        push(rows, text, grey);
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, grey);
        }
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
    if width(&summary) + width(" · ← / → Read tries") <= inner {
        summary += " · ← / → Read tries";
    }
    let start = rows.len();
    push_wrapped_line(rows, &text(&summary, grey), w);
    if mode.overview {
        pad_rows(
            &mut rows[start..],
            w,
            if mode.pad_content { grey } else { NORMAL },
        );
    }
    if !overview && !summary.contains("Read tries") {
        push_wrapped_line(rows, &text("← / → Read tries", grey), w);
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
    let show_focus = !overview || inner.saturating_sub(used + focus_w + 1) >= 32;
    if show_focus {
        columns.push(("Edit focus", focus_w));
    }
    columns.push(("Elapsed", elapsed_w));
    let activity_w = inner.saturating_sub(columns.iter().map(|(_, w)| w + 1).sum::<usize>());
    let table = activity_w >= 25;
    if table && !tries.is_empty() {
        let mut headings = Vec::new();
        for (label, width) in &columns {
            headings.push((pad(label, *width, *label == "Elapsed"), grey.bold()));
            headings.push((" ".into(), grey.bold()));
        }
        let remaining = w.saturating_sub(line_width(&headings));
        headings.push((pad("Status", remaining, false), grey.bold()));
        rows.push((headings, None));
    }
    for (index, c) in tries {
        let spotlighted = Some(index) == st.spotlight;
        let mark = if spotlighted { "▶" } else { " " };
        let name = &names[c.model.as_str()];
        let elapsed = try_elapsed(c, now);
        let color = writer_color(st, &c.model);
        let style = Style::new(color, BACKGROUND).bold();
        let mut activity = try_outcome(st, c, !overview);
        let activity_style = activity[0].1;
        let live = if c.status == "generating" && c.ended.is_none() {
            partial_text(&c.raw)
        } else {
            String::new()
        };
        if !live.is_empty() {
            let preview = live.split_whitespace().collect::<Vec<_>>().join(" ");
            let max = if table { activity_w } else { inner }
                .saturating_sub(1)
                .max(1);
            let excerpt = ending_excerpt(&preview, max);
            activity.push((
                format!("\n{excerpt}"),
                Style::new(color, BACKGROUND).italic(),
            ));
            activity.push((writer_cursor(now).into(), style));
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
            let mut first_row = Vec::new();
            for (text, (label, w)) in cells.iter().zip(&columns) {
                let ink = match *label {
                    "Try" if spotlighted => style,
                    "Try" => white,
                    "Writer" => style,
                    "Unit" => Style::new(unit_ink(st, &c.unit), BACKGROUND),
                    _ => grey,
                };
                let padding = " ".repeat(w.saturating_sub(width(text)));
                if *label == "Elapsed" {
                    first_row.push((format!("{padding}{text}"), ink));
                } else {
                    first_row.push((format!("{text}{padding}"), ink));
                }
                first_row.push((" ".into(), NORMAL));
            }
            let prefix = line_width(&first_row);
            for (row, detail) in wrap_styled_rows(&activity, w.saturating_sub(prefix))
                .into_iter()
                .enumerate()
            {
                let mut line = if row == 0 {
                    first_row.clone()
                } else {
                    columns
                        .iter()
                        .map(|(_, width)| (" ".repeat(width + 1), NORMAL))
                        .collect()
                };
                line.extend(detail);
                let trailing = w.saturating_sub(line_width(&line));
                if trailing > 0 {
                    if let Some((last, _)) =
                        line.last_mut().filter(|(_, ink)| *ink == activity_style)
                    {
                        last.push_str(&" ".repeat(trailing));
                    } else {
                        line.push((" ".repeat(trailing), activity_style));
                    }
                }
                if spotlighted {
                    for (_, cell) in &mut line {
                        cell.bg = SPOTLIGHT_BG;
                    }
                }
                rows.push((line, None));
            }
        } else {
            let prefix = if spotlighted { "▶ " } else { "" };
            let start = rows.len();
            let mut identity = text(format!("{prefix}Try {}", c.k + 1), white.bold());
            if !c.unit.is_empty() {
                identity.push((format!(" · {}", c.unit), grey.bold()));
            }
            identity.push((" · ".into(), white.bold()));
            identity.push((name.clone(), style));
            push_wrapped_line(rows, &coalesce_style(identity, white.bold()), w);
            let mut meta = Vec::new();
            if show_focus && !c.label.is_empty() {
                meta.push(format!("Edit focus {}", c.label));
            }
            if !elapsed.is_empty() {
                meta.push(format!("Elapsed {elapsed}"));
            }
            if !meta.is_empty() {
                let joined = meta.join(" · ");
                let detail = if width(&joined) <= inner {
                    joined
                } else {
                    meta.join("\n")
                };
                push_wrapped_line(rows, &text(detail, grey), w);
            }
            push_wrapped_line(rows, &activity, w);
            if spotlighted {
                for (line, _) in &mut rows[start..] {
                    for (_, style) in line {
                        style.bg = SPOTLIGHT_BG;
                    }
                }
            }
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
        if details.is_empty() || width(&details) > inner * 3 {
            details = distribution
                .into_iter()
                .map(|(model, n)| format!("{} ×{n}", names[model]))
                .collect::<Vec<_>>()
                .join(" · ");
        }
        push_wrapped_line(rows, &text(details, Style::new(GREY_70, BACKGROUND)), w);
    }
    if overview {
        rows.push((
            text(
                "All tries and stages",
                Style::new(LANES_LINK, BACKGROUND).underline(),
            ),
            Some(RowActions::entire_row(Action::Section(Section::Lanes))),
        ));
    }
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
        _ => "Unknown status",
    }
}

fn funnel(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    let grey = Style::new(GREY_82, BACKGROUND);
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    let link = Style::new(COLOR_LINK, BACKGROUND).underline();
    let planned = st.funnel.get("planned").copied();
    let no_tries = planned == Some(0) || (st.funnel.is_empty() && st.cands.is_empty());
    if no_tries && !overview {
        let label = if matches!(st.status.as_str(), "done" | "stopped" | "error") {
            "No tries in this run"
        } else {
            "No tries planned yet"
        };
        push_wrapped_line(rows, &text(label, grey), w);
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
    let inner = if overview || w < 28 {
        w.saturating_sub(4)
    } else {
        w
    };
    let bar_w = inner.saturating_sub(label_w + count_w + 2).min(28);
    for (label, n, value) in counts {
        if bar_w < 4 {
            push_wrapped_line(
                rows,
                &vec![(format!("{label} "), white), (value, white.bold())],
                w,
            );
        } else {
            let mut line = text(pad(label, label_w, false), white);
            line.push((" ".into(), white));
            if let (Some(n), Some(total)) = (n, planned.filter(|&total| total > 0)) {
                let filled = ((n as f64 / total as f64 * bar_w as f64).round_ties_even() as usize)
                    .min(bar_w);
                line.push(("━".repeat(filled), Style::new(COLOR_GOOD, BACKGROUND)));
                if filled < bar_w {
                    line.push(("·".repeat(bar_w - filled), Style::new(GREY_70, BACKGROUND)));
                }
            } else {
                line.push((" ".repeat(bar_w), NORMAL));
            }
            line.push((" ".into(), NORMAL));
            line.push((pad(&value, count_w, true), white.bold()));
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
                text("All try outcomes", link),
                Some(RowActions::entire_row(Action::Section(Section::Funnel))),
            ));
        }
    } else {
        for (n, label) in present {
            push_wrapped_line(rows, &text(format!("{n} {label}"), grey), w);
        }
        push_wrapped_line(
            rows,
            &text(
                "Content gates check rules such as keeping numbers. The meaning audit checks that the edit keeps the source's meaning.",
                grey,
            ),
            w,
        );
        add_wrapped(rows, "An archive holds a unit's five best texts.", w, grey);
    }
}

fn writers(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode) {
    let overview = mode.overview;
    let grey = Style::new(GREY_82, BACKGROUND);
    let white = Style::new(COLOR_WHITE, BACKGROUND);
    if st.model_stats.is_empty() {
        let start = rows.len();
        push_wrapped_line(rows, &text("No writer statistics yet", grey), w);
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, grey);
        }
        return;
    }
    let names = writer_names(st.model_stats.keys().map(String::as_str));
    if !overview {
        push_wrapped_line(
            rows,
            &text("Totals for this run. Costs cover writer calls.", grey),
            w,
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
                Style::new(COLOR_BAD, BACKGROUND).bold(),
            ));
        }
        head.push((format!(" · {cost}"), white.bold()));
        let start = rows.len();
        push_wrapped_line(rows, &head, w);
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, head[0].1);
        }
        let start = rows.len();
        let counts = format!(
            "Calls {} · Scored edits {} · New best {} · Errors {}",
            stats.tries, stats.valid, stats.wins, stats.errors
        );
        push_wrapped_line(rows, &text(counts, white), w);
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, white);
        }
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
        push_wrapped_line(rows, &text(timing, grey), w);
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
            push_wrapped_line(rows, &text(format!("This round · {details}"), grey), w);
        }
    }
    if overview {
        rows.push((
            text(
                "Full writer statistics",
                Style::new(COLOR_LINK, BACKGROUND).underline(),
            ),
            Some(RowActions::entire_row(Action::Section(Section::Writers))),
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

fn log_content(st: &Snapshot, w: usize, mode: PanelMode) -> Vec<(Line, Option<LogLocation>)> {
    let overview = mode.overview;
    static TRY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^try ([0-9]+) (.+)$").expect("valid try log pattern")
    });
    let mut rows = Vec::new();
    if matches!(st.status.as_str(), "done" | "stopped" | "error") && !st.outcome.is_empty() {
        let verdict =
            Style::new(if st.success { COLOR_GOOD } else { COLOR_WARN }, BACKGROUND).bold();
        rows.extend(
            wrap(&st.outcome, w)
                .into_iter()
                .map(|line| (text(line, verdict), None)),
        );
    }
    let grey = Style::new(GREY_82, BACKGROUND);
    if st.logq.is_empty() {
        let start = rows.len();
        rows.push((text("The run has no log messages.", grey), None));
        if mode.pad_content {
            pad_rows(&mut rows[start..], w, grey);
        }
        return rows;
    }
    for mut line in wrap_styled_rows(&text("Time since the run started · newest first", grey), w) {
        if mode.pad_content {
            if let Some((line, _)) = line.last_mut() {
                line.push_str(&" ".repeat(w.saturating_sub(width(line))));
            }
        }
        rows.push((line, None));
    }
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
                "red" => COLOR_BAD,
                "yellow" => COLOR_WARN,
                "green" => COLOR_GOOD,
                "cyan" => rgb(141, 216, 248),
                "dim" => GREY_74,
                _ => SCORE_INK,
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
        let stamp_style = Style::new(GREY_74, BACKGROUND);
        if columns < 24 {
            rows.push((text(stamp, stamp_style), anchor.clone()));
            for (i, line) in wrap_styled_rows(&text(&message, ink), columns)
                .into_iter()
                .enumerate()
            {
                rows.push((
                    line,
                    anchor.clone().map(|anchor| LogLocation {
                        line: i + 1,
                        ..anchor
                    }),
                ));
            }
            continue;
        }
        let rows_in_message = wrap_styled_rows(&text(&message, ink), columns - gutter);
        for (i, part) in rows_in_message.into_iter().enumerate() {
            let mut line = if i == 0 {
                let padding = " ".repeat(gutter.saturating_sub(width(&stamp)));
                vec![(stamp.clone(), stamp_style), (padding, NORMAL)]
            } else {
                text(" ".repeat(gutter), NORMAL)
            };
            line.extend(part);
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
                Style::new(COLOR_LINK, BACKGROUND).underline(),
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
        COLOR_BAD
    } else if st.success {
        COLOR_GOOD
    } else if st.outcome_code == "NO_EDITABLE_CONTENT" {
        COLOR_WHITE
    } else {
        COLOR_WARN
    };
    let line = vec![
        (
            st.outcome_code.clone(),
            Style::new(color, BACKGROUND).bold(),
        ),
        (
            format!("  {}", outcome(st)),
            Style::new(COLOR_WHITE, BACKGROUND).bold(),
        ),
    ];
    rows.extend(
        wrap_styled_rows(&line, display)
            .into_iter()
            .map(|line| (line, None)),
    );
    if st.status == "error" {
        add_wrapped(
            rows,
            "The run ended with an error.",
            display,
            Style::new(COLOR_BAD, BACKGROUND),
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
    let link = Style::new(COLOR_LINK, BACKGROUND).underline();
    for ((left, left_action), (right, right_action)) in [
        (
            ("c Copy result", Action::Copy),
            ("w Save result", Action::Save),
        ),
        (
            ("u Use result as input", Action::Reuse),
            ("b Back to setup", Action::Back),
        ),
        (
            ("v Compare text", Action::Compare),
            ("Run summary and reason", Action::Section(Section::Summary)),
        ),
    ] {
        let actions = [
            (left, link, Some(left_action)),
            ("  ·  ", NORMAL, None),
            (right, link, Some(right_action)),
        ];
        push_wrapped_links(rows, &actions, display);
    }
    push(rows, "", NORMAL);
    for line in wrap_styled_rows(&text(result, Style::new(COLOR_WHITE, BACKGROUND)), display) {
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
        return text(draft, Style::new(COLOR_WHITE, BACKGROUND));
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
    let fresh_style = Style::new(RECENT, COLOR_WARN).bold().underline();
    let insert = Style::new(INSERTED, BACKGROUND).bold().underline();
    let remove = Style::new(DELETED, BACKGROUND).strike();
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
                out.push((" ".into(), Style::new(COLOR_WHITE, BACKGROUND)));
            }
            out.push((cut, remove));
            if !token.is_empty() && !token.starts_with(char::is_whitespace) {
                out.push((" ".into(), Style::new(COLOR_WHITE, BACKGROUND)));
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
                Style::new(COLOR_WHITE, BACKGROUND)
            };
            out.push((token.into(), style));
        }
    }
    coalesce_style(out, Style::new(COLOR_WHITE, BACKGROUND))
}

fn coalesce_style(parts: Line, chosen: Style) -> Line {
    let mut coalesced = Line::new();
    for (piece, style) in parts {
        if let Some((previous, _)) = coalesced
            .last_mut()
            .filter(|(_, last)| *last == chosen && style == chosen)
        {
            previous.push_str(&piece);
        } else {
            coalesced.push((piece, style));
        }
    }
    coalesced
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel_text(rows: Panel) -> String {
        rows.into_iter()
            .map(|(line, _)| line.into_iter().map(|(text, _)| text).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn document_average_and_selected_unit_scores_use_their_own_inputs() {
        let mut st = super::super::policy::custom_snapshot();
        st.evaluation_metadata["parameters"] = serde_json::json!([
            {"id":"alpha", "label":"Alpha", "q":"Alpha?", "threshold":0.5},
            {"id":"beta", "label":"Beta", "q":"Beta?", "threshold":1.0}
        ]);
        st.scores
            .extend([("alpha".into(), 0.5), ("beta".into(), 1.0)]);
        st.units = vec![
            serde_json::json!({"name":"Intro", "scores":{"alpha":0.4, "beta":2.0}}),
            serde_json::json!({"name":"Body"}),
        ];
        st.view = Some(0);
        let mut rows = Panel::new();
        summary(&mut rows, &st, 120, false);
        let report = panel_text(rows);
        assert!(report.contains("2 of 2 document parameters pass"));
        assert!(report.contains("Average parameter score (for reference) 0.750"));
        assert!(panel_label(Section::Parameters, &st).contains("Intro   0 of 2 pass"));
        let mut rows = Panel::new();
        parameters(&mut rows, &st, 120, PanelMode::default(), false);
        let detail = panel_text(rows);
        let invalid = detail
            .lines()
            .position(|s| s.contains("Beta") && s.contains("No score"))
            .unwrap();
        let failing = detail
            .lines()
            .position(|s| s.contains("Alpha") && s.contains("Fail"))
            .unwrap();
        assert!(invalid < failing);
        st.view = Some(1);
        assert!(panel_label(Section::Parameters, &st).contains("Body   2 of 2 pass"));
        st.units[1]["scores"] = serde_json::json!({});
        assert_eq!(panel_label(Section::Parameters, &st), "Parameters · Body");
    }

    #[test]
    fn custom_policy_changes_the_label_and_floor_shown_in_the_scorecard() {
        let st = super::super::policy::custom_snapshot();
        let mut rows = Vec::new();
        parameters(&mut rows, &st, 120, PanelMode::default(), false);
        let seen = panel_text(rows);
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
        assert_eq!(
            Scorecard::from_values(&st, &selected_scores(&st)).pass_count(),
            (30, 31)
        );
    }
}

#[cfg(test)]
mod dashboard_fixture {
    use super::*;
    use crate::engine::WriterStats;
    use serde_json::json;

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
        let floors: Vec<_> = active_parameters(&st)
            .into_iter()
            .map(|parameter| (parameter.id.to_owned(), parameter.floor))
            .collect();
        for (i, (id, floor)) in floors.into_iter().enumerate() {
            let above = (floor + 0.05).min(1.0);
            let below = floor - 0.10;
            st.prev_scores
                .insert(id.clone(), if i < 8 { below } else { above });
            st.scores.insert(id, if i < 6 { below } else { above });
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

    fn multipart(mut st: Snapshot) -> Snapshot {
        const TAIL: &str = "Keep the second part stable. Leave its closing sentence alone.";
        let scores = st.scores.clone();
        let passing = scores
            .keys()
            .map(|id| (id.clone(), 1.0))
            .collect::<crate::engine::Scores>();
        st.units = vec![
            json!({
                "key": "opening", "name": "Opening", "source": SOURCE, "text": BEST,
                "prev_text": PREVIOUS, "change": st.change, "scores": scores,
                "words": word_count(BEST), "mean": 0.582, "n_fail": 6, "wins": 2,
                "stagnant": 1, "done": false, "passed": false, "confirmed": false,
                "history": [[14, 0.3], [6, 0.582]], "changed_at": current_time()-2.0,
                "archive": [{"text": BEST}],
            }),
            json!({
                "key": "close", "name": "Close", "source": TAIL, "text": TAIL,
                "prev_text": "", "scores": passing, "words": word_count(TAIL), "mean": 1.0,
                "n_fail": 0, "wins": 0, "stagnant": 0, "done": true, "passed": true,
                "confirmed": true, "why": "All mandatory parameters passed.", "history": [],
                "archive": [],
            }),
        ];
        st.n_units = st.units.len();
        st.source_text = format!("{SOURCE}\n\n{TAIL}");
        st.text = format!("{BEST}\n\n{TAIL}");
        st.prev_text = format!("{PREVIOUS}\n\n{TAIL}");
        st.win["unit"] = json!("Opening");
        for candidate in &mut st.cands {
            candidate.unit = if candidate.k % 2 == 0 {
                "Opening"
            } else {
                "Close"
            }
            .into();
        }
        st
    }

    #[test]
    fn wide_overview_keeps_focus_when_cycling_text_and_narrow_overview_opens_text() {
        let state = RunState::new(json!({}), None, SOURCE);
        *state.lock() = busy(current_time());
        let mut dashboard = Dashboard::default();
        dashboard.render(&mut Frame::new(190, 60), &state.snapshot(), true, "");
        dashboard.apply(Action::Compare, &state, true);
        assert_eq!(state.snapshot().diff_mode, "latest");
        assert_eq!(dashboard.section, None);

        dashboard.render(&mut Frame::new(48, 18), &state.snapshot(), true, "");
        dashboard.apply(Action::Compare, &state, true);
        assert_eq!(state.snapshot().diff_mode, "clean");
        assert_eq!(dashboard.section, Some(Section::Text));
        dashboard.apply(Action::Spotlight(1), &state, true);
        assert_eq!(state.snapshot().spotlight, Some(0));
        dashboard.apply(Action::Spotlight(-1), &state, true);
        assert_eq!(state.snapshot().spotlight, None);
        dashboard.open(Section::Overview);
        assert!(dashboard.finish());
        assert_eq!(dashboard.section, Some(Section::Result));
    }

    #[test]
    fn log_scroll_follows_the_message_across_append_resize_and_eviction() {
        let mut state = busy(100.0);
        state.logq = (0..300)
            .map(|n| {
                (
                    n as f64,
                    format!("message {n} with wrapped text"),
                    "cyan".into(),
                )
            })
            .collect();
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Log);
        let render = |dashboard: &mut Dashboard, state: &Snapshot, width| {
            dashboard.render(&mut Frame::new(width, 8), state, true, "");
        };
        render(&mut dashboard, &state, 80);
        dashboard.scroll = dashboard
            .log_rows
            .iter()
            .position(|row| {
                row.as_ref()
                    .is_some_and(|row| row.time == 250.0_f64.to_bits())
            })
            .unwrap();
        let anchor = dashboard.log_rows[dashboard.scroll].clone();
        state.logq.pop_front();
        state
            .logq
            .push_back((300.0, "new message".into(), "cyan".into()));
        for width in [80, 16, 29, 42] {
            render(&mut dashboard, &state, width);
            assert!(dashboard.log_rows[dashboard.scroll] == anchor);
        }
        state.logq.retain(|(time, _, _)| *time > 250.0);
        render(&mut dashboard, &state, 42);
        assert_eq!(
            dashboard.scroll,
            dashboard.log_rows.len() - dashboard.viewport.1
        );
    }

    #[test]
    fn wrapped_save_result_keeps_both_fragments_clickable() {
        let mut finished = busy(current_time());
        finished.status = "done".into();
        finished.outcome_code = "PASS".into();
        finished.success = true;
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Result);
        dashboard.render(&mut Frame::new(16, 30), &finished, false, BEST);

        let fragments: Vec<_> = dashboard
            .hits
            .iter()
            .filter_map(|(y, span, action)| matches!(action, Action::Save).then_some((*y, span)))
            .collect();
        let [(first_row, first), (second_row, second)] = fragments.as_slice() else {
            panic!("expected two clickable Save fragments, got {fragments:?}");
        };
        assert_eq!(*first, &(3..10));
        assert_eq!(*second, &(0..6));
        assert_eq!(*first_row + 1, *second_row);
        assert!(matches!(dashboard.click(3, *first_row), Action::Save));
        assert!(matches!(dashboard.click(5, *second_row), Action::Save));
        assert!(matches!(dashboard.click(2, *first_row), Action::None));
        assert!(matches!(dashboard.click(10, *first_row), Action::None));
        assert!(matches!(dashboard.click(6, *second_row), Action::None));

        dashboard.render(&mut Frame::new(36, 30), &finished, false, BEST);
        let (row, _, _) = dashboard
            .hits
            .iter()
            .find(|(_, span, action)| span.start == 2 && matches!(action, Action::Copy))
            .expect("expected Copy inside the left border");
        assert!(matches!(dashboard.click(1, *row), Action::None));
        assert!(matches!(dashboard.click(14, *row), Action::Copy));
        assert!(matches!(dashboard.click(15, *row), Action::None));
        assert!(matches!(dashboard.click(20, *row), Action::Save));
        assert!(matches!(dashboard.click(32, *row), Action::Save));
        assert!(matches!(dashboard.click(33, *row), Action::None));
    }

    #[test]
    fn wrapped_best_link_works_in_draft_and_candidate_views() {
        let mut state = busy(current_time());
        state.diff_mode = "source".into();
        let mut dashboard = Dashboard::default();
        for spotlight in [None, Some(0)] {
            state.spotlight = spotlight;
            dashboard.open(Section::Text);
            dashboard.render(&mut Frame::new(12, 24), &state, true, "");

            let fragments: Vec<_> = dashboard
                .hits
                .iter()
                .filter(|(_, _, action)| matches!(action, Action::Best))
                .collect();
            assert_eq!(fragments.len(), 2, "spotlight: {spotlight:?}");
            for (y, span, _) in fragments {
                assert!(matches!(dashboard.click(span.start, *y), Action::Best));
                assert!(matches!(dashboard.click(span.end - 1, *y), Action::Best));
                assert!(matches!(dashboard.click(span.end, *y), Action::None));
            }
        }
    }

    #[test]
    fn visible_span_takes_precedence_over_its_row_action() {
        let mut dashboard = Dashboard::default();
        let mut frame = Frame::new(8, 1);
        let entry = (
            text("an action", NORMAL),
            Some(RowActions {
                row: Some(Action::Section(Section::Summary)),
                spans: vec![(3..9, Action::Best)],
            }),
        );
        dashboard.draw_line(&mut frame, 0, 1, 6, &entry);
        assert!(matches!(
            dashboard.click(3, 0),
            Action::Section(Section::Summary)
        ));
        assert!(matches!(dashboard.click(4, 0), Action::Best));
        assert!(matches!(dashboard.click(6, 0), Action::Best));
        assert!(matches!(dashboard.click(7, 0), Action::None));
    }

    #[test]
    fn unit_grid_can_open_either_card_and_narrow_result_save_remains_clickable() {
        let state = RunState::new(json!({}), None, SOURCE);
        *state.lock() = multipart(busy(current_time()));
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Units);
        dashboard.render(&mut Frame::new(190, 60), &state.snapshot(), true, "");
        assert!(matches!(dashboard.click(5, 2), Action::Unit(0)));
        let close = dashboard.click(100, 2);
        assert!(matches!(close, Action::Unit(1)));
        dashboard.apply(close, &state, true);
        assert_eq!(state.snapshot().view, Some(1));
        assert_eq!(dashboard.section, Some(Section::Text));

        let mut finished = state.snapshot();
        finished.status = "done".into();
        finished.outcome_code = "PASS".into();
        finished.success = true;
        dashboard.open(Section::Result);
        dashboard.render(&mut Frame::new(24, 15), &finished, false, BEST);
        assert!(matches!(dashboard.click(0, 8), Action::Save));
    }
}
