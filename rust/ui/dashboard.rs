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
use super::terminal::{
    AMBER, BACKGROUND, FOCUS, Frame, INK, LIGHT, MINT, MUTED as MUTED_INK, NORMAL, PAPER,
    PAPER_MUTED, PAPER_RULE, RULE, SURFACE, Style, cell_prefix, rgb, width, wrap,
};
use crate::preservation::{capitalize, word_count};
use crate::{
    engine::{Candidate, RunState, Snapshot, word_changes},
    providers,
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::Color;
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;

const COLOR_WHITE: Color = LIGHT;
const COLOR_LINK: Color = rgb(175, 208, 214);
const COLOR_GOOD: Color = MINT;
const COLOR_WARN: Color = AMBER;
const COLOR_BAD: Color = rgb(255, 107, 107);
const COLOR_CYAN: Color = rgb(88, 209, 235);
const ACCENT: Color = AMBER;
const GREY_50: Color = rgb(128, 128, 128);

const MUTED: Style = Style::on_canvas(MUTED_INK);

const BODY: Style = Style::on_canvas(COLOR_WHITE);

const LINK: Style = Style::on_canvas(COLOR_LINK).underline();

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
    Commands,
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
    focus: Option<Section>,
    reveal_focus: bool,
    focus_screen_row: Option<usize>,
    focus_progress: f32,
    compare_result: bool,
    scroll: usize,
    hits: Vec<(usize, Range<usize>, Action)>,
    log_rows: Vec<Option<LogLocation>>,
    passage_anchor: Option<usize>,
    passage_scroll: usize,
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
        self.focus = None;
        self.reveal_focus = false;
        self.compare_result = false;
        self.scroll = 0;
        self.log_rows.clear();
        self.passage_anchor = None;
    }

    fn reveal_text(&mut self) {
        let (width, height) = self.viewport;
        if self.section.is_some()
            || self.scroll != 0
            || overview_is_compact(width.saturating_sub(1), height)
        {
            self.open(Section::Text);
        }
    }

    fn move_focus(&mut self, backward: bool, snapshot: &Snapshot) {
        let focusable = [
            Section::Text,
            Section::Parameters,
            Section::Lanes,
            Section::Funnel,
            Section::Writers,
            Section::Log,
            Section::Summary,
            Section::Units,
        ];
        let count = focusable.len() - usize::from(snapshot.units.len() < 2);
        let selected = self.focus.and_then(|focus| {
            focusable[..count]
                .iter()
                .position(|section| *section == focus)
        });
        let next = match (selected, backward) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(index), false) => (index + 1) % count,
            (Some(index), true) => (index + count - 1) % count,
        };
        self.focus = Some(focusable[next]);
        self.reveal_focus = true;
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

    pub fn key(&mut self, key: KeyEvent, _height: usize, state: &RunState, alive: bool) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::None;
        }
        let backward = matches!(key.code, KeyCode::Tab | KeyCode::BackTab)
            && (key.code == KeyCode::BackTab || key.modifiers == KeyModifiers::SHIFT);
        if key.modifiers != KeyModifiers::NONE
            && !(backward && key.modifiers == KeyModifiers::SHIFT)
        {
            return Action::None;
        }
        if key.kind == KeyEventKind::Repeat
            && !matches!(
                key.code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
            )
        {
            return Action::None;
        }
        let snapshot = state.snapshot();
        match key.code {
            KeyCode::Esc => self.open(Section::Overview),
            KeyCode::Up => self.scroll(-1),
            KeyCode::Down => self.scroll(1),
            KeyCode::PageUp => self.scroll(-(self.viewport.1.saturating_sub(1).max(1) as isize)),
            KeyCode::PageDown => self.scroll(self.viewport.1.saturating_sub(1).max(1) as isize),
            KeyCode::Tab | KeyCode::BackTab if self.section.is_none() => {
                self.move_focus(backward, &snapshot);
            }
            KeyCode::Enter if self.section.is_none() => {
                if let Some(focus) = self.focus {
                    return Action::Section(focus);
                }
            }
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = usize::MAX,
            KeyCode::F(1) => return Action::Guide,
            KeyCode::Char('g') => return Action::Sections,
            KeyCode::Char('s' | 'q') if !alive => return Action::Back,
            KeyCode::Char('s' | 'q') if !snapshot.stop_requested && !snapshot.abort_requested => {
                return Action::Stop;
            }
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
            Action::Compare if self.section == Some(Section::Result) => {
                self.compare_result = !self.compare_result;
                self.scroll = 0;
            }
            Action::Compare if snapshot.spotlight.is_none() => {
                let mode = match snapshot.diff_mode.as_str() {
                    "source" => "latest",
                    "latest" => "clean",
                    _ => "source",
                };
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

    pub fn menu(&self, snapshot: &Snapshot, alive: bool) -> Menu<super::MenuAction> {
        let action = |value| Some(super::MenuAction::Dashboard(value));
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
            rows.push((section.label().into(), action(Action::Section(section))));
        }
        rows.push(("F1  How to use the app".into(), action(Action::Guide)));
        rows.push(("Actions".into(), None));
        if selected == Section::Log {
            rows.push((
                "Home  Latest events".into(),
                action(Action::Section(Section::Log)),
            ));
        }
        if alive {
            if !snapshot.stop_requested {
                rows.push(("s  Stop after this round".into(), action(Action::Stop)));
            }
            if !snapshot.abort_requested {
                rows.push(("x  Stop now".into(), action(Action::Abort)));
            }
        } else {
            rows.extend([
                ("c  Copy result".into(), action(Action::Copy)),
                ("w  Save result".into(), action(Action::Save)),
                ("u  Use result as input".into(), action(Action::Reuse)),
                ("b  Back to setup".into(), action(Action::Back)),
            ]);
        }
        rows.push((
            if alive {
                "t  Read best text".into()
            } else {
                "t  View result".into()
            },
            action(Action::Best),
        ));
        if selected == Section::Result || snapshot.spotlight.is_none() {
            rows.push((
                if selected == Section::Result {
                    if self.compare_result {
                        "v  Read result without marks".into()
                    } else {
                        "v  Compare with input".into()
                    }
                } else {
                    "v  Change text view".into()
                },
                action(Action::Compare),
            ));
        }
        if !snapshot.cands.is_empty() {
            rows.push(("→  Next try".into(), action(Action::Spotlight(1))));
            rows.push(("←  Previous try".into(), action(Action::Spotlight(-1))));
        }
        Menu::new("Sections and keys", rows, cursor)
    }

    pub(super) fn active_pane(&self) -> Option<Section> {
        self.section.or(self.focus)
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        st: &Snapshot,
        alive: bool,
        result: &str,
        focus_progress: f32,
    ) {
        self.focus_progress = focus_progress;
        self.hits.clear();
        let header = usize::from(frame.height >= 8);
        let foot = frame.height.saturating_sub(1);
        if header > 0 {
            let title = self.section.map_or_else(
                || {
                    self.focus.map_or("Run overview".into(), |section| {
                        format!("Run overview / {}", section.label())
                    })
                },
                |section| section.label().into(),
            );
            super::setup::setup_layout::header(frame, &title);
            if dashboard_actions_in_header(frame) {
                let label = "F2 Actions";
                let x = frame.width - width("F2 Actions   F1 Help") - 2;
                frame.text(x, 0, label, width(label), Style::new(MINT, SURFACE));
                self.hits.push((0, x..x + width(label), Action::Commands));
            }
        }
        let width = frame.width.saturating_sub(1);
        let available = foot.saturating_sub(header);
        let resized = self.viewport != (frame.width, available);
        self.viewport = (frame.width, available);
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
            RunText {
                result,
                compare: self.compare_result,
            },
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
        let passage = self
            .section
            .filter(|section| matches!(section, Section::Result | Section::Text))
            .and_then(|_| grids.first()?.columns.first())
            .map(|(_, rows)| rows);
        let retained = self
            .passage_anchor
            .filter(|_| resized && self.scroll != 0 && self.scroll == self.passage_scroll);
        if let (Some(rows), Some(anchor)) = (passage, retained)
            && let Some(row) = rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| Some((index, passage_offset(row)?)))
                .take_while(|&(_, offset)| offset <= anchor)
                .last()
                .map(|(index, _)| index)
        {
            self.scroll = row;
        }
        let focus_row = self.focus.and_then(|section| focused_row(&grids, section));
        if self.reveal_focus || resized {
            if let Some(row) = focus_row {
                self.scroll = super::reveal(self.scroll, row..row + 1, available);
            }
            self.reveal_focus = false;
        }
        let max_height = grids.iter().map(DashboardGrid::height).sum::<usize>();
        self.scroll = self.scroll.min(max_height.saturating_sub(available));
        self.passage_anchor = passage
            .and_then(|rows| passage_offset(rows.get(self.scroll)?))
            .map(|offset| retained.unwrap_or(offset));
        self.passage_scroll = self.scroll;
        self.focus_screen_row = focus_row.and_then(|row| {
            row.checked_sub(self.scroll)
                .filter(|&visible_row| visible_row < available)
                .map(|visible_row| header + visible_row)
        });
        self.scrollbar_visible =
            max_height > available || (max_height == available && self.scrollbar_visible);
        if self.scrollbar_visible && max_height == available {
            frame.fill(width, header, 1, available, Style::new(MUTED_INK, SURFACE));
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
            for (w, rows) in grid.columns {
                for item in visible.clone() {
                    let y = header + offset + item - self.scroll;
                    if let Some(entry) = rows.get(item) {
                        self.draw_line(frame, y, left, w, entry);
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
            let mut style = *style;
            let active_heading = if let (Some(section), Some(actions)) = (self.focus, actions) {
                self.focus_screen_row == Some(y) && actions.focuses(section, x - left)
            } else {
                self.section.is_some() && self.scroll == 0 && y == usize::from(frame.height >= 8)
            };
            if active_heading
                && self.focus.is_some()
                && !segment.trim().is_empty()
                && !segment.starts_with("──")
            {
                style = match style.bg {
                    PAPER => Style::new(PAPER, INK).bold(),
                    _ => Style::new(LIGHT, FOCUS).bold(),
                };
            }
            let remaining = (left + w).saturating_sub(x);
            if remaining == 0 {
                break;
            }
            let result_rule = self.section == Some(Section::Result)
                && self.scroll == 0
                && y < 6
                && style.bg == PAPER;
            if (active_heading || result_rule) && segment.starts_with("──") {
                let ink = if style.bg == PAPER { PAPER_ADD } else { MINT };
                super::focus_rule(
                    frame,
                    x,
                    y,
                    width(segment).min(remaining),
                    self.focus_progress,
                    style.bg,
                    ink,
                );
            } else {
                frame.text(x, y, segment, remaining, style);
            }
            x += width(segment);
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
                self.hits.push((y, left..left + visible_width, action));
            }
        }
    }

    fn footer(&mut self, frame: &mut Frame, st: &Snapshot, alive: bool, foot: usize) {
        let width = frame.width;
        let footer = Style::new(LIGHT, SURFACE);
        let cap = Style::new(MINT, FOCUS).bold();
        frame.fill(0, foot, width, 1, footer);
        let roomy = width >= 76;
        let actions_in_footer = !dashboard_actions_in_header(frame);
        let mut keys = Vec::new();
        if actions_in_footer {
            keys.push((
                "F2",
                if width >= 10 { "Actions" } else { "Menu" },
                Some(Action::Commands),
            ));
        }
        keys.push((
            "g",
            if roomy && !actions_in_footer {
                "Sections and keys"
            } else if !actions_in_footer || width >= 19 {
                "Menu"
            } else {
                ""
            },
            Some(Action::Sections),
        ));
        if self.section.is_none() {
            if self.focus.is_some() {
                keys.push(("↵", "Open", None));
            }
            keys.push(("Tab", "Panes", None));
        }
        if alive {
            if !st.abort_requested {
                keys.push(if st.stop_requested {
                    ("x", "Stop now", Some(Action::Abort))
                } else {
                    (
                        "s",
                        if roomy {
                            "Stop after round"
                        } else {
                            "After round"
                        },
                        Some(Action::Stop),
                    )
                });
            }
        } else {
            if self.section != Some(Section::Result) {
                keys.push(("t", "Result", Some(Action::Best)));
            }
            keys.extend([
                ("c", "Copy", Some(Action::Copy)),
                ("w", "Save", Some(Action::Save)),
            ]);
        }
        if self.section == Some(Section::Result) || st.spotlight.is_none() && width >= 44 {
            let label = if self.section == Some(Section::Result) {
                if self.compare_result {
                    "Read"
                } else if width < 48 {
                    "Diff"
                } else {
                    "Compare"
                }
            } else {
                "Text view"
            };
            keys.push(("v", label, Some(Action::Compare)));
        }
        if self.section.is_some() {
            keys.push(("Esc", "Overview", Some(Action::Section(Section::Overview))));
        }
        if alive {
            keys.push(("t", "Best text", Some(Action::Best)));
        } else if self.section != Some(Section::Result)
            || width.saturating_sub(1) < RESULT_RAIL_WIDTH
        {
            keys.extend([
                ("u", "Reuse", Some(Action::Reuse)),
                ("b", "Setup", Some(Action::Back)),
            ]);
        }
        if self.section == Some(Section::Log) {
            keys.push(("Home", "Latest", Some(Action::Section(Section::Log))));
        } else if self.scrollbar_visible {
            keys.push(("↑↓", "Scroll", None));
        }
        if width < 56 || frame.height < 8 {
            keys.push(("F1", "Help", Some(Action::Guide)));
        }
        let padded = width >= if actions_in_footer { 56 } else { 40 };
        let mut x = usize::from(padded);
        for (key, label, action) in keys {
            let label =
                if width < 40 && !matches!(action, Some(Action::Sections | Action::Commands)) {
                    ""
                } else {
                    label
                };
            let key_width = super::terminal::width(key);
            let key_face_width = key_width + 2 * usize::from(padded);
            let label_width = super::terminal::width(label);
            let label_fits = label.is_empty() || x + key_face_width + 1 + label_width <= width;
            if !label_fits && x > usize::from(padded) {
                continue;
            }
            let end = (x
                + key_face_width
                + if label_fits && !label.is_empty() {
                    label_width + 1
                } else {
                    0
                })
            .min(width);
            if x >= end {
                continue;
            }
            frame.fill(x, foot, key_face_width, 1, cap);
            frame.text(x + usize::from(padded), foot, key, key_width, cap);
            if label_fits {
                frame.text(x + key_face_width + 1, foot, label, label_width, footer);
            }
            if let Some(action) = action {
                self.hits.push((foot, x..end, action));
            }
            x = end + 2;
        }
    }
}

fn dashboard_actions_in_header(frame: &Frame) -> bool {
    frame.width >= 76 && frame.height >= 8
}

type Panel = Vec<(Line, Option<RowActions>)>;

#[derive(Default)]
struct RowActions {
    row: Option<Action>,
    spans: Vec<(Range<usize>, Action)>,
    passage_offset: Option<usize>,
}

impl RowActions {
    fn focuses(&self, section: Section, column: usize) -> bool {
        self.row
            .is_some_and(|action| section_action(action, section))
            || self
                .spans
                .iter()
                .any(|(span, action)| span.contains(&column) && section_action(*action, section))
    }

    fn entire_row(action: Action) -> Self {
        Self {
            row: Some(action),
            ..Self::default()
        }
    }
}

fn passage_offset((_, actions): &(Line, Option<RowActions>)) -> Option<usize> {
    actions.as_ref()?.passage_offset
}

fn section_row(line: Line, section: Section) -> (Line, Option<RowActions>) {
    (line, Some(RowActions::entire_row(Action::Section(section))))
}

fn push(rows: &mut Panel, value: impl Into<String>, style: Style) {
    rows.push((text(value, style), None));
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

fn section_action(action: Action, section: Section) -> bool {
    matches!(action, Action::Section(value) if value == section)
        || matches!(action, Action::Unit(_) if section == Section::Units)
}

fn focused_row(grids: &[DashboardGrid], section: Section) -> Option<usize> {
    let mut top = 0;
    for grid in grids {
        let row = grid
            .columns
            .iter()
            .filter_map(|(_, rows)| {
                rows.iter().position(|(_, actions)| {
                    actions.as_ref().is_some_and(|actions| {
                        actions
                            .row
                            .is_some_and(|action| section_action(action, section))
                            || actions
                                .spans
                                .iter()
                                .any(|(_, action)| section_action(*action, section))
                    })
                })
            })
            .min();
        if let Some(row) = row {
            return Some(top + row);
        }
        top += grid.height();
    }
    None
}

#[derive(Clone, Copy)]
struct RunText<'a> {
    result: &'a str,
    compare: bool,
}

const RESULT_RAIL_WIDTH: usize = 102;
const OVERVIEW_PAPER_WIDTH: usize = 78;

fn overview_is_compact(width: usize, height: usize) -> bool {
    width < 102 || height < 10
}

fn dashboard_flow(
    st: &Snapshot,
    run_text: RunText<'_>,
    width: usize,
    height: usize,
    section: Option<Section>,
    alive: bool,
    log_anchor: impl FnMut(Option<LogLocation>),
) -> Vec<DashboardGrid> {
    if section == Some(Section::Units) && st.units.len() > 1 {
        let mut instruction = Vec::new();
        PanelWriter::new(&mut instruction, width).text(
            "A unit is a part of your text. Select a unit or press [ or ] to switch.",
            Style::on_canvas(GREY_78),
        );
        return vec![
            DashboardGrid::single(width, instruction),
            unit_cards(st, width, None),
        ];
    }
    if section == Some(Section::Result) && width >= RESULT_RAIL_WIDTH {
        let sheet = 76;
        let gap = 3;
        let rail = width - sheet - gap;
        let mut manuscript = Vec::new();
        returned(&mut manuscript, st, run_text, sheet - 6, alive, true);
        manuscript.insert(0, (Vec::new(), None));
        manuscript.push((Vec::new(), None));
        inset_reading_surface(&mut manuscript, sheet, 3);
        let mut margin = vec![(Vec::new(), None)];
        let mut notes = PanelWriter::new(&mut margin, rail);
        notes.line(&vec![
            ("Verdict  ".into(), BODY.bold()),
            ("─".repeat(rail.saturating_sub(9)), Style::on_canvas(RULE)),
        ]);
        result_status(&mut notes, st);
        push(notes.rows, "", NORMAL);
        notes.line(&vec![
            ("Next steps  ".into(), BODY.bold()),
            ("─".repeat(rail.saturating_sub(12)), Style::on_canvas(RULE)),
        ]);
        notes.links(&[("u  Reuse as input", LINK, Some(Action::Reuse))]);
        notes.links(&[("b  Back to setup", LINK, Some(Action::Back))]);
        notes.links(&[(
            "Run summary and reason ↗",
            LINK,
            Some(Action::Section(Section::Summary)),
        )]);
        return vec![DashboardGrid {
            columns: vec![(sheet, manuscript), (rail, margin)],
            gap,
        }];
    }
    if let Some(section) = section.filter(|s| *s != Section::Units) {
        let rows = panel(
            section,
            st,
            run_text,
            width,
            PanelMode::default(),
            alive,
            log_anchor,
        );
        let width = if section == Section::Result && width >= 48 {
            width.min(82)
        } else {
            width
        };
        return vec![DashboardGrid::single(width, rows)];
    }
    if overview_is_compact(width, height) {
        return vec![DashboardGrid::single(width, compact(st, width, height))];
    }
    let multipart = st.units.len() > 1;
    let mut top = Vec::new();
    summary(&mut top, st, width, true);
    if let Some((_, action)) = top.first_mut() {
        *action = Some(RowActions::entire_row(Action::Section(Section::Summary)));
    }
    let roomy = width >= 200 && height >= 48;
    let full_scorecard = width >= 200 && height >= 36 && !selected_scores(st).is_empty();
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
                    .map(|&section| {
                        (
                            section,
                            panel(section, st, run_text, w, mode, alive, |_| {}),
                        )
                    })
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
    let blank = || (Vec::new(), None);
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
                    &text(format!("All {} parts ↗", st.units.len()), LINK),
                    width,
                ) {
                    all.push(section_row(row, Section::Units));
                }
                grids.push(DashboardGrid::single(width, all));
            } else {
                grids.push(register);
            }
            top_height = grids.iter().map(DashboardGrid::height).sum();
        }
        grids.push(DashboardGrid::single(width, vec![blank()]));
        let available = height.saturating_sub(top_height + 2).max(1);
        grids.push(dashboard_columns(
            blocks(false),
            st,
            Some(available),
            anchor_outcomes,
        ));
        return grids;
    }
    top.push(blank());
    let summary = DashboardGrid::single(width, top);
    let details = dashboard_columns(natural_blocks, st, None, false);
    let separator = || DashboardGrid::single(width, vec![blank()]);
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
        let read = OVERVIEW_PAPER_WIDTH;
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
        let read = OVERVIEW_PAPER_WIDTH;
        let checks = 108.min((usable - read) / 2);
        vec![
            (read, &[Text, Log]),
            (checks, &[Parameters]),
            (usable - read - checks, &[Lanes, Writers, Funnel]),
        ]
    } else if w >= 102 {
        let usable = w - 2;
        let read = OVERVIEW_PAPER_WIDTH.min(usable * 3 / 5);
        vec![
            (read, &[Text, Log]),
            (usable - read, &[Parameters, Lanes, Funnel, Writers]),
        ]
    } else {
        vec![(w, &[Text, Parameters, Lanes, Funnel, Writers, Log])]
    }
}

fn fit_panels(panels: &mut [(Section, Panel)], st: &Snapshot, w: usize, room: usize) -> usize {
    if panels.iter().map(|(_, rows)| rows.len()).sum::<usize>() > room {
        for (section, rows) in panels.iter_mut() {
            if *section == Section::Lanes && rows.len() > room / 2 {
                *rows = activity_statuses(st, w, true);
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
        for line in wrap_styled_rows(&text(format!("{label} ↗"), LINK), w) {
            rows.push(section_row(line, *section));
        }
    }
    left
}

fn activity_statuses(st: &Snapshot, width: usize, heading: bool) -> Panel {
    let mut groups = indexmap::IndexMap::<_, Vec<_>>::new();
    for cand in &st.cands {
        let status = try_status(cand);
        groups.entry(status).or_default().push(cand.k + 1);
    }
    let mut rows = Vec::new();
    let n = st.cands.len();
    let mut writer = PanelWriter::new(&mut rows, width);
    if heading {
        writer.text(
            format!(
                "Writers at work · Round {} · {n} {}",
                st.iteration,
                try_noun(n)
            ),
            BODY.bold(),
        );
    }
    if groups.is_empty() {
        writer.text("Waiting for the first round", MUTED);
    }
    for (status, mut ids) in groups {
        let color = match status {
            "Rejected" | "Error" => COLOR_BAD,
            "Scored" => COLOR_GOOD,
            _ => FACT_BLUE,
        };
        let line = vec![
            (
                format!("{:>2} {}", ids.len(), status.to_lowercase()),
                Style::on_canvas(color).bold(),
            ),
            (
                format!(" · {} {}", try_noun(ids.len()), ranges(&mut ids)),
                MUTED.bold(),
            ),
        ];
        writer.line(&line);
    }
    if width >= 50
        && let Some((candidate, partial)) = st
            .cands
            .iter()
            .filter(|candidate| candidate.status == "generating" && candidate.ended.is_none())
            .map(|candidate| (candidate, partial_text(&candidate.raw)))
            .find(|(_, partial)| !partial.trim().is_empty())
    {
        let words = word_count(&partial);
        let noun = if words == 1 { "word" } else { "words" };
        writer.text(
            format!("Try {} · {words} {noun} so far", candidate.k + 1),
            MUTED,
        );
        let tail = ending_excerpt(&single_line(&partial), width - 1);
        writer.line(&vec![
            (tail, BODY.italic()),
            (
                writer_cursor(crate::wall_time()).into(),
                Style::on_canvas(MINT).bold(),
            ),
        ]);
    }
    if let Some(error) = st
        .cands
        .iter()
        .rev()
        .find(|candidate| candidate.status == "error" && !candidate.reason.is_empty())
    {
        writer.wrapped_words(
            &format!(
                "Try {} · {}",
                error.k + 1,
                excerpt(&single_line(&error.reason), width.saturating_sub(4))
            ),
            Style::on_canvas(COLOR_BAD),
        );
    }
    for line in wrap_styled_rows(&text("All tries and writer activity ↗", LINK), width) {
        rows.push(section_row(line, Section::Lanes));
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
    let base = Style::on_canvas(ink).bold();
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
            (detail, Style::on_canvas(color).bold()),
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

impl PanelMode {
    fn pad_rows<A>(self, rows: &mut [(Line, Option<A>)], width: usize, style: Style) {
        if self.pad_content {
            pad_rows(rows, width, style);
        }
    }
}

fn panel(
    section: Section,
    st: &Snapshot,
    run_text: RunText<'_>,
    w: usize,
    mode: PanelMode,
    alive: bool,
    mut log_anchor: impl FnMut(Option<LogLocation>),
) -> Panel {
    let overview = mode.overview;
    let narrow = w < 28;
    let reading_surface = matches!(section, Section::Text | Section::Result);
    let inset = usize::from(overview && reading_surface) * 2;
    let inner = if overview || narrow {
        w.saturating_sub(inset * 2)
    } else {
        w.saturating_sub(4)
    };
    let mut rows = Vec::new();
    match section {
        Section::Summary => summary(&mut rows, st, inner, overview),
        Section::Units | Section::Overview => {}
        Section::Text => draft(&mut rows, st, inner, mode),
        Section::Parameters => parameters(&mut rows, st, inner, mode, overview || narrow),
        Section::Lanes if overview && mode.only_exceptions && inner < 66 => {
            rows = activity_statuses(st, inner, false);
        }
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
        Section::Result => returned(&mut rows, st, run_text, inner, alive, false),
    }
    if section == Section::Result && w >= 48 {
        rows.insert(0, (Vec::new(), None));
        rows.push((Vec::new(), None));
        inset_reading_surface(&mut rows, w.min(82), 2);
        return rows;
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
                title = vec![(format!("{part} · "), base), (mode.into(), BODY.bold())];
            }
        }
    }
    if overview || narrow {
        if overview && line_width(&title) + 3 <= inner {
            title.push(("  ↗".into(), Style::on_canvas(MUTED_INK)));
        }
        if overview {
            let rule = inner.saturating_sub(line_width(&title) + 2);
            if rule > 3 {
                title.push(("  ".into(), base));
                let ink = if reading_surface { PAPER_RULE } else { RULE };
                title.push(("─".repeat(rule), Style::on_canvas(ink)));
            }
        }
        for line in wrap_styled_rows(&title, inner).into_iter().rev() {
            rows.insert(0, section_row(line, section));
        }
        if reading_surface {
            if overview && w >= 48 {
                rows.insert(0, (Vec::new(), None));
                rows.push((Vec::new(), None));
            }
            inset_reading_surface(&mut rows, w, inset);
        }
        return rows;
    }
    if reading_surface {
        inset_reading_surface(&mut rows, inner, 0);
    }
    let foreground = match section {
        Section::Result if st.success => MINT,
        _ => RULE,
    };
    bordered_panel(
        rows,
        title,
        w,
        Style::on_canvas(foreground),
        Action::Section(section),
        section == Section::Text && st.spotlight.is_none(),
    )
}

fn inset_reading_surface(rows: &mut Panel, width: usize, inset: usize) {
    let surface = Style::new(INK, PAPER);
    for (line, actions) in rows {
        for (_, style) in &mut *line {
            if style.bg == BACKGROUND || style.bg == SURFACE {
                style.bg = PAPER;
                style.fg = match style.fg {
                    PAPER_RULE => PAPER_RULE,
                    INSERTED | COLOR_GOOD | COLOR_LINK => PAPER_ADD,
                    DELETED | COLOR_BAD => PAPER_CUT,
                    COLOR_WARN => PAPER_NOTE,
                    MUTED_INK | GREY_78 | GREY_82 => PAPER_MUTED,
                    _ => INK,
                };
            }
        }
        if inset > 0 {
            line.insert(0, (" ".repeat(inset), surface));
            if let Some(actions) = actions {
                for (span, _) in &mut actions.spans {
                    *span = span.start + inset..span.end + inset;
                }
            }
        }
        pad_line(line, width, surface);
    }
}

fn bordered_panel(
    mut rows: Panel,
    mut title: Line,
    w: usize,
    border: Style,
    action: Action,
    separate_padding: bool,
) -> Panel {
    let inner = w - 4;
    let title_width = line_width(&title);
    let base = title[0].1;
    let activate = || Some(RowActions::entire_row(action));
    let top = if title_width <= w - 6 {
        let mut top = text("╭─", border);
        if title.len() == 1 && separate_padding {
            top.push((" ".into(), base));
        } else {
            title[0].0.insert(0, ' ');
        }
        if title.len() == 1 && !separate_padding {
            title[0].0.push(' ');
        } else {
            title.push((" ".into(), base));
        }
        top.extend(title);
        top.push(("─".repeat(w - 6 - title_width), border));
        top.push(("─╮".into(), border));
        (top, activate())
    } else {
        let unit = matches!(action, Action::Unit(_));
        for line in wrap_styled_rows(&title, inner).into_iter().rev() {
            rows.insert(0, (line, unit.then(|| RowActions::entire_row(action))));
        }
        (
            text(format!("╭{}╮", "─".repeat(w - 2)), border),
            (!unit).then(|| RowActions::entire_row(action)),
        )
    };
    let mut bordered = vec![top];
    for (line, mut actions) in rows {
        let used = line_width(&line);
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
const SPOTLIGHT_BG: Color = rgb(39, 58, 65);
const LANES_LINK: Color = rgb(183, 187, 255);
const PAPER_ADD: Color = rgb(13, 82, 63);
const PAPER_CUT: Color = rgb(138, 36, 43);
const PAPER_NOTE: Color = rgb(121, 72, 12);
const RECENT: Color = rgb(245, 205, 133);

const RUN_HELP: &str = "Writers propose edits. The judge checks meaning before it scores an edit.";
const SCORE_INK: Color = LIGHT;
const GREY_78: Color = rgb(198, 198, 198);
const GREY_70: Color = rgb(178, 178, 178);
const GREY_74: Color = rgb(188, 188, 188);

const GREY_82: Color = rgb(208, 208, 208);
const FACT_BLUE: Color = rgb(180, 214, 231);

fn run_title(st: &Snapshot, linked: bool) -> Line {
    let (status, _, color) = status(st);
    let style = |color| Style::on_canvas(color).bold();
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
    if linked {
        title.push(("  ↗".into(), MUTED));
    }
    title
}

fn compact_run_title(st: &Snapshot, columns: usize) -> Line {
    let title = run_title(st, columns >= 27);
    if line_width(&title) <= columns {
        return title;
    }
    let (_, short, color) = status(st);
    let style = Style::on_canvas(color).bold();
    if st.iteration > 0 {
        for round in [
            format!(" · Round {}", st.iteration),
            format!(" · R{}", st.iteration),
        ] {
            if width(short) + width(&round) <= columns {
                return vec![(short.into(), style), (round, BODY.bold())];
            }
        }
    }
    text(cell_prefix(short, columns), style)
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

fn format_totals(totals: &[(&str, String)]) -> String {
    totals
        .iter()
        .map(|(label, value)| format!("{label} {value}"))
        .collect::<Vec<_>>()
        .join("  ·  ")
}

fn line_width(line: &Line) -> usize {
    line.iter().map(|(s, _)| width(s)).sum()
}

/// Wrap styled spans on word boundaries and retain each word's trailing spaces.
fn wrap_styled_rows<T: Copy>(parts: &[(String, T)], columns: usize) -> Vec<Line<T>> {
    let mut output = Vec::new();
    wrap_styled_rows_at(parts, columns, |_, row| output.push(row));
    output
}

fn wrap_styled_rows_at<T: Copy>(
    parts: &[(String, T)],
    columns: usize,
    mut push: impl FnMut(usize, Line<T>),
) {
    let sanitized = parts
        .iter()
        .any(|(value, _)| value.chars().any(needs_cell_sanitizing))
        .then(|| sanitize_styled_cells(parts));
    let parts = sanitized.as_deref().unwrap_or(parts);
    let columns = columns.max(1);
    let plain: String = parts.iter().map(|(text, _)| text.as_str()).collect();
    let mut paragraph_start = 0;
    for paragraph in plain.split('\n') {
        let cuts = super::text::LineBreaks::Graphemes.cuts(paragraph, columns);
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
            push(lo, row);
        }
        paragraph_start += paragraph.len() + 1;
    }
}

fn needs_cell_sanitizing(c: char) -> bool {
    matches!(c, '\t' | '\u{7}' | '\u{8}' | '\u{b}' | '\u{c}' | '\r')
}

fn sanitize_styled_cells<T: Copy>(parts: &[(String, T)]) -> Line<T> {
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

fn single_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn excerpt(value: &str, limit: usize) -> String {
    let value = single_line(value);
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
    crate::regexes! { BREAK = r"\n\s*\n"; }
    static ABBR: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(r"\b(?:[A-Za-z]\.){2,}(?=\s+[a-z])").unwrap()
    });
    static EAST_ASIAN: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(r"(?<=[。！？])\s*(?=[^。！？」「』”’\s])").unwrap()
    });
    let mut blocks = BREAK.split(draft.trim());
    let first = blocks.next().unwrap_or_default();
    // A standalone Markdown heading should not consume the whole opening excerpt.
    let first = if first.lines().all(|line| {
        let line = line.trim_start();
        let title = line.trim_start_matches('#');
        (1..=6).contains(&(line.len() - title.len())) && title.starts_with(' ')
    }) {
        blocks.next().unwrap_or(first)
    } else {
        first
    };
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
    (single_line(first), single_line(last))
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
                Style::on_canvas(self.color).bold().underline(),
            ),
            (format!("  {value}"), NORMAL),
        ]
    }

    fn clipped(&self, w: usize, rows: usize) -> Line {
        crate::regexes! { TRACE = r"(?i)\b(?:trace|request|correlation)[ _-]?id\s*[:=]\s*[\w./:-]{16,}"; }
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

fn append_linked_row(
    (line, actions): &mut (Line, Option<RowActions>),
    (pieces, other_actions): (Line, Option<RowActions>),
) {
    let start = line_width(line);
    let columns = line_width(&pieces);
    if let Some(other_actions) = other_actions {
        let actions = actions.get_or_insert_with(RowActions::default);
        if let Some(action) = other_actions.row
            && columns > 0
        {
            actions.spans.push((start..start + columns, action));
        }
        actions.spans.extend(
            other_actions
                .spans
                .into_iter()
                .map(|(span, action)| (start + span.start..start + span.end, action)),
        );
    }
    line.extend(pieces);
}

fn compact(st: &Snapshot, w: usize, height: usize) -> Panel {
    use Excerpt::*;
    use Section::*;
    let mut title = compact_run_title(st, w);
    let totals = run_totals(st);
    let totals_line = format_totals(&totals);
    let totals_fit = line_width(&title) + 5 + width(&totals_line) <= w;
    if totals_fit {
        title.push((format!("  ·  {totals_line}"), MUTED.bold()));
    }
    let outcome = outcome(st);
    let activity = activity(st);
    let mut facts = Vec::new();
    if !outcome.is_empty() {
        facts.push(Fact::new(Summary, "Outcome", outcome));
    } else if !activity.is_empty() && !st.phase.starts_with(&format!("round {}:", st.iteration)) {
        facts.push(Fact::new(Summary, "Now", activity));
    }
    let unit = current_unit(st).map(|(_, unit)| unit);
    let field = |key: &str| unit.and_then(|u| u[key].as_str());
    let best = field("text").unwrap_or(&st.text);
    let (draft, kind) = if best.is_empty() {
        (field("source").unwrap_or(&st.source_text), "Input text")
    } else {
        (best, "Best text")
    };
    let (opening, ending) = draft_edges(draft);
    let label = field("name").map_or_else(|| kind.into(), |name| format!("{kind} in {name}"));
    let all = single_line(draft);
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
        .prose(Head, MINT),
    );
    if show_ending {
        facts.push(Fact::new(Text, "Last words", ending).prose(Tail, MINT));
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
        let active = st.cands.iter().filter(|c| c.active()).count();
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
                try_noun(planned)
            ),
        ));
    } else if !st.cands.is_empty() || count("tries") > 0 {
        facts.push(Fact::new(
            Funnel,
            "Try progress",
            format!("{scored} {} scored", try_noun(scored)),
        ));
    } else {
        facts.push(Fact::new(Funnel, "Try progress", "No tries yet"));
    }
    crate::regexes! { REVIEW = r"(?i)^\s*try (\d+)\b.*?\bneeds (?:semantic )?review:\s*"; }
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
    if !explanation.is_empty()
        && !best.is_empty()
        && best != field("source").unwrap_or(&st.source_text)
    {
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
    let mut title_actions = None;
    if needed.iter().sum::<usize>() > room {
        let link = facts[stage].line(&facts[stage].value, w);
        if line_width(&title) + 3 + line_width(&link) <= w {
            let mut entry = section_row(title, Summary);
            entry.0.push(("   ".into(), NORMAL));
            append_linked_row(&mut entry, section_row(link, Funnel));
            (title, title_actions) = entry;
            facts.remove(stage);
            needed.remove(stage);
        }
    }
    let mut rows: Panel = if let Some(actions) = title_actions {
        vec![(title, Some(actions))]
    } else {
        wrap_styled_rows(&title, w)
            .into_iter()
            .map(|line| section_row(line, Summary))
            .collect()
    };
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
                } else if i == 0 && facts[i].section == Text && height >= 8 {
                    needed[i].min(2)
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
                let mut rows = wrap_styled_rows(&line, span)
                    .into_iter()
                    .map(|l| section_row(l, f.section))
                    .collect::<Panel>();
                if f.section == Section::Text && w < 102 {
                    inset_reading_surface(&mut rows, span, 0);
                }
                rows
            })
            .collect::<Panel>()
    };
    let mut left = fit(0, split);
    if split < facts.len() {
        let right = fit(split, facts.len());
        left.resize_with(left.len().max(right.len()), || (Vec::new(), None));
        for (entry, right) in left.iter_mut().zip(right) {
            if let Some(actions) = entry.1.as_mut()
                && let Some(action) = actions.row.take()
            {
                actions.spans.push((0..line_width(&entry.0), action));
            }
            entry.0.push((
                " ".repeat((span + 3).saturating_sub(line_width(&entry.0))),
                NORMAL,
            ));
            append_linked_row(entry, right);
        }
    }
    rows.extend(left);
    let mut entry = (Vec::new(), None);
    for f in extra {
        let next = f.line(
            &excerpt(&f.value, w.saturating_sub(width(&f.label) + 2).max(1)),
            w,
        );
        if !entry.0.is_empty() && line_width(&entry.0) + 3 + line_width(&next) > w {
            rows.push(std::mem::take(&mut entry));
        }
        if !entry.0.is_empty() {
            entry.0.push(("   ".into(), NORMAL));
        }
        append_linked_row(&mut entry, section_row(next, f.section));
    }
    if !entry.0.is_empty() {
        rows.push(entry);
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

fn status(st: &Snapshot) -> (&'static str, &'static str, Color) {
    match st.status.as_str() {
        "error" => ("Run ended with an error", "Run error", COLOR_BAD),
        "stopped" => ("Run stopped", "Stopped", COLOR_WARN),
        "done" => (
            "Run finished",
            "Finished",
            if st.success { COLOR_GOOD } else { COLOR_WARN },
        ),
        _ if st.abort_requested => ("Stopping now", "Stopping now", COLOR_WARN),
        _ if st.stop_requested => ("Stopping after this round", "Stop pending", COLOR_WARN),
        "starting" => ("Starting the run", "Starting", COLOR_WHITE),
        _ => ("Run in progress", "Running", COLOR_WHITE),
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
            let count = st.cands.len();
            format!("{count} {} this round", try_noun(count))
        }
        activity => capitalize(activity),
    }
}

fn outcome(st: &Snapshot) -> &str {
    if !st.is_finished() {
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
    let mut panel = PanelWriter::new(rows, w);
    let mut title = run_title(st, overview);
    let totals = run_totals(st);
    let result = outcome(st);
    let activity = activity(st);
    let writers = writer_team(st);
    let winning_model = st.win["model"].as_str().filter(|name| !name.is_empty());
    let names = providers::writer_names(writers.iter().map(String::as_str).chain(winning_model));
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
    if let Some(card) = &card
        && !overview
    {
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
    if st.win.as_object().is_some_and(|win| !win.is_empty()) && result.is_empty() {
        let mut best = String::from("Latest winning edit");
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
        points.push(text(best, Style::on_canvas(COLOR_GOOD)));
    }
    if overview {
        if let Some((label, style)) = title.first_mut() {
            *label = format!(" {label} ");
            style.bg = SURFACE;
        }
        let metrics = format_totals(&totals);
        let gap = w.saturating_sub(line_width(&title) + width(&metrics));
        if gap >= 4 {
            title.push((" ".repeat(gap - 1), NORMAL));
            title.push((metrics, MUTED.bold()));
        } else {
            title.push((format!("  ·  {metrics}"), MUTED.bold()));
        }
        panel.line(&title);
        if !points.is_empty() {
            let mut line = Vec::new();
            for point in points {
                if !line.is_empty() {
                    line.push(("  ·  ".into(), NORMAL));
                }
                line.extend(point);
            }
            panel.line(&coalesce_style(line, NORMAL));
        }
        return;
    }
    panel.line(&title);
    panel.text(
        format!("Elapsed {} (minutes and seconds)", totals[0].1),
        NORMAL,
    );
    panel.text(format_totals(&totals[1..]), NORMAL);
    if let Some(limit) = st.cfg["time_limit"].as_f64().filter(|&limit| limit != 0.0) {
        panel.text(format!("Time limit {}", mmss(limit)), NORMAL);
    }
    for point in points {
        panel.line(&point);
    }
    if !result.is_empty() {
        panel.text(format!("Outcome code {}", st.outcome_code), MUTED);
        crate::regexes! { CODE = r"^(?:PASS|FAIL|INCOMPLETE|NO EDITABLE CONTENT|ERROR|STOPPED):\s*"; }
        let reason = CODE.replace(&st.outcome, "");
        if !reason.is_empty() {
            panel.text(reason, NORMAL);
        }
    }
    if let Some(card) = card {
        let mean = card
            .diagnostic_mean()
            .map_or_else(|| "unavailable".into(), |mean| format!("{mean:.3}"));
        panel.text(
            format!("Average parameter score (for reference) {mean}"),
            MUTED,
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
            panel.text(format!(
                    "Parameters below their floors{scope}. First round {first}. Latest round {last}."
                ), NORMAL);
        }
    }
    if !st.source_text.is_empty() && !st.text.is_empty() && st.source_text != st.text {
        let (_, removed, original) = word_changes(&st.source_text, &st.text);
        let percent = if original == 0 {
            0.0
        } else {
            100.0 * (removed as f64 / original as f64).min(1.0)
        };
        panel.text(format!("{percent:.0}% of the input edited"), NORMAL);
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
        panel.text(format!("Writer team  {team}"), NORMAL);
    }
    if let Some(judge) = st.cfg["jev_model"]
        .as_str()
        .filter(|judge| !judge.is_empty())
    {
        panel.text(format!("Judge  TypeSafe Jev ({judge})"), NORMAL);
    }
    push(panel.rows, "", NORMAL);
    panel.text(RUN_HELP, NORMAL);
    panel.text(
        "Each try asks one writer for an edit. One batch of tries is a round.",
        NORMAL,
    );
    if st.units.len() > 1 {
        panel.text(
            "A unit is a part of the document that the app edits on its own.",
            NORMAL,
        );
    }
    if st.cfg["budget"].as_f64().is_some_and(|v| v != 0.0) {
        panel.text("The app checks the budget after each round.", NORMAL);
    }
}

struct PanelWriter<'a> {
    rows: &'a mut Panel,
    columns: usize,
}

impl<'a> PanelWriter<'a> {
    fn new(rows: &'a mut Panel, columns: usize) -> Self {
        Self { rows, columns }
    }

    fn text(&mut self, value: impl Into<String>, style: Style) {
        self.line(&[(value.into(), style)]);
    }

    fn line(&mut self, line: &[(String, Style)]) {
        self.rows.extend(
            wrap_styled_rows(line, self.columns)
                .into_iter()
                .map(|line| (line, None)),
        );
    }

    fn passage(&mut self, line: &[(String, Style)], start: usize) {
        wrap_styled_rows_at(line, self.columns, |offset, row| {
            self.rows.push((
                row,
                Some(RowActions {
                    passage_offset: Some(start + offset),
                    ..RowActions::default()
                }),
            ));
        });
    }

    fn wrapped_words(&mut self, value: &str, style: Style) {
        for line in wrap(value, self.columns) {
            push(self.rows, line, style);
        }
    }

    fn links(&mut self, parts: &[(&str, Style, Option<Action>)]) {
        let parts: Vec<_> = parts
            .iter()
            .map(|&(label, style, action)| (label.to_owned(), (style, action)))
            .collect();
        for wrapped in wrap_styled_rows(&parts, self.columns) {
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
            self.rows
                .push((line, (!actions.spans.is_empty()).then_some(actions)));
        }
    }
}

fn pad_rows<A>(rows: &mut [(Line, Option<A>)], width: usize, style: Style) {
    for (line, _) in rows {
        pad_line(line, width, style);
    }
}

fn pad_line(line: &mut Line, width: usize, style: Style) {
    let width = width.saturating_sub(line_width(line));
    if width > 0 {
        if let Some((last, _)) = line.last_mut().filter(|(_, current)| *current == style) {
            last.push_str(&" ".repeat(width));
        } else {
            line.push((" ".repeat(width), style));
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
    let fresh = !st.is_finished() && unit_is_fresh(unit);
    let (status, color) = unit_state(unit);
    let grey = Style::on_canvas(GREY_78);
    let good = Style::on_canvas(COLOR_GOOD);
    let state_style = Style::on_canvas(color);
    let mut status_line = text(status, state_style);
    let active = live_for_unit(st, name);
    if active > 0 {
        status_line.push((format!(" · {active} active {}", try_noun(active)), BODY));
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
    let mut panel = PanelWriter::new(&mut body, inner);
    panel.line(&status_line);
    let status_height = panel.rows.len();
    let scores = unit_scores(unit).unwrap_or_default();
    let words = unit["words"].as_u64().unwrap_or_default();
    let source = unit["source"].as_str().unwrap_or_default();
    let value = unit["text"].as_str().unwrap_or_default();
    if scores.is_empty() {
        panel.text("Waiting for scores", BODY);
    } else {
        let (passing, total) = Scorecard::from_values(st, &scores).pass_count();
        let mean = unit["mean"].as_f64().unwrap_or_default();
        let line = vec![
            (
                format!("{passing} of {total} parameters pass"),
                if passing == total {
                    good.bold()
                } else {
                    BODY.bold()
                },
            ),
            (format!(" · Average score {mean:.3}"), BODY),
        ];
        panel.line(&line);
    }
    panel.text(
        format!(
            "Words in your input {} · Words now {words}",
            word_count(source)
        ),
        BODY,
    );
    let (_, removed, count) = word_changes(source, value);
    let edited = if count == 0 {
        0.0
    } else {
        100.0 * (removed as f64 / count as f64).min(1.0)
    };
    panel.text(format!("{edited:.0}% of the input edited"), grey);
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
        panel.line(&line);
        if let Some(reason) = unit["why"]
            .as_str()
            .filter(|reason| !reason.is_empty() && unit["done"] == true)
        {
            panel.text(reason, BODY);
        }
        if let Some(history) = unit["history"].as_array().filter(|h| h.len() > 1) {
            if let (Some(first), Some(last)) = (
                history[0][0].as_number(),
                history[history.len() - 1][0].as_number(),
            ) {
                panel.text(
                    format!("Parameters below their floors went from {first} to {last}"),
                    grey,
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
    let mut preview = wrap_styled_rows(&text(value, BODY), inner);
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
    pad_rows(&mut body[start..], inner, BODY);
    let mut name = name.to_owned();
    if selected {
        name.push_str(" · Selected");
    }
    let ink = unit_ink(st, unit["name"].as_str().unwrap_or_default());
    let title_style = Style::on_canvas(ink).bold();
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
    bordered_panel(
        body,
        text(name, title_style),
        columns,
        border,
        Action::Unit(i),
        false,
    )
}

fn try_noun(n: usize) -> &'static str {
    if n == 1 { "try" } else { "tries" }
}

fn live_for_unit(st: &Snapshot, name: &str) -> usize {
    st.cands
        .iter()
        .filter(|c| c.unit == name && c.active())
        .count()
}

fn unit_is_fresh(unit: &Value) -> bool {
    !super::reduced_motion()
        && unit["changed_at"]
            .as_f64()
            .is_some_and(|at| (0.0..12.0).contains(&(crate::wall_time() - at)))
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
    let grey = Style::on_canvas(GREY_78);
    unit_grid(st.units.len(), width, columns, 1, |index, width| {
        let current = current_unit(st).is_some_and(|(active, _)| index == active);
        let unit = &st.units[index];
        let name = unit["name"].as_str().unwrap_or_default();
        let marker = if current { "▸ " } else { "  " };
        let ink = if current { BODY.bold() } else { grey };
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
        line.push((format!(" · {status}"), Style::on_canvas(ink)));
        if !st.is_finished() && unit_is_fresh(unit) {
            line.push((" · Just improved".into(), Style::on_canvas(COLOR_GOOD)));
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
    if st.units.len() < 2 || (st.is_finished() && st.view.is_none()) {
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
        Section::Result => "Delivered text".into(),
        Section::Text => {
            if let Some(c) = st.spotlight.and_then(|i| st.cands.get(i)) {
                return format!(
                    "try {} · {} · round {}",
                    c.k + 1,
                    providers::writer_names(
                        writer_team(st)
                            .iter()
                            .map(String::as_str)
                            .chain(st.cands.iter().map(|candidate| candidate.model.as_str()))
                            .chain(std::iter::once(c.model.as_str())),
                    )[c.model.as_str()],
                    st.iteration
                );
            }
            let unit = current_unit(st).map(|(_, unit)| unit);
            let best = unit
                .and_then(|unit| unit["text"].as_str())
                .unwrap_or(&st.text);
            let mode = if best.is_empty() {
                "Input text"
            } else {
                match st.diff_mode.as_str() {
                    "clean" => "Best text",
                    "latest" => "Latest edit",
                    _ => "Changes from your input",
                }
            };
            match unit.and_then(|unit| unit["name"].as_str()) {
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
    let done = st.is_finished();
    let display = w.min(78);
    let mut panel = PanelWriter::new(rows, display);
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
    let fresh = if done || clean || previous.is_empty() || super::reduced_motion() {
        None
    } else {
        changed.and_then(|at| recent_edit_style(crate::wall_time() - at))
    };
    let mut controls = vec![(
        if !clean || done {
            "v Change text view · "
        } else {
            "v Change text view"
        },
        MUTED,
        None,
    )];
    if !clean || done {
        let link = if done {
            "t View result"
        } else {
            "t Read best text"
        };
        controls.push((link, LINK, Some(Action::Best)));
    }
    if selected.is_some() {
        controls.push((" · [ or ] Switch unit", MUTED, None));
    }
    let start = panel.rows.len();
    panel.links(&controls);
    if latest && previous.is_empty() {
        panel.wrapped_words("There is no new best text yet.", MUTED);
    }
    if !base.is_empty() && !current.is_empty() && base != current {
        comparison_legend(panel.rows, display, fresh, !done);
    }
    mode.pad_rows(&mut panel.rows[start..], display, MUTED);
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
                Style::on_canvas(ACCENT).bold(),
            ),
            (explanation.into(), BODY.bold()),
        ];
        let start = panel.rows.len();
        panel.line(&why);
        mode.pad_rows(&mut panel.rows[start..], display, why[0].1);
    }
    draft_separator(panel.rows, display, mode.pad_content);
    if current.is_empty() {
        let start = panel.rows.len();
        if source.is_empty() {
            panel.wrapped_words("The best text will appear here.", MUTED);
        } else {
            panel.passage(&text(source, BODY), 0);
        }
        mode.pad_rows(&mut panel.rows[start..], display, BODY);
    } else {
        let start = panel.rows.len();
        panel.passage(
            &diff(base, current, fresh.map(|style| (previous, style))),
            0,
        );
        mode.pad_rows(&mut panel.rows[start..], display, BODY);
        draft_separator(panel.rows, display, mode.pad_content);
        let foot = format!(
            "Words in your input {} · Words now {}",
            word_count(source),
            word_count(current)
        );
        let start = panel.rows.len();
        panel.text(foot, MUTED);
        if !source.is_empty() && current != source {
            let (added, cut, total) = word_changes(source, current);
            let share = if total == 0 {
                0.0
            } else {
                cut as f64 / total as f64 * 100.0
            };
            let edits = vec![
                (format!("Added {added} words"), Style::on_canvas(INSERTED)),
                (format!(" · Removed {cut} words"), Style::on_canvas(DELETED)),
                (format!(" · {share:.0}% of the input edited"), MUTED),
            ];
            panel.line(&edits);
        }
        mode.pad_rows(&mut rows[start..], display, MUTED);
    }
}

fn draft_separator(rows: &mut Panel, display: usize, in_grid: bool) {
    if in_grid {
        push(rows, " ".repeat(display), NORMAL);
    } else {
        push(rows, "", NORMAL);
    }
}

fn comparison_legend(rows: &mut Panel, max: usize, fresh: Option<Style>, show_recency: bool) {
    let mut line = vec![
        (
            "Added".into(),
            Style::on_canvas(INSERTED).underline().bold(),
        ),
        ("  ".into(), MUTED),
        ("Removed".into(), Style::on_canvas(DELETED).strike()),
    ];
    if show_recency {
        line.push(("  ".into(), MUTED));
        line.push(("Latest edit".into(), fresh.unwrap_or(MUTED)));
    }
    PanelWriter::new(rows, max).line(&line);
}

fn recent_edit_style(age: f64) -> Option<Style> {
    if !(0.0..4.0).contains(&age) {
        return None;
    }
    // Hold briefly to register the change, then ease out without shifting the text.
    let mix = (1.0 - ((age - 0.8) / 3.2).max(0.0)).powi(3);
    let blend = |end, start| match (end, start) {
        (
            Color::Rgb {
                r: er,
                g: eg,
                b: eb,
            },
            Color::Rgb {
                r: sr,
                g: sg,
                b: sb,
            },
        ) => {
            let channel = |from: u8, to: u8| {
                (f64::from(from) + (f64::from(to) - f64::from(from)) * mix).round() as u8
            };
            rgb(channel(er, sr), channel(eg, sg), channel(eb, sb))
        }
        _ => start,
    };
    Some(
        Style::new(blend(PAPER_ADD, PAPER_NOTE), blend(PAPER, RECENT))
            .bold()
            .underline(),
    )
}

fn unit_draft<'a>(st: &'a Snapshot, name: &str) -> &'a str {
    st.units
        .iter()
        .find(|unit| unit["name"] == name)
        .and_then(|unit| unit["text"].as_str())
        .unwrap_or(&st.text)
}

fn try_base<'a>(st: &'a Snapshot, c: &'a Candidate) -> &'a str {
    if !c.base.is_empty() {
        &c.base
    } else if st.units.len() > 1 {
        unit_draft(st, &c.unit)
    } else {
        &st.text
    }
}

fn try_outcome(st: &Snapshot, c: &Candidate, show_changes: bool) -> Line {
    if c.ended.is_some() && c.in_progress() {
        return text("Stopped before it could finish", MUTED);
    }
    if c.status == "queued" {
        return text("Waiting to start", MUTED);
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
        return text(message, Style::on_canvas(writer_color(st, &c.model)));
    }
    let mut style = Style::on_canvas(ACCENT);
    let mut out = try_status(c).to_owned();
    if c.status == "scored" {
        style = BODY;
        let best = unit_draft(st, &c.unit);
        if !c.text.is_empty() && c.text == best {
            out = "Current best text".into();
            style = Style::on_canvas(COLOR_GOOD).bold();
        }
        if let Some(n) = c.n_fail {
            out += &format!(" · {n} below floor");
        }
        if let Some(mean) = c.mean.filter(|_| show_changes) {
            out += &format!(" · Average score {mean:.3}");
        }
    } else if !c.in_progress() {
        style = Style::on_canvas(COLOR_BAD).bold();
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
    if !c.in_progress() && c.status != "scored" && !c.reason.is_empty() {
        line.push((format!(" · {}", c.reason), BODY.bold()));
    }
    if show_changes && !c.text.is_empty() && (c.in_progress() || c.status == "scored") {
        let (added, removed, _) = word_changes(try_base(st, c), &c.text);
        line.extend([
            (format!("\n{added} words added"), Style::on_canvas(INSERTED)),
            (" · ".into(), style),
            (
                format!("{removed} words removed"),
                Style::on_canvas(DELETED),
            ),
        ]);
    }
    line
}

fn candidate(rows: &mut Panel, c: &Candidate, st: &Snapshot, w: usize) {
    let display = w.min(78);
    let mut panel = PanelWriter::new(rows, display);
    let best = if st.is_finished() {
        "t View result"
    } else {
        "t Read best text"
    };
    let controls = [
        (best, LINK, Some(Action::Best)),
        (" · ← Previous · → Next", MUTED, None),
    ];
    panel.links(&controls);
    panel.line(&try_outcome(st, c, true));
    let mut details = Vec::new();
    if !c.label.is_empty() {
        details.push(format!("Edit focus  {}", c.label));
    }
    if !c.unit.is_empty() {
        details.push(c.unit.clone());
    }
    if !details.is_empty() {
        panel.text(details.join(" · "), MUTED);
    }
    if !c.change.is_empty() {
        panel.text(
            format!("What the writer changed  {}", c.change),
            NORMAL.bold(),
        );
    }
    let partial = partial_text(&c.raw);
    let writing = c.ended.is_none() && c.status == "generating";
    if writing && !partial.is_empty() {
        push(panel.rows, "", NORMAL);
        let content = vec![
            (partial, BODY),
            (
                writer_cursor(crate::wall_time()).into(),
                Style::on_canvas(writer_color(st, &c.model)).bold(),
            ),
        ];
        panel.line(&content);
    } else if !c.text.is_empty() && !writing {
        let base = try_base(st, c);
        if !base.is_empty() && base != c.text {
            panel.text("Changes from the text this try used", NORMAL.bold());
            comparison_legend(panel.rows, display, None, false);
        }
        push(panel.rows, "", NORMAL);
        panel.line(&diff(base, &c.text, None));
    } else if !partial.is_empty() {
        panel.text("Partial text", NORMAL.bold());
        panel.text(partial, NORMAL);
    } else if !writing && c.status != "queued" {
        panel.text("This try has no text.", MUTED);
    }
}

fn writer_cursor(now: f64) -> &'static str {
    if super::reduced_motion() || (now * 2.0) as u64 % 2 == 0 {
        "▌"
    } else {
        " "
    }
}

fn partial_text(raw: &str) -> String {
    crate::regexes! { PREFIX = r#""text"\s*:\s*""#; }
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

fn score_strip(rows: &mut Panel, w: usize, card: &Scorecard<'_>) {
    let mut panel = PanelWriter::new(rows, w);
    let (passed, total) = card.pass_count();
    let pending = card.rows.iter().filter(|row| row.value.is_none()).count();
    let below = total - passed - pending;
    panel.line(&vec![
        (format!("■ {passed} pass"), Style::on_canvas(MINT).bold()),
        (
            format!("   ◆ {below} below floor"),
            Style::on_canvas(if below > 0 { AMBER } else { MUTED_INK }).bold(),
        ),
        (format!("   · {pending} pending"), MUTED),
    ]);
    let glyphs = card
        .rows
        .iter()
        .map(|row| {
            let (glyph, color) = match row.value {
                None => ("·", MUTED_INK),
                Some(_) if row.passes() => ("■", MINT),
                Some(_) => ("◆", AMBER),
            };
            (glyph.into(), Style::on_canvas(color))
        })
        .collect::<Line>();
    panel.line(&glyphs);
}

fn parameters(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode, borderless: bool) {
    let mut panel = PanelWriter::new(rows, w);
    let only_exceptions = mode.only_exceptions;
    let values = selected_scores(st);
    let card = Scorecard::from_values(st, &values);
    if only_exceptions {
        score_strip(panel.rows, w, &card);
        if let Some(lowest) = card
            .rows
            .iter()
            .copied()
            .filter(|row| row.value.is_some() && !row.passes())
            .min_by(ParameterScore::by_margin)
        {
            let (score, floor) = formatted_score(lowest.value, lowest.parameter.floor);
            let label = capitalize(parameter_name(lowest.parameter.id, lowest.parameter.label));
            panel.text(label, BODY.bold());
            panel.text(
                format!("Score {score}   Minimum {floor}"),
                Style::on_canvas(AMBER),
            );
        }
        panel.rows.push(section_row(
            text(
                format!("View all {} parameter scores ↗", card.rows.len()),
                LINK,
            ),
            Section::Parameters,
        ));
        return;
    }
    let mut params = card.rows;
    let ref_scores = (st.units.len() < 2 && !st.prev_scores.is_empty()).then_some(&st.prev_scores);
    params.sort_by(ParameterScore::by_margin);
    let start = panel.rows.len();
    let explanation = "A parameter is a check on the text. The floor is the lowest passing score.";
    panel.text(explanation, MUTED);
    mode.pad_rows(&mut panel.rows[start..], w, MUTED);
    if ref_scores.is_some() {
        let start = panel.rows.len();
        panel.text(
            "Change is from the previous best text.",
            Style::on_canvas(GREY_78),
        );
        mode.pad_rows(&mut panel.rows[start..], w, Style::on_canvas(GREY_78));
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
            let used = line_width(&pieces);
            content.extend(pieces);
            if (i + 1) < cols.len() && used < *col {
                content.push((" ".repeat(col - used), NORMAL));
            }
        }
        panel.rows.push((content, None));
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
            let header = Style::on_canvas(SCORE_INK);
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
            let style = Style::on_canvas(color).bold();
            if stacked {
                lines.extend(wrap_styled_rows(
                    &text(&label, Style::on_canvas(GREY_78)),
                    col_width,
                ));
                let mut line = vec![
                    (result.into(), style),
                    (" · Score ".into(), NORMAL),
                    (reading, Style::on_canvas(SCORE_INK)),
                    (" · Floor ".into(), NORMAL),
                    (floor, Style::on_canvas(GREY_74)),
                ];
                if !delta.is_empty() {
                    line.push((" · Change ".into(), NORMAL));
                    line.push((delta, delta_style));
                }
                for mut line in wrap_styled_rows(&line, col_width) {
                    pad_line(&mut line, col_width, NORMAL);
                    lines.push(line);
                }
            } else {
                for (j, label) in
                    wrap_styled_rows(&text(&label, Style::on_canvas(GREY_78)), label_width)
                        .into_iter()
                        .enumerate()
                {
                    let used = line_width(&label);
                    let mut current = label;
                    let padding = " ".repeat(label_width.saturating_sub(used));
                    if let Some((last, _)) = current.last_mut() {
                        last.push_str(&padding);
                    } else {
                        current.push((padding, Style::on_canvas(GREY_78)));
                    }
                    current.push((" ".into(), NORMAL));
                    if j == 0 {
                        current.push((format!("{reading:>7}"), Style::on_canvas(SCORE_INK)));
                        current.push((" ".into(), NORMAL));
                        current.push((format!("{floor:>6}"), Style::on_canvas(GREY_74)));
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
    let mut panel = PanelWriter::new(rows, w);
    let overview = mode.overview;
    let inner = if overview || w < 28 {
        w.saturating_sub(4).max(1)
    } else {
        w
    };
    if st.cands.is_empty() {
        let text = if st.is_finished() {
            "No tries in this run"
        } else {
            "Waiting for the first round"
        };
        let start = panel.rows.len();
        push(panel.rows, text, MUTED);
        mode.pad_rows(&mut panel.rows[start..], w, MUTED);
        return;
    }
    let active = st.cands.iter().filter(|c| c.active()).count();
    let scored = st.cands.iter().filter(|c| c.status == "scored").count();
    let mut summary = format!(
        "{} tries · {active} active · {scored} scored",
        st.cands.len()
    );
    if width(&summary) + width(" · ← / → Read tries") <= inner {
        summary += " · ← / → Read tries";
    }
    let start = panel.rows.len();
    panel.text(&summary, MUTED);
    if mode.overview {
        pad_rows(
            &mut panel.rows[start..],
            w,
            if mode.pad_content { MUTED } else { NORMAL },
        );
    }
    if !overview && !summary.contains("Read tries") {
        panel.text("← / → Read tries", MUTED);
    }
    let names = providers::writer_names(
        crate::json::strings(&st.cfg["writers"])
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
    let now = crate::wall_time();
    let column = |label: &'static str, measure: &dyn Fn(&Candidate) -> usize| {
        let content = tries.iter().map(|(_, c)| measure(c)).max().unwrap_or(0);
        (label, width(label).max(content))
    };
    let mut columns = vec![column("Try", &|c| (c.k + 1).to_string().len() + 1)];
    if show_unit {
        columns.push(column("Unit", &|c| width(&c.unit)));
    }
    columns.push(column("Writer", &|c| width(&names[c.model.as_str()])));
    let (_, elapsed_w) = column("Elapsed", &|c| width(&try_elapsed(c, now)));
    let (_, focus_w) = column("Edit focus", &|c| width(&c.label));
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
            headings.push((pad(label, *width, *label == "Elapsed"), MUTED.bold()));
            headings.push((" ".into(), MUTED.bold()));
        }
        let remaining = w.saturating_sub(line_width(&headings));
        headings.push((pad("Status", remaining, false), MUTED.bold()));
        panel.rows.push((headings, None));
    }
    for (index, c) in tries {
        let spotlighted = Some(index) == st.spotlight;
        let mark = if spotlighted { "▶" } else { " " };
        let name = &names[c.model.as_str()];
        let elapsed = try_elapsed(c, now);
        let color = writer_color(st, &c.model);
        let style = Style::on_canvas(color).bold();
        let mut activity = try_outcome(st, c, !overview);
        let activity_style = activity[0].1;
        let live = if c.status == "generating" && c.ended.is_none() {
            partial_text(&c.raw)
        } else {
            String::new()
        };
        if !live.is_empty() {
            let preview = single_line(&live);
            let max = if table { activity_w } else { inner }
                .saturating_sub(1)
                .max(1);
            let excerpt = ending_excerpt(&preview, max);
            activity.push((format!("\n{excerpt}"), Style::on_canvas(color).italic()));
            activity.push((writer_cursor(now).into(), style));
        }
        let start = panel.rows.len();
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
                    "Try" => BODY,
                    "Writer" => style,
                    "Unit" => Style::on_canvas(unit_ink(st, &c.unit)),
                    _ => MUTED,
                };
                first_row.push((pad(text, *w, *label == "Elapsed"), ink));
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
                pad_line(&mut line, w, activity_style);
                panel.rows.push((line, None));
            }
        } else {
            let prefix = if spotlighted { "▶ " } else { "" };
            let mut identity = text(format!("{prefix}Try {}", c.k + 1), BODY.bold());
            if !c.unit.is_empty() {
                identity.push((format!(" · {}", c.unit), MUTED.bold()));
            }
            identity.push((" · ".into(), BODY.bold()));
            identity.push((name.clone(), style));
            panel.line(&coalesce_style(identity, BODY.bold()));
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
                panel.text(detail, MUTED);
            }
            panel.line(&activity);
        }
        if spotlighted {
            for (line, _) in &mut panel.rows[start..] {
                for (_, style) in line {
                    style.bg = SPOTLIGHT_BG;
                }
            }
        }
    }
    if !queue.is_empty() {
        let mut ids = queue.iter().map(|(_, c)| c.k + 1).collect::<Vec<_>>();
        panel.wrapped_words(
            &format!(
                "{} waiting to start · tries {}",
                queue.len(),
                ranges(&mut ids)
            ),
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
        panel.text(details, Style::on_canvas(GREY_70));
    }
    if overview {
        rows.push(section_row(
            text(
                "All tries and stages",
                Style::on_canvas(LANES_LINK).underline(),
            ),
            Section::Lanes,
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

fn try_status(candidate: &Candidate) -> &'static str {
    if candidate.ended.is_some() && candidate.in_progress() {
        return "Stopped";
    }
    match candidate.status.as_str() {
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

fn progress_meter(value: usize, total: usize, columns: usize) -> Line {
    let fraction = value.min(total) as f64 / total.max(1) as f64;
    let cells = fraction * columns as f64;
    let whole = cells.floor() as usize;
    let edge = cells.fract() >= 0.25;
    let fill = Style::on_canvas(MINT);
    let mut line = text("━".repeat(whole), fill);
    if edge {
        line.push(("╸".into(), fill));
    }
    if columns > whole + usize::from(edge) {
        line.push((
            "─".repeat(columns - whole - usize::from(edge)),
            Style::on_canvas(RULE),
        ));
    }
    line
}

fn funnel(rows: &mut Panel, st: &Snapshot, w: usize, overview: bool) {
    let mut panel = PanelWriter::new(rows, w);
    let planned = st.funnel.get("planned").copied();
    let no_tries = planned == Some(0) || (st.funnel.is_empty() && st.cands.is_empty());
    if no_tries {
        let label = if st.is_finished() {
            "No tries in this run"
        } else {
            "No tries planned yet"
        };
        panel.text(label, MUTED);
        if overview && st.cands.is_empty() && st.funnel.values().all(|&count| count == 0) {
            return;
        }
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
            panel.line(&vec![(format!("{label} "), BODY), (value, BODY.bold())]);
        } else {
            let mut line = text(pad(label, label_w, false), BODY);
            line.push((" ".into(), BODY));
            if let (Some(n), Some(total)) = (n, planned.filter(|&total| total > 0)) {
                line.extend(progress_meter(n, total, bar_w));
            } else {
                line.push((" ".repeat(bar_w), NORMAL));
            }
            line.push((" ".into(), NORMAL));
            line.push((pad(&value, count_w, true), BODY.bold()));
            panel.rows.push((line, None));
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
            panel
                .rows
                .push(section_row(text("All try outcomes", LINK), Section::Funnel));
        }
    } else {
        for (n, label) in present {
            panel.text(format!("{n} {label}"), MUTED);
        }
        panel.text("Content gates check rules such as keeping numbers. The meaning audit checks that the edit keeps the source's meaning.", MUTED);
        panel.wrapped_words("An archive holds a unit's five best texts.", MUTED);
    }
}

fn writers(rows: &mut Panel, st: &Snapshot, w: usize, mode: PanelMode) {
    let mut panel = PanelWriter::new(rows, w);
    let overview = mode.overview;
    if st.model_stats.is_empty() {
        let start = panel.rows.len();
        panel.text("No writer statistics yet", MUTED);
        mode.pad_rows(&mut panel.rows[start..], w, MUTED);
        return;
    }
    let names = providers::writer_names(st.model_stats.keys().map(String::as_str));
    if !overview {
        panel.text("Totals for this run. Costs cover writer calls.", MUTED);
    }
    for (i, (model, stats)) in st.model_stats.iter().enumerate() {
        if i > 0 && !overview {
            push(panel.rows, "", NORMAL);
        }
        let cost = match stats.billing.as_deref() {
            Some("flat") => "Covered by a plan".into(),
            Some("unmetered") => "Cost not counted".into(),
            _ if stats.cost > 0.0 && stats.cost < 0.0001 => "Under $0.0001".into(),
            _ => stats.cost_text(4, false),
        };
        let mut head = vec![(
            names[model.as_str()].clone(),
            Style::on_canvas(writer_color(st, model)).bold(),
        )];
        if stats.tripped {
            head.push((
                " · Skipped after errors".into(),
                Style::on_canvas(COLOR_BAD).bold(),
            ));
        }
        head.push((format!(" · {cost}"), BODY.bold()));
        let start = panel.rows.len();
        panel.line(&head);
        mode.pad_rows(&mut panel.rows[start..], w, head[0].1);
        let start = panel.rows.len();
        let counts = format!(
            "Calls {} · Scored edits {} · New best {} · Errors {}",
            stats.tries, stats.valid, stats.wins, stats.errors
        );
        panel.text(counts, BODY);
        mode.pad_rows(&mut panel.rows[start..], w, BODY);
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
        panel.text(timing, MUTED);
        let mut round: indexmap::IndexMap<&str, usize> = indexmap::IndexMap::new();
        for c in st.cands.iter().filter(|c| c.model == *model) {
            let status = try_status(c);
            *round.entry(status).or_default() += 1;
        }
        if !round.is_empty() {
            let details = round
                .into_iter()
                .map(|(status, n)| format!("{status} {n}"))
                .collect::<Vec<_>>()
                .join(" · ");
            panel.text(format!("This round · {details}"), MUTED);
        }
    }
    if overview {
        rows.push(section_row(
            text("Full writer statistics", LINK),
            Section::Writers,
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
    crate::regexes! { TRY = r"^try ([0-9]+) (.+)$"; }
    let mut rows = Vec::new();
    if st.is_finished() && !st.outcome.is_empty() {
        let verdict = Style::on_canvas(if st.success { COLOR_GOOD } else { COLOR_WARN }).bold();
        rows.extend(
            wrap(&st.outcome, w)
                .into_iter()
                .map(|line| (text(line, verdict), None)),
        );
    }
    if st.logq.is_empty() {
        let start = rows.len();
        rows.push((text("The run has no log messages.", MUTED), None));
        mode.pad_rows(&mut rows[start..], w, MUTED);
        return rows;
    }
    for mut line in wrap_styled_rows(&text("Time since the run started · newest first", MUTED), w)
    {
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
        let stamp_style = Style::on_canvas(GREY_74);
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
                LINK,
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

fn result_color(st: &Snapshot) -> Color {
    if st.status == "error" || st.outcome_code == "FAIL" {
        COLOR_BAD
    } else if st.success {
        COLOR_GOOD
    } else if st.outcome_code == "NO_EDITABLE_CONTENT" {
        COLOR_WHITE
    } else {
        COLOR_WARN
    }
}

fn result_status(panel: &mut PanelWriter<'_>, st: &Snapshot) {
    let line = vec![
        (
            st.outcome_code.clone(),
            Style::on_canvas(result_color(st)).bold(),
        ),
        (format!("  {}", outcome(st)), BODY.bold()),
    ];
    panel.line(&line);
    if st.status == "stopped" && st.stop_requested {
        panel.wrapped_words("You stopped the run.", MUTED);
    }
}

fn returned(
    rows: &mut Panel,
    st: &Snapshot,
    run_text: RunText<'_>,
    w: usize,
    alive: bool,
    has_margins: bool,
) {
    let RunText { result, compare } = run_text;
    if alive {
        return;
    }
    let display = w.min(78);
    let mut panel = PanelWriter::new(rows, display);
    if !has_margins {
        result_status(&mut panel, st);
    }
    if result.is_empty() && (!compare || st.source_text.is_empty()) {
        panel.wrapped_words("The run has no result text.", MUTED);
    } else {
        let label = if compare {
            "Comparison with your input"
        } else if result == st.source_text {
            "Original text"
        } else {
            "Full edited document"
        };
        let words = word_count(result);
        let original_words = word_count(&st.source_text);
        let meta = if original_words == words {
            format!("{words} {}", if words == 1 { "word" } else { "words" })
        } else {
            format!("{original_words} → {words} words")
        };
        let remaining = display.saturating_sub(width(label) + width(&meta));
        if display >= 40 && remaining > 1 {
            panel.line(&vec![
                (label.into(), Style::on_canvas(MINT).bold()),
                (" ".repeat(remaining), NORMAL),
                (meta, MUTED),
            ]);
            panel.text("─".repeat(display), Style::on_canvas(PAPER_RULE));
            push(panel.rows, "", NORMAL);
        } else {
            panel.text(label, Style::on_canvas(MINT).bold());
        }
        if compare {
            result_comparison(&mut panel, &st.source_text, result);
        } else {
            panel.passage(&result_document(result), 0);
        }
    }
    if has_margins {
        return;
    }
    push(panel.rows, "", NORMAL);
    if w >= 44 {
        panel.links(&[(
            "Run summary and reason ↗",
            LINK,
            Some(Action::Section(Section::Summary)),
        )]);
        return;
    }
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
            (
                if compare {
                    "v Read result"
                } else {
                    "v Compare text"
                },
                Action::Compare,
            ),
            ("Run summary and reason", Action::Section(Section::Summary)),
        ),
    ] {
        let actions = [
            (left, LINK, Some(left_action)),
            ("  ·  ", NORMAL, None),
            (right, LINK, Some(right_action)),
        ];
        panel.links(&actions);
    }
}

fn result_document(result: &str) -> Line {
    let mut spans = Vec::new();
    for row in result.split_inclusive('\n') {
        let marker = row.trim_start_matches('#');
        let hash_count = row.len() - marker.len();
        if (1..=6).contains(&hash_count) && marker.starts_with(' ') {
            spans.push((row[..hash_count].into(), MUTED));
            spans.push((marker.into(), BODY.bold()));
        } else {
            spans.push((row.into(), BODY));
        }
    }
    coalesce_style(spans, BODY)
}

fn result_comparison(panel: &mut PanelWriter<'_>, source: &str, result: &str) {
    let added = Style::on_canvas(INSERTED).bold().underline();
    let removed = Style::on_canvas(DELETED).strike();
    let contents = if source == result {
        panel.text("The result matches your input.", MUTED);
        result_document(result)
    } else if source.split_whitespace().eq(result.split_whitespace()) {
        panel.line(&[
            ("Spacing changed".into(), BODY.bold()),
            ("  ·  ".into(), MUTED),
            ("Added".into(), added),
            ("  ".into(), MUTED),
            ("Removed".into(), removed),
        ]);
        panel.text("· Space   ⇥ Tab   ↵ Line break   ␍ Return", MUTED);
        spacing_comparison(source, result, added, removed)
    } else {
        let (add_count, remove_count, _) = word_changes(source, result);
        panel.line(&[
            (format!("{add_count} added"), added),
            ("  ·  ".into(), MUTED),
            (format!("{remove_count} removed"), removed),
        ]);
        if source.is_empty() {
            text(result, added)
        } else {
            diff(source, result, None)
        }
    };
    push(panel.rows, "", NORMAL);
    panel.passage(&contents, 0);
}

fn spacing_comparison(source: &str, result: &str, added: Style, removed: Style) -> Line {
    crate::regexes! { WORDS = r"\S+"; }
    let mut spans = Vec::new();
    let (mut old_end, mut new_end) = (0, 0);
    for (old, new) in WORDS.find_iter(source).zip(WORDS.find_iter(result)) {
        spacing_span(
            &mut spans,
            &source[old_end..old.start()],
            &result[new_end..new.start()],
            added,
            removed,
        );
        spans.push((new.as_str().into(), BODY));
        (old_end, new_end) = (old.end(), new.end());
    }
    spacing_span(
        &mut spans,
        &source[old_end..],
        &result[new_end..],
        added,
        removed,
    );
    coalesce_style(spans, BODY)
}

fn spacing_span(spans: &mut Line, source: &str, result: &str, added: Style, removed: Style) {
    if source == result {
        spans.push((result.into(), BODY));
        return;
    }
    if !source.is_empty() {
        spans.push((spacing_marks(source, false), removed));
    }
    if !result.is_empty() {
        spans.push((spacing_marks(result, true), added));
    }
}

fn spacing_marks(value: &str, retain_breaks: bool) -> String {
    let mut marks = String::new();
    for c in value.chars() {
        match c {
            ' ' => marks.push('·'),
            '\t' => marks.push('⇥'),
            '\n' => {
                marks.push('↵');
                if retain_breaks {
                    marks.push('\n');
                }
            }
            '\r' => marks.push('␍'),
            other => marks.push_str(&format!("⟨U+{:04X}⟩", u32::from(other))),
        }
    }
    marks
}

pub(super) fn mmss(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn diff(base: &str, draft: &str, fresh_edit: Option<(&str, Style)>) -> Line {
    if base.is_empty() || base == draft {
        return text(draft, BODY);
    }
    crate::regexes! { TOKENS = r"\s+|\S+"; }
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
    for (old, new) in crate::engine::changed_ranges(&source, &words) {
        if !old.is_empty() {
            let next_token = targets.get(new.start).map_or(tokens.len(), |(i, _)| *i);
            removed.insert(next_token, source[old].join(" "));
        }
        for &(index, _) in &targets[new] {
            added[index] = true;
        }
    }
    let mut fresh = vec![false; tokens.len()];
    if let Some((before, _)) = fresh_edit {
        let before: Vec<_> = before.split_whitespace().collect();
        for (_, new) in crate::engine::changed_ranges(&before, &words) {
            for &(index, _) in &targets[new] {
                fresh[index] = true;
            }
        }
    }
    let insert = Style::on_canvas(INSERTED).bold().underline();
    let fresh_style = fresh_edit.map_or(insert, |(_, style)| style);
    let remove = Style::on_canvas(DELETED).strike();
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
                out.push((" ".into(), BODY));
            }
            out.push((cut, remove));
            if !token.is_empty() && !token.starts_with(char::is_whitespace) {
                out.push((" ".into(), BODY));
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
                BODY
            };
            out.push((token.into(), style));
        }
    }
    coalesce_style(out, BODY)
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
    use serde_json::json;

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
    fn score_strip_distinguishes_pass_low_and_missing_in_policy_order() {
        let mut st = super::super::policy::custom_snapshot();
        st.evaluation_metadata["parameters"] = serde_json::json!([
            {"id":"low","label":"Low","q":"Low?","threshold":0.6},
            {"id":"pass","label":"Pass","q":"Pass?","threshold":0.8},
            {"id":"missing","label":"Missing","q":"Missing?","threshold":0.7}
        ]);
        st.scores = [("low".into(), 0.4), ("pass".into(), 0.8)].into();
        let mut rows = Panel::new();
        parameters(
            &mut rows,
            &st,
            42,
            PanelMode {
                overview: true,
                only_exceptions: true,
                pad_content: false,
            },
            true,
        );
        let rendered = panel_text(rows);
        assert!(
            rendered.contains("■ 1 pass   ◆ 1 below floor   · 1 pending"),
            "{rendered}"
        );
        assert!(rendered.contains("◆■·"), "{rendered}");
        assert!(rendered.contains("Score 0.40   Minimum 0.60"), "{rendered}");
        assert!(
            rendered.contains("View all 3 parameter scores"),
            "{rendered}"
        );
    }

    #[test]
    fn wider_overview_keeps_the_reading_measure_and_full_scorecard() {
        let snapshot = super::super::policy::custom_snapshot();
        for width in [199, 200, 334, 335, 336, 400] {
            let track = &overview_tracks(width)[0];
            assert_eq!(track.0, OVERVIEW_PAPER_WIDTH);
            if width >= 200 {
                let rows = dashboard_flow(
                    &snapshot,
                    RunText {
                        result: "",
                        compare: false,
                    },
                    width,
                    45,
                    None,
                    true,
                    |_| {},
                );
                let scores = rows.last().unwrap().columns[1]
                    .1
                    .iter()
                    .flat_map(|(line, _)| line.iter().map(|(text, _)| text.as_str()))
                    .collect::<Vec<_>>()
                    .join(" ");
                assert!(
                    scores
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .contains("lowest passing score"),
                    "{width}: {scores}"
                );
            }
        }
    }

    #[test]
    fn two_column_overview_shows_recent_events_below_a_short_manuscript() {
        let state = RunState::new(json!({}), None, "A short manuscript.");
        let mut snapshot = state.snapshot();
        snapshot.status = "running".into();
        snapshot
            .logq
            .push_back((12.0, "Latest writer event".into(), "cyan".into()));
        let grids = dashboard_flow(
            &snapshot,
            RunText {
                result: "",
                compare: false,
            },
            149,
            40,
            None,
            true,
            |_| {},
        );
        let left = &grids.last().unwrap().columns[0].1;
        let index = |needle: &str| {
            left.iter()
                .position(|(line, _)| line.iter().any(|(text, _)| text.contains(needle)))
                .expect(needle)
        };
        let manuscript = index("A short manuscript.");
        let event = index("Latest writer event");
        let log = focused_row(&grids, Section::Log).unwrap();
        assert!(manuscript < event);
        assert!(left[event].0.iter().all(|(_, style)| style.bg != PAPER));
        assert!(log < 40);

        let mut dashboard = Dashboard::default();
        dashboard.render(&mut Frame::new(150, 42), &snapshot, true, "", 1.0);
        assert!(matches!(
            dashboard.click(0, log + 1),
            Action::Section(Section::Log)
        ));
    }

    #[test]
    fn result_resize_maps_the_active_passage_across_wrapping_modes() {
        let document = (1..=18)
            .map(|n| format!("Paragraph {n:02}. We walked past the orchard and followed the river to station {n:02}, then carried back the samples we collected."))
            .collect::<Vec<_>>()
            .join("\n\n");
        let state = RunState::new(json!({}), None, &document);
        let mut snapshot = state.snapshot();
        snapshot.status = "done".into();
        snapshot.outcome_code = "PASS".into();
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Result);
        let paint = |dashboard: &mut Dashboard, width| {
            dashboard.render(&mut Frame::new(width, 14), &snapshot, false, &document, 1.0);
        };
        paint(&mut dashboard, 108);
        dashboard.scroll(22);
        paint(&mut dashboard, 108);
        let original = dashboard.passage_anchor.unwrap();
        let top = dashboard.scroll;
        for width in [44, 34, 24, 108] {
            paint(&mut dashboard, width);
            assert_eq!(dashboard.passage_anchor, Some(original));
        }
        assert_eq!(dashboard.scroll, top);
    }

    #[test]
    fn comparison_marks_spacing_only_changes_and_creation_from_empty_input() {
        let mut rows = Vec::new();
        result_comparison(
            &mut PanelWriter::new(&mut rows, 75),
            "Alpha Beta\r\n",
            "Alpha\tBeta\n",
        );
        let changes: Vec<_> = rows
            .iter()
            .skip_while(|(_, actions)| actions.is_none())
            .flat_map(|(line, _)| line)
            .filter_map(|(value, style)| {
                (style.strike || style.underline).then_some((value.as_str(), style.strike))
            })
            .collect();
        assert_eq!(
            changes,
            [("·", true), ("⇥", false), ("␍↵", true), ("↵", false)]
        );
        assert!(panel_text(rows).contains("Spacing changed"));

        let mut rows = Vec::new();
        result_comparison(&mut PanelWriter::new(&mut rows, 75), "", "Entirely new.");
        let (content, _) = rows.last().unwrap();
        assert_eq!(content[0].0, "Entirely new.");
        assert!(content[0].1.underline);
        assert!(panel_text(rows).contains("2 added"));
    }

    #[test]
    fn stop_after_round_is_idempotent_and_abort_requires_a_plain_press() {
        let state = RunState::new(json!({}), None, "An original draft.");
        let mut dashboard = Dashboard::default();
        let key = |letter, modifiers, kind| {
            KeyEvent::new_with_kind(KeyCode::Char(letter), modifiers, kind)
        };
        let press = |letter| key(letter, KeyModifiers::NONE, KeyEventKind::Press);
        for unsupported in [
            key('x', KeyModifiers::CONTROL, KeyEventKind::Press),
            key('x', KeyModifiers::ALT, KeyEventKind::Press),
            key('x', KeyModifiers::NONE, KeyEventKind::Repeat),
            key('x', KeyModifiers::NONE, KeyEventKind::Release),
            key('v', KeyModifiers::SUPER, KeyEventKind::Press),
        ] {
            assert!(matches!(
                dashboard.key(unsupported, 15, &state, true),
                Action::None
            ));
        }
        let stop = dashboard.key(press('s'), 15, &state, true);
        assert!(matches!(stop, Action::Stop));
        dashboard.apply(stop, &state, true);
        for next in [
            press('s'),
            press('q'),
            key('s', KeyModifiers::NONE, KeyEventKind::Repeat),
        ] {
            assert!(matches!(
                dashboard.key(next, 15, &state, true),
                Action::None
            ));
        }
        assert!(state.snapshot().stop_requested);
        assert!(!state.snapshot().abort_requested);
        assert!(matches!(
            dashboard.key(press('x'), 15, &state, true),
            Action::Abort
        ));
    }

    #[test]
    fn compact_footer_keeps_both_action_and_section_labels_clickable() {
        let state = RunState::new(json!({}), None, "An original draft.");
        let mut dashboard = Dashboard::default();
        dashboard.render(&mut Frame::new(27, 7), &state.snapshot(), true, "", 1.0);
        for x in 0..10 {
            assert!(matches!(dashboard.click(x, 6), Action::Commands));
        }
        for x in 12..18 {
            assert!(matches!(dashboard.click(x, 6), Action::Sections));
        }
        dashboard.render(&mut Frame::new(108, 31), &state.snapshot(), true, "", 1.0);
        assert!(dashboard.hits.iter().any(|(row, span, action)| {
            *row == 0 && span.len() == 10 && matches!(action, Action::Commands)
        }));
    }

    #[test]
    fn compact_overview_keeps_the_round_and_status_on_one_row() {
        let state = RunState::new(json!({}), None, "An original draft.");
        let mut snapshot = state.snapshot();
        snapshot.status = "running".into();
        snapshot.iteration = 1;
        let title = compact_run_title(&snapshot, 26);
        assert_eq!(wrap_styled_rows(&title, 26).len(), 1);
        assert_eq!(title.last().unwrap().0, " · Round 1");

        let overview = panel_text({
            let mut rows = Vec::new();
            funnel(&mut rows, &snapshot, 50, true);
            rows
        });
        assert_eq!(overview, "No tries planned yet");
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
                "history": [[14, 0.3], [6, 0.582]], "changed_at": crate::wall_time()-2.0,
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
    fn input_paragraph_is_visible_behind_pending_scores_in_compact_view() {
        let raw = "## Field notes\n\nRain made the north path impassable.\n\nWe crossed at the footbridge.";
        let state = RunState::new(json!({}), None, raw);
        let snapshot = state.snapshot();
        assert!(snapshot.text.is_empty());
        let rows = compact(&snapshot, 43, 10);
        let plain = rows
            .iter()
            .take(10)
            .map(|(line, _)| {
                line.iter()
                    .map(|(text, _)| text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ");
        let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(plain.contains("Input text Rain made"), "{plain}");
        assert!(plain.contains("north path impassable."), "{plain}");
    }

    #[test]
    fn keyboard_focus_keeps_its_pane_in_view_after_resize() {
        use crossterm::event::KeyModifiers;
        let state = RunState::new(json!({}), None, SOURCE);
        *state.lock() = busy(crate::wall_time());
        let mut dashboard = Dashboard::default();
        dashboard.render(&mut Frame::new(144, 36), &state.snapshot(), true, "", 1.0);
        for key in [KeyCode::Tab, KeyCode::Tab] {
            dashboard.key(KeyEvent::new(key, KeyModifiers::NONE), 36, &state, true);
        }
        assert_eq!(dashboard.focus, Some(Section::Parameters));
        for (width, height) in [(144, 36), (44, 12), (16, 4), (209, 45)] {
            dashboard.render(
                &mut Frame::new(width, height),
                &state.snapshot(),
                true,
                "",
                1.0,
            );
            let focused = dashboard.focus_screen_row.expect("focus must be visible");
            assert!(focused < height - 1);
            assert!(dashboard.hits.iter().any(|(row, _, action)| {
                *row == focused && matches!(action, Action::Section(Section::Parameters))
            }));
        }
        let action = dashboard.key(
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            45,
            &state,
            true,
        );
        dashboard.apply(action, &state, true);
        assert_eq!(dashboard.section, Some(Section::Parameters));
    }

    #[test]
    fn compact_summary_links_have_independent_hit_targets() {
        let st = busy(crate::wall_time());
        let rows = compact(&st, 145, 16);
        let (line, actions) = rows.into_iter().find(|(_, actions)| {
            actions.as_ref().is_some_and(|actions| {
                actions.spans.iter().any(|(_, action)| matches!(action, Action::Section(Section::Text)))
                    && actions.spans.iter().any(|(_, action)| {
                        matches!(action, Action::Section(section) if *section != Section::Text)
                    })
            })
        }).expect("expected a row joining two sections");
        let mut dashboard = Dashboard::default();
        let actions = actions.unwrap();
        let positions = actions.spans.clone();
        dashboard.draw_line(&mut Frame::new(146, 1), 0, 0, 145, &(line, Some(actions)));
        for (span, action) in positions {
            match (dashboard.click(span.start, 0), action) {
                (Action::Section(actual), Action::Section(expected)) => {
                    assert_eq!(actual, expected)
                }
                _ => panic!("click did not open the linked section"),
            }
        }
    }

    #[test]
    fn result_comparison_uses_the_full_delivered_text_and_keeps_actions_visible() {
        let state = RunState::new(json!({}), None, "Old intro. Old ending.");
        let mut saved = multipart(busy(crate::wall_time()));
        saved.status = "done".into();
        saved.outcome_code = "PASS".into();
        saved.success = true;
        saved.source_text = "Old intro. Old ending.".into();
        *state.lock() = saved;
        let result = "New intro. New ending.";
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Result);
        dashboard.apply(Action::Compare, &state, false);
        assert_eq!(dashboard.section, Some(Section::Result));
        assert!(dashboard.compare_result);
        let rows = panel(
            Section::Result,
            &state.snapshot(),
            RunText {
                result,
                compare: true,
            },
            107,
            PanelMode::default(),
            false,
            |_| {},
        );
        let marked: Vec<_> = rows
            .iter()
            .flat_map(|(line, _)| line)
            .filter(|(piece, style)| style.strike && piece == "Old")
            .map(|(piece, _)| piece.as_str())
            .collect();
        assert_eq!(marked, ["Old", "Old"]);
        for (width, height) in [(108, 31), (44, 12), (32, 8)] {
            dashboard.render(
                &mut Frame::new(width, height),
                &state.snapshot(),
                false,
                result,
                1.0,
            );
            assert!(
                dashboard
                    .hits
                    .iter()
                    .any(|(row, _, action)| *row == height - 1 && matches!(action, Action::Save))
            );
            assert!(dashboard.hits.iter().any(|(row, _, action)| *row == height - 1 && matches!(action, Action::Compare)));
            if width >= 48 {
                assert!(dashboard.hits.iter().any(|(row, span, action)| {
                    *row < height - 1 && span.start >= 79 && matches!(action, Action::Reuse)
                }));
                assert!(
                    !dashboard
                        .hits
                        .iter()
                        .any(|(row, _, action)| *row < height - 1
                            && matches!(action, Action::Save | Action::Compare))
                );
            }
        }
        dashboard.apply(Action::Compare, &state, false);
        assert!(!dashboard.compare_result);
        assert_eq!(dashboard.section, Some(Section::Result));
    }

    #[test]
    fn recent_edit_highlights_ease_out_without_changing_word_marks() {
        let start = recent_edit_style(0.0).unwrap();
        assert_eq!(start, recent_edit_style(0.8).unwrap());
        assert_eq!((start.bg, start.fg), (RECENT, PAPER_NOTE));
        let later = recent_edit_style(2.0).unwrap();
        assert!(later.underline);
        assert_ne!(later.bg, start.bg);
        assert_eq!(recent_edit_style(3.9).unwrap().bg, PAPER);
        assert!(recent_edit_style(4.0).is_none());
    }

    #[test]
    fn wide_overview_keeps_focus_when_cycling_text_and_narrow_overview_opens_text() {
        let state = RunState::new(json!({}), None, SOURCE);
        *state.lock() = busy(crate::wall_time());
        let mut dashboard = Dashboard::default();
        dashboard.render(&mut Frame::new(190, 60), &state.snapshot(), true, "", 1.0);
        dashboard.apply(Action::Compare, &state, true);
        assert_eq!(state.snapshot().diff_mode, "latest");
        assert_eq!(dashboard.section, None);

        dashboard.render(&mut Frame::new(48, 18), &state.snapshot(), true, "", 1.0);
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
            dashboard.render(&mut Frame::new(width, 8), state, true, "", 1.0);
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
        let mut finished = busy(crate::wall_time());
        finished.status = "done".into();
        finished.outcome_code = "PASS".into();
        finished.success = true;
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Result);
        dashboard.render(&mut Frame::new(16, 30), &finished, false, BEST, 1.0);

        let fragments: Vec<_> = dashboard
            .hits
            .iter()
            .filter_map(|(y, span, action)| {
                (*y < 29 && matches!(action, Action::Save)).then_some((*y, span))
            })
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

        dashboard.render(&mut Frame::new(36, 30), &finished, false, BEST, 1.0);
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
        let mut state = busy(crate::wall_time());
        state.diff_mode = "source".into();
        let mut dashboard = Dashboard::default();
        for spotlight in [None, Some(0)] {
            state.spotlight = spotlight;
            dashboard.open(Section::Text);
            dashboard.render(&mut Frame::new(12, 24), &state, true, "", 1.0);

            let fragments: Vec<_> = dashboard
                .hits
                .iter()
                .filter(|(y, _, action)| *y < 23 && matches!(action, Action::Best))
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
                passage_offset: None,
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
        *state.lock() = multipart(busy(crate::wall_time()));
        let mut dashboard = Dashboard::default();
        dashboard.open(Section::Units);
        dashboard.render(&mut Frame::new(190, 60), &state.snapshot(), true, "", 1.0);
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
        dashboard.render(&mut Frame::new(24, 15), &finished, false, BEST, 1.0);
        let (row, span, _) = dashboard
            .hits
            .iter()
            .find(|(row, _, action)| *row == 14 && matches!(action, Action::Save))
            .expect("the Save shortcut remains clickable in the narrow footer");
        assert!(matches!(dashboard.click(span.start, *row), Action::Save));
    }
}
