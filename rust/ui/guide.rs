//! Offline guide and its keyboard navigation.

use super::terminal::{DamageRegion, Frame, GuideGeometry, LIGHT, SURFACE, Style, width};
use crate::observe::wrap_terminal as wrap;
use crossterm::event::{KeyCode, KeyEvent};
use crossterm::style::Color;

const TOPICS: &[(&str, &[&str])] = &[
    (
        "Connect a provider",
        &[
            "A provider runs an AI model. An API key connects this app to your account and can spend its credit. The default writers and the checker use OpenRouter.",
            "1. Open https://openrouter.ai/settings/keys in your browser. Sign in, create a key, set a spending limit if you want one, and copy the key.",
            "2. Keep your draft somewhere safe and close the app. In the same zsh or bash terminal where you launch it, enter the command below. Then paste the key and press Enter. The terminal hides what you paste.",
            "read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY",
            "3. Run deslop --here. This terminal keeps the key until you close it. Open Writer team and check its connection status. For other services, that section gives the environment variable to use in place of OPENROUTER_API_KEY.",
        ],
    ),
    (
        "Writers and cost",
        &[
            "Writers propose edits. A separate checker, Jev, scores the writing and checks the meaning. Starting sends your text to the services used by the selected writers and checker. Testing a writer also makes a service request.",
            "Open Writer team to see each writer, provider and price. Adding another copy of a writer gives it another place on the team. A fallback writer can try a focused edit when progress stalls.",
            "Interactive runs have no spending limit. Press s to finish the current round and stop, or x to stop now. Command-line runs can use a budget in US dollars, checked between rounds. Input and output prices count the text sent and received, per million tokens (pieces of text). A free price counts zero. Skipping the price leaves that writer's charges out of the estimate.",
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

const INTRO: &str = "Paste or type your draft into the editor. You can also load a plain-text file. Read the message above Start run. When you’re ready, press Ctrl+R. After the run, press t to read the result.\n\nChoose a topic. Use Tab and Enter, or click.";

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
            KeyCode::Tab if self.current.is_some() => {
                self.focus = self.focus.is_none().then_some(TOPICS.len());
            }
            KeyCode::Tab => {
                self.focus = Some(self.focus.map_or(0, |i| (i + 1) % (TOPICS.len() + 1)));
                self.reveal = true;
            }
            KeyCode::BackTab if self.current.is_some() => {
                self.focus = self.focus.is_none().then_some(TOPICS.len());
            }
            KeyCode::BackTab => {
                self.focus = Some(
                    self.focus
                        .filter(|&i| i > 0)
                        .map_or(TOPICS.len(), |i| i - 1),
                );
                self.reveal = true;
            }
            KeyCode::Up => self.offset = self.offset.saturating_sub(1),
            KeyCode::Down => self.offset = self.offset.saturating_add(1),
            KeyCode::PageUp => self.offset = self.offset.saturating_sub(viewport),
            KeyCode::PageDown => self.offset = self.offset.saturating_add(viewport),
            KeyCode::Home => self.offset = 0,
            KeyCode::End => self.offset = usize::MAX,
            _ => {}
        }
        false
    }

    pub fn click(&mut self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let (left, top, w, h) = geometry(width, height);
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
        let (left, top, w, h) = geometry(frame.width, frame.height);
        if w == 0 || h == 0 {
            return;
        }
        let outside = Style::new(Color::Reset, SURFACE);
        let base = Style::new(
            Color::Rgb {
                r: 225,
                g: 225,
                b: 225,
            },
            SURFACE,
        );
        let button = Style::new(LIGHT, SURFACE).underline();
        let highlight = Style::new(
            LIGHT,
            Color::Rgb {
                r: 39,
                g: 39,
                b: 39,
            },
        )
        .bold();
        let region = DamageRegion {
            rows: top..top + h,
            columns: left..left + w,
        };
        frame.fill(left, top, w, h, outside);
        frame.modal_box(&region);
        let text_width = w.saturating_sub(2);
        let body_height = h.saturating_sub(1);
        for row in top..top + body_height {
            frame.segment(left + 1, row);
            frame.segment(left + w.saturating_sub(1), row);
        }
        let mut lines: Vec<(String, Style, bool)> = Vec::new();
        if let Some(topic) = self.current {
            let (title, paragraphs) = TOPICS[topic];
            lines.push((title.to_owned(), base.bold(), false));
            lines.push((String::new(), base, false));
            lines.extend(
                wrap(
                    &paragraphs.join("\n\n").replace(
                        "Run deslop --here.",
                        &format!("Run {} --here.", crate::command_name()),
                    ),
                    text_width,
                )
                .into_iter()
                .map(|line| (line, base, false)),
            );
        } else {
            lines.push(("Edit your first text".into(), base.bold(), false));
            lines.extend(
                wrap(INTRO, text_width)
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
        self.offset = self.offset.min(lines.len().saturating_sub(body_height));
        for (row, (line, style, centered)) in
            lines.iter().skip(self.offset).take(body_height).enumerate()
        {
            let y = top + row;
            frame.widget_boundary(left + 1, y);
            frame.widget_boundary(left + w.saturating_sub(1), y);
            frame.segment(left + 1, y);
            frame.segment(left + w.saturating_sub(1), y);
            if *centered {
                compact_button(frame, left + 1, y, text_width, line, *style);
            } else {
                let shown = line.trim_end();
                if shown.is_empty() {
                    frame.empty_segment(left + 1, y, *style);
                } else {
                    frame.text(left + 1, y, shown, text_width, *style);
                    frame.segment(left + 1, y);
                    frame.segment(left + 1 + width(shown), y);
                }
            }
        }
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
        compact_button(frame, left, top + h - 1, w, back, shown);
        frame.guide_geometry(GuideGeometry {
            box_region: region,
            content_region: DamageRegion {
                rows: top..top + lines.len().saturating_sub(self.offset).min(body_height),
                columns: left + 1..left + w.saturating_sub(1),
            },
            footer_region: DamageRegion {
                rows: top + h - 1..top + h,
                columns: left..left + w,
            },
        });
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
    frame.segment(start, y);
    frame.segment(start + size, y);
}

fn geometry(width: usize, height: usize) -> (usize, usize, usize, usize) {
    let w = width.min(76);
    let h = height.min(30);
    ((width - w) / 2, (height - h) / 2, w, h)
}

fn topic_start(columns: usize) -> usize {
    1 + wrap(INTRO, columns).len()
}
