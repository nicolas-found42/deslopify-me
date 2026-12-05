//! Draft content, saved checkpoint, and the lifetime of manuscript widgets.

use eframe::egui;

#[derive(Clone, Copy, Default)]
pub(in crate::desktop) enum DraftMode {
    Preview,
    #[default]
    Edit,
    FocusEditor,
}

#[derive(Default)]
pub(in crate::desktop) struct Draft {
    pub text: String,
    pub mode: DraftMode,
    checkpoint: String,
    revision: u64,
}

pub(super) enum DraftReplacement {
    File { text: String, name: String },
    Clear,
    Fresh,
    Result(String),
}

impl Draft {
    pub fn is_editing(&self) -> bool {
        !matches!(self.mode, DraftMode::Preview)
    }

    pub fn widget_id(&self, name: &'static str) -> egui::Id {
        egui::Id::unique((name, self.revision))
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn checkpoint(&mut self, text: &str) {
        self.checkpoint.clear();
        self.checkpoint.push_str(text);
    }

    pub(super) fn needs_confirmation(&self, replacement: &DraftReplacement) -> bool {
        if self.text.is_empty() {
            return false;
        }
        let changes_text = match replacement {
            DraftReplacement::File { text, .. } | DraftReplacement::Result(text) => {
                text != &self.text
            }
            DraftReplacement::Clear | DraftReplacement::Fresh => true,
        };
        changes_text
            && (self.text != self.checkpoint || matches!(replacement, DraftReplacement::Clear))
    }

    pub(super) fn open(&mut self, text: String, mode: DraftMode) {
        self.revision += 1;
        self.checkpoint.clone_from(&text);
        self.text = text;
        self.mode = mode;
    }
}
