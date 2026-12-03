//! Workspace editor, writer team, and persisted run settings.

#[path = "setup_layout.rs"]
pub(super) mod setup_layout;

use super::edit::{Editor, first_line, layout, locate};
use super::terminal::{
    BACKGROUND, FOCUS, Frame, LIGHT, NORMAL, RED, SURFACE, SetupGeometry, Style, width, wrap,
};
use crate::{
    providers::{self, Member, ModelInfo},
    runner,
};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
use crossterm::style::Color;
use serde_json::{Value, json};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Draft,
    Help,
    Load,
    Paste,
    Clear,
    Readiness,
    Start,
    Writers,
    Team,
    Add,
    Price,
    Remove,
    Test,
    PickFallback,
    PriceFallback,
    ClearFallback,
    Providers,
    Settings,
    Field(usize),
}

struct Field {
    key: &'static str,
    label: &'static str,
    guidance: &'static str,
    placeholder: &'static str,
}

const FIELDS: &[Field] = &[
    Field {
        key: "profile",
        label: "Profile",
        guidance: "Use General for most writing. Academic protects research details such as citations and numbers.",
        placeholder: "General",
    },
    Field {
        key: "audience",
        label: "Audience",
        guidance: "Who will read the text. Use source to keep the audience the text already implies.",
        placeholder: "source",
    },
    Field {
        key: "allow",
        label: "Allowed terms",
        guidance: "These words can stay if a pattern flags them. Enter terms separated by commas.",
        placeholder: "robust, landscape",
    },
    Field {
        key: "judge",
        label: "Judge",
        guidance: "TypeSafe Jev checks meaning and scores the text. Its model runs on OpenRouter.",
        placeholder: "",
    },
    Field {
        key: "k",
        label: "Tries per round",
        guidance: "A try asks one writer for an edit. Set how many tries each unit can get per round.",
        placeholder: "12",
    },
    Field {
        key: "unit_words",
        label: "Words per unit",
        guidance: "A unit is a part of the text that the app edits on its own. Give an approximate size of 20 words or more.",
        placeholder: "220",
    },
    Field {
        key: "polish",
        label: "Polish rounds",
        guidance: "After a unit passes, keep searching for this many rounds without a better text. Use 0 to turn off extra rounds.",
        placeholder: "0",
    },
    Field {
        key: "target_grade",
        label: "Polishing target",
        guidance: "An average score that can end polishing early. Every parameter must still pass. Use a value above 0 through 1, or leave blank.",
        placeholder: "Off",
    },
    Field {
        key: "temp",
        label: "Writer temperature range",
        guidance: "The app picks a value in this range for each try. Higher values give more varied edits. Use two numbers from 0 to 2, lower first.",
        placeholder: "0.2, 0.5",
    },
];

struct Fragment {
    text: String,
    x: usize,
    max: usize,
    style: Style,
    control: Option<Control>,
    writer_row: Option<usize>,
}

impl Fragment {
    fn new(
        text: impl Into<String>,
        x: usize,
        max: usize,
        style: Style,
        control: Option<Control>,
    ) -> Self {
        Self {
            text: text.into(),
            x,
            max,
            style,
            control,
            writer_row: None,
        }
    }

    fn writer_row(mut self, index: usize) -> Self {
        self.writer_row = Some(index);
        self
    }
}

type Rows = Vec<Vec<Fragment>>;

const PROBLEM_INK: Style = Style::new(
    crossterm::style::Color::Rgb {
        r: 209,
        g: 126,
        b: 146,
    },
    BACKGROUND,
);

pub(super) fn visible_draft_columns(screen_width: usize) -> usize {
    setup_layout::sheet_width(screen_width)
        .saturating_sub(5)
        .max(1)
}

pub struct Setup {
    pub draft: Editor,
    pub settings: Value,
    pub team: Vec<Member>,
    pub fallback: Option<Member>,
    pub team_row: usize,
    team_offset: usize,
    writer_hits: Vec<(usize, usize)>,
    pub writer_status: HashMap<String, String>,
    pub focus: Control,
    fields: Vec<Editor>,
    field_error: Option<(usize, String)>,
    pub judge_options: Vec<String>,
    pub writers_open: bool,
    settings_open: bool,
    providers_open: bool,
    pub problems_open: bool,
    pub start_problem: Option<String>,
    offset: usize,
    mounted: bool,
    deferred_mount_scroll: usize,
    draft_offset: usize,
    scroll_to: Option<Control>,
    hits: Vec<(Control, usize, Range<usize>)>,
    controls: Vec<Control>,
}

impl Setup {
    pub fn new(settings: Value, text: &str) -> Self {
        let fields = FIELDS
            .iter()
            .map(|field| {
                let value = &settings[field.key];
                let text = if let Some(text) = value.as_str() {
                    text.to_owned()
                } else if value.is_number() {
                    value.to_string()
                } else {
                    String::new()
                };
                Editor::at_end(text)
            })
            .collect();
        let mut team: Vec<Member> =
            serde_json::from_value(settings["team"].clone()).unwrap_or_default();
        let fallback: Option<Member> =
            serde_json::from_value(settings["escalate"].clone()).unwrap_or_default();
        if let Some(member) = &fallback {
            let spec = member.spec();
            for copy in team.iter_mut().filter(|copy| copy.spec() == spec) {
                *copy = member.clone();
            }
        }
        let judge = settings["judge"].as_str().unwrap_or("typesafe/jev-1.14");
        let mut judge_options = vec!["typesafe/jev-1.14".into()];
        if judge != "typesafe/jev-1.14" {
            judge_options.push(judge.into());
        }
        Self {
            draft: Editor::new(text.to_owned()),
            settings,
            team,
            fallback,
            team_row: 0,
            team_offset: 0,
            writer_hits: Vec::new(),
            writer_status: HashMap::new(),
            focus: Control::Draft,
            fields,
            field_error: None,
            judge_options,
            writers_open: false,
            settings_open: false,
            providers_open: false,
            problems_open: false,
            start_problem: None,
            offset: 0,
            mounted: false,
            deferred_mount_scroll: 0,
            draft_offset: 0,
            scroll_to: None,
            hits: Vec::new(),
            controls: Vec::new(),
        }
    }

    pub fn replace_draft(&mut self, text: String) {
        self.draft = Editor::new(text);
        self.draft_offset = 0;
        self.select(Control::Draft);
    }

    pub fn scroll(&mut self, amount: isize) {
        self.offset = self.offset.saturating_add_signed(amount);
        self.scroll_to = None;
    }

    pub fn select(&mut self, control: Control) {
        if control != self.focus && let Control::Field(index) = control && !matches!(index, 0 | 3) {
            self.fields[index].select_all();
        }
        self.focus = control;
        self.scroll_to = Some(control);
    }

    pub fn tab(&mut self, back: bool) {
        let len = self.controls.len();
        if len == 0 {
            return;
        }
        let current = self
            .controls
            .iter()
            .position(|item| *item == self.focus)
            .unwrap_or(0);
        let next = if back {
            (current + len - 1) % len
        } else {
            (current + 1) % len
        };
        self.select(self.controls[next]);
    }

    fn hit(&self, x: usize, y: usize) -> Option<Control> {
        self.hits.iter().rev().find_map(|(control, row, span)| {
            (*row == y && span.contains(&x)).then_some(*control)
        })
    }

    pub fn pointer(&mut self, kind: MouseEventKind, x: usize, y: usize, width: usize, height: usize) -> bool {
        let down = kind == MouseEventKind::Down(MouseButton::Left);
        let control = if down {
            let Some(control) = self.hit(x, y) else { return false };
            control
        } else {
            self.focus
        };
        let target = match control {
            Control::Draft => {
                let left = setup_layout::sheet_left(width) + 2;
                let first_row = usize::from(height >= 14) + usize::from(width < 32) + 2;
                let row = (y + self.offset).saturating_sub(first_row) + self.draft_offset;
                self.draft.visual_target(visible_draft_columns(width), row, x.saturating_sub(left))
            }
            Control::Field(i) if !matches!(i, 0 | 3) => {
                let Some((_, _, span)) = self.hits.iter().rev().find(|(field, _, _)| *field == control) else {
                    return false;
                };
                self.fields[i].input_target(0, x.saturating_sub(span.start))
            }
            _ => return false,
        };
        if down {
            self.focus = control;
            self.scroll_to = None;
        }
        self.focused_editor()
            .is_some_and(|(editor, _)| editor.pointer(kind, target))
    }

    pub fn click(&mut self, x: usize, y: usize) -> Option<Control> {
        let control = self.hit(x, y)?;
        if control == Control::Team
            && let Some((_, index)) = self.writer_hits.iter().find(|(row, _)| *row == y)
        {
            self.team_row = *index;
        }
        self.select(control);
        Some(control)
    }

    pub fn focused_editor(&mut self) -> Option<(&mut Editor, bool)> {
        match self.focus {
            Control::Draft => Some((&mut self.draft, true)),
            Control::Field(index) if !matches!(index, 0 | 3) => {
                self.fields.get_mut(index).map(|field| (field, false))
            }
            _ => None,
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some((editor, multiline)) = self.focused_editor() {
            if multiline {
                editor.insert(&text.replace("\r\n", "\n").replace('\r', "\n"));
                self.start_problem = None;
            } else {
                editor.insert(first_line(text));
                self.field_error = None;
            }
        }
    }

    pub fn toggle(&mut self, control: Control) {
        match control {
            Control::Writers => self.writers_open = !self.writers_open,
            Control::Providers => self.providers_open = !self.providers_open,
            Control::Settings => self.settings_open = !self.settings_open,
            Control::Readiness => {
                let (_, panel) = self.readiness();
                match panel {
                    Some(Control::Providers) => {
                        self.writers_open = true;
                        self.providers_open = true;
                    }
                    Some(Control::Writers) => self.writers_open = true,
                    Some(Control::Settings) => self.settings_open = true,
                    _ => {}
                }
                if let Some(panel) = panel {
                    self.select(panel);
                }
            }
            _ => {}
        }
    }

    pub fn key(&mut self, event: KeyEvent, width: usize) {
        match self.focus {
            Control::Draft => {
                if self.draft.handle(event, true, visible_draft_columns(width)) {
                    self.start_problem = None;
                }
            }
            Control::Team => match event.code {
                KeyCode::Up => self.team_row = self.team_row.saturating_sub(1),
                KeyCode::Down => {
                    self.team_row = (self.team_row + 1).min(self.team.len().saturating_sub(1))
                }
                KeyCode::Home => self.team_row = 0,
                KeyCode::End => self.team_row = self.team.len().saturating_sub(1),
                _ => {}
            },
            Control::Field(0 | 3) => {}
            Control::Field(i) => {
                if self.fields[i].handle(event, false, usize::MAX) {
                    self.field_error = None;
                }
            }
            _ => match event.code {
                KeyCode::Up => self.scroll(-1),
                KeyCode::Down => self.scroll(1),
                _ => {}
            },
        }
    }

    pub fn choices(&self, index: usize) -> Vec<(String, String)> {
        match index {
            0 => vec![
                ("General".into(), "general".into()),
                ("Academic".into(), "academic".into()),
            ],
            3 => self
                .judge_options
                .iter()
                .map(|judge| (judge.clone(), judge.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn selected_choice(&self, index: usize) -> &str {
        &self.fields[index].text
    }

    pub fn choose(&mut self, index: usize, selection: String) {
        self.fields[index] = Editor::at_end(selection);
        self.select(Control::Field(index));
    }

    pub fn collect(&self) -> Result<Value, (usize, String)> {
        let mut settings = self.settings.clone();
        settings["team"] = json!(self.team);
        settings["escalate"] = json!(self.fallback);
        settings["profile"] = json!(self.fields[0].text);
        settings["audience"] = json!(match self.fields[1].text.trim() {
            "" => "source",
            audience => audience,
        });
        settings["allow"] = json!(self.fields[2].text);
        settings["judge"] = json!(self.fields[3].text);
        for (i, minimum, message) in [
            (
                4,
                1,
                "Enter a whole number of 1 or more for tries per round.",
            ),
            (
                5,
                20,
                "Enter a whole number of 20 or more for words per unit.",
            ),
            (6, 0, "Enter a whole number of 0 or more for polish rounds."),
        ] {
            let entry = self.fields[i].text.trim();
            let value = if entry.is_empty() {
                Some(0)
            } else {
                entry.parse::<u64>().ok()
            };
            let value = value
                .filter(|&n| n >= minimum)
                .ok_or_else(|| (i, message.to_owned()))?;
            settings[FIELDS[i].key] = json!(value);
        }
        let target = self.fields[7].text.trim();
        settings["target_grade"] = if target.is_empty() {
            Value::Null
        } else {
            let n = crate::cli::python_float(target).filter(|n| (0.0..=1.0).contains(n))
                .ok_or_else(|| (7, "Enter a polishing target above 0 through 1, such as 0.85. Leave blank or use 0 to turn it off.".into()))?;
            if n == 0.0 { Value::Null } else { json!(n) }
        };
        let temperature = match self.fields[8].text.trim() {
            "" => "0.2,0.5",
            range => range,
        };
        runner::temperature(temperature).map_err(|message| (8, message))?;
        settings["temp"] = json!(temperature);
        settings["tolerance"] = json!(0);
        settings["threshold"] = Value::Null;
        Ok(settings)
    }

    pub fn show_field_problem(&mut self, i: usize, message: String) {
        self.field_error = Some((i, message));
        self.settings_open = true;
        self.select(Control::Field(i));
    }

    pub fn problems(&self, settings: &Value) -> Vec<String> {
        let mut problems = runner::problems(settings);
        for problem in &mut problems {
            if let Some(detail) = problem.strip_prefix("Escalation writer:") {
                *problem = format!("Fallback writer:{detail}");
            }
        }
        if self.draft.text.trim().is_empty() {
            problems.insert(0, "Type or paste text, or load a text file.".into());
        }
        problems
    }

    fn readiness(&self) -> (&'static str, Option<Control>) {
        if self.draft.text.trim().is_empty() {
            let message = if self.team.is_empty() {
                "Add text and a writer to start."
            } else {
                "Add text to start."
            };
            (message, None)
        } else if self.team.is_empty() {
            ("Add a writer in Writer team.", Some(Control::Writers))
        } else if self.team.iter().any(|m| m.problem().is_some()) {
            ("Set a writer price in Writer team.", Some(Control::Writers))
        } else if providers::provider(providers::OPENROUTER)
            .and_then(|p| p.key())
            .is_none()
        {
            (
                "Set the OpenRouter API key for the judge.",
                Some(Control::Providers),
            )
        } else if self.team.iter().any(no_key) {
            (
                "Set the missing provider key in Writer team.",
                Some(Control::Providers),
            )
        } else if self
            .fallback
            .as_ref()
            .is_some_and(|m| m.problem().is_some() || no_key(m))
        {
            (
                "Check the fallback writer in Writer team.",
                Some(Control::Writers),
            )
        } else if !self
            .collect()
            .is_ok_and(|settings| self.problems(&settings).is_empty())
        {
            (
                "Check Run settings before you start.",
                Some(Control::Settings),
            )
        } else {
            (
                "Ready to start.\nModel services receive your text and may charge. No app spending cap. s stops after the round. x stops now.",
                None,
            )
        }
    }

    pub fn pick_models(&mut self, models: Vec<ModelInfo>, single: bool) {
        let first = self.team.len();
        for model in models {
            let spec = model.spec();
            let picked = self
                .team
                .iter()
                .chain(self.fallback.iter())
                .rfind(|m| m.spec() == spec)
                .cloned()
                .unwrap_or_else(|| Member::from_model(&model));
            if single {
                self.set_fallback(Some(picked));
                break;
            }
            self.team.push(picked);
        }
        if !single && self.team.len() > first {
            self.team_row = first;
            self.writers_open = true;
            self.select(Control::Team);
        }
    }

    pub fn set_fallback(&mut self, fallback: Option<Member>) {
        let previous = self
            .fallback
            .replace(fallback.clone().unwrap_or_else(|| Member::from_spec("")));
        self.fallback = fallback;
        if let Some(member) = &self.fallback {
            let spec = member.spec();
            for copy in self.team.iter_mut().filter(|copy| copy.spec() == spec) {
                *copy = member.clone();
            }
        }
        if let Some(previous) = previous {
            let spec = previous.spec();
            if !self
                .team
                .iter()
                .chain(self.fallback.iter())
                .any(|member| member.spec() == spec)
            {
                self.writer_status.remove(&spec);
            }
        }
    }

    pub fn price(&mut self, spec: &str, price: providers::PriceOverride) {
        let mut changed = false;
        for member in self.team.iter_mut().chain(self.fallback.iter_mut()) {
            if member.spec() == spec {
                let priced = member.with_price(price.0, price.1, price.2);
                changed |= priced != *member;
                *member = priced;
            }
        }
        if changed {
            self.writer_status.remove(spec);
        }
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let mounted_scroll = std::mem::take(&mut self.deferred_mount_scroll);
        if mounted_scroll > 0 {
            self.offset = mounted_scroll;
        }
        let heading = usize::from(frame.height >= 14);
        frame.fill(0, 0, frame.width, frame.height, setup_layout::CANVAS);
        if heading == 1 {
            setup_layout::header(frame, "Set up a run");
        }
        let sheet = setup_layout::sheet_width(frame.width);
        let left = setup_layout::sheet_left(frame.width);
        let body_height = frame.height.saturating_sub(heading);
        let rows = self.rows(sheet, frame.width, frame.height);
        if !self.mounted {
            self.deferred_mount_scroll =
                setup_layout::mount_focus_scroll(sheet, body_height, rows.len());
            self.mounted = true;
        }
        self.controls.clear();
        for control in [
            Control::Draft,
            Control::Help,
            Control::Load,
            Control::Paste,
            Control::Clear,
        ] {
            if rows
                .iter()
                .flatten()
                .any(|item| item.control == Some(control))
            {
                self.controls.push(control);
            }
        }
        for control in rows.iter().flatten().filter_map(|item| item.control) {
            if !self.controls.contains(&control) {
                self.controls.push(control);
            }
        }
        if let Some(control) = self.scroll_to.take()
            && let Some(start) = rows
                .iter()
                .position(|row| row.iter().any(|item| item.control == Some(control)))
        {
            self.offset = self
                .offset
                .min(start)
                .max((start + 1).saturating_sub(body_height));
        }
        self.offset = self.offset.min(rows.len().saturating_sub(body_height));
        self.hits.clear();
        self.writer_hits.clear();
        for (index, row) in rows.iter().skip(self.offset).take(body_height).enumerate() {
            let y = index + heading;
            self.mark_setup_widgets(frame, row, left, sheet, y);
            for item in row {
                let column = left + item.x;
                if item.max == 0 && item.text.is_empty() && item.style == PROBLEM_INK {
                    frame.empty_segment(column, y, item.style);
                    continue;
                }
                let focused = item.control == Some(self.focus)
                    && matches!(
                        self.focus,
                        Control::Add
                            | Control::Price
                            | Control::Remove
                            | Control::Test
                            | Control::PickFallback
                            | Control::PriceFallback
                            | Control::ClearFallback
                            | Control::Providers
                            | Control::Field(_)
                    );
                let style = if focused {
                    Style {
                        bg: FOCUS,
                        ..item.style
                    }
                } else {
                    item.style
                };
                if style.bg != BACKGROUND {
                    frame.fill(column, y, item.max, 1, style);
                }
                frame.text(column, y, &item.text, item.max, style);
                if style == setup_layout::EDITOR_CARET {
                    frame.cursor_to(column, y);
                }
                if let Some(control) = item.control {
                    self.hits.push((control, y, column..column + item.max));
                }
                if let Some(index) = item.writer_row {
                    self.writer_hits.push((y, index));
                }
            }
            frame.segment(left.saturating_sub(1), y);
            frame.segment(left + sheet + 1, y);
            if self.offset + index + 1 < rows.len() {
                frame.segment(left, y);
                frame.segment(left + sheet, y);
            }
            for item in row.iter().filter(|fragment| fragment.max > 0) {
                frame.segment(left + item.x, y);
                frame.segment(left + item.x + item.max, y);
                if item.control == Some(Control::Draft) && item.style == setup_layout::EDITOR_MARGIN
                {
                    frame.segment(left + sheet.saturating_sub(2), y);
                }
            }
        }
        setup_layout::scrollbar(frame, heading, body_height, rows.len(), self.offset);
        let has_scrollbar = rows.len() > body_height;
        if has_scrollbar {
            for y in heading..frame.height {
                frame.widget_boundary(frame.width.saturating_sub(1), y);
            }
        }
        let editor_top = heading + 1 + usize::from(frame.width < 32);
        let editor_end = editor_top + setup_layout::editor_height(frame.height);
        let tools_height = if frame.width < 32 { 3 } else { 1 };
        let readiness = editor_end + 1 + tools_height + heading;
        let readiness_height = setup_layout::text_lines(self.readiness().0, sheet).len();
        let visible_row = |row: usize| row.saturating_sub(self.offset).max(heading);
        let relabeled_regions = if frame.width >= 32
            && setup_layout::editor_height(frame.height) == setup_layout::DEFAULT_EDITOR_HEIGHT
        {
            setup_layout::startup_relabels(&rows, left, sheet, frame.width, frame.height)
        } else {
            Vec::new()
        };
        frame.setup_geometry(SetupGeometry {
            top: heading,
            occupied_rows: rows.len(),
            default_editor_rows: rows.len() - setup_layout::editor_height(frame.height)
                + setup_layout::DEFAULT_EDITOR_HEIGHT,
            relabeled_regions,
            mounted_scroll: mounted_scroll > 0,
            sheet: left.min(frame.width)..(left + sheet).min(frame.width),
            editor: visible_row(editor_top)..visible_row(editor_end),
            outer_scrollbar: has_scrollbar,
            editor_border: (setup_layout::ACCENT, setup_layout::INACTIVE),
            caret_underlay: if self.draft.text.is_empty() {
                setup_layout::EDITOR_PLACEHOLDER
            } else {
                setup_layout::EDITOR_CURRENT_LINE
            },
            caret_at_line_end: !self.draft.text.is_empty()
                && self
                    .draft
                    .text
                    .as_bytes()
                    .get(self.draft.cursor)
                    .is_none_or(|&byte| byte == b'\n'),
            draft: self.draft.text.clone(),
            count: visible_row(editor_end),
            readiness: visible_row(readiness)..visible_row(readiness + readiness_height),
        });
    }

    fn mark_setup_widgets(
        &self,
        frame: &mut Frame,
        row: &[Fragment],
        left: usize,
        sheet: usize,
        y: usize,
    ) {
        frame.widget_boundary(left.saturating_sub(1), y);
        frame.widget_boundary(left + sheet + 1, y);
        if row.is_empty() {
            return;
        }
        frame.widget_boundary(left, y);
        frame.widget_boundary(left + sheet, y);
        for item in row {
            if matches!(
                item.control,
                Some(Control::Help | Control::Load | Control::Paste | Control::Clear)
            ) {
                if frame.width >= 32 || item.control == Some(Control::Help) {
                    frame.widget_boundary(left + item.x, y);
                    frame.widget_boundary(left + item.x + item.max, y);
                } else {
                    frame.widget_boundary(left + sheet.saturating_sub(1), y);
                }
            }
        }
        if row.first().is_some_and(|fragment| {
            matches!(fragment.control, Some(Control::Writers | Control::Settings))
        }) {
            frame.widget_boundary(left + 1, y);
            if let Some(label) = row.iter().find(|item| item.x == 2 && !item.text.is_empty()) {
                frame.widget_boundary(left + 3 + label.max, y);
            }
        }
    }

    fn rows(&mut self, sheet: usize, screen_width: usize, screen_height: usize) -> Rows {
        let mut rows = Vec::new();
        setup_layout::body_heading(&mut rows, sheet, screen_width);
        self.editor_rows(&mut rows, sheet, screen_height);
        let words = word_count(&self.draft.text);
        line(
            &mut rows,
            format!(
                "{} {}",
                commas(words),
                if words == 1 { "word" } else { "words" }
            ),
            sheet,
            NORMAL,
            None,
        );
        setup_layout::text_tools(&mut rows, sheet, screen_width);
        if screen_height >= 14 {
            rows.push(Vec::new());
        }
        let (readiness, panel) = self.readiness();
        let style = panel.map_or(NORMAL, |_| NORMAL.underline());
        for text in setup_layout::text_lines(readiness, sheet) {
            line(
                &mut rows,
                text,
                sheet,
                style,
                panel.map(|_| Control::Readiness),
            );
        }
        setup_layout::start_button(&mut rows, sheet, screen_width, screen_height);

        let mut problems = self.start_problem.iter().cloned().collect::<Vec<_>>();
        if self.problems_open
            && let Ok(settings) = self.collect()
        {
            problems.extend(self.problems(&settings));
        }
        if !problems.is_empty() {
            let warning = PROBLEM_INK.bold();
            rows.push(Vec::new());
            wrapped(&mut rows, "Run did not start", sheet, warning, None);
            line(&mut rows, "", 0, PROBLEM_INK, None);
            for problem in problems {
                wrapped(&mut rows, &format!("• {problem}"), sheet, warning, None);
            }
            rows.push(Vec::new());
        }

        rows.push(Vec::new());
        setup_layout::collapse_row(
            &mut rows,
            sheet,
            self.writers_open,
            "Writer team",
            Control::Writers,
            self.focus == Control::Writers,
        );
        if self.writers_open {
            self.writer_rows(&mut rows, sheet);
        }
        setup_layout::collapse_row(
            &mut rows,
            sheet,
            self.settings_open,
            "Run settings",
            Control::Settings,
            self.focus == Control::Settings,
        );
        if self.settings_open {
            self.settings_rows(&mut rows, sheet);
        }
        rows.push(Vec::new());
        for text in setup_layout::text_lines("Tab moves between controls.", sheet) {
            line(&mut rows, text, sheet, NORMAL, None);
        }
        rows.push(Vec::new()); // bottom padding of the sheet
        rows
    }

    fn editor_rows(&mut self, rows: &mut Rows, sheet: usize, screen_height: usize) {
        if sheet < 2 {
            rows.extend(
                std::iter::repeat_with(Vec::new).take(setup_layout::editor_height(screen_height)),
            );
            return;
        }
        let inner = sheet.saturating_sub(4);
        let focused = self.focus == Control::Draft;
        let border = setup_layout::editor_border(focused, SURFACE);
        let side = setup_layout::editor_border(focused, BACKGROUND);
        let control = Some(Control::Draft);
        let edge = |glyph: &str| {
            vec![
                Fragment::new("▊", 0, 1, side.reverse(), control),
                Fragment::new(glyph.repeat(sheet - 2), 1, sheet - 2, border, control),
                Fragment::new("▎", sheet - 1, 1, side, control),
            ]
        };
        rows.push(edge("▔"));

        let placeholder = self.draft.text.is_empty();
        let placeholder_rows =
            placeholder.then(|| setup_layout::text_lines("Type or paste your text here.", inner));
        let content_rows = layout(&self.draft.text, inner.saturating_sub(1));
        let (cursor_row, cursor_column) = if placeholder {
            (0, 0)
        } else {
            locate(&self.draft.text, &content_rows, self.draft.cursor)
        };
        let visible = setup_layout::editor_height(screen_height) - 2;
        self.draft_offset = if placeholder {
            0
        } else {
            self.draft_offset
                .min(cursor_row)
                .max((cursor_row + 1).saturating_sub(visible))
        };
        let line_start = self.draft.text[..self.draft.cursor]
            .rfind('\n')
            .map_or(0, |start| start + 1);
        let line_end = self.draft.text[self.draft.cursor..]
            .find('\n')
            .map_or(self.draft.text.len(), |end| self.draft.cursor + end);
        let selection = self.draft.selection();
        for number in self.draft_offset..self.draft_offset + visible {
            let mut row = vec![
                Fragment::new("▊", 0, 1, side.reverse(), control),
                Fragment::new("", 1, sheet - 2, setup_layout::EDITOR_MARGIN, control),
                Fragment::new("▎", sheet - 1, 1, side, control),
            ];
            if let Some(placeholder_rows) = &placeholder_rows {
                if let Some(&text) = placeholder_rows.get(number) {
                    row.push(Fragment::new(
                        text,
                        2,
                        width(text).min(inner),
                        setup_layout::EDITOR_PLACEHOLDER,
                        None,
                    ));
                    if focused && number == 0 && inner > 0 {
                        row.push(Fragment::new("T", 2, 1, setup_layout::EDITOR_CARET, None));
                    }
                } else {
                    row.push(Fragment::new("", 2, inner, setup_layout::EDITOR_TEXT, None));
                }
            } else {
                let content = content_rows.get(number);
                let cursor_line =
                    content.is_some_and(|range| (line_start..=line_end).contains(&range.start));
                let style = if cursor_line {
                    setup_layout::EDITOR_CURRENT_LINE
                } else {
                    setup_layout::EDITOR_TEXT
                };
                let text = content.map_or("", |range| &self.draft.text[range.clone()]);
                let text_width = content.map_or(inner, |range| {
                    let logical_end = self
                        .draft
                        .text
                        .as_bytes()
                        .get(range.end)
                        .is_none_or(|&byte| byte == b'\n');
                    (width(text) + usize::from(logical_end)).min(inner)
                });
                row.push(Fragment::new(text, 2, text_width, style, None));
                if text_width < inner {
                    row.push(Fragment::new(
                        "",
                        2 + text_width,
                        inner - text_width,
                        style,
                        None,
                    ));
                }
                if let (Some(range), Some(selection)) = (content, &selection) {
                    let start = range.start.max(selection.start);
                    let end = range.end.min(selection.end);
                    if start < end {
                        let column = width(&self.draft.text[range.start..start]);
                        let selected = &self.draft.text[start..end];
                        row.push(Fragment::new(
                            selected,
                            2 + column,
                            width(selected).min(inner.saturating_sub(column)),
                            setup_layout::EDITOR_SELECTION,
                            None,
                        ));
                    }
                }
                if focused && number == cursor_row && cursor_column < inner {
                    let glyph = self.draft.text[self.draft.cursor..]
                        .chars()
                        .next()
                        .filter(|&c| c != '\n')
                        .unwrap_or(' ');
                    let glyph = glyph.to_string();
                    row.push(Fragment::new(
                        &glyph,
                        2 + cursor_column,
                        width(&glyph).max(1).min(inner - cursor_column),
                        setup_layout::EDITOR_CARET,
                        None,
                    ));
                }
            }
            rows.push(row);
        }
        rows.push(edge("▁"));
    }

    fn writer_rows(&mut self, rows: &mut Rows, w: usize) {
        let first = rows.len();
        let indent = 4.min(w.saturating_sub(1) / 2);
        let w = w - indent;
        rows.push(Vec::new());
        wrapped(
            rows,
            "Writers propose edits. The judge checks the edits.",
            w,
            NORMAL,
            None,
        );
        let n = self.team.len();
        if n > 0 {
            line(
                rows,
                format!(
                    "{n} {} on the team.",
                    if n == 1 { "writer" } else { "writers" }
                ),
                w,
                NORMAL,
                None,
            );
        }

        let focused = self.focus == Control::Team;
        let status_width = (w / 2).clamp(6, 12);
        let max_name = w.saturating_sub(status_width + 5).max(6);
        let mut names = HashMap::new();
        for member in &self.team {
            let spec = member.spec();
            let short = providers::short(&spec);
            names.insert(spec, short);
        }
        let mut collisions = HashMap::new();
        for short in names.values() {
            *collisions.entry(short.clone()).or_insert(0) += 1;
        }
        let truncate = |name: &str| super::picker::ellipsis(name, max_name);
        let display_name = |member: &Member| {
            let spec = member.spec();
            let short = &names[&spec];
            if collisions[short] > 1 {
                truncate(&spec)
            } else {
                truncate(short)
            }
        };
        let width = self
            .team
            .iter()
            .map(|member| width(&display_name(member)))
            .max()
            .unwrap_or(0)
            .max(6);
        let status_x = width + 3;
        let header = if focused {
            rgb(45, 55, 64)
        } else {
            rgb(36, 47, 56)
        };
        let style = Style::new(LIGHT, header).bold();
        rows.push(vec![
            Fragment::new("", 0, w, style, Some(Control::Team)),
            Fragment::new("Writer", 1, w.saturating_sub(1), style, None),
            Fragment::new("Status", status_x, w.saturating_sub(status_x), style, None),
        ]);
        const VISIBLE_ROWS: usize = 11;
        self.team_offset = self
            .team_offset
            .min(self.team_row)
            .max((self.team_row + 1).saturating_sub(VISIBLE_ROWS))
            .min(n.saturating_sub(VISIBLE_ROWS));
        for (i, member) in self
            .team
            .iter()
            .enumerate()
            .skip(self.team_offset)
            .take(VISIBLE_ROWS)
        {
            let (status, warn) = if no_key(member) {
                ("Key needed", true)
            } else if member.problem().is_some() {
                ("Price needed", true)
            } else {
                (
                    self.writer_status
                        .get(&member.spec())
                        .map_or("Untested", |s| s.lines().next().unwrap_or("Untested")),
                    false,
                )
            };
            let selected = i == self.team_row;
            let style = if selected && focused {
                Style::new(rgb(221, 237, 249), rgb(1, 120, 212)).bold()
            } else if selected {
                Style::new(LIGHT, rgb(21, 56, 84))
            } else {
                Style::new(
                    LIGHT,
                    if i % 2 == 0 {
                        rgb(23, 23, 23)
                    } else if focused {
                        rgb(39, 39, 39)
                    } else {
                        SURFACE
                    },
                )
            };
            let state_style = if warn && !(selected && focused) {
                Style::new(rgb(255, 215, 95), style.bg)
            } else {
                style
            };
            rows.push(vec![
                Fragment::new("", 0, w, style, Some(Control::Team)).writer_row(i),
                Fragment::new(
                    display_name(member),
                    1,
                    width.min(w.saturating_sub(1)),
                    style,
                    None,
                ),
                Fragment::new(
                    super::picker::ellipsis(status, status_width),
                    status_x,
                    status_width.min(w.saturating_sub(status_x)),
                    state_style,
                    None,
                ),
            ]);
        }
        for _ in n..2 {
            line(rows, "", w, Style::new(LIGHT, SURFACE), Some(Control::Team));
        }
        rows.push(Vec::new());
        if let Some(member) = self.team.get(self.team_row) {
            let detail = member_details(member, self.writer_status.get(&member.spec()));
            let (spec, rest) = detail.split_once('\n').unwrap_or((&detail, ""));
            wrapped(rows, spec, w, NORMAL.bold(), None);
            wrapped(rows, rest, w, NORMAL, None);
        } else {
            line(
                rows,
                "Choose Add writer to build your team.",
                w,
                NORMAL,
                None,
            );
        }
        rows.push(Vec::new());
        writer_buttons(
            rows,
            &[
                ("Add writer", Control::Add, true),
                ("Set price", Control::Price, n > 0),
                ("Remove", Control::Remove, n > 0),
                ("Test team", Control::Test, n > 0 || self.fallback.is_some()),
            ],
            w,
            if w >= 56 {
                4
            } else if w >= 26 {
                2
            } else {
                1
            },
        );
        rows.push(Vec::new());
        wrapped(
            rows,
            "A team test sends sample text to each writer model, including the optional fallback writer. Your provider can charge for each call.",
            w,
            NORMAL,
            None,
        );
        rows.push(Vec::new());
        line(rows, "Fallback writer (optional)", w, NORMAL.bold(), None);
        wrapped(
            rows,
            "The app can use this writer for one-sentence edits after a unit goes two rounds without a better text.",
            w,
            NORMAL,
            None,
        );
        if let Some(member) = &self.fallback {
            wrapped(
                rows,
                &member_details(member, self.writer_status.get(&member.spec())),
                w,
                NORMAL,
                None,
            );
        } else {
            line(rows, "Off", w, NORMAL, None);
        }
        buttons(
            rows,
            &[
                ("Choose writer", Control::PickFallback),
                ("Set price", Control::PriceFallback),
                ("Clear", Control::ClearFallback),
            ],
            w,
            29,
            self.fallback.is_some(),
        );
        line(
            rows,
            collapse(self.providers_open, "Providers and API keys"),
            w,
            NORMAL,
            Some(Control::Providers),
        );
        if self.providers_open {
            wrapped(
                rows,
                "Set each API key in your terminal. Start the app again from that terminal. Press F1 and choose Connect a provider for the steps.",
                w,
                NORMAL,
                None,
            );
            for (provider, has_key) in providers::provider_status() {
                rows.push(Vec::new());
                wrapped(
                    rows,
                    &format!(
                        "{} · {}",
                        provider.label,
                        if has_key {
                            "API key found"
                        } else {
                            "API key missing"
                        }
                    ),
                    w,
                    NORMAL.bold(),
                    None,
                );
                if provider.id == providers::OPENROUTER {
                    wrapped(
                        rows,
                        "The judge needs an OpenRouter API key.",
                        w,
                        NORMAL,
                        None,
                    );
                }
                if !has_key {
                    let mut instruction = format!("Set {}.", provider.env_hint());
                    if provider.env.len() > 1 {
                        instruction +=
                            &format!(" You can also set {}.", provider.env[1..].join(" or "));
                    }
                    wrapped(rows, &instruction, w, NORMAL, None);
                }
                let billing = match provider.billing {
                    "reported" => "The provider reports the cost of each call.",
                    "metered" => "The provider charges for input and output tokens.",
                    _ => "The provider uses a subscription plan.",
                };
                wrapped(rows, billing, w, NORMAL, None);
            }
        }
        for fragment in rows[first..].iter_mut().flatten() {
            fragment.x += indent;
        }
    }

    fn settings_rows(&self, rows: &mut Rows, w: usize) {
        rows.push(Vec::new());
        line(rows, "Text and judge", w, NORMAL.bold(), None);
        for (i, field) in FIELDS.iter().enumerate() {
            if i == 4 {
                wrapped(
                    rows,
                    "All 31 parameters must pass. Each floor is a minimum passing score. Final validation checks the whole text.",
                    w,
                    NORMAL,
                    None,
                );
                rows.push(Vec::new());
                line(rows, "Search options", w, NORMAL.bold(), None);
            }
            line(rows, field.label, w, NORMAL.bold(), None);
            wrapped(rows, field.guidance, w, NORMAL, None);
            if let Some((_, message)) = self.field_error.as_ref().filter(|(field, _)| *field == i) {
                wrapped(rows, message, w, Style::new(RED, BACKGROUND), None);
            }
            let text = self.fields[i].text.as_str();
            let shown = match (i, text) {
                (_, "") => field.placeholder,
                (0, "general") => "General",
                (0, "academic") => "Academic",
                (_, text) => text,
            };
            line(
                rows,
                shown,
                w,
                Style::new(LIGHT, SURFACE),
                Some(Control::Field(i)),
            );
            rows.push(Vec::new());
        }
        line(rows, "When the run stops", w, NORMAL.bold(), None);
        wrapped(
            rows,
            "The app has no budget, time, round or patience limit. Press s to finish the current round or x to stop now. The app also stops when the result passes or it cannot edit or check the text.",
            w,
            NORMAL,
            None,
        );
    }
}

pub use crate::preservation::word_count;

pub fn commas(value: usize) -> String {
    let number = value.to_string();
    let mut grouped = String::with_capacity(number.len() + number.len() / 3);
    for (i, digit) in number.chars().enumerate() {
        if i > 0 && (number.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

pub(super) fn general_price(value: f64) -> String {
    let text = format!("{value:.5e}");
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text;
    };
    let exponent = exponent.parse::<i32>().unwrap_or_default();
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    if !(-4..6).contains(&exponent) {
        format!("{mantissa}e{exponent:+03}")
    } else {
        super::picker::fixed_decimal(mantissa, exponent)
    }
}

pub fn price_text(member: &Member) -> String {
    match member.billing() {
        "tokens" => format!(
            "${} input, ${} output per million tokens",
            general_price(member.price_in.unwrap_or_default()),
            general_price(member.price_out.unwrap_or_default())
        ),
        "flat" => "Subscription plan".into(),
        "reported" => "Provider reports the cost of each call".into(),
        "unmetered" => "Provider can charge. The app leaves this cost out.".into(),
        _ => "Price needed. Choose Set price.".into(),
    }
}

fn member_details(member: &Member, status: Option<&String>) -> String {
    let label = providers::provider(&member.provider).map_or(member.provider.as_str(), |p| p.label);
    let mut details = format!("{}\n{label} · {}", member.spec(), price_text(member));
    if let Some(provider) = providers::provider(&member.provider).filter(|p| p.key().is_none()) {
        details += &format!("\nSet {} and restart the app.", provider.env_hint());
    }
    if let Some(status) = status {
        details.push('\n');
        details.push_str(status);
    }
    details
}

fn no_key(member: &Member) -> bool {
    providers::provider(&member.provider)
        .and_then(|p| p.key())
        .is_none()
}

fn line(
    rows: &mut Rows,
    text: impl Into<String>,
    width: usize,
    style: Style,
    control: Option<Control>,
) {
    rows.push(vec![Fragment::new(text, 0, width, style, control)]);
}

fn wrapped(rows: &mut Rows, text: &str, w: usize, style: Style, control: Option<Control>) {
    for text in wrap(text, w) {
        line(rows, text, w, style, control);
    }
}

fn collapse(expanded: bool, title: &str) -> String {
    format!("    {} {title}", if expanded { "▼" } else { "▶" })
}

fn writer_buttons(rows: &mut Rows, items: &[(&str, Control, bool)], width: usize, columns: usize) {
    for (index, group) in items.chunks(columns).enumerate() {
        if index > 0 {
            rows.push(Vec::new());
        }
        let mut row = Vec::new();
        for (column, &(label, control, enabled)) in group.iter().enumerate() {
            let x = column * width / columns;
            let button_width = (column + 1) * width / columns - x;
            let fg = if enabled { LIGHT } else { rgb(113, 113, 113) };
            let bg = if control == Control::Add {
                rgb(0, 83, 170)
            } else {
                rgb(39, 39, 39)
            };
            let label = super::picker::ellipsis(label, button_width);
            row.push(Fragment::new(
                "",
                x,
                button_width,
                Style::new(Color::Reset, bg),
                enabled.then_some(control),
            ));
            let start = x + button_width.saturating_sub(super::terminal::width(&label)) / 2;
            row.push(Fragment::new(
                label,
                start,
                x + button_width - start,
                Style::new(fg, bg).bold(),
                enabled.then_some(control),
            ));
        }
        rows.push(row);
    }
}

fn buttons(
    rows: &mut Rows,
    items: &[(&str, Control)],
    width: usize,
    horizontal_at: usize,
    has_fallback: bool,
) {
    let style = NORMAL.underline();
    let enabled = |control| control == Control::PickFallback || has_fallback;
    if width < horizontal_at {
        for &(label, control) in items {
            line(
                rows,
                label,
                width,
                style,
                enabled(control).then_some(control),
            );
        }
    } else {
        let mut x = 0;
        let mut row = Vec::new();
        for &(label, control) in items {
            let w = super::terminal::width(label);
            row.push(Fragment::new(
                label,
                x,
                w,
                style,
                enabled(control).then_some(control),
            ));
            x += w + 3;
        }
        rows.push(row);
    }
}

#[cfg(test)]
mod writer_team_tests {
    use super::*;

    fn writer(in_price: f64, out_price: f64) -> Member {
        Member::from_spec("groq:fixture/test-only").with_price(
            Some(in_price),
            Some(out_price),
            false,
        )
    }

    #[test]
    fn saved_fallback_price_applies_to_all_copies_and_edits_stay_synchronized() {
        let fallback = writer(0.004, 0.044);
        let mut setup = Setup::new(
            json!({"team": [writer(0.05, 0.08), writer(0.07, 0.09)], "escalate": fallback}),
            "",
        );
        assert_eq!(setup.team, vec![fallback.clone(), fallback.clone()]);
        assert_eq!(setup.fallback, Some(fallback.clone()));

        let spec = fallback.spec();
        setup
            .writer_status
            .insert(spec.clone(), "Passed test".into());
        setup.price(&spec, (Some(0.004), Some(0.044), false));
        assert_eq!(setup.writer_status[&spec], "Passed test");
        setup.price(&spec, (None, None, true));
        assert!(setup.team.iter().all(|member| member.unmetered));
        assert!(setup.fallback.as_ref().unwrap().unmetered);
        assert!(!setup.writer_status.contains_key(&spec));
    }

    #[test]
    fn team_price_uses_the_reference_six_significant_digit_format() {
        assert_eq!(general_price(0.1), "0.1");
        assert_eq!(general_price(0.0001), "0.0001");
        assert_eq!(general_price(0.000001), "1e-06");
        assert_eq!(general_price(1_234_567.0), "1.23457e+06");
    }
}
