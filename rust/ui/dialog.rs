//! File, writer-price, and action dialogs.

use super::edit::{Editor, input_start};
use super::terminal::CARET_INTERVAL;
use super::terminal::{
    BACKGROUND, DamageRegion, Frame, LIGHT, MenuGeometry, PromptMount, ReadingFooter,
    ReadingGeometry, SURFACE, Style, centered_box, rgb, width,
};
use crate::observe::wrap_terminal;
use crate::providers::Member;
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
use crossterm::style::Color;
use std::{
    io,
    path::{Path, PathBuf},
    time::Instant,
};

const ACCENT: Color = rgb(254, 166, 43);
const PROMPT_TEXT: Color = rgb(225, 225, 225);
const INPUT_BG: Color = rgb(39, 39, 39);
const COMPACT_INPUT_BG: Color = rgb(38, 38, 38);
const PRIMARY_BG: Color = rgb(0, 83, 170);

const OPEN_INSTRUCTIONS: &str =
    "Enter the path of a plain text or Markdown file. The file replaces the text in the editor.";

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
    mounted: bool,
    validation_changed: bool,
    caret_next: Instant,
    caret_reset: bool,
    caret_visible: bool,
}

pub enum PromptAction {
    None,
    Submit,
    Close,
}

impl Prompt {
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

    pub fn save(directory: &Path, value: String) -> Self {
        Self::new(
            PromptKind::Save,
            "Save result",
            "Save result",
            format!(
                "The run folder is {}. Choose a file name or path.",
                directory.display()
            ),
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
            mounted: false,
            validation_changed: false,
            caret_next: Instant::now() + CARET_INTERVAL,
            caret_reset: true,
            caret_visible: true,
        }
    }

    fn restart_caret(&mut self) {
        self.caret_reset = true;
        self.caret_visible = true;
    }

    pub fn error(&mut self, title: &'static str, message: &str) {
        self.compact_title = title;
        self.hint = format!("{message}\n{}", self.instructions);
        self.hint_scroll = 0;
        self.focus = 0;
        self.validation_changed = true;
        self.restart_caret();
    }

    pub fn key(&mut self, key: KeyEvent, width: usize, height: usize) -> PromptAction {
        if self.reading {
            let viewport = height.min(30).saturating_sub(1);
            if key.code == KeyCode::Esc {
                self.reading = false;
                self.restart_caret();
            } else {
                self.scroll = super::navigate(self.scroll, key.code, viewport, usize::MAX);
            }
            return PromptAction::None;
        }
        if self.focus == 0 {
            self.restart_caret();
        }
        match key.code {
            KeyCode::Esc => return PromptAction::Close,
            KeyCode::Enter if self.focus == 2 => return PromptAction::Close,
            KeyCode::Enter if self.focus != 3 => return PromptAction::Submit,
            KeyCode::F(1) => {
                self.reading = true;
                self.scroll = 0;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let focusable: Vec<_> = [0, 1, 2, 3]
                    .into_iter()
                    .filter(|&field| field != 2 || width >= 19)
                    .filter(|&field| field != 3 || (height >= 6 && !self.hint.is_empty()))
                    .collect();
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
            }
            _ => {}
        }
        PromptAction::None
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> PromptAction {
        if self.reading {
            let bottom = (height + height.min(30)) / 2;
            let left = width.saturating_sub(78) / 2;
            if y + 1 == bottom && (left..left + 9).contains(&x) {
                self.reading = false;
                self.restart_caret();
            }
            return PromptAction::None;
        }
        let geometry = self.geometry(width, height);
        let g = &geometry;
        if x < g.left || x >= g.left + g.width || y < g.top || y >= g.top + g.height {
            return PromptAction::None;
        }
        if g.compact && y == g.title_row() {
            if g.width >= 16 && g.width < 19 && x >= g.left + 8 {
                return PromptAction::Close;
            }
            if g.width < 19 || x >= g.left + super::terminal::width(self.compact_title) + 2 {
                self.reading = true;
                self.scroll = 0;
            }
        }
        let button_row = g.button_row();
        let active = if g.compact {
            y == button_row
        } else {
            (button_row - 1..=button_row + 1).contains(&y)
        };
        if active {
            let (first, second, _, _) = self.buttons(g);
            let start = g.left + g.inset();
            if (start..start + first).contains(&x) {
                return PromptAction::Submit;
            }
            if (start + first + 1..start + first + 1 + second).contains(&x) {
                return PromptAction::Close;
            }
        }
        self.focus = 0;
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
        let column = g.left + g.inset();
        let row = g.input_row();
        let inset = if g.compact { 0 } else { 3 };
        let shown = g.inner().saturating_sub(2 * inset);
        let inside_row = if g.compact {
            y == row
        } else {
            (row - 1..=row + 1).contains(&y)
        };
        if kind == MouseEventKind::Down(MouseButton::Left) {
            if !inside_row || !(column..column + g.inner()).contains(&x) {
                return false;
            }
            self.focus = 0;
        }
        let start = input_start(&self.value, shown);
        let offset = x.saturating_sub(column + inset).min(shown);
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
        let column = g.left + g.inset();
        if (start..start + g.help_rows).contains(&y) && (column..column + g.inner()).contains(&x) {
            self.hint_scroll = self.hint_scroll.saturating_add_signed(distance);
        }
    }

    fn geometry(&self, width: usize, height: usize) -> PromptGeometry {
        let compact = width < 52 || height < 16;
        let w = if compact {
            width.min(60)
        } else {
            (width * 4 / 5).min(90)
        };
        let inset = if compact { 0 } else { 3 };
        let help_rows = if height < 6 {
            0
        } else {
            wrap_terminal(&self.hint, w.saturating_sub(2 * inset))
                .len()
                .min(
                    height
                        .saturating_sub(if compact { 3 } else { 12 })
                        .clamp(1, 8),
                )
        };
        let h = (help_rows + if compact { 3 } else { 13 }).min(height);
        PromptGeometry {
            left: (width - w) / 2,
            top: (height - h) / 2,
            width: w,
            height: h,
            help_rows,
            compact,
        }
    }

    fn buttons(&self, g: &PromptGeometry) -> (usize, usize, String, &'static str) {
        let mut submit = if g.compact {
            format!("Enter {}", self.submit)
        } else {
            self.submit.into()
        };
        if submit.len() + 2 > g.width {
            submit = "Enter".into();
        }
        let cancel = if g.width < 23 {
            "Esc"
        } else if g.compact {
            "Esc Cancel"
        } else {
            "Cancel"
        };
        let left = if g.compact { submit.len() + 2 } else { 16 };
        let right = if g.width < 19 {
            0
        } else if g.compact {
            cancel.len() + 2
        } else {
            16
        };
        (
            left.min(g.inner()),
            right.min(g.inner().saturating_sub(left + 1)),
            submit,
            cancel,
        )
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let now = Instant::now();
        if self.focus == 0 && self.caret_next <= now {
            // Consume a reset at the next scheduled tick, before starting a new interval.
            if !std::mem::take(&mut self.caret_reset) {
                self.caret_visible = self.reading || !self.caret_visible;
            }
            self.caret_next = now + CARET_INTERVAL;
        }
        let g = self.geometry(frame.width, frame.height);
        if g.width == 0 || g.height == 0 {
            return;
        }
        let fill = Style::new(Color::Reset, SURFACE);
        let edge = Style::new(ACCENT, SURFACE);
        let ink = Style::new(PROMPT_TEXT, SURFACE);
        frame.fill(g.left, g.top, g.width, g.height, fill);
        let box_area = DamageRegion::rect(g.left, g.top, g.width, g.height);
        frame.modal_box(&box_area);
        frame.prompt_bounds = Some(box_area.clone());
        if std::mem::take(&mut self.validation_changed) {
            frame.prompt_refresh = Some(box_area.clone());
        }
        if !g.compact {
            let bar = |character: char| format!("█{}█", character.to_string().repeat(g.width - 2));
            frame.text(g.left, g.top, &bar('▀'), g.width, edge);
            frame.text(g.left, g.top + g.height - 1, &bar('▄'), g.width, edge);
            for row in [g.top, g.top + g.height - 1] {
                frame.segments(row, [g.left + 1, g.left + g.width - 1]);
            }
            for row in g.top + 1..g.top + g.height - 1 {
                frame.text(g.left, row, "█", 1, edge);
                frame.text(g.left + g.width - 1, row, "█", 1, edge);
                frame.segment(g.left + 1, row);
                if row > g.top + 1 && row < g.top + g.height - 2 {
                    frame.segments(row, [g.left + g.inset(), g.left + g.width - g.inset()]);
                }
            }
        }
        let x = g.left + g.inset();
        let y = g.title_row();
        let inner = g.inner();
        let title = if !g.compact {
            self.title
        } else if g.width < 19 || (width(self.compact_title) + 9 > inner && g.height < 6) {
            ""
        } else {
            self.compact_title
        };
        let title_w = width(title);
        frame.text(x, y, title, inner, edge.bold());
        frame.segments(y, [x, x + title_w]);
        frame.widget_edges(y, x, x + inner);
        if g.compact && (title_w == 0 || title_w + 9 <= inner) {
            let column = if title_w == 0 { x } else { x + title_w + 2 };
            if title_w > 0 {
                frame.fill(x + title_w, y, 2, 1, edge.bold());
            }
            let help = if g.width >= 16 && g.width < 19 {
                "F1 Help Esc back"
            } else {
                "F1 Help"
            };
            frame.text(
                column,
                y,
                help,
                inner.saturating_sub(column - x),
                ink.bold().underline(),
            );
            frame.segments(y, [column, column + width(help)]);
        }
        let help = wrap_terminal(&self.hint, inner);
        let hint_style =
            if matches!(self.kind, PromptKind::Price(_)) && self.hint != self.instructions {
                Style::new(rgb(255, 107, 107), SURFACE)
            } else {
                ink
            };
        self.hint_scroll = self.hint_scroll.min(help.len().saturating_sub(g.help_rows));
        for (i, text) in help
            .iter()
            .skip(self.hint_scroll)
            .take(g.help_rows)
            .enumerate()
        {
            let row = y + i + 1;
            let text = text.trim_end();
            frame.text(x, row, text, inner, hint_style);
            frame.segments(row, [x, x + width(text)]);
            frame.widget_edges(row, x, x + inner);
        }
        self.render_input(frame, &g, self.focus == 0);
        let (submit_w, cancel_w, submit, cancel) = self.buttons(&g);
        self.render_button(frame, &g, x, submit_w, &submit, true);
        if cancel_w > 0 {
            self.render_button(frame, &g, x + submit_w + 1, cancel_w, cancel, false);
        }
        if !g.compact {
            for row in g.button_row() - 1..=g.button_row() + 1 {
                frame.widget_boundary(x + inner, row);
            }
        }
        if !self.mounted {
            self.mounted = true;
            let mut unfocused = frame.clone();
            self.render_input(&mut unfocused, &g, false);
            let button_rows = if g.compact {
                g.button_row()..g.button_row() + 1
            } else {
                g.button_row() - 1..g.button_row() + 2
            };
            let input_end = g.input_row() + if g.compact { 1 } else { 2 };
            let mut buttons = vec![x..x + submit_w];
            if cancel_w > 0 {
                buttons.push(x + submit_w + 1..x + submit_w + 1 + cancel_w);
            }
            frame.prompt_mount = Some(PromptMount {
                first: box_area,
                input: DamageRegion::new(x..x + inner, g.title_row()..input_end),
                buttons,
                button_rows,
                unfocused: Box::new(unfocused),
                dashboard: matches!(self.kind, PromptKind::Save),
            });
        }
        if self.reading {
            frame.dim_for_modal();
            render_reading(frame, self.title, &self.hint, &mut self.scroll);
        }
    }

    fn render_input(&self, frame: &mut Frame, g: &PromptGeometry, focused: bool) {
        let x = g.left + g.inset();
        let y = g.input_row();
        let inner = g.inner();
        let bg = if !focused {
            SURFACE
        } else if g.compact {
            COMPACT_INPUT_BG
        } else {
            INPUT_BG
        };
        let fill = Style::new(Color::Reset, bg);
        let input_style = Style::new(LIGHT, bg);
        let input_rows = if g.compact { y..y + 1 } else { y - 1..y + 2 };
        for row in input_rows.clone() {
            frame.widget_edges(row, x, x + inner);
        }
        if input_rows.end <= frame.height {
            frame.prompt_input = Some(DamageRegion::new(x..x + inner, input_rows));
        }
        frame.fill(x, y, inner, 1, input_style);
        if !g.compact && inner >= 2 {
            let edge = if focused {
                rgb(1, 120, 212)
            } else {
                rgb(25, 25, 25)
            };
            let end = x + inner - 1;
            for row in y - 1..=y + 1 {
                frame.text(x, row, "▊", 1, Style::new(edge, SURFACE).reverse());
                frame.text(end, row, "▎", 1, Style::new(edge, SURFACE));
                frame.segments(row, [x + 1, end]);
            }
            frame.text(
                x + 1,
                y - 1,
                &"▔".repeat(inner - 2),
                inner - 2,
                Style::new(edge, bg),
            );
            frame.text(
                x + 1,
                y + 1,
                &"▁".repeat(inner - 2),
                inner - 2,
                Style::new(edge, bg),
            );
            frame.fill(x + 1, y, 2, 1, fill);
            frame.fill(end.saturating_sub(2), y, 2, 1, fill);
        }
        let inner_x = x + if g.compact { 0 } else { 3 };
        let inner_w = inner.saturating_sub(if g.compact { 0 } else { 6 });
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
            let shade = if !focused {
                115
            } else if g.compact {
                120
            } else {
                121
            };
            Style::new(rgb(shade, shade, shade), bg)
        } else {
            input_style
        };
        frame.text(inner_x, y, &value[start..], inner_w, text_style);
        frame.segments(y, [inner_x, inner_x + width(&value[start..]).min(inner_w)]);
        if focused {
            if let Some(selected) = self.value.selection().filter(|range| range.end > start) {
                let selected = selected.start.max(start)..selected.end;
                let index = inner_x + width(&self.value.text[start..selected.start]);
                let take = inner_w.saturating_sub(index - inner_x);
                let selection = rgb(if g.compact { 44 } else { 45 }, 78, 116);
                let style = Style::new(LIGHT, selection);
                frame.text(index, y, &self.value.text[selected.clone()], take, style);
                frame.segments(
                    y,
                    [index, index + width(&self.value.text[selected]).min(take)],
                );
            }
            let cursor = width(&self.value.text[start..self.value.cursor]).min(inner_w - 1);
            let value_offset = if self.value.text.is_empty() {
                0
            } else {
                self.value.cursor
            };
            let at_cursor = value[value_offset..].chars().next().unwrap_or(' ');
            let length = super::terminal::width(&at_cursor.to_string()).max(1);
            frame.prompt_blink_at = Some(self.caret_next);
            if self.reading || self.caret_visible {
                let style = Style::new(BACKGROUND, LIGHT);
                frame.save_prompt_caret_underlay(inner_x + cursor, y, length);
                frame.text(inner_x + cursor, y, &at_cursor.to_string(), length, style);
                frame.segments(y, [inner_x + cursor, inner_x + cursor + length]);
            }
            frame.cursor_to(inner_x + cursor + usize::from(!g.compact), y);
        }
    }

    fn render_button(
        &self,
        frame: &mut Frame,
        g: &PromptGeometry,
        x: usize,
        w: usize,
        title: &str,
        primary: bool,
    ) {
        let y = g.button_row();
        let bg = if primary { PRIMARY_BG } else { SURFACE };
        let color = if primary { rgb(255, 255, 255) } else { LIGHT };
        let style = Style::new(color, bg).bold();
        let style = if (primary && self.focus == 1) || (!primary && self.focus == 2) {
            style.underline()
        } else {
            style
        };
        frame.fill(x, y, w, 1, Style::new(Color::Reset, bg));
        if g.compact {
            frame.fill(x, y, w, 1, style);
            frame.centered(x, y, title, w, style);
        } else {
            let top = if primary {
                rgb(109, 178, 255)
            } else {
                rgb(45, 45, 45)
            };
            let bottom = if primary {
                rgb(0, 66, 149)
            } else {
                rgb(13, 13, 13)
            };
            frame.text(x, y - 1, &"▔".repeat(w), w, Style::new(top, bg));
            frame.text(x, y + 1, &"▁".repeat(w), w, Style::new(bottom, bg));
            let label_width = width(title) + 2;
            let padding = w.saturating_sub(label_width) / 2;
            frame.fill(x + padding, y, label_width.min(w), 1, style);
            frame.centered(x, y, title, w, style);
        }
        let top = if g.compact { y } else { y - 1 };
        let bottom = if g.compact { y } else { y + 1 };
        for row in top..=bottom {
            frame.widget_edges(row, x, x + w);
            frame.segments(row, [x, x + w]);
        }
    }
}

struct PromptGeometry {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    help_rows: usize,
    compact: bool,
}

impl PromptGeometry {
    fn inset(&self) -> usize {
        if self.compact { 0 } else { 3 }
    }
    fn inner(&self) -> usize {
        self.width.saturating_sub(2 * self.inset())
    }
    fn title_row(&self) -> usize {
        self.top + if self.compact { 0 } else { 3 }
    }
    fn input_row(&self) -> usize {
        self.title_row() + self.help_rows + if self.compact { 1 } else { 2 }
    }
    fn button_row(&self) -> usize {
        self.input_row() + if self.compact { 1 } else { 4 }
    }
}

const TOPICS: &[(&str, &[&str])] = &[
    (
        "Connect a provider",
        &[
            "A provider runs an AI model. An API key connects this app to your account and can spend its credit. The checker uses OpenRouter.",
            "1. Open https://openrouter.ai/settings/keys in your browser. Sign in, create a key, set a spending limit if you want one, and copy the key.",
            "2. Keep your draft somewhere safe and close the app. In the same zsh or bash terminal where you launch it, enter the command below. Then paste the key and press Enter. The terminal hides what you paste.",
            "read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY",
            "3. Run deslop. This terminal keeps the key until you close it. Open Writer team and check its connection status. For other services, that section gives the environment variable to use in place of OPENROUTER_API_KEY.",
        ],
    ),
    (
        "Writers and cost",
        &[
            "Writers propose edits. A separate checker, Jev, scores the writing and checks the meaning. Starting sends your text to the services used by the selected writers and checker. Testing a writer also makes a service request.",
            "Open Writer team to see each writer, provider and price. Adding another copy of a writer gives it another place on the team. A fallback writer can try a focused edit when progress stalls.",
            "Editing runs have no spending limit. Press s to finish the current round and stop, or x to stop now. Input and output prices count the text sent and received, per million tokens (pieces of text). A free price counts zero. Skipping the price leaves that writer's charges out of the estimate.",
        ],
    ),
    (
        "How edits are checked",
        &[
            "A unit is a section of your text. In each round, writers suggest edits for units that still need work. Each suggestion is a try. The dashboard lets you read a try and see why it advanced or was rejected.",
            "Content checks protect details such as numbers and quotations. Jev checks whether edits preserve meaning and scores 31 writing criteria. Each criterion has a minimum score, called its floor. The average helps you track progress.",
            "For a PASS, the assembled document must clear the content checks, all 31 floors and the final meaning check. Open Sections and keys on the dashboard to inspect individual checks, attempts and the activity log.",
        ],
    ),
    (
        "Keyboard shortcuts",
        &[
            "In setup, use Tab or Shift+Tab to move between controls. Enter activates a button. Ctrl+O opens a text file, Ctrl+N adds a writer, Ctrl+T tests the team, and Ctrl+R starts the run.",
            "In the writer team table, use the arrows to select a writer. Press a to add, p to set a price, or Delete, Backspace or d to remove a copy. Press t to test the team. In the model list, Space marks a model and Ctrl+S adds the marked models. Esc cancels.",
            "During a run, press g for Sections and keys. The menu lists the actions available now. Scroll with the arrows or Page Up and Page Down. Esc returns to the overview. Press s to stop after the round or x to stop now.",
            "In help, use Tab to move, Enter to choose, and the arrows to scroll. Esc goes back one screen. F1 closes the guide.",
        ],
    ),
    (
        "Read and keep a result",
        &[
            "After the run ends, press t to read the returned text. Press c to copy it, w to save it, or u to put it into setup for another edit. Open Sections and keys for the same actions. Press b to return to setup with the original input.",
            "PASS means the final document passed every required check. FAIL means a final check found a problem. INCOMPLETE means the run ended without a final decision. NO_EDITABLE_CONTENT means the app found only protected material and returned it unchanged.",
            "When a run falls short of PASS, inspect the returned text. It may be an edit that passed the meaning check or your original. A selected try is an individual proposal. The run folder holds the original, best text and report so you can return to them later.",
        ],
    ),
];

const INTRO: &str = "Add a writer with Ctrl+N, then paste your draft to start. For a typed draft or a loaded file, press Ctrl+R. Your team and the checker receive your text and may charge until it passes or you stop. After the run, press t to read the result.\n\nChoose a topic. Use Tab and Enter, or click.";

#[derive(Default)]
pub struct Guide {
    current: Option<usize>,
    focus: Option<usize>,
    offset: usize,
    reveal: bool,
}

impl Guide {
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
            KeyCode::Tab => {
                self.focus = Some(self.focus.map_or(0, |i| (i + 1) % (TOPICS.len() + 1)));
                self.reveal = true;
            }
            KeyCode::BackTab => {
                self.focus = Some(
                    self.focus
                        .filter(|&i| i > 0)
                        .map_or(TOPICS.len(), |i| i - 1),
                );
                self.reveal = true;
            }
            code => self.offset = super::navigate(self.offset, code, viewport, usize::MAX),
        }
        false
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let (left, top, w, h) = centered_box(width, height, 76, 30);
        if x < left || x >= left + w || y < top || y >= top + h {
            return false;
        }
        if y == top + h - 1 {
            return self.back();
        }
        if self.current.is_none() {
            let topic_offset = topic_start(w.saturating_sub(2));
            let line = y.saturating_sub(top).saturating_add(self.offset);
            if let Some(topic) = line.checked_sub(topic_offset).filter(|&n| n < TOPICS.len()) {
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

    pub fn render(&mut self, frame: &mut Frame) {
        let bounds @ (_, _, w, h) = centered_box(frame.width, frame.height, 76, 30);
        if w == 0 || h == 0 {
            return;
        }
        let text_width = w.saturating_sub(2);
        let body_height = h - 1;
        let base = Style::new(PROMPT_TEXT, SURFACE);
        let button = Style::new(LIGHT, SURFACE).underline();
        let highlight = Style::new(LIGHT, INPUT_BG).bold();
        let mut lines: Vec<(String, Style, bool)> = Vec::new();
        if let Some(topic) = self.current {
            let (title, paragraphs) = TOPICS[topic];
            lines.push((title.to_owned(), base.bold(), false));
            lines.push((String::new(), base, false));
            lines.extend(
                wrap_terminal(&paragraphs.join("\n\n"), text_width)
                    .into_iter()
                    .map(|line| (line, base, false)),
            );
        } else {
            lines.push(("Edit your first text".into(), base.bold(), false));
            lines.extend(
                wrap_terminal(INTRO, text_width)
                    .into_iter()
                    .map(|line| (line, base, false)),
            );
            let start = lines.len();
            for (index, (title, _)) in TOPICS.iter().enumerate() {
                let style = if self.focus == Some(index) {
                    highlight
                } else {
                    button
                };
                lines.push(((*title).into(), style, true));
            }
            if self.reveal
                && let Some(index) = self.focus.filter(|&i| i < TOPICS.len())
            {
                self.offset = self.offset.min(start + index);
                if body_height > 0 {
                    self.offset = self
                        .offset
                        .max((start + index + 1).saturating_sub(body_height));
                }
            }
        }
        self.reveal = false;
        let back = if self.current.is_some() {
            "Back to topics"
        } else {
            "Close help"
        };
        let shown = if self.focus == Some(TOPICS.len()) {
            highlight
        } else {
            button
        };
        paint_reading(frame, bounds, &lines, &mut self.offset, Some((back, shown)));
    }
}

fn compact_button(frame: &mut Frame, x: usize, y: usize, w: usize, label: &str, style: Style) {
    let label_w = width(label);
    let size = (label_w + 2).min(w);
    let start = x + (w - size) / 2;
    frame.fill(start, y, size, 1, style);
    if size >= 2 {
        frame.text(start + 1, y, label, size - 2, style);
    } else if size == 1 {
        frame.text(start, y, label, size, style);
    }
    frame.segments(y, [start, start + size]);
}

fn topic_start(columns: usize) -> usize {
    1 + wrap_terminal(INTRO, columns).len()
}

pub fn render_reading(frame: &mut Frame, title: &str, details: &str, scroll: &mut usize) {
    let bounds @ (_, _, w, h) = centered_box(frame.width, frame.height, 78, 30);
    if w < 2 || h == 0 {
        return;
    }
    let base = Style::new(PROMPT_TEXT, SURFACE);
    let lines: Vec<_> = wrap_terminal(&format!("{title}\n\n{details}"), w)
        .into_iter()
        .map(|line| {
            let style = if line.trim_end().is_empty() {
                base
            } else {
                base.bold()
            };
            (line, style, false)
        })
        .collect();
    paint_reading(frame, bounds, &lines, scroll, None);
}

fn paint_reading(
    frame: &mut Frame,
    (left, top, w, h): (usize, usize, usize, usize),
    lines: &[(String, Style, bool)],
    scroll: &mut usize,
    guide_button: Option<(&str, Style)>,
) {
    let guide = guide_button.is_some();
    let margin = usize::from(guide);
    let x = left + margin;
    let right = left + w.saturating_sub(margin);
    let content_width = w.saturating_sub(2 * margin);
    let body_height = h - 1;
    let y = top + body_height;
    let box_region = DamageRegion::rect(left, top, w, h);
    frame.fill(left, top, w, h, Style::new(Color::Reset, SURFACE));
    frame.modal_box(&box_region);
    if guide {
        for row in top..y {
            frame.segments(row, [x, right]);
        }
    }
    *scroll = (*scroll).min(lines.len().saturating_sub(body_height));
    let visible = &lines[*scroll..lines.len().min(*scroll + body_height)];
    for (row, (line, style, centered)) in visible.iter().enumerate() {
        let row = top + row;
        if guide {
            frame.widget_edges(row, x, right);
            frame.segments(row, [x, right]);
        }
        if *centered {
            compact_button(frame, x, row, content_width, line, *style);
        } else {
            let line = line.trim_end();
            if line.is_empty() {
                frame.empty_segment(x, row, *style);
            } else {
                frame.text(x, row, line, content_width, *style);
                if guide {
                    frame.segment(x, row);
                }
                frame.segment(x + width(line), row);
            }
        }
    }
    let footer = if let Some((back, style)) = guide_button {
        compact_button(frame, left, y, w, back, style);
        ReadingFooter::Guide
    } else {
        let footer = Style::new(rgb(226, 226, 226), COMPACT_INPUT_BG);
        frame.fill(left, y, w, 1, Style::new(Color::Reset, COMPACT_INPUT_BG));
        frame.text(left, y, "Esc Close", w, footer.underline());
        if frame.width >= 21 {
            frame.text(left + 9, y, "  ↑↓ Scroll", w.saturating_sub(9), footer);
        }
        ReadingFooter::Close(footer)
    };
    frame.reading_pane(ReadingGeometry {
        footer,
        box_region,
        content_region: DamageRegion::new(x..right, top..top + visible.len()),
        footer_region: DamageRegion::rect(left, y, w, 1),
    });
}

pub struct Menu<A> {
    title: String,
    pub rows: Vec<(String, Option<A>)>,
    selected: usize,
    offset: usize,
    hits: Vec<(usize, usize)>,
    reveal: bool,
    detail_colors: Vec<Color>,
}

impl<A: Clone> Menu<A> {
    pub fn new(title: &str, rows: Vec<(String, Option<A>)>, selected: usize) -> Self {
        Self {
            title: title.into(),
            rows,
            selected,
            offset: 0,
            hits: Vec::new(),
            reveal: true,
            detail_colors: Vec::new(),
        }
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
            KeyCode::Enter => return self.rows.get(old).and_then(|(_, action)| action.clone()),
            KeyCode::BackTab => KeyCode::Up,
            KeyCode::Tab => KeyCode::Down,
            code => code,
        };
        let end = super::navigate(old, direction, height.min(24).saturating_sub(3), last);
        let step = if end < old { -1 } else { 1 };
        let mut index = end;
        while self.rows[index].1.is_none() {
            let candidate = index.saturating_add_signed(step).min(last);
            if candidate == index {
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
    }

    pub fn cancel_hit(&self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let (left, top, w, h) = centered_box(width, height, 48, 24);
        if height < 6 || y != top + h - 1 {
            return false;
        }
        let label = menu_keys(width);
        let start = left
            + w.saturating_sub(super::terminal::width(label) + 9) / 2
            + super::terminal::width(label);
        (start..start + 9).contains(&x)
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> Option<A> {
        let (left, _, w, _) = centered_box(width, height, 48, 24);
        if x < left || x >= left + w {
            return None;
        }
        let (_, index) = self.hits.iter().find(|(row, _)| *row == y)?;
        self.rows.get(*index).and_then(|(_, action)| action.clone())
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let (left, top, w, h) = centered_box(frame.width, frame.height, 48, 24);
        if w == 0 || h == 0 {
            return;
        }
        let bordered = frame.height >= 6 && w >= 2;
        let margin = usize::from(bordered);
        let menu_h = h.saturating_sub(margin);
        let body_height = menu_h.saturating_sub(margin * 2);
        let body_w = w.saturating_sub(margin * 2);
        let normal = Style::new(LIGHT, INPUT_BG);
        let highlighted = Style::new(rgb(221, 237, 249), rgb(1, 120, 212)).bold();
        let disabled = Style::new(rgb(121, 121, 121), INPUT_BG);
        let border = Style::new(ACCENT, INPUT_BG);
        frame.fill(left, top, w, menu_h, normal);
        frame.modal_box(&DamageRegion::rect(left, top, w, h));
        if bordered {
            let title_max = w.saturating_sub(6);
            let mut label = String::new();
            for character in self.title.chars() {
                if width(&label) + super::terminal::width(&character.to_string()) > title_max {
                    break;
                }
                label.push(character);
            }
            let title = format!(
                "╭─ {label} {}╮",
                "─".repeat(w.saturating_sub(width(&label) + 5))
            );
            frame.text(left, top, &title, w, border);
            for offset in [1, 2, width(&label) + 4, w - 1] {
                frame.segment(left + offset, top);
            }
            let bottom = top + menu_h - 1;
            frame.text(left, bottom, &format!("╰{}╯", "─".repeat(w - 2)), w, border);
            frame.segments(bottom, [left + 1, left + w - 1]);
            for y in top + 1..bottom {
                frame.text(left, y, "│", 1, border);
                frame.text(left + w - 1, y, "│", 1, border);
                frame.segments(y, [left + 1, left + w - 1]);
            }
        }

        let content_lines: Vec<(usize, String, Option<Color>)> = self
            .rows
            .iter()
            .enumerate()
            .flat_map(|(option, (label, _))| {
                let (summary, detail) = self
                    .detail_colors
                    .get(option)
                    .and_then(|&color| label.split_once('\n').map(|(a, b)| (a, Some((b, color)))))
                    .unwrap_or((label, None));
                wrap_terminal(summary, body_w)
                    .into_iter()
                    .map(move |line| (option, line, None))
                    .chain(detail.into_iter().flat_map(move |(text, color)| {
                        wrap_terminal(text, body_w)
                            .into_iter()
                            .map(move |line| (option, line, Some(color)))
                    }))
            })
            .collect();
        let start = content_lines.partition_point(|(option, _, _)| *option < self.selected);
        let end = content_lines.partition_point(|(option, _, _)| *option <= self.selected);
        if self.reveal {
            self.offset = super::reveal(self.offset, start..end, body_height);
            self.reveal = false;
        }
        self.offset = self
            .offset
            .min(content_lines.len().saturating_sub(body_height));
        self.hits.clear();
        for (i, (option, text, color)) in content_lines
            .iter()
            .skip(self.offset)
            .take(body_height)
            .enumerate()
        {
            let y = top + margin + i;
            let style = if *option == self.selected {
                highlighted
            } else if self.rows[*option].1.is_none() && self.rows[*option].0 == "Actions" {
                normal.bold()
            } else if self.rows[*option].1.is_none() {
                disabled
            } else {
                normal
            };
            frame.fill(left + margin, y, body_w, 1, style);
            let text_style = if self.detail_colors.get(*option).is_some() {
                style.bold()
            } else {
                style
            };
            frame.text(
                left + margin,
                y,
                text,
                body_w,
                color.map_or(text_style, |fg| Style { fg, ..text_style }),
            );
            frame.segments(y, [left + margin, left + margin + width(text).min(body_w)]);
            self.hits.push((y, *option));
        }
        let footer_ink = Style::new(PROMPT_TEXT, SURFACE);
        let columns = left..left + w;
        if bordered {
            let y = top + h - 1;
            let label = menu_keys(frame.width);
            frame.fill(left, y, w, 1, Style::new(Color::Reset, SURFACE));
            let x = left + w.saturating_sub(width(label) + 9) / 2;
            frame.text(x, y, label, w, footer_ink);
            frame.text(x + width(label), y, "Esc Close", w, footer_ink.underline());
        }
        frame.menu_geometry = Some(MenuGeometry {
            list: DamageRegion::new(columns.clone(), top..top + menu_h),
            footer: bordered.then(|| DamageRegion::new(columns, top + h - 1..top + h)),
            footer_ink,
        });
    }
}

fn menu_keys(width: usize) -> &'static str {
    if width >= 36 {
        "↑↓ Move  Enter Select  "
    } else if width >= 22 {
        "↑↓  Enter  "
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

    #[test]
    fn typing_replaces_the_prefilled_price() {
        let member = Member {
            provider: "groq".into(),
            model: "fixture-metered".into(),
            price_in: Some(0.004),
            price_out: Some(0.044),
            unmetered: false,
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
