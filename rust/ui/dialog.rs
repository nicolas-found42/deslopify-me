//! File, writer-price, and action dialogs.

use super::edit::{Editor, input_start};
use super::terminal::{BACKGROUND, DamageRegion, Frame, LIGHT, PromptMount, SURFACE, Style, width};
use crate::observe::rich_wrap;
use crate::providers::Member;
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
use crossterm::style::Color;
use std::{
    io,
    path::{Path, PathBuf},
};

const ACCENT: Color = rgb(254, 166, 43);
const PROMPT_TEXT: Color = rgb(225, 225, 225);
const INPUT_BG: Color = rgb(39, 39, 39);
const COMPACT_INPUT_BG: Color = rgb(38, 38, 38);
const PRIMARY_BG: Color = rgb(0, 83, 170);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}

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
    mounted: bool,
}

pub enum PromptAction {
    None,
    Submit,
    Close,
}

impl Prompt {
    pub fn focused_editor(&mut self) -> Option<&mut Editor> {
        (!self.reading && self.focus == 0).then_some(&mut self.value)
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
        Self {
            kind,
            value: Editor::new(value),
            title,
            compact_title,
            hint: instructions.clone(),
            instructions,
            placeholder,
            submit,
            focus: 0,
            reading: false,
            scroll: 0,
            mounted: false,
        }
    }

    pub fn error(&mut self, title: &'static str, message: &str) {
        self.compact_title = title;
        self.hint = format!("{message}\n{}", self.instructions);
        self.focus = 0;
    }

    pub fn key(&mut self, key: KeyEvent, width: usize) -> PromptAction {
        if self.reading {
            match key.code {
                KeyCode::Esc | KeyCode::F(1) => self.reading = false,
                KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
                KeyCode::Down => self.scroll = self.scroll.saturating_add(1),
                KeyCode::Home => self.scroll = 0,
                KeyCode::End => self.scroll = usize::MAX,
                _ => {}
            }
            return PromptAction::None;
        }
        let count = if width < 19 { 2 } else { 3 };
        match key.code {
            KeyCode::Esc => return PromptAction::Close,
            KeyCode::Enter if self.focus == 2 => return PromptAction::Close,
            KeyCode::Enter => return PromptAction::Submit,
            KeyCode::F(1) => {
                self.reading = true;
                self.scroll = 0;
            }
            KeyCode::Tab => self.focus = (self.focus + 1) % count,
            KeyCode::BackTab => self.focus = (self.focus + count - 1) % count,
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
            if y + 1 == bottom {
                self.reading = false;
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
            if g.width < 19 || x >= g.left + width_of(self.compact_title) + 2 {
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
        self.value.pointer(kind, target)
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
            rich_wrap(&self.hint, w.saturating_sub(2 * inset))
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
        if self.reading {
            render_reading(frame, self.title, &self.hint, &mut self.scroll);
            return;
        }
        let g = self.geometry(frame.width, frame.height);
        if g.width == 0 || g.height == 0 {
            return;
        }
        let fill = Style::new(Color::Reset, SURFACE);
        let edge = Style::new(ACCENT, SURFACE);
        let ink = Style::new(PROMPT_TEXT, SURFACE);
        frame.fill(g.left, g.top, g.width, g.height, fill);
        let box_area = DamageRegion {
            rows: g.top..g.top + g.height,
            columns: g.left..g.left + g.width,
        };
        frame.modal_box(&box_area);
        if !g.compact {
            let bar = |character: char| format!("█{}█", character.to_string().repeat(g.width - 2));
            frame.text(g.left, g.top, &bar('▀'), g.width, edge);
            frame.text(g.left, g.top + g.height - 1, &bar('▄'), g.width, edge);
            for row in [g.top, g.top + g.height - 1] {
                frame.segment(g.left + 1, row);
                frame.segment(g.left + g.width - 1, row);
            }
            for row in g.top + 1..g.top + g.height - 1 {
                frame.text(g.left, row, "█", 1, edge);
                frame.text(g.left + g.width - 1, row, "█", 1, edge);
                frame.segment(g.left + 1, row);
                if row > g.top + 1 && row < g.top + g.height - 2 {
                    frame.segment(g.left + g.inset(), row);
                    frame.segment(g.left + g.width - g.inset(), row);
                }
            }
        }
        let x = g.left + g.inset();
        let y = g.title_row();
        let inner = g.inner();
        let title = if !g.compact {
            self.title
        } else if g.width < 19 || (width_of(self.compact_title) + 9 > inner && g.height < 6) {
            ""
        } else {
            self.compact_title
        };
        let title_w = width(title);
        frame.text(x, y, title, inner, edge.bold());
        frame.segment(x, y);
        frame.segment(x + title_w, y);
        frame.widget_boundary(x, y);
        frame.widget_boundary(x + inner, y);
        if g.compact && (title_w == 0 || title_w + 9 <= inner) {
            let column = if title_w == 0 { x } else { x + title_w + 2 };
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
            frame.segment(column, y);
            frame.segment(column + width(help), y);
        }
        for (i, text) in rich_wrap(&self.hint, inner)
            .iter()
            .take(g.help_rows)
            .enumerate()
        {
            let row = y + i + 1;
            let text = text.trim_end();
            frame.text(x, row, text, inner, ink);
            frame.segment(x, row);
            frame.segment(x + width(text), row);
            frame.widget_boundary(x, row);
            frame.widget_boundary(x + inner, row);
        }
        self.render_input(frame, &g, self.focus == 0);
        let (submit_w, cancel_w, submit, cancel) = self.buttons(&g);
        self.render_button(frame, &g, x, submit_w, &submit, true);
        if cancel_w > 0 {
            self.render_button(frame, &g, x + submit_w + 1, cancel_w, cancel, false);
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
            frame.prompt_mount(PromptMount {
                first: box_area,
                second: vec![
                    DamageRegion {
                        rows: g.title_row()..input_end,
                        columns: x..x + inner,
                    },
                    DamageRegion {
                        rows: button_rows,
                        columns: x..x + submit_w + usize::from(cancel_w > 0) + cancel_w,
                    },
                ],
                unfocused: Box::new(unfocused),
            });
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
            frame.widget_boundary(x, row);
            frame.widget_boundary(x + inner, row);
        }
        if input_rows.end <= frame.height {
            frame.prompt_input(DamageRegion {
                rows: input_rows,
                columns: x..x + inner,
            });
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
                frame.segment(x + 1, row);
                frame.segment(end, row);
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
        frame.segment(inner_x, y);
        frame.segment(inner_x + width(&value[start..]).min(inner_w), y);
        if focused {
            if let Some(selected) = self.value.selection().filter(|range| range.end > start) {
                let selected = selected.start.max(start)..selected.end;
                let index = inner_x + width(&self.value.text[start..selected.start]);
                let take = inner_w.saturating_sub(index - inner_x);
                let style = Style::new(LIGHT, rgb(0, 47, 84));
                frame.text(index, y, &self.value.text[selected.clone()], take, style);
                frame.segment(index, y);
                frame.segment(index + width(&self.value.text[selected]).min(take), y);
            }
            let cursor = width(&self.value.text[start..self.value.cursor]).min(inner_w - 1);
            let value_offset = if self.value.text.is_empty() {
                0
            } else {
                self.value.cursor
            };
            let at_cursor = value[value_offset..].chars().next().unwrap_or(' ');
            let length = super::terminal::width(&at_cursor.to_string()).max(1);
            let style = Style::new(BACKGROUND, LIGHT);
            frame.text(inner_x + cursor, y, &at_cursor.to_string(), length, style);
            frame.segment(inner_x + cursor, y);
            frame.segment(inner_x + cursor + length, y);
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
            if w > 2 {
                frame.segment(x + 1, y);
                frame.segment(x + w - 1, y);
            }
        }
        let top = if g.compact { y } else { y - 1 };
        let bottom = if g.compact { y } else { y + 1 };
        for row in top..=bottom {
            frame.widget_boundary(x, row);
            frame.widget_boundary(x + w, row);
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

fn width_of(text: &str) -> usize {
    width(text)
}

pub fn render_reading(frame: &mut Frame, title: &str, details: &str, scroll: &mut usize) {
    let w = frame.width.min(78);
    let h = frame.height.min(30);
    if w < 2 || h == 0 {
        return;
    }
    let left = (frame.width - w) / 2;
    let top = (frame.height - h) / 2;
    let base = Style::new(PROMPT_TEXT, SURFACE).bold();
    let background = Style::new(Color::Reset, SURFACE);
    let footer = Style::new(rgb(226, 226, 226), COMPACT_INPUT_BG);
    frame.fill(left, top, w, h, background);
    frame.modal_box(&DamageRegion {
        rows: top..top + h,
        columns: left..left + w,
    });
    let contents = format!("{title}\n\n{details}");
    let lines = rich_wrap(&contents, w);
    *scroll = (*scroll).min(lines.len().saturating_sub(h - 1));
    for (row, text) in lines.iter().skip(*scroll).take(h - 1).enumerate() {
        let text = text.trim_end();
        if text.is_empty() {
            frame.empty_segment(left, top + row, Style::new(PROMPT_TEXT, SURFACE));
        } else {
            frame.text(left, top + row, text, w, base);
            frame.segment(left + width(text), top + row);
        }
    }
    let y = top + h - 1;
    frame.fill(left, y, w, 1, Style::new(Color::Reset, COMPACT_INPUT_BG));
    frame.text(left, y, "Esc Close", w, footer.underline());
    if frame.width >= 21 {
        frame.text(left + 9, y, "  ↑↓ Scroll", w.saturating_sub(9), footer);
    }
}

pub struct Menu<A> {
    title: String,
    pub rows: Vec<(String, Option<A>)>,
    selected: usize,
    offset: usize,
    hits: Vec<(usize, usize)>,
}

impl<A: Clone> Menu<A> {
    pub fn new(title: &str, rows: Vec<(String, Option<A>)>, selected: usize) -> Self {
        Self {
            title: title.into(),
            rows,
            selected,
            offset: 0,
            hits: Vec::new(),
        }
    }

    pub fn key(&mut self, key: KeyEvent, height: usize) -> Option<A> {
        if self.rows.is_empty() {
            return None;
        }
        let last = self.rows.len() - 1;
        let old = self.selected;
        let end = match key.code {
            KeyCode::Enter => {
                return self
                    .rows
                    .get(self.selected)
                    .and_then(|(_, action)| action.clone());
            }
            KeyCode::Up | KeyCode::BackTab => old.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => (old + 1).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::PageUp => old.saturating_sub(height.min(24).saturating_sub(3)),
            KeyCode::PageDown => (old + height.min(24).saturating_sub(3)).min(last),
            _ => old,
        };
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
        None
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> Option<A> {
        let (left, _, w, _) = menu_geometry(width, height);
        if x < left || x >= left + w {
            return None;
        }
        let (_, index) = self.hits.iter().find(|(row, _)| *row == y)?;
        self.rows.get(*index).and_then(|(_, action)| action.clone())
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let (left, top, w, h) = menu_geometry(frame.width, frame.height);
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
        frame.modal_box(&DamageRegion {
            rows: top..top + h,
            columns: left..left + w,
        });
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
            frame.text(
                left,
                top + menu_h - 1,
                &format!("╰{}╯", "─".repeat(w - 2)),
                w,
                border,
            );
            for y in top + 1..top + menu_h - 1 {
                frame.text(left, y, "│", 1, border);
                frame.text(left + w - 1, y, "│", 1, border);
                frame.segment(left + 1, y);
                frame.segment(left + w - 1, y);
            }
        }

        let content_lines: Vec<(usize, String)> = self
            .rows
            .iter()
            .enumerate()
            .flat_map(|(option, (label, _))| {
                rich_wrap(label, body_w)
                    .into_iter()
                    .map(move |line| (option, line))
            })
            .collect();
        let start = content_lines.partition_point(|(option, _)| *option < self.selected);
        let end = content_lines.partition_point(|(option, _)| *option <= self.selected);
        self.offset = self.offset.min(start).max(end.saturating_sub(body_height));
        self.offset = self
            .offset
            .min(content_lines.len().saturating_sub(body_height));
        self.hits.clear();
        for (i, (option, text)) in content_lines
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
            frame.text(left + margin, y, text, body_w, style);
            frame.segment(left + margin, y);
            self.hits.push((y, *option));
        }
        if bordered {
            let y = top + h - 1;
            let label = if frame.width >= 36 {
                "↑↓ Move  Enter Select  "
            } else if frame.width >= 22 {
                "↑↓  Enter  "
            } else {
                ""
            };
            let footer = Style::new(PROMPT_TEXT, SURFACE);
            frame.fill(left, y, w, 1, Style::new(Color::Reset, SURFACE));
            let x = left + w.saturating_sub(width(label) + 9) / 2;
            frame.text(x, y, label, w, footer);
            frame.text(x + width(label), y, "Esc Close", w, footer.underline());
        }
    }
}

fn menu_geometry(width: usize, height: usize) -> (usize, usize, usize, usize) {
    let w = width.min(48);
    let h = height.min(24);
    ((width - w) / 2, (height - h) / 2, w, h)
}

fn unquote(path: &str) -> &str {
    path.trim().trim_matches(['\'', '"'])
}

pub fn prompt_path(path: &str) -> PathBuf {
    PathBuf::from(crate::path_string(unquote(path)))
}

pub fn reason(error: &io::Error) -> String {
    let description = error.to_string();
    description
        .split_once(" (os error ")
        .map_or(description.as_str(), |(reason, _)| reason)
        .to_owned()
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
        Ok(text) => Ok(text.replace("\r\n", "\n").replace('\r', "\n")),
        Err(error) if error.kind() == io::ErrorKind::InvalidData =>
            Err("This file needs a different format. Export it as UTF-8 plain text and open the exported file.".into()),
        Err(error) => Err(failure(&reason(&error))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_prompt_preserves_pathlib_error_cases() {
        assert_eq!(prompt_path("''"), PathBuf::from("."));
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
