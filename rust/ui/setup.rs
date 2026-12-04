//! Workspace editor, draft and writer team.

#[path = "setup_layout.rs"]
pub(super) mod setup_layout;

use super::edit::{Editor, layout, locate};
use super::terminal::{
    AMBER, BACKGROUND, FOCUS, Frame, INK, LIGHT, MINT, MUTED, NORMAL, PAPER, PAPER_MUTED,
    PAPER_RULE, RULE, SURFACE, ScrollRow, ScrollThumb, SetupGeometry, Style, rgb, width, wrap,
};
use crate::{
    providers::{self, Member, ModelInfo},
    runner,
};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
use crossterm::style::Color;
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::{collections::HashMap, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Control {
    #[default]
    Draft,
    Start,
    Writers,
    Team,
    Effort,
    Add,
    Price,
    Remove,
    Test,
    PickFallback,
    EffortFallback,
    PriceFallback,
    ClearFallback,
    Providers,
}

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
}

type Rows = Vec<Vec<Fragment>>;

#[derive(Clone, Copy)]
struct Area {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

const PAPER_STYLE: Style = Style::new(INK, PAPER);
const PAPER_NOTE: Style = Style::new(PAPER_MUTED, PAPER);

fn control_row(rows: &Rows, control: Control) -> Option<usize> {
    rows.iter()
        .position(|row| row.iter().any(|item| item.control == Some(control)))
}

const PROBLEM_INK: Style = Style::on_canvas(rgb(209, 126, 146));

#[derive(Default)]
struct Viewport {
    offset: usize,
    team_offset: usize,
    draft_offset: usize,
    draft_top: usize,
    draft_left: usize,
    draft_outer_offset: usize,
    draft_visible: usize,
    body_height: usize,
    desk: bool,
    draft_columns: usize,
    scroll_to: Option<Control>,
    reveal_expansion: Option<Control>,
    size: (usize, usize),
    manually_scrolled: bool,
}

#[derive(Default)]
pub struct Setup {
    pub draft: Editor,
    profile: Option<String>,
    pub team: Vec<Member>,
    pub fallback: Option<Member>,
    pub team_row: usize,
    writer_hits: Vec<(usize, usize)>,
    pub writer_status: HashMap<String, String>,
    pub focus: Control,
    pub writers_open: bool,
    providers_open: bool,
    pub problems_open: bool,
    pub reveal_problems: bool,
    pub start_problem: Option<String>,
    writing_return_focus: Option<Control>,
    draft_scrolled: bool,
    hits: Vec<(Control, usize, Range<usize>)>,
    controls: Vec<Control>,
    viewport: Viewport,
}

impl Setup {
    pub fn new(settings: Value, text: &str) -> Self {
        let mut team: Vec<Member> =
            serde_json::from_value(settings["team"].clone()).unwrap_or_default();
        let mut fallback: Option<Member> =
            serde_json::from_value(settings["escalate"].clone()).unwrap_or_default();
        providers::normalize_reasoning(&mut team, fallback.as_mut());
        if let Some(member) = &fallback {
            let spec = member.spec();
            for copy in team.iter_mut().filter(|copy| copy.spec() == spec) {
                *copy = member.clone();
            }
        }
        Self {
            draft: Editor::new(text.to_owned()),
            profile: settings["profile"].as_str().map(str::to_owned),
            team,
            fallback,
            viewport: Viewport {
                draft_columns: 1,
                ..Viewport::default()
            },
            ..Self::default()
        }
    }

    pub fn replace_draft(&mut self, text: String) {
        self.draft = Editor::new(text);
        self.viewport.draft_offset = 0;
        self.draft_scrolled = false;
        self.select(Control::Draft);
    }

    pub fn paste_draft(&mut self, text: &str) {
        self.draft.insert(&crate::normalize_newlines(text));
        self.draft_scrolled = false;
        self.start_problem = None;
        self.select(Control::Draft);
    }

    pub fn scroll(&mut self, amount: isize) {
        self.viewport.offset = self.viewport.offset.saturating_add_signed(amount);
        self.viewport.scroll_to = None;
        self.viewport.manually_scrolled = true;
    }

    pub fn scroll_at(&mut self, amount: isize, x: usize, y: usize, _height: usize) {
        if self.writing_mode() || self.hit(x, y) == Some(Control::Draft) {
            let rows = layout(&self.draft.text, self.viewport.draft_columns).len();
            let viewport = self.viewport.draft_visible;
            let offset = self
                .viewport
                .draft_offset
                .saturating_add_signed(amount)
                .min(rows.saturating_sub(viewport));
            if offset != self.viewport.draft_offset {
                self.viewport.draft_offset = offset;
                self.draft_scrolled = true;
                return;
            }
            if self.viewport.desk {
                return;
            }
        }
        self.scroll(amount);
    }

    pub fn page(&mut self, direction: isize, _height: usize) {
        if self.focus != Control::Draft {
            self.scroll(direction * self.viewport.body_height as isize);
            return;
        }
        let viewport = self.viewport.draft_visible;
        let lines = layout(&self.draft.text, self.viewport.draft_columns);
        let distance = direction * viewport as isize;
        self.viewport.draft_offset = self
            .viewport
            .draft_offset
            .saturating_add_signed(distance)
            .min(lines.len().saturating_sub(viewport));
        self.draft.move_page(&lines, distance);
        self.draft_scrolled = false;
        self.select(Control::Draft);
    }

    pub fn select(&mut self, control: Control) {
        self.focus = control;
        self.viewport.scroll_to = Some(control);
        self.viewport.manually_scrolled = false;
        if self.viewport.reveal_expansion != Some(control) {
            self.viewport.reveal_expansion = None;
        }
    }

    pub fn tab(&mut self, back: bool) {
        if self.writing_return_focus.take().is_some() {
            self.select(Control::Draft);
        }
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

    pub fn toggle_writing_mode(&mut self) {
        if !self.exit_writing_mode() {
            self.writing_return_focus = Some(self.focus);
            self.draft_scrolled = false;
            self.select(Control::Draft);
        }
    }

    pub fn writing_mode(&self) -> bool {
        self.writing_return_focus.is_some()
    }

    pub fn exit_writing_mode(&mut self) -> bool {
        let Some(focus) = self.writing_return_focus.take() else {
            return false;
        };
        self.select(focus);
        true
    }

    fn hit(&self, x: usize, y: usize) -> Option<Control> {
        self.hits
            .iter()
            .rev()
            .find_map(|(control, row, span)| (*row == y && span.contains(&x)).then_some(*control))
    }

    pub fn pointer(&mut self, kind: MouseEventKind, x: usize, y: usize, _width: usize) -> bool {
        let down = kind == MouseEventKind::Down(MouseButton::Left);
        let control = if down {
            let Some(control) = self.hit(x, y) else {
                return false;
            };
            control
        } else {
            self.focus
        };
        let target = match control {
            Control::Draft => {
                let row = (y + self.viewport.draft_outer_offset)
                    .saturating_sub(self.viewport.draft_top)
                    + self.viewport.draft_offset;
                self.draft.visual_target(
                    self.viewport.draft_columns,
                    row,
                    x.saturating_sub(self.viewport.draft_left),
                )
            }
            _ => return false,
        };
        if down {
            self.focus = control;
            self.viewport.scroll_to = None;
            self.viewport.manually_scrolled = false;
        }
        match control {
            Control::Draft => {
                let handled = self.draft.pointer(kind, target);
                if handled {
                    self.draft_scrolled = false;
                }
                handled
            }
            _ => false,
        }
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
            Control::Draft => {
                self.draft_scrolled = false;
                Some((&mut self.draft, true))
            }
            _ => None,
        }
    }

    pub fn toggle(&mut self, control: Control) {
        let open = match control {
            Control::Writers => &mut self.writers_open,
            Control::Providers => &mut self.providers_open,
            _ => return,
        };
        *open = !*open;
        if *open {
            self.viewport.reveal_expansion = Some(control);
        }
    }

    pub fn key(&mut self, event: KeyEvent) {
        match self.focus {
            Control::Draft => {
                let before = self.draft.cursor;
                let handled = self.draft.handle(event, true, self.viewport.draft_columns);
                if handled {
                    self.start_problem = None;
                }
                if handled || before != self.draft.cursor {
                    self.draft_scrolled = false;
                    self.select(Control::Draft);
                }
            }
            Control::Team if !matches!(event.code, KeyCode::PageDown | KeyCode::PageUp) => {
                self.team_row = super::navigate(
                    self.team_row,
                    event.code,
                    0,
                    self.team.len().saturating_sub(1),
                );
                if matches!(
                    event.code,
                    KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End
                ) {
                    self.select(Control::Team);
                }
            }
            _ => match event.code {
                KeyCode::Up => self.scroll(-1),
                KeyCode::Down => self.scroll(1),
                _ => {}
            },
        }
    }

    pub fn settings(&self) -> Value {
        let mut settings = runner::editing_settings(&self.team, self.fallback.as_ref());
        if let Some(profile) = &self.profile {
            settings["profile"] = Value::from(profile.as_str());
        }
        settings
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

    pub fn pick_models(&mut self, models: Vec<ModelInfo>, single: bool) {
        let first = self.team.len();
        for model in models {
            let spec = model.spec();
            self.update_model_reasoning(&model);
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

    pub fn set_reasoning_effort(&mut self, spec: &str, effort: Option<providers::ReasoningEffort>) {
        let mut changed = false;
        for member in self.team.iter_mut().chain(self.fallback.iter_mut()) {
            if member.spec() == spec && member.reasoning_effort != effort {
                member.reasoning_effort = effort;
                changed = true;
            }
        }
        if changed {
            self.writer_status.remove(spec);
        }
    }

    pub fn update_model_reasoning(&mut self, model: &ModelInfo) -> bool {
        let Some(capabilities) = model.reasoning_capabilities.as_ref() else {
            return false;
        };
        let spec = model.spec();
        let mut changed = false;
        for member in self.team.iter_mut().chain(self.fallback.iter_mut()) {
            if member.spec() == spec && member.reasoning_capabilities.as_ref() != Some(capabilities)
            {
                member.reasoning_capabilities = Some(capabilities.clone());
                changed = true;
            }
        }
        if changed {
            self.writer_status.remove(&spec);
        }
        changed
    }

    pub fn render(&mut self, frame: &mut Frame, focus_progress: f32) {
        self.hits.clear();
        self.writer_hits.clear();
        let writing = self.writing_mode();
        self.viewport.desk = writing || (frame.width >= 94 && frame.height >= 18);
        if writing {
            self.render_writing_desk(frame);
        } else {
            let problems = self.problems(&self.settings());
            if self.viewport.desk {
                self.render_desk(frame, focus_progress, &problems);
            } else {
                self.render_stack(frame, focus_progress, &problems);
            }
        }
        frame.setup_geometry = Some(SetupGeometry {
            caret_underlay: if self.draft.text.is_empty() {
                setup_layout::EDITOR_PLACEHOLDER
            } else {
                setup_layout::EDITOR_CURRENT_LINE
            },
        });
    }

    fn render_writing_desk(&mut self, frame: &mut Frame) {
        let width = setup_layout::manuscript_width(frame.width);
        let header = usize::from(frame.height >= 4);
        let footer = usize::from(frame.height >= 2);
        let margin = usize::from(frame.height >= 9);
        let page = Area {
            x: (frame.width - width) / 2,
            y: header + margin,
            width,
            height: frame.height.saturating_sub(header + footer + margin * 2),
        };
        if header > 0 {
            setup_layout::header(frame, "Writing desk");
        }
        let mut rows = Vec::new();
        self.editor_rows(&mut rows, page.width, page.height);
        self.position_draft(page.x, page.y, 0);
        self.paint_rows(frame, &rows, page, 0, PAPER);
        if footer > 0 {
            let (line, column) = self.draft.cursor_position();
            setup_layout::writing_status(
                frame,
                page.x,
                page.y + page.height,
                page.width,
                word_count(&self.draft.text),
                line,
                column,
            );
        }
    }

    fn render_desk(&mut self, frame: &mut Frame, focus_progress: f32, problems: &[String]) {
        let width = frame.width.saturating_sub(6).min(138);
        let height = (frame.height - 4).min(30);
        let x = (frame.width - width) / 2;
        let rail_width = (width / 3).clamp(29, 40);
        let page = Area {
            x,
            y: 3,
            width: width - rail_width - 3,
            height,
        };
        let panel_x = x + page.width + 3;
        let rail = Area {
            x: panel_x + 2,
            y: 6,
            width: rail_width - 4,
            height: height - 8,
        };
        setup_layout::masthead(frame, x, x + width);
        frame.fill(panel_x, 3, rail_width, height, Style::new(LIGHT, SURFACE));
        frame.text(
            rail.x,
            4,
            "Prepare the run",
            rail.width,
            Style::new(LIGHT, SURFACE).bold(),
        );

        let mut page_rows = self.page_rows(page.width, page.height - 3, true);
        let ready = problems.is_empty() && self.start_problem.is_none();
        let mut rail_rows = self.run_rows(rail.width, rail.height, false, true, problems);
        let mut action = Vec::new();
        setup_layout::start_button(
            &mut action,
            rail.width,
            self.focus == Control::Start,
            true,
            ready,
        );
        if self.reconcile_focus(page_rows.iter().chain(&rail_rows).chain(&action)) {
            page_rows = self.page_rows(page.width, page.height - 3, true);
            rail_rows = self.run_rows(rail.width, rail.height, false, true, problems);
            action.clear();
            setup_layout::start_button(
                &mut action,
                rail.width,
                self.focus == Control::Start,
                true,
                ready,
            );
        }
        self.position_viewport(&rail_rows, rail.height, (frame.width, frame.height));
        self.position_draft(page.x, page.y + 2, 0);
        self.paint_rows(frame, &page_rows, page, 0, PAPER);
        self.paint_rows(frame, &rail_rows, rail, self.viewport.offset, SURFACE);
        setup_layout::scrollbar_at(
            frame,
            panel_x + rail_width - 1,
            rail.y,
            rail.height,
            rail_rows.len(),
            self.viewport.offset,
            SURFACE,
        );

        let dock = Area {
            y: page.y + page.height - 2,
            height: 1,
            ..rail
        };
        let (readiness, ink) = if ready {
            ("Ready to run", MINT)
        } else if self.draft.text.trim().is_empty() {
            ("Draft needed", AMBER)
        } else if self.team.is_empty() {
            ("Writer team needed", AMBER)
        } else {
            ("Setup needs attention", AMBER)
        };
        frame.text(
            dock.x,
            dock.y - 1,
            readiness,
            dock.width,
            Style::new(ink, SURFACE),
        );
        self.paint_rows(frame, &action, dock, 0, SURFACE);
        if self.focus == Control::Start {
            super::focus_rule(
                frame,
                dock.x,
                dock.y + 1,
                dock.width,
                focus_progress,
                SURFACE,
                MINT,
            );
        } else if self.focus == Control::Draft {
            super::focus_rule(
                frame,
                page.x + 2,
                page.y + 1,
                page.width - 4,
                focus_progress,
                PAPER,
                PAPER_MUTED,
            );
        } else {
            super::focus_rule(
                frame,
                rail.x,
                rail.y - 1,
                rail.width,
                focus_progress,
                SURFACE,
                MINT,
            );
        }
        let hints = "Tab Next  ·  Shift+Tab Back";
        frame.text(
            page.x,
            page.y + page.height,
            hints,
            super::terminal::width(hints),
            Style::on_canvas(MUTED),
        );
    }

    fn render_stack(&mut self, frame: &mut Frame, focus_progress: f32, problems: &[String]) {
        let heading = usize::from(frame.height >= 14);
        let roomy = heading == 1;
        if roomy {
            setup_layout::header(frame, "Set up a run");
        }
        let width = setup_layout::sheet_width(frame.width);
        let area = Area {
            x: setup_layout::sheet_left(frame.width),
            y: heading,
            width,
            height: frame.height.saturating_sub(heading),
        };
        let mut rows = self.stacked_rows(width, frame.width, frame.height, problems);
        if self.reconcile_focus(&rows) {
            rows = self.stacked_rows(width, frame.width, frame.height, problems);
        }
        self.position_viewport(&rows, area.height, (frame.width, frame.height));
        self.position_draft(
            area.x,
            area.y + 1 + usize::from(roomy) * 2,
            self.viewport.offset,
        );
        self.paint_rows(frame, &rows, area, self.viewport.offset, BACKGROUND);
        setup_layout::scrollbar(frame, area.y, area.height, rows.len(), self.viewport.offset);

        if roomy && self.focus == Control::Draft && self.viewport.offset <= 2 && width >= 5 {
            super::focus_rule(
                frame,
                area.x + 2,
                area.y + 2 - self.viewport.offset,
                width - 4,
                focus_progress,
                PAPER,
                PAPER_MUTED,
            );
        }
    }

    fn reconcile_focus<'a>(&mut self, rows: impl IntoIterator<Item = &'a Vec<Fragment>>) -> bool {
        self.controls.clear();
        for control in rows.into_iter().flatten().filter_map(|item| item.control) {
            if !self.controls.contains(&control) {
                self.controls.push(control);
            }
        }
        if self.controls.contains(&self.focus) {
            return false;
        }
        let replacement = match self.focus {
            Control::Effort if self.controls.contains(&Control::Team) => Control::Team,
            Control::Team | Control::Effort | Control::Remove | Control::Price | Control::Test => {
                Control::Add
            }
            Control::EffortFallback | Control::ClearFallback | Control::PriceFallback => {
                Control::PickFallback
            }
            _ => Control::Draft,
        };
        let replacement = if self.controls.contains(&replacement) {
            replacement
        } else {
            Control::Draft
        };
        self.select(replacement);
        true
    }

    fn position_draft(&mut self, x: usize, y: usize, outer_offset: usize) {
        self.viewport.draft_left += x;
        self.viewport.draft_top = y;
        self.viewport.draft_outer_offset = outer_offset;
    }

    fn paint_rows(
        &mut self,
        frame: &mut Frame,
        rows: &Rows,
        area: Area,
        offset: usize,
        backdrop: Color,
    ) {
        for (index, row) in rows.iter().skip(offset).take(area.height).enumerate() {
            let y = area.y + index;
            for item in row {
                let x = area.x + item.x;
                let focused_button = item.control == Some(self.focus)
                    && matches!(
                        self.focus,
                        Control::Add
                            | Control::Effort
                            | Control::Price
                            | Control::Remove
                            | Control::Test
                            | Control::PickFallback
                            | Control::EffortFallback
                            | Control::PriceFallback
                            | Control::ClearFallback
                            | Control::Providers
                    );
                let style = if focused_button {
                    Style::new(BACKGROUND, MINT).bold()
                } else if item.style.bg == BACKGROUND && backdrop == SURFACE {
                    Style {
                        bg: backdrop,
                        ..item.style
                    }
                } else {
                    item.style
                };
                if style.bg != BACKGROUND {
                    frame.fill(x, y, item.max, 1, style);
                }
                frame.text(x, y, &item.text, item.max, style);
                if style == setup_layout::EDITOR_CARET {
                    frame.cursor_to(x, y);
                }
                if let Some(control) = item.control {
                    self.hits.push((control, y, x..x + item.max));
                }
                if let Some(index) = item.writer_row {
                    self.writer_hits.push((y, index));
                }
            }
        }
    }

    fn position_viewport(&mut self, rows: &Rows, body_height: usize, size: (usize, usize)) {
        self.viewport.body_height = body_height;
        let resized = self.viewport.size != size;
        self.viewport.size = size;
        let focus = self
            .viewport
            .scroll_to
            .take()
            .or_else(|| (resized && !self.viewport.manually_scrolled).then_some(self.focus));
        if let Some(control) = focus {
            let active_row = match control {
                Control::Draft => rows.iter().position(|row| {
                    row.iter()
                        .any(|item| item.style == setup_layout::EDITOR_CARET)
                }),
                Control::Team => rows.iter().position(|row| {
                    row.iter()
                        .any(|item| item.writer_row == Some(self.team_row))
                }),
                _ => None,
            };
            if let Some(row) = active_row.or_else(|| control_row(rows, control)) {
                let end = if control == Control::Team {
                    control_row(rows, Control::Effort)
                        .filter(|&action| action >= row && action - row < body_height)
                        .map_or(row + 1, |action| {
                            (action + 3).min(row + body_height).min(rows.len())
                        })
                } else {
                    row + 1
                };
                self.viewport.offset = super::reveal(self.viewport.offset, row..end, body_height);
            }
        }
        if let Some(control) = self.viewport.reveal_expansion.take()
            && let Some(start) = control_row(rows, control)
        {
            let end = (start + 6.min(body_height)).min(rows.len());
            self.viewport.offset = super::reveal(self.viewport.offset, start..end, body_height);
        }
        if std::mem::take(&mut self.reveal_problems) {
            let is_problem =
                |row: &Vec<Fragment>| row.iter().any(|item| item.style == PROBLEM_INK.bold());
            if let Some(start) = rows.iter().position(is_problem) {
                let end = rows.iter().rposition(is_problem).unwrap_or(start) + 1;
                let visible_end = end.min(start + body_height);
                self.viewport.offset =
                    super::reveal(self.viewport.offset, start..visible_end, body_height);
            }
        }
        self.viewport.offset = self
            .viewport
            .offset
            .min(rows.len().saturating_sub(body_height));
    }

    fn stacked_rows(
        &mut self,
        sheet: usize,
        screen_width: usize,
        screen_height: usize,
        problems: &[String],
    ) -> Rows {
        let roomy = screen_height >= 14;
        let visible = screen_height
            .saturating_sub(if roomy { 9 } else { 6 })
            .clamp(1, 18);
        let mut rows = Vec::new();
        if roomy {
            rows.push(Vec::new());
        }
        rows.extend(self.page_rows(sheet, visible, roomy));
        let header_has_help = roomy && setup_layout::header_help_fits(screen_width);
        let navigation = if header_has_help {
            [
                "Tab Next  ·  Shift+Tab Back  ·  F2 Actions  ·  F8 Writing desk",
                "Tab Next  ·  F2 Actions  ·  F8 Writing desk",
                "Tab Next  F2 Actions  F8 Write",
                "F2 Menu  F8 Write",
                "F2  F8",
            ]
        } else {
            [
                "Tab Next  ·  F1 Help  ·  F2 Actions  ·  F8 Writing desk",
                "Tab Next  ·  F1 Help  ·  F2 Actions  ·  F8 Write",
                "Tab Next  F1 Help  F2 Menu  F8 Write",
                "Tab Next  F2 Menu  F8 Write",
                "F2  F8",
            ]
        };
        let navigation = navigation
            .into_iter()
            .find(|hint| width(hint) <= sheet)
            .unwrap_or("F2");
        line(&mut rows, navigation, sheet, Style::on_canvas(MUTED), None);
        if roomy {
            rows.push(Vec::new());
        }
        rows.extend(self.run_rows(
            sheet,
            screen_height.saturating_sub(usize::from(roomy)),
            true,
            false,
            problems,
        ));
        rows
    }

    fn page_rows(&mut self, sheet: usize, visible: usize, rule: bool) -> Rows {
        let label = Style::new(INK, PAPER).bold();
        let mut rows = vec![paper_row(sheet, "Text to edit", label, "Ctrl+O Open file")];
        if rule {
            let columns = sheet.saturating_sub(4);
            rows.push(vec![
                Fragment::new("", 0, sheet, PAPER_STYLE, None),
                Fragment::new(
                    "─".repeat(columns),
                    2,
                    columns,
                    Style::new(PAPER_RULE, PAPER),
                    None,
                ),
            ]);
        }
        self.editor_rows(&mut rows, sheet, visible);
        let words = word_count(&self.draft.text);
        let count = format!(
            "{} {}",
            crate::math::thousands(words),
            if words == 1 { "word" } else { "words" }
        );
        rows.push(paper_row(sheet, &count, PAPER_NOTE, ""));
        rows
    }

    fn run_rows(
        &mut self,
        sheet: usize,
        body_height: usize,
        include_start: bool,
        desk: bool,
        problems: &[String],
    ) -> Rows {
        let mut rows = Vec::new();
        let team_label = match self.team.len() {
            0 => "Create writer team".to_owned(),
            1 => "Writer team (1 writer)".to_owned(),
            n => format!("Writer team ({n} writers)"),
        };
        setup_layout::collapse_row(
            &mut rows,
            sheet,
            self.writers_open,
            &team_label,
            if self.team.is_empty() { "Required" } else { "" },
            Control::Writers,
            self.focus == Control::Writers,
        );
        if self.writers_open {
            self.writer_rows(&mut rows, sheet, body_height);
        } else if desk {
            rows.push(Vec::new());
            if self.team.is_empty() {
                wrapped(
                    &mut rows,
                    "Add at least one writer.",
                    sheet,
                    Style::on_canvas(AMBER),
                    None,
                );
                wrapped(
                    &mut rows,
                    "Ctrl+N Add writer",
                    sheet,
                    Style::on_canvas(MUTED),
                    None,
                );
            } else {
                let names = providers::writer_names(self.team.iter().map(Member::spec));
                for member in self.team.iter().take(3) {
                    let spec = member.spec();
                    let name = super::picker::ellipsis(&names[&spec], sheet.saturating_sub(2));
                    line(
                        &mut rows,
                        format!("· {name}"),
                        sheet,
                        Style::on_canvas(MUTED),
                        None,
                    );
                }
            }
            line(
                &mut rows,
                "─".repeat(sheet),
                sheet,
                Style::on_canvas(RULE),
                None,
            );
            judge_rows(&mut SheetRows {
                rows: &mut rows,
                width: sheet,
            });
        }
        if include_start {
            let ready = problems.is_empty() && self.start_problem.is_none();
            setup_layout::start_button(
                &mut rows,
                sheet,
                self.focus == Control::Start,
                false,
                ready,
            );
        }

        let visible_problems = if self.problems_open { problems } else { &[] };
        if self.start_problem.is_some() || !visible_problems.is_empty() {
            let warning = PROBLEM_INK.bold();
            rows.push(Vec::new());
            wrapped(&mut rows, "Run did not start", sheet, warning, None);
            for problem in self.start_problem.iter().chain(visible_problems) {
                wrapped(&mut rows, &format!("• {problem}"), sheet, warning, None);
            }
            rows.push(Vec::new());
        }

        rows
    }

    fn editor_rows(&mut self, rows: &mut Rows, sheet: usize, visible: usize) {
        if visible == 0 {
            self.viewport.draft_visible = 0;
            return;
        }
        let logical_lines = 1 + self
            .draft
            .text
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
        let folio_width = if sheet >= 24 {
            (logical_lines.ilog10() as usize + 2).max(4)
        } else {
            0
        };
        let inset = (folio_width + 2).min(sheet.saturating_sub(1));
        self.viewport.draft_left = inset;
        self.viewport.draft_visible = visible;
        let inner = sheet.saturating_sub(inset + 2).max(1);
        let columns = inner.saturating_sub(1).max(1);
        let content_rows = layout(&self.draft.text, columns);
        if self.draft_scrolled && self.viewport.draft_columns != columns {
            let previous = layout(&self.draft.text, self.viewport.draft_columns);
            if let Some(anchor) = previous.get(self.viewport.draft_offset) {
                self.viewport.draft_offset =
                    locate(&self.draft.text, &content_rows, anchor.start).0;
            }
        }
        self.viewport.draft_columns = columns;
        let focused = self.focus == Control::Draft;
        let placeholder = self.draft.text.is_empty();
        let placeholder_rows = placeholder.then(|| {
            let full = "Type or paste your text here.";
            let text = if inner >= width(full) {
                full
            } else {
                "Type or paste text"
            };
            wrap(text, inner)
        });
        let (cursor_row, cursor_column) = if placeholder {
            (0, 0)
        } else {
            locate(&self.draft.text, &content_rows, self.draft.cursor)
        };
        let last_offset = content_rows.len().saturating_sub(visible);
        self.viewport.draft_offset = if placeholder {
            0
        } else if self.draft_scrolled {
            self.viewport.draft_offset.min(last_offset)
        } else {
            super::reveal(
                self.viewport.draft_offset,
                cursor_row..cursor_row + 1,
                visible,
            )
            .min(last_offset)
        };
        let selection = self.draft.selection();
        let offset = self.viewport.draft_offset;
        let scrollbar = (sheet >= 8 && content_rows.len() > visible)
            .then(|| ScrollThumb::new(visible, content_rows.len(), offset));
        let text = &self.draft.text;
        let mut line_number = 1 + text[..content_rows[offset].start]
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count();
        for number in offset..offset + visible {
            let mut row = vec![Fragment::new(
                "",
                0,
                sheet,
                PAPER_STYLE,
                Some(Control::Draft),
            )];
            if folio_width > 0
                && let Some(range) = content_rows.get(number)
            {
                let starts_line = range.start == 0 || text.as_bytes()[range.start - 1] == b'\n';
                if starts_line {
                    let label = format!("{line_number:>folio_width$}");
                    row.push(Fragment::new(label, 0, folio_width, PAPER_NOTE, None));
                }
                if text.as_bytes().get(range.end) == Some(&b'\n') {
                    line_number += 1;
                }
            }
            if let Some(placeholder_rows) = &placeholder_rows {
                if let Some(text) = placeholder_rows.get(number) {
                    row.push(Fragment::new(
                        text,
                        inset,
                        width(text).min(inner),
                        setup_layout::EDITOR_PLACEHOLDER,
                        None,
                    ));
                    if focused && number == 0 && inner > 0 {
                        row.push(Fragment::new(
                            "T",
                            inset,
                            1,
                            setup_layout::EDITOR_CARET,
                            None,
                        ));
                    }
                } else {
                    row.push(Fragment::new(
                        "",
                        inset,
                        inner,
                        setup_layout::EDITOR_TEXT,
                        None,
                    ));
                }
            } else {
                let content = content_rows.get(number);
                let style = if focused && number == cursor_row {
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
                row.push(Fragment::new(text, inset, text_width, style, None));
                if text_width < inner {
                    row.push(Fragment::new(
                        "",
                        inset + text_width,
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
                            inset + column,
                            width(selected).min(inner.saturating_sub(column)),
                            setup_layout::EDITOR_SELECTION,
                            None,
                        ));
                    }
                }
                if focused && number == cursor_row && cursor_column < inner {
                    let glyph = self.draft.text[self.draft.cursor..]
                        .graphemes(true)
                        .next()
                        .filter(|&g| !g.ends_with('\n'))
                        .unwrap_or(" ");
                    row.push(Fragment::new(
                        glyph,
                        inset + cursor_column,
                        width(glyph).max(1).min(inner - cursor_column),
                        setup_layout::EDITOR_CARET,
                        None,
                    ));
                }
            }
            if let Some(scrollbar) = &scrollbar {
                let (glyph, style) = match scrollbar.row(number - offset) {
                    ScrollRow::Track => ("│", Style::new(PAPER_RULE, PAPER)),
                    _ => ("┃", PAPER_NOTE),
                };
                row.push(Fragment::new(glyph, sheet - 2, 1, style, None));
            }
            rows.push(row);
        }
    }

    fn writer_rows(&mut self, rows: &mut Rows, width: usize, body_height: usize) {
        let first = rows.len();
        let indent = 2.min(width.saturating_sub(1) / 2);
        let w = width - indent;
        let mut sheet = SheetRows { rows, width: w };
        sheet.rows.push(Vec::new());

        let n = self.team.len();
        if n == 0 {
            wrapped(
                sheet.rows,
                "Add at least one writer before starting a run.",
                w,
                Style::on_canvas(MUTED),
                None,
            );
        } else {
            self.writer_table(&mut sheet, body_height);
        }
        sheet.rows.push(Vec::new());
        writer_buttons(
            sheet.rows,
            &[
                ("Add writer", Control::Add, true),
                ("Test team", Control::Test, n > 0 || self.fallback.is_some()),
                ("Set price", Control::Price, n > 0),
                ("Remove", Control::Remove, n > 0),
            ],
            w,
            if w >= 56 {
                4
            } else if w >= 26 {
                2
            } else {
                1
            },
            n == 0,
        );
        sheet.rows.push(Vec::new());
        if n > 0 || self.fallback.is_some() {
            sheet.wrapped(
                "Test team sends a sample to each writer. Providers may charge for the calls.",
                Style::on_canvas(MUTED),
            );
            sheet.rows.push(Vec::new());
        }
        sheet.line("Fallback writer (optional)", NORMAL.bold());
        sheet.wrapped(
            "After two rounds without improvement, this writer can try a single sentence.",
            Style::on_canvas(MUTED),
        );
        if let Some(member) = &self.fallback {
            effort_row(&mut sheet, member, Control::EffortFallback, false);
            self.member_details(&mut sheet, member);
        } else {
            sheet.line("Off", NORMAL);
        }
        buttons(
            sheet.rows,
            &[
                ("Choose writer", Control::PickFallback),
                ("Set price", Control::PriceFallback),
                ("Clear", Control::ClearFallback),
            ],
            w,
            29,
            self.fallback.is_some(),
        );
        sheet.rows.push(Vec::new());
        sheet.line("─".repeat(w), Style::on_canvas(RULE));
        judge_rows(&mut sheet);
        sheet.rows.push(Vec::new());
        sheet.control(
            collapse(self.providers_open, "Providers and sign-in"),
            NORMAL,
            Control::Providers,
        );
        if self.providers_open {
            sheet.wrapped("Use Test team to check the selected models and get sign-in instructions if needed.", NORMAL);
            for provider in providers::PROVIDERS {
                sheet.rows.push(Vec::new());
                sheet.wrapped(
                    &format!("{} · {}", provider.label, provider.connection_label()),
                    NORMAL.bold(),
                );
                if provider.id == providers::OPENROUTER {
                    sheet.wrapped("The judge needs an OpenRouter API key.", NORMAL);
                }
                if provider.show_connection_help() {
                    sheet.wrapped(&provider.connection_help(), NORMAL);
                }
                let billing = match provider.billing {
                    "reported" => "The provider reports the cost of each call.",
                    "metered" => "Set token prices to track spending.",
                    "external" => {
                        "Usage follows your CLI account and is outside the cost estimate."
                    }
                    "local" => "Runs on this computer.",
                    _ => "The provider uses a subscription plan.",
                };
                sheet.wrapped(billing, NORMAL);
            }
        }
        for fragment in sheet.rows[first..].iter_mut().flatten() {
            fragment.x += indent;
        }
    }

    fn writer_table(&mut self, sheet: &mut SheetRows<'_>, body_height: usize) {
        let n = self.team.len();
        let focused = self.focus == Control::Team;
        let table_width = sheet.width.saturating_sub(1);
        let digits = n.to_string().len();
        let slot_width = (digits + 3).min(table_width);
        let after_slot = table_width - slot_width;
        let state_width = if after_slot >= 21 {
            (after_slot / 3).clamp(8, 12)
        } else {
            0
        };
        let model_width = after_slot - state_width;
        let names = providers::writer_names(self.team.iter().map(Member::spec));
        let state_of = |member: &Member| {
            if needs_connection(member) {
                (
                    if state_width >= 12 {
                        "Setup needed"
                    } else {
                        "Setup"
                    },
                    true,
                )
            } else if member.reasoning_effort_problem().is_some() {
                (
                    if state_width >= 10 {
                        "Fix effort"
                    } else {
                        "Effort!"
                    },
                    true,
                )
            } else if member.billing() == "unpriced" {
                (
                    if state_width >= 12 {
                        "Price needed"
                    } else {
                        "No price"
                    },
                    true,
                )
            } else {
                (
                    self.writer_status
                        .get(&member.spec())
                        .map_or("Untested", |status| {
                            status.lines().next().unwrap_or("Untested")
                        }),
                    false,
                )
            }
        };
        let style = super::terminal::table_header(focused);
        sheet.rows.push(writer_cells(
            [
                (" #", slot_width, style),
                ("Model", model_width, style),
                ("Status", state_width, style),
            ],
            None,
        ));
        let visible = body_height.saturating_sub(4).clamp(1, 11);
        self.viewport.team_offset = super::reveal(
            self.viewport.team_offset,
            self.team_row..self.team_row + 1,
            visible,
        )
        .min(n.saturating_sub(visible));
        for (i, member) in self
            .team
            .iter()
            .enumerate()
            .skip(self.viewport.team_offset)
            .take(visible)
        {
            let (status, warn) = state_of(member);
            let selected = i == self.team_row;
            let style = super::terminal::table_row(i, self.team_row, focused);
            let state_style = if warn && !(selected && focused) {
                Style::new(AMBER, style.bg)
            } else {
                style
            };
            let marker = if selected { "›" } else { " " };
            let slot = format!("{marker}{:>digits$}  ", i + 1);
            let model = writer_label(
                member,
                &names[&member.spec()],
                model_width.saturating_sub(1),
            );
            sheet.rows.push(writer_cells(
                [
                    (&slot, slot_width, style),
                    (&model, model_width, style),
                    (status, state_width, state_style),
                ],
                Some(i),
            ));
        }
        if let Some(member) = self.team.get(self.team_row) {
            sheet.rows.push(Vec::new());
            effort_row(sheet, member, Control::Effort, focused);
            self.member_details(sheet, member);
        }
    }

    fn member_details(&self, sheet: &mut SheetRows<'_>, member: &Member) {
        let spec = member.spec();
        let provider = providers::provider(&member.provider);
        let label = provider.map_or(member.provider.as_str(), |p| p.label);
        let mut detail = format!("{spec}\n{label} · {}", price_text(member));
        if let Some(problem) = provider.and_then(|p| p.setup_problem()) {
            detail += &format!("\n{problem}");
        }
        if let Some(status) = self.writer_status.get(&spec) {
            detail.push('\n');
            detail.push_str(status);
        }
        let (first, rest) = detail.split_once('\n').unwrap();
        sheet.wrapped(first, NORMAL.bold());
        sheet.wrapped(rest, Style::on_canvas(MUTED));
        if member.reasoning_effort_problem().is_some() {
            sheet.wrapped(
                "Review the saved effort or choose Default.",
                Style::on_canvas(AMBER),
            );
        }
    }
}

pub use crate::preservation::word_count;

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
        "external" => "CLI charges are outside the cost estimate".into(),
        "local" => "Local model".into(),
        "reported" => "Provider reports the cost of each call".into(),
        "unmetered" => "Provider can charge. The app leaves this cost out.".into(),
        _ => "Price needed. Choose Set price.".into(),
    }
}

fn needs_connection(member: &Member) -> bool {
    providers::provider(&member.provider).is_none_or(|p| !p.ready())
}

fn paper_row(sheet: usize, label: &str, style: Style, hint: &str) -> Vec<Fragment> {
    let margin = usize::from(sheet >= 7) * 2;
    let len = width(label).min(sheet.saturating_sub(margin));
    let mut row = vec![
        Fragment::new("", 0, sheet, PAPER_STYLE, None),
        Fragment::new(label, margin, len, style, None),
    ];
    let hint_width = width(hint);
    if !hint.is_empty() && sheet >= margin * 2 + len + hint_width + 2 {
        row.push(Fragment::new(
            hint,
            sheet - margin - hint_width,
            hint_width,
            PAPER_NOTE,
            None,
        ));
    }
    row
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

struct SheetRows<'a> {
    rows: &'a mut Rows,
    width: usize,
}

impl SheetRows<'_> {
    fn line(&mut self, text: impl Into<String>, style: Style) {
        line(self.rows, text, self.width, style, None);
    }

    fn control(&mut self, text: impl Into<String>, style: Style, control: Control) {
        line(self.rows, text, self.width, style, Some(control));
    }

    fn wrapped(&mut self, text: &str, style: Style) {
        wrapped(self.rows, text, self.width, style, None);
    }
}

fn judge_rows(sheet: &mut SheetRows<'_>) {
    sheet.wrapped("Judge · TypeSafe Jev", NORMAL.bold());
    let has_key = providers::provider(providers::OPENROUTER)
        .and_then(|provider| provider.key())
        .is_some();
    let (label, ink) = if has_key {
        ("OpenRouter key found", MUTED)
    } else {
        ("OpenRouter key needed", AMBER)
    };
    sheet.wrapped(label, Style::on_canvas(ink));
}

pub(super) fn effort_unknown(member: &Member) -> bool {
    matches!(
        member.provider.as_str(),
        providers::OPENROUTER | "opencode-go" | "ollama"
    ) && !member.reasoning_capabilities_known()
}

fn effort_row(sheet: &mut SheetRows<'_>, member: &Member, control: Control, enter: bool) {
    let editable =
        member.reasoning_effort.is_some() || !member.reasoning_effort_options().is_empty();
    let check = !editable && effort_unknown(member);
    let level = member
        .reasoning_effort
        .map_or("Default", |effort| effort.label());
    let action = match (editable, check) {
        (true, _) => "Edit effort",
        (false, true) => "Check effort",
        _ => "Effort",
    };
    let hint = if enter && (editable || check) {
        "Enter "
    } else {
        ""
    };
    let mut label = format!("{hint}{action} · {level}");
    if width(&label) > sheet.width {
        label = if check {
            format!("{hint}{action}")
        } else {
            format!("{hint}Effort · {level}")
        };
    }
    let style = if editable || check {
        let ink = if member.reasoning_effort_problem().is_some() {
            AMBER
        } else {
            MINT
        };
        Style::new(ink, FOCUS).bold()
    } else {
        Style::on_canvas(MUTED)
    };
    wrapped(
        sheet.rows,
        &label,
        sheet.width,
        style,
        (editable || check).then_some(control),
    );
}

fn collapse(expanded: bool, title: &str) -> String {
    format!(" {} {title}", if expanded { "▾" } else { "▸" })
}

fn writer_cells(cells: [(&str, usize, Style); 3], index: Option<usize>) -> Vec<Fragment> {
    let control = index.map(|_| Control::Team);
    let mut spans = Vec::new();
    let mut x = 0;
    for (label, cell_width, ink) in cells {
        if cell_width > 0 {
            let text = super::picker::ellipsis(label, cell_width);
            let mut fragment = Fragment::new(text, x, cell_width, ink, control);
            if x == 0 {
                fragment.writer_row = index;
            }
            spans.push(fragment);
            x += cell_width;
        }
    }
    spans
}

fn writer_label(member: &Member, label: &str, columns: usize) -> String {
    if width(label) <= columns {
        return label.to_owned();
    }
    if let Some((owner, model)) = member.model.rsplit_once('/')
        && label.starts_with(&format!("{}:", member.provider))
        && columns >= 10
    {
        let owner_columns = columns / 3;
        let owner = if width(owner) > owner_columns {
            format!("…{}", cell_suffix(owner, owner_columns - 1))
        } else {
            owner.to_owned()
        };
        return format!(
            "{owner}/{}",
            model_ellipsis(model, columns - width(&owner) - 1)
        );
    }
    model_ellipsis(label, columns)
}

fn model_ellipsis(value: &str, columns: usize) -> String {
    if width(value) <= columns {
        return value.to_owned();
    }
    if columns < 4 {
        return super::picker::ellipsis(value, columns);
    }
    let head = super::terminal::cell_prefix(value, (columns - 1) / 2);
    let tail = cell_suffix(value, columns - width(head) - 1);
    format!("{head}…{tail}")
}

fn cell_suffix(value: &str, columns: usize) -> &str {
    let mut start = value.len();
    let mut used = 0;
    for (index, grapheme) in value.grapheme_indices(true).rev() {
        used += width(grapheme);
        if used > columns {
            break;
        }
        start = index;
    }
    &value[start..]
}

fn writer_buttons(
    rows: &mut Rows,
    items: &[(&str, Control, bool)],
    width: usize,
    columns: usize,
    needs_team: bool,
) {
    let available = width.saturating_sub(columns);
    for (index, group) in items.chunks(columns).enumerate() {
        if index > 0 {
            rows.push(Vec::new());
        }
        let mut row = Vec::new();
        for (column, &(label, control, enabled)) in group.iter().enumerate() {
            let x = column * available / columns + column;
            let button_width = (column + 1) * available / columns - x + column;
            let primary = control == Control::Add && needs_team;
            let fg = if !enabled { MUTED } else { LIGHT };
            let bg = if primary && enabled { FOCUS } else { SURFACE };
            let label = super::picker::ellipsis(&format!(" {label} "), button_width);
            let label_width = super::terminal::width(&label);
            row.push(Fragment::new(
                "",
                x,
                button_width,
                Style::new(Color::Reset, bg),
                enabled.then_some(control),
            ));
            let start = x + button_width.saturating_sub(label_width) / 2;
            row.push(Fragment::new(
                label,
                start,
                label_width,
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
    let vertical = width < horizontal_at;
    let mut x = 0;
    let mut row = Vec::new();
    for &(label, control) in items {
        let enabled = control == Control::PickFallback || has_fallback;
        let fg = if enabled { LIGHT } else { MUTED };
        let style = Style::new(fg, SURFACE);
        let label = format!(" {label} ");
        let columns = super::terminal::width(&label);
        row.push(Fragment::new(
            label,
            x,
            columns.min(width.saturating_sub(x)),
            style,
            enabled.then_some(control),
        ));
        if vertical {
            rows.push(std::mem::take(&mut row));
        } else {
            x += columns + 1;
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_settings_keep_the_requested_academic_profile() {
        let setup = Setup::new(json!({"team": [], "profile": "academic"}), "A draft");
        assert_eq!(setup.settings()["profile"], "academic");
    }

    use crossterm::event::KeyModifiers;

    fn writer(in_price: f64, out_price: f64) -> Member {
        Member::from_spec("groq:fixture/test-only").with_price(
            Some(in_price),
            Some(out_price),
            false,
        )
    }

    #[test]
    fn main_menu_shows_the_editor_team_and_start_button() {
        for (width, height) in [(120, 40), (80, 24), (30, 16), (24, 12)] {
            let mut setup = Setup::new(json!({"team": []}), "");
            let mut frame = Frame::new(width, height);
            setup.render(&mut frame, 1.0);
            assert_eq!(
                setup.controls,
                [Control::Draft, Control::Writers, Control::Start]
            );
            for control in &setup.controls {
                assert!(setup.hits.iter().any(|(hit, _, _)| hit == control));
            }
            setup.tab(false);
            assert_eq!(setup.focus, Control::Writers);
            setup.toggle(Control::Writers);
            setup.render(&mut frame, 1.0);
            assert!(setup.controls.contains(&Control::Add));
            setup.toggle(Control::Writers);
            setup.render(&mut frame, 1.0);
            setup.tab(false);
            assert_eq!(setup.focus, Control::Start);
        }
    }

    #[test]
    fn selected_writer_stays_visible_when_moving_and_resizing() {
        let team: Vec<_> = (0..16)
            .map(|index| Member::from_spec(&format!("groq:fixture/writer-{index}")))
            .collect();
        let mut setup = Setup::new(json!({"team": team}), "");
        setup.toggle(Control::Writers);
        setup.select(Control::Team);
        setup.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        let mut frame = Frame::new(80, 60);
        setup.render(&mut frame, 1.0);
        assert_eq!(setup.writer_hits.first().map(|&(_, index)| index), Some(5));
        assert!(setup.writer_hits.iter().any(|&(_, index)| index == 15));

        let mut narrow = Frame::new(24, 8);
        setup.render(&mut narrow, 1.0);
        assert!(setup.writer_hits.iter().any(|&(_, index)| index == 15));

        setup.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        setup.render(&mut narrow, 1.0);
        assert_eq!(setup.viewport.team_offset, 0);
        assert_eq!(setup.writer_hits.first().map(|&(_, index)| index), Some(0));
    }

    #[test]
    fn compact_table_distinguishes_model_owners_and_keeps_the_selected_effort_action_visible() {
        let team = [
            Member::from_spec("openrouter:same-organization-x/identical-extended-prefix-one"),
            Member::from_spec("openrouter:same-organization-y/identical-extended-prefix-one"),
        ];
        let names = providers::writer_names(team.iter().map(Member::spec));
        for columns in [10, 13, 19, 25] {
            let x = writer_label(&team[0], &names[&team[0].spec()], columns);
            let y = writer_label(&team[1], &names[&team[1].spec()], columns);
            assert_ne!(x, y);
            assert!(width(&x) <= columns && width(&y) <= columns);
        }
        let mut setup = Setup::new(json!({ "team": team }), "A draft");
        setup.team[1].reasoning_effort = Some(providers::ReasoningEffort::Low);
        setup.toggle(Control::Writers);
        setup.select(Control::Team);
        setup.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        for (columns, lines) in [(132, 30), (108, 31), (44, 12), (27, 8)] {
            setup.render(&mut Frame::new(columns, lines), 1.0);
            assert_eq!(setup.team_row, 1);
            let row = setup
                .writer_hits
                .iter()
                .find(|&&(_, index)| index == 1)
                .unwrap()
                .0;
            assert!(setup.hits.iter().any(|(control, y, span)| {
                *control == Control::Effort && *y > row && !span.is_empty()
            }));
        }
    }

    #[test]
    fn resizing_preserves_the_draft_caret_and_start_button_focus() {
        let mut setup = Setup::new(json!({"team": []}), "");
        setup.paste_draft(&"界 café 👩🏽‍💻\n".repeat(20));
        setup.render(&mut Frame::new(100, 40), 1.0);

        let mut compact = Frame::new(24, 8);
        setup.render(&mut compact, 1.0);
        let rows = setup.stacked_rows(setup_layout::sheet_width(24), 24, 8, &[]);
        let caret_row = rows
            .iter()
            .position(|row| {
                row.iter()
                    .any(|item| item.style == setup_layout::EDITOR_CARET)
            })
            .unwrap();
        let top = setup.viewport.offset;
        assert!((top..top + 8).contains(&caret_row));
        setup.select(Control::Start);
        let mut compact = Frame::new(24, 8);
        setup.render(&mut compact, 1.0);
        assert!(
            setup
                .hits
                .iter()
                .any(|&(control, _, _)| control == Control::Start)
        );
    }

    #[test]
    fn writing_desk_preserves_the_logical_caret_and_resumes_setup_navigation() {
        let mut setup = Setup::new(json!({"team": []}), "");
        setup.paste_draft("Draft\n\n");
        setup.paste_draft(&"wide 界 and 👩🏽‍💻 ".repeat(30));
        setup.render(&mut Frame::new(108, 31), 1.0);
        setup.select(Control::Writers);
        setup.toggle_writing_mode();
        assert_eq!(setup.focus, Control::Draft);
        let position = setup.draft.cursor_position();
        assert_eq!(position, (3, 391));
        let text = setup.draft.text.clone();
        for (width, height) in [(150, 32), (44, 12), (16, 3), (140, 32)] {
            setup.render(&mut Frame::new(width, height), 1.0);
            let columns = setup.viewport.draft_columns;
            assert_eq!(setup.draft.cursor_position(), position);
            assert!(columns <= 78);
            assert!(
                setup
                    .hits
                    .iter()
                    .all(|&(control, _, _)| control == Control::Draft)
            );
            let lines = layout(&setup.draft.text, columns);
            let caret_row = locate(&setup.draft.text, &lines, setup.draft.cursor).0;
            let top = setup.viewport.draft_offset;
            assert!((top..top + setup.viewport.draft_visible).contains(&caret_row));
        }
        assert_eq!(setup.draft.text, text);
        assert!(setup.exit_writing_mode());
        assert!(!setup.exit_writing_mode());
        assert_eq!(setup.focus, Control::Writers);

        setup.toggle_writing_mode();
        setup.tab(true);
        assert_eq!(setup.focus, Control::Start);
        setup.toggle_writing_mode();
        setup.tab(false);
        assert_eq!(setup.focus, Control::Writers);
    }

    #[test]
    fn enlarging_setup_recovers_the_entire_draft_when_it_fits() {
        let mut setup = Setup::new(json!({"team": []}), "");
        setup.paste_draft(&"One example paragraph fits in a wider editor. ".repeat(12));
        setup.render(&mut Frame::new(24, 8), 1.0);
        assert!(setup.viewport.draft_offset > 0);
        setup.render(&mut Frame::new(100, 40), 1.0);
        assert_eq!(setup.viewport.draft_offset, 0);
    }

    #[test]
    fn clicking_and_dragging_selects_the_whole_visible_emoji() {
        let emoji = "👩🏽‍💻";
        let mut setup = Setup::new(json!({"team": []}), &format!("a{emoji}b"));
        let width = 40;
        setup.render(&mut Frame::new(width, 18), 1.0);
        let x = setup.viewport.draft_left;
        let y = setup.viewport.draft_top;
        assert!(setup.pointer(MouseEventKind::Down(MouseButton::Left), x + 2, y, width));
        assert_eq!(setup.draft.cursor, 1);
        assert!(setup.pointer(MouseEventKind::Drag(MouseButton::Left), x + 3, y, width));
        assert_eq!(setup.draft.selected_text(), Some(emoji));
    }

    #[test]
    fn desk_pins_start_in_a_separate_rail_while_the_writer_panel_scrolls() {
        let team: Vec<_> = (0..16)
            .map(|index| Member::from_spec(&format!("groq:fixture/writer-{index}")))
            .collect();
        let mut setup = Setup::new(json!({"team": team}), "");
        let render = |setup: &mut Setup| {
            setup.render(&mut Frame::new(108, 24), 1.0);
            setup
                .hits
                .iter()
                .find(|hit| hit.0 == Control::Start)
                .cloned()
                .unwrap()
        };
        let start = render(&mut setup);
        assert!(
            setup
                .hits
                .iter()
                .filter(|hit| hit.0 == Control::Draft)
                .all(|hit| hit.2.end < start.2.start)
        );
        setup.paste_draft(&"A line in a long draft.\n".repeat(80));
        setup.toggle(Control::Writers);
        setup.select(Control::Team);
        setup.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        assert_eq!(render(&mut setup), start);
        assert!(setup.writer_hits.iter().any(|&(_, index)| index == 15));
    }

    #[test]
    fn removing_an_action_restores_focus_to_its_replacement() {
        let member = writer(0.004, 0.044);
        let mut setup = Setup::new(
            json!({"team": [member.clone()], "escalate": member}),
            "Draft",
        );
        setup.toggle(Control::Writers);
        setup.select(Control::Remove);
        setup.team.clear();
        setup.render(&mut Frame::new(108, 24), 1.0);
        assert_eq!(setup.focus, Control::Add);
        assert!(setup.hits.iter().any(|hit| hit.0 == Control::Add));

        setup.select(Control::ClearFallback);
        setup.set_fallback(None);
        setup.render(&mut Frame::new(44, 12), 1.0);
        assert_eq!(setup.focus, Control::PickFallback);
        assert!(setup.hits.iter().any(|hit| hit.0 == Control::PickFallback));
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
    fn reasoning_updates_duplicate_writers_and_fallback_and_clears_stale_check() {
        use providers::ReasoningEffort::High;

        let member = Member::from_spec("groq:openai/gpt-oss-120b");
        let other = Member::from_spec("groq:openai/gpt-oss-20b");
        let mut setup = Setup::new(
            json!({"team": [member.clone(), member.clone(), other.clone()], "escalate": member}),
            "",
        );
        let spec = member.spec();
        setup
            .writer_status
            .insert(spec.clone(), "Test passed".into());
        setup.set_reasoning_effort(&spec, None);
        assert_eq!(setup.writer_status[&spec], "Test passed");
        setup.set_reasoning_effort(&spec, Some(High));
        assert!(!setup.writer_status.contains_key(&spec));
        assert_eq!(setup.team[0].reasoning_effort, Some(High));
        assert_eq!(setup.team[0], setup.team[1]);
        assert_eq!(setup.fallback.as_ref(), setup.team.first());
        assert_eq!(setup.team[2], other);
        let catalog_model = serde_json::from_value(json!({
            "provider": member.provider, "id": member.model, "name": "Fixture writer",
            "reasoning_capabilities": {"efforts": ["high"]},
        }))
        .unwrap();
        setup.writer_status.insert(spec.clone(), "Testing".into());
        assert!(setup.update_model_reasoning(&catalog_model));
        assert!(!setup.writer_status.contains_key(&spec));
        setup.pick_models(vec![catalog_model], false);
        assert_eq!(setup.team[3], setup.team[0]);
        assert_eq!(setup.fallback.as_ref(), setup.team.first());
        assert_eq!(setup.team[0].reasoning_effort, Some(High));
        setup.set_reasoning_effort(&spec, None);
        assert!(
            setup.settings()["escalate"]
                .get("reasoning_effort")
                .is_none()
        );
    }

    #[test]
    fn team_price_uses_six_significant_digits() {
        assert_eq!(general_price(0.1), "0.1");
        assert_eq!(general_price(0.0001), "0.0001");
        assert_eq!(general_price(0.000001), "1e-06");
        assert_eq!(general_price(1_234_567.0), "1.23457e+06");
    }
}
