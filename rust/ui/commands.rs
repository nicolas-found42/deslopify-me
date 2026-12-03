//! Search the actions available on the underlying setup or run screen.

use super::{
    MenuAction,
    edit::{Editor, first_line, input_start},
    terminal::{
        FOCUS, Frame, INK, LIGHT, MINT, MUTED, PAPER, PAPER_MUTED, SURFACE, Style, centered_box,
        width,
    },
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Commands {
    entries: Vec<(String, MenuAction)>,
    matches: Vec<usize>,
    query: Editor,
    selected: usize,
    offset: usize,
    capacity: usize,
    hit_rows: Range<usize>,
    hit_columns: Range<usize>,
}

impl Commands {
    pub fn new(rows: Vec<(String, Option<MenuAction>)>) -> Self {
        let entries: Vec<_> = rows
            .into_iter()
            .filter_map(|(label, action)| Some((label, action?)))
            .collect();
        Self {
            matches: (0..entries.len()).collect(),
            entries,
            query: Editor::default(),
            selected: 0,
            offset: 0,
            capacity: 0,
            hit_rows: 0..0,
            hit_columns: 0..0,
        }
    }

    pub fn filter(&mut self) {
        let query = self.query.text.to_lowercase();
        self.matches = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, (text, _))| {
                let text = text.to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| text.contains(word))
                    .then_some(index)
            })
            .collect();
        self.selected = 0;
        self.offset = 0;
        self.hit_rows = 0..0;
    }

    pub fn paste(&mut self, text: &str) {
        self.query.insert(first_line(text));
        self.filter();
    }

    pub fn editor(&mut self) -> &mut Editor {
        &mut self.query
    }

    pub fn step(&mut self, distance: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(distance)
            .min(self.matches.len().saturating_sub(1));
    }

    pub fn key(&mut self, key: KeyEvent, height: usize) -> Option<MenuAction> {
        let plain = key.modifiers.is_empty();
        match key.code {
            KeyCode::Esc | KeyCode::F(2) if plain && key.kind == KeyEventKind::Press => {
                return Some(MenuAction::Cancel);
            }
            KeyCode::Enter if plain && height >= 2 && key.kind == KeyEventKind::Press => {
                let index = *self.matches.get(self.selected)?;
                return Some(self.entries[index].1.clone());
            }
            KeyCode::Up | KeyCode::BackTab => self.step(-1),
            KeyCode::Down | KeyCode::Tab => self.step(1),
            KeyCode::PageUp => self.step(-(self.capacity as isize)),
            KeyCode::PageDown => self.step(self.capacity as isize),
            _ => {
                if self.query.handle(key, false, self.hit_columns.len().max(1)) {
                    self.filter();
                }
            }
        }
        None
    }

    pub fn click(&self, x: usize, y: usize) -> Option<MenuAction> {
        if !self.hit_columns.contains(&x) || !self.hit_rows.contains(&y) {
            return None;
        }
        let index = *self.matches.get(self.offset + y - self.hit_rows.start)?;
        Some(self.entries[index].1.clone())
    }

    pub fn render(&mut self, frame: &mut Frame, progress: f32) {
        // Keep the search field in place as matches disappear.
        let max_height = (self.entries.len() + 5).clamp(6, 15);
        let (left, top, w, max_h) = centered_box(frame.width, frame.height, 64, max_height);
        let h = max_h.min(self.matches.len().max(1) + 3 + usize::from(max_h >= 9));
        if w == 0 || h == 0 {
            return;
        }
        let inset = usize::from(w >= 12) + usize::from(w >= 40);
        let x = left + inset;
        let inner = w - 2 * inset;
        let normal = Style::new(LIGHT, SURFACE);
        let title = Style::new(INK, PAPER).bold();
        frame.fill(left, top, w, h, normal);
        let title_rows = usize::from(h >= 4);
        if title_rows > 0 {
            frame.fill(left, top, w, 1, title);
            frame.text(
                x,
                top,
                "Actions",
                inner,
                super::dialog::modal_heading(INK, PAPER, progress),
            );
            let count = if self.matches.is_empty() {
                "0 matches".into()
            } else {
                format!("{} of {}", self.selected + 1, self.matches.len())
            };
            let end = x + inner;
            if inner >= 10 + width(&count) {
                frame.text(
                    end - width(&count),
                    top,
                    &count,
                    width(&count),
                    Style::new(PAPER_MUTED, PAPER),
                );
            }
        }
        let query_y = top + title_rows;
        let field = Style::new(INK, PAPER);
        frame.fill(left, query_y, w, 1, field);
        let marker = if inner >= 3 { 2 } else { 0 };
        if marker > 0 {
            frame.text(x, query_y, "/", 1, field.bold());
        }
        let available = inner - marker;
        let start = input_start(&self.query, available.max(1));
        let query_x = x + marker;
        if self.query.text.is_empty() {
            frame.text(
                query_x,
                query_y,
                "Find an action",
                available,
                Style::new(PAPER_MUTED, PAPER),
            );
        } else {
            frame.text(
                query_x,
                query_y,
                &self.query.text[start..],
                available,
                field,
            );
            if let Some(selection) = self.query.selection().filter(|r| r.end > start) {
                let from = selection.start.max(start);
                let dx = width(&self.query.text[start..from]);
                frame.text(
                    query_x + dx,
                    query_y,
                    &self.query.text[from..selection.end],
                    available.saturating_sub(dx),
                    Style::new(LIGHT, FOCUS),
                );
            }
        }
        let cursor = width(&self.query.text[start..self.query.cursor]);
        if cursor < available {
            let value = if self.query.text.is_empty() {
                "Find an action"
            } else {
                &self.query.text[self.query.cursor..]
            };
            let glyph = value
                .graphemes(true)
                .next()
                .filter(|glyph| (1..=available - cursor).contains(&width(glyph)))
                .unwrap_or(" ");
            frame.text(
                query_x + cursor,
                query_y,
                glyph,
                available - cursor,
                Style::new(PAPER, INK),
            );
            frame.cursor_to(query_x + cursor, query_y);
        }
        let footer = usize::from(h >= 4);
        let gap = usize::from(max_h >= 9 && h >= 5);
        let first = query_y + 1 + gap;
        let end = top + h - footer;
        self.capacity = end.saturating_sub(first);
        self.offset = super::reveal(
            self.offset,
            self.selected..self.selected + 1,
            self.capacity.max(1),
        )
        .min(self.matches.len().saturating_sub(self.capacity));
        self.hit_rows = first..end;
        self.hit_columns = x..x + inner;
        if self.matches.is_empty() && first < end {
            frame.text(
                x,
                first,
                "No matching actions",
                inner,
                Style::new(MUTED, SURFACE),
            );
        }
        for (row, &index) in self
            .matches
            .iter()
            .skip(self.offset)
            .take(self.capacity)
            .enumerate()
        {
            let active = self.offset + row == self.selected;
            let style = if active {
                Style::new(LIGHT, FOCUS).bold()
            } else {
                normal
            };
            let y = first + row;
            frame.fill(x, y, inner, 1, style);
            let indent = if inner >= 6 { 2 } else { 0 };
            if active && indent > 0 {
                frame.text(x, y, "›", 1, style);
            }
            let entry = &self.entries[index].0;
            let (key, label) = entry.split_once("  ").unwrap_or(("", entry));
            let room = inner - indent;
            let key_w = width(key);
            if !key.is_empty() && width(label) + key_w + 3 <= room {
                frame.text(
                    x + inner - key_w - 1,
                    y,
                    key,
                    key_w,
                    Style::new(MINT, style.bg),
                );
                frame.text(x + indent, y, label, room - key_w - 2, style);
            } else {
                frame.text(x + indent, y, label, room, style);
            }
        }
        if footer > 0 {
            let hint = if self.matches.is_empty() {
                "Esc Close"
            } else if inner >= 37 {
                "↑↓ Choose    Enter Run    Esc Close"
            } else if inner >= 21 {
                "Enter Run   Esc Close"
            } else {
                "↵ Run  Esc"
            };
            frame.text(x, end, hint, inner, Style::new(MUTED, SURFACE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    #[test]
    fn filtered_action_requires_a_visible_row_and_deliberate_enter() {
        let mut actions = Commands::new(vec![(
            "F8  Writing desk".into(),
            Some(MenuAction::WritingDesk),
        )]);
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        actions.paste("desk writing");
        actions.render(&mut Frame::new(16, 1), 1.0);
        assert!(actions.key(enter, 1).is_none());
        actions.render(&mut Frame::new(16, 3), 1.0);
        let held = KeyEvent {
            kind: KeyEventKind::Repeat,
            ..enter
        };
        assert!(actions.key(held, 3).is_none());
        assert!(matches!(
            actions.key(enter, 3),
            Some(MenuAction::WritingDesk)
        ));
        actions.paste(" unmatched");
        actions.render(&mut Frame::new(16, 3), 1.0);
        assert!(actions.key(enter, 3).is_none());
        assert!(actions.click(3, 1).is_none());
    }
}
