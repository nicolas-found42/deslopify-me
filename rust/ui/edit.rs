//! UTF-8 text editing and soft wrapping for setup and the modal fields.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use std::ops::Range;
use std::time::{Duration, Instant};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use unicode_width::UnicodeWidthStr;

struct Change {
    start: usize,
    old: String,
    new: String,
    before: usize,
    anchor_before: Option<usize>,
    after: usize,
}

#[derive(Default)]
struct History {
    undo: Vec<Vec<Change>>,
    redo: Vec<Vec<Change>>,
    last_edit: Option<Instant>,
    inserted: usize,
    checkpoint: bool,
}

#[derive(Default)]
pub struct Editor {
    pub text: String,
    pub cursor: usize,
    anchor: Option<usize>,
    selecting_with_mouse: bool,
    vertical_column: Option<usize>,
    history: History,
}

impl Editor {
    pub fn new(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    pub fn at_end(text: String) -> Self {
        let cursor = text.len();
        Self {
            text,
            cursor,
            ..Self::default()
        }
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        self.anchor
            .filter(|&a| a != self.cursor)
            .map(|a| a.min(self.cursor)..a.max(self.cursor))
    }

    pub(super) fn cursor_position(&self) -> (usize, usize) {
        let before = &self.text[..self.cursor];
        let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
        let column = before
            .rsplit_once('\n')
            .map_or(before, |(_, tail)| tail)
            .graphemes(true)
            .count()
            + 1;
        (line, column)
    }

    pub fn pointer(&mut self, kind: MouseEventKind, target: usize) -> bool {
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                // Start a new selection even for a modified click.
                self.move_to(target, false);
                self.selecting_with_mouse = true;
            }
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Moved
                if self.selecting_with_mouse =>
            {
                self.move_to(target, true);
            }
            MouseEventKind::Up(MouseButton::Left) if self.selecting_with_mouse => {
                self.selecting_with_mouse = false;
            }
            _ => return false,
        }
        true
    }

    pub fn visual_target(&self, columns: usize, row: usize, column: usize) -> usize {
        let lines = layout(&self.text, columns);
        self.column_in_row(&lines, row.min(lines.len() - 1), column)
    }

    pub fn input_target(&self, start: usize, column: usize) -> usize {
        self.column(&(start..self.text.len()), column)
    }

    pub(super) fn move_page(&mut self, lines: &[Range<usize>], distance: isize) {
        let (row, column) = locate(&self.text, lines, self.cursor);
        let row = row.saturating_add_signed(distance).min(lines.len() - 1);
        let target = self.column_in_row(lines, row, column);
        self.move_to(target, false);
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
        self.vertical_column = None;
        self.history.checkpoint = true;
    }

    pub fn insert(&mut self, value: &str) {
        let replace = self.selection().unwrap_or(self.cursor..self.cursor);
        self.replace(replace, value);
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|range| &self.text[range])
    }

    pub fn cut(&mut self, multiline: bool) -> String {
        let selection = self.selection();
        if selection.is_none() && !multiline {
            return String::new();
        }
        let mut restore_column = None;
        let range = selection.unwrap_or_else(|| {
            let line = self.logical_line();
            restore_column = Some(self.text[line.start..self.cursor].graphemes(true).count());
            line.start..line.end + usize::from(line.end < self.text.len())
        });
        let cut = self.text[range.clone()].to_owned();
        self.replace(range, "");
        if let Some(column) = restore_column {
            let line = self.logical_line();
            self.cursor = self.text[line.clone()]
                .grapheme_indices(true)
                .nth(column)
                .map_or(line.end, |(offset, _)| line.start + offset);
        }
        cut
    }

    fn replace(&mut self, range: Range<usize>, value: &str) {
        if range.is_empty() && value.is_empty() {
            return;
        }
        let before = self.cursor;
        self.vertical_column = None;
        let removed = self.text[range.clone()].to_owned();
        let added = value.chars().count();
        let isolated = added > 1 || value.contains('\n') || removed.contains('\n');
        let now = Instant::now();
        let history = &mut self.history;
        let previous = history.undo.last().and_then(|group| group.last());
        let new_group = history.checkpoint
            || isolated
            || history.inserted + added > 100
            || history
                .last_edit
                .is_none_or(|last| now.duration_since(last) > Duration::from_secs(2))
            || previous.is_none_or(|change| change.old.is_empty() != removed.is_empty());
        if new_group {
            history.undo.push(Vec::new());
            history.inserted = 0;
        }
        let start = range.start;
        self.text.replace_range(range, value);
        self.cursor = grapheme_end_at(&self.text, start + value.len());
        if let Some(group) = history.undo.last_mut() {
            group.push(Change {
                start,
                old: removed,
                new: value.to_owned(),
                before,
                anchor_before: self.anchor,
                after: self.cursor,
            });
        }
        if history.undo.len() > 50 {
            history.undo.remove(0);
        }
        history.redo.clear();
        history.inserted += added;
        history.last_edit = Some(now);
        history.checkpoint = isolated;
        self.anchor = None;
    }

    fn undo(&mut self, redo: bool) -> bool {
        let history = &mut self.history;
        let (from, to) = if redo {
            (&mut history.redo, &mut history.undo)
        } else {
            (&mut history.undo, &mut history.redo)
        };
        let Some(changes) = from.pop() else {
            return false;
        };
        if redo {
            for change in &changes {
                self.text
                    .replace_range(change.start..change.start + change.old.len(), &change.new);
                self.cursor = change.after;
                self.anchor = None;
            }
        } else {
            for change in changes.iter().rev() {
                self.text
                    .replace_range(change.start..change.start + change.new.len(), &change.old);
                self.cursor = change.before;
                self.anchor = change.anchor_before;
            }
        }
        history.checkpoint = true;
        self.vertical_column = None;
        to.push(changes);
        true
    }

    pub(super) fn logical_line(&self) -> Range<usize> {
        let left = self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let right = self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |index| {
                let newline = self.cursor + index;
                newline - usize::from(self.text[..newline].ends_with('\r'))
            });
        left..right
    }
    fn previous(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |grapheme| self.cursor + grapheme.len())
    }

    fn word_search_range(&self, multiline: bool) -> Range<usize> {
        if multiline {
            self.logical_line()
        } else {
            0..self.text.len()
        }
    }

    fn previous_word(&self, multiline: bool) -> usize {
        let line = self.word_search_range(multiline);
        if multiline && self.cursor == line.start {
            return self.previous();
        }
        let left = &self.text[line.start..self.cursor];
        let search = if multiline {
            left.trim_end_matches(crate::preservation::is_space)
        } else {
            left
        };
        line.start + word_boundaries(search, !multiline).last().unwrap_or(0)
    }

    fn next_word(&self, multiline: bool) -> usize {
        let line = self.word_search_range(multiline);
        if multiline && self.cursor == line.end {
            return self.next();
        }
        let right = &self.text[self.cursor..line.end];
        let search = if multiline {
            right.trim_start_matches(crate::preservation::is_space)
        } else {
            right
        };
        word_boundaries(search, !multiline)
            .next()
            .map_or(line.end, |offset| line.end - search.len() + offset)
    }

    fn move_to(&mut self, cursor: usize, select: bool) {
        self.vertical_column = None;
        self.history.checkpoint = true;
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = cursor;
    }

    fn delete(&mut self, fallback: Range<usize>) {
        let selection = self.selection().unwrap_or(fallback);
        self.replace(selection, "");
    }

    pub fn handle(&mut self, event: KeyEvent, multiline: bool, columns: usize) -> bool {
        let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        let alt = event.modifiers.contains(KeyModifiers::ALT);
        let super_key = event.modifiers.contains(KeyModifiers::SUPER);
        let control = ctrl || alt || super_key;
        let select = event.modifiers.contains(KeyModifiers::SHIFT);
        match event.code {
            KeyCode::F(7) if multiline => {
                self.select_all();
                false
            }
            KeyCode::Char('a' | 'A') if ctrl && select && !multiline => {
                self.select_all();
                false
            }
            KeyCode::F(6) if multiline => {
                let line = self.logical_line();
                self.anchor = Some(line.start);
                self.cursor = line.end;
                self.vertical_column = None;
                false
            }
            KeyCode::Char('a' | 'e') if ctrl => {
                if !multiline {
                    let target = if event.code == KeyCode::Char('a') {
                        0
                    } else {
                        self.text.len()
                    };
                    self.move_to(target, false);
                    return false;
                }
                let lines = layout(&self.text, columns);
                let (row, _) = locate(&self.text, &lines, self.cursor);
                self.move_to(
                    if event.code == KeyCode::Char('a') {
                        self.visual_home(&lines[row])
                    } else {
                        self.visual_end(&lines, row)
                    },
                    false,
                );
                false
            }
            KeyCode::Char('z') if (ctrl || super_key) && multiline => self.undo(false),
            KeyCode::Char('y') if (ctrl || super_key) && multiline => self.undo(true),
            KeyCode::Char(c) if !control => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                true
            }
            KeyCode::Enter if multiline => {
                self.insert("\n");
                true
            }
            KeyCode::Char('w') if ctrl => {
                self.delete(self.previous_word(multiline)..self.cursor);
                true
            }
            KeyCode::Char('u') if ctrl => {
                let left = self.logical_line().start;
                self.delete(
                    if multiline && left == self.cursor {
                        self.previous()
                    } else {
                        left
                    }..self.cursor,
                );
                true
            }
            KeyCode::Char('k' | 'K') if ctrl => {
                let line = self.logical_line();
                if multiline && select {
                    self.delete(line.start..line.end + usize::from(line.end < self.text.len()));
                } else {
                    let end = if multiline && self.cursor == line.end {
                        self.next()
                    } else {
                        line.end
                    };
                    self.delete(self.cursor..end);
                }
                true
            }
            KeyCode::Backspace if !multiline && (ctrl || alt) => {
                self.delete(self.cursor..self.next_word(multiline));
                true
            }
            KeyCode::Backspace => {
                let left = if super_key {
                    self.logical_line().start
                } else if control {
                    self.previous_word(multiline)
                } else {
                    self.previous()
                };
                self.delete(left..self.cursor);
                true
            }
            KeyCode::Delete | KeyCode::Char('d') if event.code == KeyCode::Delete || ctrl => {
                let right = if alt {
                    self.next_word(multiline)
                } else {
                    self.next()
                };
                self.delete(self.cursor..right);
                true
            }
            KeyCode::Left => {
                let cursor = if control {
                    self.previous_word(multiline)
                } else if !select {
                    self.selection()
                        .map_or_else(|| self.previous(), |range| range.start)
                } else {
                    self.previous()
                };
                self.move_to(cursor, select);
                false
            }
            KeyCode::Right => {
                let cursor = if control {
                    self.next_word(multiline)
                } else if !select {
                    self.selection()
                        .map_or_else(|| self.next(), |range| range.end)
                } else {
                    self.next()
                };
                self.move_to(cursor, select);
                false
            }
            KeyCode::Home | KeyCode::End | KeyCode::Up | KeyCode::Down => {
                if ctrl && matches!(event.code, KeyCode::Home | KeyCode::End) {
                    return false;
                }
                if !multiline && matches!(event.code, KeyCode::Up | KeyCode::Down) {
                    return false;
                }
                if !multiline && matches!(event.code, KeyCode::Home | KeyCode::End) {
                    let target = if event.code == KeyCode::Home {
                        0
                    } else {
                        self.text.len()
                    };
                    self.anchor = None;
                    self.move_to(target, select);
                    return false;
                }
                let layout = layout(&self.text, columns);
                let (row, column) = locate(&self.text, &layout, self.cursor);
                let vertical = matches!(event.code, KeyCode::Up | KeyCode::Down);
                let goal = column.max(self.vertical_column.unwrap_or_default());
                let cursor = match event.code {
                    KeyCode::Home if control => 0,
                    KeyCode::End if control => self.text.len(),
                    KeyCode::Home => self.visual_home(&layout[row]),
                    KeyCode::End => self.visual_end(&layout, row),
                    KeyCode::Up if row > 0 => self.column_in_row(&layout, row - 1, goal),
                    KeyCode::Up => 0,
                    KeyCode::Down if row + 1 < layout.len() => {
                        self.column_in_row(&layout, row + 1, goal)
                    }
                    KeyCode::Down => self.text.len(),
                    _ => self.cursor,
                };
                self.move_to(cursor, select);
                self.vertical_column = vertical.then_some(goal);
                false
            }
            _ => false,
        }
    }

    fn column_in_row(&self, lines: &[Range<usize>], row: usize, goal: usize) -> usize {
        self.column(&lines[row], goal)
            .min(self.visual_end(lines, row))
    }

    fn visual_end(&self, lines: &[Range<usize>], row: usize) -> usize {
        let range = &lines[row];
        if lines
            .get(row + 1)
            .is_some_and(|next| next.start == range.end)
        {
            self.text[range.clone()]
                .grapheme_indices(true)
                .next_back()
                .map_or(range.start, |(offset, _)| range.start + offset)
        } else {
            range.end
        }
    }

    fn visual_home(&self, range: &Range<usize>) -> usize {
        if *range != self.logical_line() {
            return range.start;
        }
        let indent = self.text[range.clone()]
            .grapheme_indices(true)
            .find(|(_, grapheme)| !grapheme.chars().all(crate::preservation::is_space))
            .map_or(range.start, |(offset, _)| range.start + offset);
        if self.cursor == range.start || self.cursor > indent {
            indent
        } else {
            range.start
        }
    }

    fn column(&self, range: &Range<usize>, goal: usize) -> usize {
        let mut column = 0;
        for (offset, grapheme) in self.text[range.clone()].grapheme_indices(true) {
            let cells = grapheme.width();
            if column + cells > goal {
                return range.start + offset;
            }
            column += cells;
        }
        range.end
    }
}

fn grapheme_end_at(text: &str, offset: usize) -> usize {
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    if cursor
        .is_boundary(text, 0)
        .expect("complete grapheme context")
    {
        offset
    } else {
        cursor
            .next_boundary(text, 0)
            .expect("complete grapheme context")
            .unwrap_or(text.len())
    }
}

fn word_boundaries(text: &str, starts_only: bool) -> impl Iterator<Item = usize> + '_ {
    let mut previous = None;
    text.grapheme_indices(true)
        .filter_map(move |(offset, grapheme)| {
            // Treat letters, numbers, and underscores as word characters.
            // Rust's Alphabetic property also includes combining marks.
            crate::regexes! { WORD = r"^[\p{L}\p{N}_]$"; }
            let character = grapheme.chars().next()?;
            let next = if character.is_ascii() {
                character.is_ascii_alphanumeric() || character == '_'
            } else {
                WORD.is_match(character.encode_utf8(&mut [0; 4]))
            };
            let matched = previous.is_some_and(|prior| prior != next && (!starts_only || next));
            previous = Some(next);
            matched.then_some(offset)
        })
}

pub fn first_line(text: &str) -> &str {
    text.split([
        '\r', '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
    .next()
    .unwrap_or_default()
}

pub fn input_start(editor: &Editor, width: usize) -> usize {
    let mut start = editor.cursor;
    let mut cells = 0;
    for (offset, grapheme) in editor.text[..editor.cursor].grapheme_indices(true).rev() {
        cells += grapheme.width();
        if cells >= width {
            break;
        }
        start = offset;
    }
    start
}

pub fn locate(text: &str, layout: &[Range<usize>], cursor: usize) -> (usize, usize) {
    let row = layout
        .partition_point(|line| line.start <= cursor)
        .saturating_sub(1);
    let beginning = layout[row].start;
    (row, UnicodeWidthStr::width(&text[beginning..cursor]))
}

pub fn layout(text: &str, width: usize) -> Vec<Range<usize>> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut start = 0;
    let mut columns = 0;
    let mut word_boundary = None;
    for (i, grapheme) in text.grapheme_indices(true) {
        if grapheme.ends_with('\n') {
            lines.push(start..i);
            start = i + grapheme.len();
            columns = 0;
            word_boundary = None;
            continue;
        }
        let cells = grapheme.width();
        if columns + cells > width && i > start {
            let end = word_boundary.filter(|&space| space > start).unwrap_or(i);
            lines.push(start..end);
            start = end;
            columns = UnicodeWidthStr::width(&text[start..i]);
            word_boundary = None;
        }
        columns += cells;
        if grapheme.chars().all(char::is_whitespace) {
            word_boundary = Some(i + grapheme.len());
        }
    }
    lines.push(start..text.len());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_and_hit_testing_share_grapheme_cells() {
        let emoji = "👩🏽‍💻";
        let draft = format!("a{emoji}b");
        let word = Editor::new(draft.clone());
        assert_eq!(layout(&draft, 4), vec![0..draft.len()]);
        assert_eq!(
            layout(&draft, 3),
            vec![0..1 + emoji.len(), 1 + emoji.len()..draft.len()]
        );
        for column in [1, 2] {
            assert_eq!(word.visual_target(4, 0, column), 1);
        }
        assert_eq!(word.visual_target(4, 0, 3), 1 + emoji.len());
    }

    #[test]
    fn cursor_line_keeps_crlf_as_a_single_boundary() {
        let draft = Editor::new("first\r\nsecond".to_owned());
        assert_eq!(draft.logical_line(), 0..5);
        assert_eq!(layout(&draft.text, 40), vec![0..5, 7..13]);
    }

    #[test]
    fn cursor_and_backspace_walk_whole_graphemes() {
        let accent = "e\u{301}";
        let emoji = "👩🏽‍💻";
        let mut editor = Editor::at_end(format!("{accent}{emoji}"));
        editor.handle(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE), true, 20);
        assert_eq!(editor.cursor, accent.len());
        editor.handle(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE), true, 20);
        assert_eq!(editor.cursor, 0);
        editor.handle(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE), true, 20);
        assert_eq!(editor.cursor, accent.len());
        editor.handle(
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
            true,
            20,
        );
        assert_eq!(editor.text, emoji);
        assert_eq!(editor.cursor, 0);
    }

    #[test]
    fn insertion_may_join_the_grapheme_after_the_cursor() {
        let mut editor = Editor::new("\u{301}".to_owned());
        editor.insert("e");
        assert_eq!(editor.cursor, editor.text.len());
        assert!(editor.undo(false));
        assert_eq!(editor.text, "\u{301}");
        assert_eq!(editor.cursor, 0);
        assert!(editor.undo(true));
        assert_eq!(editor.cursor, editor.text.len());
    }
}
