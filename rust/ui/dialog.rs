//! File, writer-price, and action dialogs.

use super::edit::{Editor, input_start};
use super::terminal::CARET_INTERVAL;
use super::terminal::{
    AMBER, BACKGROUND, FOCUS, Frame, INK, LIGHT, MINT, MUTED, PAPER, PAPER_MUTED, PAPER_RULE, RULE,
    SURFACE, Style, blend_color, centered_box, rgb, width,
};
use crate::observe::wrap_terminal;
use crate::providers::Member;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEventKind};
use crossterm::style::Color;
use std::{io, path::PathBuf, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

const OPEN_INSTRUCTIONS: &str =
    "Enter the path of a plain text or Markdown file. The file replaces the text in the editor.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ModalSurface {
    Guide,
    GuideTopic(usize),
    Prompt,
    PromptHelp,
    Picker,
    PickerMenu(&'static str),
    PickerReading(&'static str),
    Menu,
}

pub(super) fn modal_heading(ink: Color, canvas: Color, progress: f32) -> Style {
    let accent = if canvas == PAPER {
        rgb(0, 94, 82)
    } else {
        MINT
    };
    Style::new(blend_color(accent, ink, progress), canvas).bold()
}

pub enum PromptKind {
    Open,
    Save,
    Price(String),
}

pub struct Prompt {
    pub kind: PromptKind,
    pub value: Editor,
    title: &'static str,
    compact_title: &'static str,
    instructions: String,
    hint: String,
    placeholder: &'static str,
    submit: &'static str,
    focus: usize,
    reading: bool,
    scroll: usize,
    hint_scroll: usize,
    has_error: bool,
    caret_next: Instant,
    caret_visible: bool,
}

pub enum PromptAction {
    None,
    Submit,
    Close,
}

impl Prompt {
    pub(super) fn modal_surface(&self) -> ModalSurface {
        if self.reading {
            ModalSurface::PromptHelp
        } else {
            ModalSurface::Prompt
        }
    }

    pub fn focused_editor(&mut self) -> Option<&mut Editor> {
        (!self.reading && self.focus == 0).then(|| {
            self.restart_caret();
            &mut self.value
        })
    }

    pub fn open() -> Self {
        Self::new(
            PromptKind::Open,
            "Open a text file",
            "Open text file",
            OPEN_INSTRUCTIONS.to_owned(),
            String::new(),
            "File path",
            "Open",
        )
    }

    pub fn save(value: String) -> Self {
        Self::new(
            PromptKind::Save,
            "Save result",
            "Save result",
            "Enter a name or path. Relative paths start in the folder where you launched deslop."
                .to_owned(),
            value,
            "File name or path",
            "Save",
        )
    }

    pub fn price(member: &Member) -> Self {
        let spec = member.spec();
        let value = if member.unmetered {
            "skip".to_owned()
        } else if let (Some(a), Some(b)) = (member.price_in, member.price_out) {
            format!(
                "{},{}",
                super::setup::general_price(a),
                super::setup::general_price(b)
            )
        } else {
            String::new()
        };
        let hint = format!(
            "US dollars per million tokens. Enter input price, then output price. Example 0.10,0.50.\nType free to record zero cost or skip to leave the cost out of app totals. Your provider can still charge.\nModel {spec}"
        );
        Self::new(
            PromptKind::Price(spec),
            "Set model price",
            "Model price",
            hint,
            value,
            "0.10,0.50 or free or skip",
            "Save",
        )
    }

    fn new(
        kind: PromptKind,
        title: &'static str,
        compact_title: &'static str,
        instructions: String,
        value: String,
        placeholder: &'static str,
        submit: &'static str,
    ) -> Self {
        let mut value = Editor::at_end(value);
        value.select_all();
        Self {
            kind,
            value,
            title,
            compact_title,
            hint: instructions.clone(),
            instructions,
            placeholder,
            submit,
            focus: 0,
            reading: false,
            scroll: 0,
            hint_scroll: 0,
            has_error: false,
            caret_next: Instant::now() + CARET_INTERVAL,
            caret_visible: true,
        }
    }

    fn restart_caret(&mut self) {
        self.caret_next = Instant::now() + CARET_INTERVAL;
        self.caret_visible = true;
    }

    pub fn error(&mut self, title: &'static str, message: &str) {
        self.compact_title = title;
        self.hint = format!("{message}\n{}", self.instructions);
        self.hint_scroll = 0;
        self.focus = 0;
        self.has_error = true;
        self.restart_caret();
    }

    pub fn key(&mut self, key: KeyEvent, width: usize, height: usize) -> PromptAction {
        if self.reading {
            let viewport = reading_layout(width, height, &self.hint)
                .0
                .body_height()
                .max(1);
            if key.code == KeyCode::Esc {
                self.reading = false;
                self.restart_caret();
            } else {
                self.scroll = super::navigate(self.scroll, key.code, viewport, usize::MAX);
            }
            return PromptAction::None;
        }
        let geometry = self.geometry(width, height);
        let buttons = self.buttons(&geometry);
        let focusable = self.focusable(&geometry, &buttons);
        if !focusable.contains(&self.focus) {
            self.focus = 0;
        }
        match key.code {
            KeyCode::Esc => return PromptAction::Close,
            KeyCode::Enter if self.focus == 2 => return PromptAction::Close,
            KeyCode::Enter if self.focus != 3 => return PromptAction::Submit,
            KeyCode::F(1) | KeyCode::Enter => {
                self.reading = true;
                self.scroll = 0;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let current = focusable
                    .iter()
                    .position(|&field| field == self.focus)
                    .unwrap_or(0);
                let step = if key.code == KeyCode::Tab {
                    1
                } else {
                    focusable.len() - 1
                };
                self.focus = focusable[(current + step) % focusable.len()];
                if self.focus == 0 {
                    self.value.select_all();
                    self.restart_caret();
                }
            }
            KeyCode::Up if self.focus == 3 => self.hint_scroll = self.hint_scroll.saturating_sub(1),
            KeyCode::Down if self.focus == 3 => {
                self.hint_scroll = self.hint_scroll.saturating_add(1)
            }
            _ if self.focus == 0 => {
                self.value.handle(key, false, usize::MAX);
                self.restart_caret();
            }
            _ => {}
        }
        PromptAction::None
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> PromptAction {
        if self.reading {
            if reading_close_hit(x, y, width, height, &self.hint) {
                self.reading = false;
                self.restart_caret();
            }
            return PromptAction::None;
        }
        let g = self.geometry(width, height);
        if g.height >= 3
            && y == g.title_row()
            && let Some(column) = self.help_column(&g)
            && (column..column + width_of_help()).contains(&x)
        {
            self.reading = true;
            self.scroll = 0;
        }
        if g.height >= 2 && y == g.button_row() {
            let buttons = self.buttons(&g);
            let start = g.x();
            if (start..start + buttons.submit_w).contains(&x) {
                return PromptAction::Submit;
            }
            let cancel = start + buttons.submit_w + 1;
            if (cancel..cancel + buttons.cancel_w).contains(&x) {
                return PromptAction::Close;
            }
        }
        PromptAction::None
    }

    pub fn pointer(
        &mut self,
        kind: MouseEventKind,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> bool {
        if self.reading {
            return false;
        }
        let g = self.geometry(width, height);
        let inset = g.input_inset();
        let shown = g.inner().saturating_sub(2 * inset);
        if kind == MouseEventKind::Down(MouseButton::Left) {
            if y != g.input_row() || !(g.x()..g.x() + g.inner()).contains(&x) {
                return false;
            }
            self.focus = 0;
        }
        let start = input_start(&self.value, shown);
        let offset = x.saturating_sub(g.x() + inset).min(shown);
        let target = self.value.input_target(start, offset);
        let handled = self.value.pointer(kind, target);
        if handled {
            self.restart_caret();
        }
        handled
    }

    pub fn scroll_by(&mut self, distance: isize, x: usize, y: usize, width: usize, height: usize) {
        if self.reading {
            self.scroll = self.scroll.saturating_add_signed(distance);
            return;
        }
        let g = self.geometry(width, height);
        let start = g.title_row() + 1;
        let column = g.x();
        if (start..start + g.help_rows).contains(&y) && (column..column + g.inner()).contains(&x) {
            self.hint_scroll = self.hint_scroll.saturating_add_signed(distance);
        }
    }

    fn geometry(&self, width: usize, height: usize) -> PromptGeometry {
        let compact = width < 48 || height < 10;
        let w = width.min(if compact { 52 } else { 76 });
        let inset = if compact { usize::from(w >= 32) * 2 } else { 3 };
        let base = if compact { 3 } else { 8 };
        let help_limit = height.saturating_sub(base).min(6);
        let help_lines = wrap_terminal(&self.hint, w.saturating_sub(2 * inset)).len();
        let help_rows = help_lines.min(help_limit);
        let h = (base + help_rows).min(height);
        PromptGeometry {
            left: (width - w) / 2,
            top: (height - h) / 2,
            width: w,
            height: h,
            inset,
            help_rows,
            help_lines,
            compact,
        }
    }

    fn buttons(&self, g: &PromptGeometry) -> PromptButtons {
        let inner = g.inner();
        let variants = if g.compact {
            [format!("Enter {}", self.submit), self.submit.into()]
        } else {
            [format!("Enter  {}", self.submit), self.submit.into()]
        };
        let cancel = if inner >= 26 { "Esc  Cancel" } else { "Esc" };
        let pad = if inner >= 13 { 2 } else { 0 };
        let cancel_w = if inner >= 8 { width(cancel) + pad } else { 0 };
        let right = cancel_w + usize::from(cancel_w != 0);
        let left = inner.saturating_sub(right);
        let submit = variants
            .into_iter()
            .find(|label| width(label) + pad <= left)
            .unwrap_or_else(|| self.submit.into());
        PromptButtons {
            submit_w: (width(&submit) + pad).min(left),
            cancel_w,
            submit,
            cancel,
        }
    }

    fn focusable(&self, g: &PromptGeometry, buttons: &PromptButtons) -> Vec<usize> {
        let mut fields = vec![0];
        if g.height >= 2 && buttons.submit_w != 0 {
            fields.push(1);
        }
        if g.height >= 2 && buttons.cancel_w != 0 {
            fields.push(2);
        }
        if g.help_rows > 0 && g.help_lines > g.help_rows {
            fields.push(3);
        }
        fields
    }

    fn title(&self, g: &PromptGeometry) -> &'static str {
        if self.has_error || g.compact {
            self.compact_title
        } else {
            self.title
        }
    }

    fn help_column(&self, g: &PromptGeometry) -> Option<usize> {
        let help = width_of_help();
        (g.inner() >= width(self.title(g)) + help + 2).then(|| g.x() + g.inner() - help)
    }

    pub fn render(&mut self, frame: &mut Frame, progress: f32) {
        if self.reading {
            render_reading(frame, self.title, &self.hint, &mut self.scroll, progress);
            return;
        }
        let now = Instant::now();
        if !super::reduced_motion() && self.caret_next <= now {
            self.caret_visible = !self.caret_visible;
            self.caret_next = now + CARET_INTERVAL;
        }
        frame.hide_cursor();
        let g = self.geometry(frame.width, frame.height);
        if g.width == 0 || g.height == 0 {
            return;
        }
        let buttons = self.buttons(&g);
        if !self.focusable(&g, &buttons).contains(&self.focus) {
            self.focus = 0;
            self.restart_caret();
        }
        let paper = g.width >= 40 && g.height >= 7;
        let (canvas, ink, note) = if paper {
            (PAPER, INK, PAPER_MUTED)
        } else {
            (SURFACE, LIGHT, MUTED)
        };
        frame.fill(g.left, g.top, g.width, g.height, Style::new(ink, canvas));
        let x = g.x();
        let y = g.title_row();
        let inner = g.inner();
        if g.height >= 3 {
            let title = if self.has_error && !paper {
                Style::new(AMBER, canvas).bold()
            } else {
                modal_heading(ink, canvas, progress)
            };
            frame.text(x, y, self.title(&g), inner, title);
            if let Some(column) = self.help_column(&g) {
                frame.text(
                    column,
                    y,
                    PROMPT_HELP,
                    width_of_help(),
                    Style::new(if paper { INK } else { MINT }, canvas).underline(),
                );
            }
        }

        let help = wrap_terminal(&self.hint, inner);
        self.hint_scroll = self.hint_scroll.min(help.len().saturating_sub(g.help_rows));
        let hint_bg = if self.focus == 3 { FOCUS } else { canvas };
        for (i, text) in help
            .iter()
            .skip(self.hint_scroll)
            .take(g.help_rows)
            .enumerate()
        {
            let row = y + i + 1;
            let error_line = self.has_error && i + self.hint_scroll == 0;
            let tone = if error_line && !paper {
                AMBER
            } else if self.focus == 3 {
                LIGHT
            } else {
                note
            };
            let style = if error_line {
                Style::new(tone, hint_bg).bold()
            } else {
                Style::new(tone, hint_bg)
            };
            frame.fill(x, row, inner, 1, style);
            frame.text(x, row, text.trim_end(), inner, style);
        }
        self.render_input(frame, &g, self.focus == 0);
        if g.height >= 2 {
            let row = g.button_row();
            let primary = if self.focus == 1 {
                Style::new(BACKGROUND, MINT)
            } else if paper {
                Style::new(PAPER, INK)
            } else {
                Style::new(MINT, FOCUS)
            };
            let secondary = if self.focus == 2 {
                Style::new(BACKGROUND, MINT)
            } else {
                Style::new(note, canvas)
            };
            paint_button(
                frame,
                x,
                row,
                buttons.submit_w,
                &buttons.submit,
                primary.bold(),
            );
            paint_button(
                frame,
                x + buttons.submit_w + 1,
                row,
                buttons.cancel_w,
                buttons.cancel,
                secondary,
            );
        }
    }

    fn render_input(&self, frame: &mut Frame, g: &PromptGeometry, focused: bool) {
        let x = g.x();
        let y = g.input_row();
        let inner = g.inner();
        let bg = if focused { FOCUS } else { BACKGROUND };
        let input_style = Style::new(LIGHT, bg);
        frame.fill(x, y, inner, 1, input_style);
        let inset = g.input_inset();
        if inset > 0 && focused {
            frame.text(x, y, "›", 1, Style::new(MINT, bg).bold());
        }
        let inner_x = x + inset;
        let inner_w = inner.saturating_sub(2 * inset);
        if inner_w == 0 {
            return;
        }
        let value = if self.value.text.is_empty() {
            self.placeholder
        } else {
            &self.value.text
        };
        let start = input_start(&self.value, inner_w);
        let text_style = if self.value.text.is_empty() {
            Style::new(if focused { LIGHT } else { MUTED }, bg).italic()
        } else {
            input_style
        };
        frame.text(inner_x, y, &value[start..], inner_w, text_style);
        if focused {
            if let Some(selected) = self.value.selection().filter(|range| range.end > start) {
                let selected = selected.start.max(start)..selected.end;
                let index = inner_x + width(&self.value.text[start..selected.start]);
                let take = inner_w.saturating_sub(index - inner_x);
                frame.text(
                    index,
                    y,
                    &self.value.text[selected],
                    take,
                    Style::new(MINT, BACKGROUND),
                );
            }
            let cursor = width(&self.value.text[start..self.value.cursor]).min(inner_w - 1);
            if super::reduced_motion() || self.caret_visible {
                let glyph = value[self.value.cursor..]
                    .graphemes(true)
                    .next()
                    .unwrap_or(" ");
                let limit = inner_w - cursor;
                let glyph = if width(glyph) == 0 || width(glyph) > limit {
                    " "
                } else {
                    glyph
                };
                frame.text(
                    inner_x + cursor,
                    y,
                    glyph,
                    limit,
                    Style::new(BACKGROUND, MINT),
                );
            }
            if !super::reduced_motion() {
                frame.caret_deadline = Some(self.caret_next);
            }
            frame.cursor_to(inner_x + cursor, y);
        }
    }
}

const PROMPT_HELP: &str = "F1 Help";

fn width_of_help() -> usize {
    width(PROMPT_HELP)
}

struct PromptButtons {
    submit_w: usize,
    cancel_w: usize,
    submit: String,
    cancel: &'static str,
}

struct PromptGeometry {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    inset: usize,
    help_rows: usize,
    help_lines: usize,
    compact: bool,
}

impl PromptGeometry {
    fn x(&self) -> usize {
        self.left + self.inset
    }
    fn inner(&self) -> usize {
        self.width.saturating_sub(2 * self.inset)
    }
    fn input_inset(&self) -> usize {
        if self.inner() >= 12 { 2 } else { 0 }
    }
    fn title_row(&self) -> usize {
        self.top + if self.compact { 0 } else { 2 }
    }
    fn input_row(&self) -> usize {
        if self.height < 3 {
            self.top
        } else {
            self.title_row() + self.help_rows + 1
        }
    }
    fn button_row(&self) -> usize {
        self.top + self.height.saturating_sub(if self.compact { 1 } else { 3 })
    }
}

fn paint_button(frame: &mut Frame, x: usize, y: usize, w: usize, label: &str, style: Style) {
    frame.fill(x, y, w, 1, style);
    frame.centered(x, y, label, w, style);
}

pub(super) fn modal_border(frame: &mut Frame, left: usize, top: usize, w: usize, h: usize) {
    let edge = Style::new(RULE, SURFACE);
    let middle = "─".repeat(w - 2);
    frame.text(left, top, &format!("╭{middle}╮"), w, edge);
    frame.text(left, top + h - 1, &format!("╰{middle}╯"), w, edge);
    for row in top + 1..top + h - 1 {
        frame.text(left, row, "│", 1, edge);
        frame.text(left + w - 1, row, "│", 1, edge);
    }
}

const TOPICS: &[(&str, &str, &[&str])] = &[
    (
        "Start an edit",
        "From draft to result",
        &[
            "Paste your draft. Use Ctrl+O to open a plain text or Markdown file.",
            "Open Writer team to add a writer, then choose Start run or press Ctrl+R. The writers and checker receive the text and may charge until it passes or you stop.",
            "Press t to read the result. To save a copy, press w.",
        ],
    ),
    (
        "Connect a provider",
        "Set up a provider",
        &[
            "A provider runs an AI model. An API key connects this app to your account and can spend its credit. The checker uses OpenRouter.",
            "1. Open https://openrouter.ai/settings/keys in your browser. Sign in, create a key, set a spending limit if you want one, and copy the key.",
            "2. Keep your draft somewhere safe and close the app. In the same zsh or bash terminal where you launch it, enter the command below. Then paste the key and press Enter. The terminal hides what you paste.",
            "read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY",
            "3. Run deslop. This terminal keeps the key until you close it. Open Writer team and check its connection status. For other APIs, use the variable shown in Providers and sign-in.",
            "For CLI writers, run Test writers in Writer team. If a writer needs authentication, follow the terminal sign-in command in its test status.",
        ],
    ),
    (
        "Writers and cost",
        "Choose models and check rates",
        &[
            "Writers propose edits. A separate checker, Jev, scores the writing and checks the meaning. Starting sends your text to the services used by the selected writers and checker. Testing a writer also makes a service request.",
            "Open Writer team to see each writer, provider and price. Adding another copy of a writer gives it another place on the team. A fallback writer can try a focused edit when progress stalls.",
            "Editing runs have no spending limit. Press s to finish the current round and stop, or x to stop now. Input and output prices count the text sent and received, per million tokens (pieces of text). A free price counts zero. Skipping the price leaves that writer's charges out of the estimate.",
        ],
    ),
    (
        "How edits are checked",
        "Understand scores and meaning",
        &[
            "A unit is a section of your text. In each round, writers suggest edits for units that still need work. Each suggestion is a try. The dashboard lets you read a try and see why it advanced or was rejected.",
            "Content checks protect details such as numbers and quotations. Jev checks whether edits preserve meaning and scores 31 writing criteria. Each criterion has a minimum score, called its floor. The average helps you track progress.",
            "For a PASS, the assembled document must clear the content checks, all 31 floors and the final meaning check. Open Sections and keys on the dashboard to inspect individual checks, attempts and the activity log.",
        ],
    ),
    (
        "Keyboard shortcuts",
        "Find commands by screen",
        &[
            "In setup, use Tab or Shift+Tab to move between controls. Enter activates a button. Ctrl+O opens a text file, Ctrl+N adds a writer, Ctrl+T tests the team, and Ctrl+R starts the run. F8 toggles the Writing desk.",
            "In the writer team table, use the arrows to select a writer. Press a to add, p to set a price, or Delete, Backspace or d to remove a copy. Press t to test the team. In the model picker, F2 chooses a provider, F3 opens details, and F4 sorts the models. Space marks a focused model. Ctrl+S adds the marked models. Esc cancels.",
            "In setup and during a run, F2 opens searchable Actions. During a run, g opens Sections and keys. Scroll with the arrows or Page Up and Page Down. Esc returns to the overview. Press s or q to finish the current round and stop, or x to stop now.",
            "In help, use Tab or the arrows to move through topics, Enter to choose, and the arrows to scroll a topic. Esc goes back one screen. F1 closes the guide.",
        ],
    ),
    (
        "Read and keep a result",
        "Inspect, copy, or save",
        &[
            "After the run ends, press t to read the returned text. Press c to copy it, w to save it, or u to put it into setup for another edit. Open Sections and keys for the same actions. Press b to return to setup with the original input.",
            "PASS means the final document passed every required check. FAIL means a final check found a problem. INCOMPLETE means the run ended without a final decision. NO_EDITABLE_CONTENT means the app found only protected material and returned it unchanged.",
            "When a run falls short of PASS, inspect the returned text. It may be an edit that passed the meaning check or your original. A selected try is an individual proposal. The run folder holds the original, best text and report so you can return to them later.",
        ],
    ),
];

const GUIDE_TOPICS_HEADING: &str = "Help";

pub struct Guide {
    current: Option<usize>,
    focus: Option<usize>,
    offset: usize,
    reveal: bool,
    viewport: Option<(usize, usize)>,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            current: None,
            focus: Some(0),
            offset: 0,
            reveal: true,
            viewport: None,
        }
    }
}

impl Guide {
    pub(super) fn modal_surface(&self) -> ModalSurface {
        self.current
            .map_or(ModalSurface::Guide, ModalSurface::GuideTopic)
    }

    pub fn scroll_by(&mut self, distance: isize) {
        self.offset = self.offset.saturating_add_signed(distance);
    }

    /// Returns true when the guide closes.
    pub fn key(&mut self, key: KeyEvent, viewport: usize) -> bool {
        match key.code {
            KeyCode::F(1) => return true,
            KeyCode::Esc => return self.back(),
            KeyCode::Enter if self.focus == Some(TOPICS.len()) => return self.back(),
            KeyCode::Enter if self.current.is_none() => {
                if let Some(topic) = self.focus {
                    self.select(topic);
                }
            }
            KeyCode::Tab | KeyCode::BackTab if self.current.is_some() => {
                self.focus = self.focus.is_none().then_some(TOPICS.len());
            }
            KeyCode::Tab | KeyCode::Down if self.current.is_none() => {
                self.focus = Some(self.focus.map_or(0, |i| (i + 1) % (TOPICS.len() + 1)));
                self.reveal = true;
            }
            KeyCode::BackTab | KeyCode::Up if self.current.is_none() => {
                self.focus = Some(
                    self.focus
                        .filter(|&i| i > 0)
                        .map_or(TOPICS.len(), |i| i - 1),
                );
                self.reveal = true;
            }
            code => self.offset = super::navigate(self.offset, code, viewport.min(29), usize::MAX),
        }
        false
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let panel = self.panel(width, height);
        if panel.w == 0 || panel.h == 0 || !panel.columns().contains(&x) {
            return false;
        }
        let back = self.back_label();
        if y == panel.footer() && x < panel.x() + super::terminal::width(back) {
            return self.back();
        }
        if self.current.is_none() && (panel.body_top()..panel.footer()).contains(&y) {
            let topic = y - panel.body_top() + self.offset;
            if topic < TOPICS.len() {
                self.select(topic);
            }
        }
        false
    }

    fn select(&mut self, topic: usize) {
        self.current = Some(topic);
        self.offset = 0;
        self.focus = None;
    }

    fn back(&mut self) -> bool {
        match self.current.take() {
            None => true,
            Some(topic) => {
                self.focus = Some(topic);
                self.offset = 0;
                self.reveal = true;
                false
            }
        }
    }

    fn back_label(&self) -> &'static str {
        if self.current.is_some() {
            "Esc  Topics"
        } else {
            "Esc  Close"
        }
    }

    fn panel(&self, width: usize, height: usize) -> ReadingPanel {
        if self.current.is_some() {
            ReadingPanel::new(width, height)
        } else {
            ReadingPanel::with_limit(width, height, TOPICS.len() + 5)
        }
    }

    pub fn render(&mut self, frame: &mut Frame, progress: f32) {
        let panel = self.panel(frame.width, frame.height);
        if panel.w == 0 || panel.h == 0 {
            return;
        }
        let body = Style::new(INK, PAPER);
        let mut lines = Vec::new();
        let heading = if let Some(topic) = self.current {
            let (title, _, paragraphs) = TOPICS[topic];
            lines.extend(
                wrap_terminal(&paragraphs.join("\n\n"), panel.text_width())
                    .into_iter()
                    .map(|line| (line, body)),
            );
            title
        } else {
            for (index, (title, summary, _)) in TOPICS.iter().enumerate() {
                let focused = self.focus == Some(index);
                let marker = if focused { "› " } else { "  " };
                let style = if focused {
                    Style::new(PAPER, INK).bold()
                } else {
                    body
                };
                let line = if panel.text_width() >= 52 {
                    format!("{marker}{title:<24}  {summary}")
                } else {
                    format!("{marker}{title}")
                };
                lines.push((line, style));
            }
            if (self.reveal || self.viewport != Some((panel.w, panel.h)))
                && let Some(index) = self.focus.filter(|&i| i < TOPICS.len())
            {
                self.offset = super::reveal(self.offset, index..index + 1, panel.body_height());
            }
            GUIDE_TOPICS_HEADING
        };
        self.viewport = Some((panel.w, panel.h));
        self.reveal = false;
        let back = self.back_label();
        let footer_focus = self.focus == Some(TOPICS.len());
        let keys = if self.current.is_none() {
            "↑↓ Topics  Enter Open"
        } else {
            panel.scroll_hint(lines.len())
        };
        panel.paint(
            frame,
            heading,
            modal_heading(INK, PAPER, progress),
            &lines,
            &mut self.offset,
            back,
            keys,
            footer_focus,
        );
    }
}

const READING_CLOSE: &str = "Esc  Close";

pub(super) fn reading_close_hit(
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    details: &str,
) -> bool {
    let (panel, _) = reading_layout(width, height, details);
    panel.h > 0
        && y == panel.footer()
        && panel.columns().contains(&x)
        && x < panel.x() + super::terminal::width(READING_CLOSE)
}

pub fn render_reading(
    frame: &mut Frame,
    title: &str,
    details: &str,
    scroll: &mut usize,
    progress: f32,
) {
    let (panel, lines) = reading_layout(frame.width, frame.height, details);
    if panel.w == 0 || panel.h == 0 {
        return;
    }
    let body = Style::new(INK, PAPER);
    let lines: Vec<_> = lines.into_iter().map(|line| (line, body)).collect();
    panel.paint(
        frame,
        title,
        modal_heading(INK, PAPER, progress),
        &lines,
        scroll,
        READING_CLOSE,
        panel.scroll_hint(lines.len()),
        false,
    );
}

fn reading_layout(width: usize, height: usize, details: &str) -> (ReadingPanel, Vec<String>) {
    let full = ReadingPanel::new(width, height);
    let lines = wrap_terminal(details, full.text_width());
    let panel = ReadingPanel::with_limit(width, height, (lines.len() + 5).clamp(7, 22));
    let lines = if panel.text_width() == full.text_width() {
        lines
    } else {
        wrap_terminal(details, panel.text_width())
    };
    (panel, lines)
}

struct ReadingPanel {
    left: usize,
    top: usize,
    w: usize,
    h: usize,
}

impl ReadingPanel {
    fn new(width: usize, height: usize) -> Self {
        Self::with_limit(width, height, 22)
    }

    fn with_limit(width: usize, height: usize, max_height: usize) -> Self {
        let (left, top, w, h) = centered_box(width, height, 66, max_height);
        Self { left, top, w, h }
    }

    fn bordered(&self) -> bool {
        self.w >= 26 && self.h >= 9
    }

    fn x(&self) -> usize {
        self.left
            + if self.bordered() {
                3
            } else if self.w >= 20 {
                1
            } else {
                0
            }
    }

    fn text_width(&self) -> usize {
        self.w.saturating_sub(2 * (self.x() - self.left))
    }

    fn columns(&self) -> std::ops::Range<usize> {
        self.x()..self.x() + self.text_width()
    }

    fn title_row(&self) -> usize {
        self.top + if self.bordered() { 1 } else { 0 }
    }

    fn body_top(&self) -> usize {
        if self.h >= 3 {
            self.title_row() + if self.bordered() { 2 } else { 1 }
        } else {
            self.top
        }
    }

    fn footer(&self) -> usize {
        self.top + self.h.saturating_sub(1 + usize::from(self.bordered()))
    }

    fn body_height(&self) -> usize {
        self.footer().saturating_sub(self.body_top())
    }

    fn scroll_hint(&self, lines: usize) -> &'static str {
        if self.body_height() != 0 && lines > self.body_height() {
            "↑↓ Scroll"
        } else {
            ""
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        frame: &mut Frame,
        title: &str,
        title_ink: Style,
        lines: &[(String, Style)],
        scroll: &mut usize,
        back: &str,
        keys: &str,
        back_focused: bool,
    ) {
        let body = Style::new(INK, PAPER);
        let footer = Style::new(PAPER_MUTED, PAPER);
        let rule = Style::new(PAPER_RULE, PAPER);
        let link = if back_focused {
            Style::new(PAPER, INK).bold()
        } else {
            body.underline()
        };
        let x = self.x();
        let w = self.text_width();
        frame.hide_cursor();
        frame.fill(self.left, self.top, self.w, self.h, body);
        if self.h >= 3 {
            frame.text(x, self.title_row(), title, w, title_ink);
        }
        if self.bordered() {
            frame.text(x, self.title_row() + 1, &"─".repeat(w), w, rule);
        }
        let body_height = self.body_height();
        *scroll = (*scroll).min(lines.len().saturating_sub(body_height));
        for (i, (line, style)) in lines.iter().skip(*scroll).take(body_height).enumerate() {
            let row = self.body_top() + i;
            frame.fill(x, row, w, 1, *style);
            frame.text(x, row, line.trim_end(), w, *style);
        }
        let row = self.footer();
        frame.text(x, row, back, w, link);
        let keys_w = width(keys);
        if w >= width(back) + keys_w + 2 {
            frame.text(x + w - keys_w, row, keys, keys_w, footer);
        }
    }
}

pub struct Menu<A> {
    title: &'static str,
    pub rows: Vec<(String, Option<A>)>,
    selected: usize,
    offset: usize,
    hits: Vec<(usize, usize)>,
    reveal: bool,
    waiting_for_selection_paint: bool,
    detail_colors: Vec<Color>,
    viewport: Option<MenuLayout>,
}

impl<A: Clone> Menu<A> {
    pub fn new(title: &'static str, rows: Vec<(String, Option<A>)>, selected: usize) -> Self {
        Self {
            title,
            rows,
            selected,
            offset: 0,
            hits: Vec::new(),
            reveal: true,
            waiting_for_selection_paint: false,
            detail_colors: Vec::new(),
            viewport: None,
        }
    }

    pub(super) fn title(&self) -> &'static str {
        self.title
    }

    pub fn with_detail_colors(mut self, colors: Vec<Color>) -> Self {
        self.detail_colors = colors;
        self
    }

    pub fn key(&mut self, key: KeyEvent, height: usize) -> Option<A> {
        if self.rows.is_empty() {
            return None;
        }
        let last = self.rows.len() - 1;
        let old = self.selected;
        let direction = match key.code {
            KeyCode::Enter => {
                if !key.modifiers.is_empty() || key.kind != KeyEventKind::Press {
                    return None;
                }
                if self.waiting_for_selection_paint
                    || !self.reveal && !self.hits.iter().any(|&(_, option)| option == old)
                {
                    self.reveal = true;
                    self.waiting_for_selection_paint = true;
                    return None;
                }
                return self.rows.get(old).and_then(|(_, action)| action.clone());
            }
            KeyCode::BackTab => KeyCode::Up,
            KeyCode::Tab => KeyCode::Down,
            code => code,
        };
        let page = self
            .viewport
            .map_or(height.min(24), |layout| layout.body_height)
            .max(1);
        let end = super::navigate(old, direction, page, last);
        let step = if matches!(direction, KeyCode::Home | KeyCode::Down | KeyCode::PageDown) {
            1
        } else {
            -1
        };
        let mut index = end;
        while self.rows[index].1.is_none() {
            let candidate = index.saturating_add_signed(step).min(last);
            if candidate == index {
                let actionable = if index == last {
                    (old..=last).rev().find(|&i| self.rows[i].1.is_some())
                } else {
                    (0..=old).find(|&i| self.rows[i].1.is_some())
                };
                if let Some(i) = actionable {
                    self.selected = i;
                    self.reveal = true;
                }
                return None;
            }
            index = candidate;
        }
        self.selected = index;
        self.reveal = true;
        None
    }

    pub fn scroll_by(&mut self, distance: isize) {
        self.reveal = false;
        self.offset = self.offset.saturating_add_signed(distance);
        self.hits.clear();
    }

    pub fn cancel_hit(&self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let Some(layout) = self
            .viewport
            .filter(|layout| layout.screen == (width, height))
        else {
            return false;
        };
        layout.footer == Some(y)
            && (layout.x..layout.x + layout.inner.min(super::terminal::width(MENU_CLOSE)))
                .contains(&x)
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> Option<A> {
        let layout = self
            .viewport
            .filter(|layout| layout.screen == (width, height))?;
        if !(layout.x..layout.x + layout.inner).contains(&x) {
            return None;
        }
        let (_, index) = self.hits.iter().find(|(row, _)| *row == y)?;
        self.rows.get(*index).and_then(|(_, action)| action.clone())
    }

    pub fn render(&mut self, frame: &mut Frame, progress: f32) {
        let screen = (frame.width, frame.height);
        let w = frame.width.min(54);
        if w == 0 || frame.height == 0 {
            return;
        }
        let bordered = frame.height >= 8 && w >= 26;
        let inset = if bordered { 2 } else { usize::from(w >= 20) };
        let inner = w.saturating_sub(2 * inset);
        let marker_w = if inner >= 12 { 2 } else { 0 };
        let text_w = inner.saturating_sub(marker_w);
        let lines: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .flat_map(|(option, (label, _))| {
                let detail = self
                    .detail_colors
                    .get(option)
                    .and_then(|&color| label.split_once('\n').map(|(a, b)| (a, b, color)));
                let summary = detail.map_or(label.as_str(), |(summary, _, _)| summary);
                wrap_terminal(summary, text_w)
                    .into_iter()
                    .enumerate()
                    .map(move |(i, line)| (option, line, i == 0, None))
                    .chain(detail.into_iter().flat_map(move |(_, text, color)| {
                        wrap_terminal(text, text_w)
                            .into_iter()
                            .map(move |line| (option, line, false, Some(color)))
                    }))
            })
            .collect();
        let rows = lines.len().max(1);
        let title = usize::from(frame.height >= 3);
        let footer = usize::from(frame.height >= 2);
        let edge = usize::from(bordered);
        let h = (rows + title + footer + 2 * edge).min(frame.height.min(24));
        let (left, top, _, _) = centered_box(frame.width, frame.height, w, h);
        let layout = MenuLayout {
            screen,
            x: left + inset,
            inner,
            body_height: h.saturating_sub(title + footer + 2 * edge),
            footer: (footer > 0).then(|| top + h - 1 - edge),
        };
        let body_top = top + title + edge;
        let body_height = layout.body_height;
        let normal = Style::new(LIGHT, SURFACE);
        let highlighted = Style::new(MINT, FOCUS).bold();
        let muted = Style::new(MUTED, SURFACE);
        frame.hide_cursor();
        frame.fill(left, top, w, h, normal);
        if bordered {
            modal_border(frame, left, top, w, h);
        }
        if title > 0 {
            frame.text(
                layout.x,
                top + edge,
                self.title,
                inner,
                modal_heading(LIGHT, SURFACE, progress),
            );
        }
        if self.reveal || self.viewport != Some(layout) {
            let start = lines.partition_point(|(option, _, _, _)| *option < self.selected);
            let end = lines.partition_point(|(option, _, _, _)| *option <= self.selected);
            self.offset = super::reveal(
                self.offset,
                start..end.min(start + body_height),
                body_height,
            );
            self.reveal = false;
        }
        self.viewport = Some(layout);
        self.waiting_for_selection_paint = false;
        self.offset = self.offset.min(lines.len().saturating_sub(body_height));
        self.hits.clear();
        for (i, (option, text, first, color)) in
            lines.iter().skip(self.offset).take(body_height).enumerate()
        {
            let y = body_top + i;
            let selectable = self.rows[*option].1.is_some();
            let selected = selectable && *option == self.selected;
            let style = if selected {
                highlighted
            } else if selectable {
                normal
            } else {
                muted
            };
            frame.fill(layout.x, y, inner, 1, style);
            if *first && selected && marker_w > 0 {
                frame.text(layout.x, y, "›", 1, style);
            }
            let ink = if selected {
                style
            } else {
                color.map_or(style, |fg| Style { fg, ..style })
            };
            frame.text(layout.x + marker_w, y, text.trim_end(), text_w, ink);
            if selectable {
                self.hits.push((y, *option));
            }
        }
        if let Some(y) = layout.footer {
            frame.text(
                layout.x,
                y,
                MENU_CLOSE,
                inner,
                Style::new(MINT, SURFACE).underline(),
            );
            let keys = if self.rows.iter().any(|(_, action)| action.is_some()) {
                menu_keys(inner)
            } else {
                ""
            };
            let keys_w = width(keys);
            frame.text(layout.x + inner - keys_w, y, keys, keys_w, muted);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MenuLayout {
    screen: (usize, usize),
    x: usize,
    inner: usize,
    body_height: usize,
    footer: Option<usize>,
}

const MENU_CLOSE: &str = "Esc  Close";

fn menu_keys(width: usize) -> &'static str {
    if width >= 36 {
        "↑↓ Move  Enter Select"
    } else if width >= 22 {
        "↑↓  Enter"
    } else {
        ""
    }
}

fn unquote(path: &str) -> &str {
    path.trim_matches(crate::preservation::is_space)
        .trim_matches(['\'', '"'])
}

pub fn prompt_path(path: &str) -> PathBuf {
    PathBuf::from(crate::path_string(unquote(path)))
}

pub fn read_draft(path: &str) -> Result<String, String> {
    let failure = |reason: &str| {
        format!("Cannot open this file. {reason}. Check the file path and try again.")
    };
    let path = crate::expand_home(&prompt_path(path)).map_err(|reason| failure(&reason))?;
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(failure("embedded null byte"));
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(crate::normalize_newlines(&text)),
        Err(error) if error.kind() == io::ErrorKind::InvalidData =>
            Err("This file needs a different format. Export it as UTF-8 plain text and open the exported file.".into()),
        Err(error) => Err(failure(&crate::os_reason(&error))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn compact_prompt_reconciles_keyboard_focus_with_visible_actions() {
        let mut prompt = Prompt::open();
        let geometry = prompt.geometry(19, 4);
        let buttons = prompt.buttons(&geometry);
        assert!(buttons.cancel_w >= width(buttons.cancel));
        assert!(buttons.submit_w + 1 + buttons.cancel_w <= geometry.inner());
        prompt.key(press(KeyCode::Tab), 19, 4);
        prompt.key(press(KeyCode::Tab), 19, 4);
        assert_eq!(prompt.focus, 2);
        prompt.render(&mut Frame::new(7, 2), 1.0);
        assert_eq!(prompt.focus, 0);
        assert!(matches!(
            prompt.key(press(KeyCode::Enter), 7, 2),
            PromptAction::Submit
        ));
        assert!(matches!(
            prompt.key(press(KeyCode::Esc), 7, 2),
            PromptAction::Close
        ));
    }

    #[test]
    fn reading_hints_follow_wrapped_content_after_resize() {
        let (wide, wide_lines) = reading_layout(120, 40, OPEN_INSTRUCTIONS);
        let (narrow, narrow_lines) = reading_layout(28, 5, OPEN_INSTRUCTIONS);
        assert_eq!(wide.scroll_hint(wide_lines.len()), "");
        assert_eq!(narrow.scroll_hint(narrow_lines.len()), "↑↓ Scroll");
    }

    #[test]
    fn guide_is_actionable_on_first_paint_and_reveals_focus_after_resize() {
        let mut guide = Guide::default();
        guide.render(&mut Frame::new(44, 12), 1.0);
        assert!(!guide.key(press(KeyCode::Enter), 11));
        assert_eq!(guide.current, Some(0));
        assert!(!guide.key(press(KeyCode::Esc), 11));
        for _ in 0..4 {
            guide.key(press(KeyCode::Down), 11);
        }
        let panel = ReadingPanel::new(32, 4);
        guide.render(&mut Frame::new(32, 4), 1.0);
        assert_eq!(guide.focus, Some(4));
        assert!(guide.offset <= 4 && 4 < guide.offset + panel.body_height());
        guide.click(panel.x() + 1, panel.body_top() + 4 - guide.offset, 32, 4);
        assert_eq!(guide.current, Some(4));
        guide.click(panel.x() + 20, panel.footer(), 32, 4);
        assert_eq!(guide.current, Some(4));
        guide.click(panel.x(), panel.footer(), 32, 4);
        assert_eq!(guide.current, None);
    }

    #[test]
    fn narrow_menu_reveals_selected_action_headline_and_skips_headings() {
        let mut menu = Menu::new(
            "Actions",
            vec![
                ("First".to_owned(), Some(1)),
                ("Break".to_owned(), None),
                (
                    "Selected action with an extended explanation".to_owned(),
                    Some(3),
                ),
                ("Closing information".to_owned(), None),
            ],
            0,
        );
        menu.render(&mut Frame::new(16, 3), 1.0);
        assert_eq!(menu.key(press(KeyCode::Down), 3), None);
        assert_eq!(menu.selected, 2);
        menu.render(&mut Frame::new(10, 3), 1.0);
        assert_eq!(menu.offset, 2);
        assert_eq!(menu.click(2, 1, 10, 3), Some(3));
        assert_eq!(menu.key(press(KeyCode::End), 3), None);
        assert_eq!(menu.key(press(KeyCode::Enter), 3), Some(3));
    }

    #[test]
    fn menu_requires_a_fresh_press_and_reveals_an_offscreen_selection() {
        let mut menu = Menu::new(
            "Reasoning effort",
            vec![
                ("Default".to_owned(), Some(0)),
                ("Low".to_owned(), Some(1)),
                ("High".to_owned(), Some(2)),
            ],
            0,
        );
        let mut frame = Frame::new(20, 3);
        menu.render(&mut frame, 1.0);
        assert_eq!(
            menu.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL), 3),
            None
        );
        assert_eq!(
            menu.key(
                KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Repeat),
                3,
            ),
            None
        );
        menu.scroll_by(2);
        menu.render(&mut frame, 1.0);
        assert_eq!(menu.offset, 2);
        assert_eq!(menu.key(press(KeyCode::Enter), 3), None);
        assert_eq!(menu.key(press(KeyCode::Enter), 3), None);
        menu.render(&mut frame, 1.0);
        assert_eq!(menu.offset, 0);
        assert_eq!(menu.key(press(KeyCode::Enter), 3), Some(0));
    }

    #[test]
    fn typing_replaces_the_prefilled_price() {
        let member = Member {
            provider: "groq".into(),
            model: "fixture-metered".into(),
            price_in: Some(0.004),
            price_out: Some(0.044),
            unmetered: false,
            reasoning_effort: None,
            reasoning_capabilities: None,
        };
        let mut prompt = Prompt::price(&member);
        assert_eq!(prompt.value.selected_text(), Some("0.004,0.044"));
        prompt.key(
            KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
            150,
            40,
        );
        assert_eq!(prompt.value.text, "f");
    }

    #[test]
    fn file_prompt_reports_specific_path_errors() {
        assert_eq!(prompt_path("''"), PathBuf::from("."));
        assert_eq!(
            prompt_path("\u{1c} 'draft.txt' \u{1c}"),
            PathBuf::from("draft.txt")
        );
        assert_eq!(
            read_draft("''").unwrap_err(),
            "Cannot open this file. Is a directory. Check the file path and try again."
        );
        assert_eq!(
            read_draft("nul\0name").unwrap_err(),
            "Cannot open this file. embedded null byte. Check the file path and try again."
        );
        assert_eq!(
            read_draft("~deslop-unknown-parity-fixture-user/fixture.txt").unwrap_err(),
            "Cannot open this file. Could not determine home directory.. Check the file path and try again."
        );
    }
}
