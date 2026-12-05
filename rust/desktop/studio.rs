//! The studio window: journey bar, Explain panel, live story, modals and the tour.

mod dialogs;
mod draft;

pub(super) use draft::DraftMode;
use draft::{Draft, DraftReplacement};
mod panels;
mod starts;

use super::{
    live::{self, Tracker},
    picker::Picker,
    run::{Event as RunEvent, Run, Submission},
    setup::Setup,
    theme, words,
};
use crate::{
    api::{Client, RunProgress, StopMode},
    runner,
};
use eframe::egui::{self, Rect, Response};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StoryFilter {
    All,
    Improvements,
    Problems,
}

pub(super) enum Severity {
    Info,
    Warning,
    Error,
}

pub(super) struct Notice {
    text: String,
    severity: Severity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Picker,
    Palette,
    Quit,
    ReplaceDraft,
    Tour,
    Explanation,
    Attempt,
    Dock,
}

/// Everything the palette and the keyboard can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    OpenFile,
    ClearDraft,
    AddHelpers,
    ChooseBackup,
    TestHelpers,
    Start,
    StopAfterRound,
    StopNow,
    CopyResult,
    SaveResult,
    EditAndRerun,
    StartFresh,
    OpenRunFolder,
    Tour,
    ToggleExplain,
    ToggleStory,
    ToggleMotion,
    Step(usize),
}

const ACTIONS: &[(Action, &str, &str)] = &[
    (Action::OpenFile, "Open a text file", "⌘O"),
    (Action::AddHelpers, "Add helpers", "⌘N"),
    (Action::ChooseBackup, "Choose a backup helper", ""),
    (Action::TestHelpers, "Test my helpers", "⌘T"),
    (Action::Start, "Start improving the text", "⌘↩"),
    (Action::StopAfterRound, "Stop after this round", "⌘."),
    (Action::StopNow, "Stop the run now", ""),
    (Action::CopyResult, "Copy the result", "⌘⇧C"),
    (Action::SaveResult, "Save the result as a file", "⌘S"),
    (Action::EditAndRerun, "Edit the result and run again", ""),
    (Action::StartFresh, "Start fresh with new text", ""),
    (Action::OpenRunFolder, "Open the run folder", ""),
    (Action::Tour, "Take the tour", "F1"),
    (Action::ToggleExplain, "Explain the current step", ""),
    (Action::ToggleStory, "Show or hide Live story", ""),
    (Action::ToggleMotion, "Toggle reduced motion", ""),
    (Action::Step(0), "Go to step 1 · Your text", "⌘1"),
    (Action::Step(1), "Go to step 2 · Your helpers", "⌘2"),
    (Action::Step(2), "Go to step 3 · Watch it work", "⌘3"),
    (Action::Step(3), "Go to step 4 · Final check", "⌘4"),
    (Action::Step(4), "Go to step 5 · Your result", "⌘5"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dock {
    Explain,
    Story,
}

#[derive(Default)]
struct Palette {
    query: String,
    selected: usize,
    navigated: bool,
}

const WIDE_WORKSPACE: f32 = 1260.0;

pub struct Studio {
    pub(super) setup: Setup,
    client: Option<Client>,
    pub(super) run: Option<Run>,
    pending_start: Option<Arc<Submission>>,
    pub(super) snapshot: Option<Arc<RunProgress>>,
    pub(super) tracker: Tracker,
    pub(super) stage: usize,
    followed: Option<usize>,
    pinned_term: Option<&'static str>,
    hover: Option<&'static str>,
    pub(super) shown: &'static str,
    pub(super) tour: Option<usize>,
    tour_regions: [Rect; 4],
    explanation: Option<&'static str>,
    dialog: Option<Dialog>,
    pub(super) draft: Draft,
    draft_replacement: Option<DraftReplacement>,
    return_focus: Option<egui::Id>,
    pub(super) filter: StoryFilter,
    pub(super) show_changes: bool,
    pub(super) selected: Option<usize>,
    pub(super) focus_part: Option<String>,
    pub(super) picker: Option<Picker>,
    palette: Option<Palette>,
    dock: Option<Dock>,
    focus_in_dock: Option<egui::Id>,
    show_explain: bool,
    show_story: Option<bool>,
    pub(super) price_edit: Option<super::stages::PriceEdit>,
    pub(super) focus_backup_chooser: bool,
    pub(super) start_problem: Option<String>,
    notice: Option<Notice>,
    pub(super) cache: super::stages::Cache,
    pub(super) pipeline_motion: super::stages::PipelineMotion,
    confirm_quit: bool,
    quitting: bool,
}

impl Studio {
    pub fn new(settings: &Value) -> Self {
        let setup = Setup::new(settings);
        let first_time = setup.team.is_empty();
        Self {
            setup,
            client: None,
            run: None,
            pending_start: None,
            snapshot: None,
            tracker: Tracker::default(),
            stage: 0,
            followed: None,
            pinned_term: None,
            hover: None,
            shown: words::STAGE_KEYS[0],
            tour: first_time.then_some(0),
            tour_regions: [Rect::NOTHING; 4],
            explanation: None,
            dialog: None,
            draft: Draft::default(),
            draft_replacement: None,
            return_focus: None,
            filter: StoryFilter::All,
            show_changes: true,
            selected: None,
            focus_part: None,
            picker: None,
            palette: None,
            dock: None,
            focus_in_dock: None,
            show_explain: true,
            show_story: None,
            price_edit: None,
            focus_backup_chooser: false,
            start_problem: None,
            notice: None,
            cache: Default::default(),
            pipeline_motion: Default::default(),
            confirm_quit: false,
            quitting: false,
        }
    }

    pub(super) fn with_client(settings: &Value, client: Client) -> Self {
        let mut studio = Self::new(settings);
        studio.setup.refresh_readiness(client.clone());
        studio.client = Some(client);
        studio
    }

    pub(super) fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.result.is_none())
    }

    pub(super) fn finished(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.result.is_some())
    }

    pub(super) fn result_text(&self) -> Option<String> {
        self.run
            .as_ref()?
            .result
            .as_ref()
            .map(|result| result.text.clone())
    }

    pub(super) fn notify(&mut self, text: impl Into<String>, severity: Severity) {
        self.notice = Some(Notice {
            text: text.into(),
            severity,
        });
    }

    pub(super) fn check_effort(&mut self, member: &crate::providers::Member) {
        if let Some(client) = self.client.clone() {
            self.setup.check_effort(client, member);
        } else {
            self.notify("The editing API is unavailable.", Severity::Error);
        }
    }

    pub(super) fn check_connections(&mut self) {
        if let Some(client) = self.client.clone() {
            self.setup.refresh_readiness(client);
        } else {
            self.notify("The editing API is unavailable.", Severity::Error);
        }
    }

    pub(super) fn tip(&mut self, response: &Response, key: &'static str) {
        if response.hovered() || response.has_focus() {
            self.hover = Some(key);
        }
    }

    pub(super) fn term(&mut self, ui: &mut egui::Ui, text: &str, key: &'static str) {
        let response = theme::info_button(ui, text);
        self.tip(&response, key);
        if response.clicked() {
            self.pinned_term = Some(key);
            self.explanation = Some(key);
        }
    }

    fn current_dialog(&self) -> Option<Dialog> {
        if self.confirm_quit {
            Some(Dialog::Quit)
        } else if self.draft_replacement.is_some() {
            Some(Dialog::ReplaceDraft)
        } else if self.picker.is_some() {
            Some(Dialog::Picker)
        } else if self.palette.is_some() {
            Some(Dialog::Palette)
        } else if self.tour.is_some() {
            Some(Dialog::Tour)
        } else if self.explanation.is_some() {
            Some(Dialog::Explanation)
        } else if self.selected.is_some() {
            Some(Dialog::Attempt)
        } else {
            self.dock.map(|_| Dialog::Dock)
        }
    }

    // ---- the frame ------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        theme::zoom(&ctx);
        if ctx.content_rect().width() >= WIDE_WORKSPACE {
            self.dock = None;
            self.focus_in_dock = None;
        }
        self.poll(&ctx);
        self.close_guard(&ctx);
        if self.current_dialog().is_none() {
            if self.run.is_some()
                && let Some(stage) = self.snapshot.as_deref().map(live::run_stage)
                && self.followed != Some(stage)
            {
                if self.followed.is_none() || self.followed == Some(self.stage) {
                    self.stage = stage;
                }
                self.followed = Some(stage);
            }
            self.keys(&ctx);
            if self.current_dialog().is_none() {
                self.drops(&ctx);
            }
        }
        let modal_open = self.current_dialog().is_some();
        let mut restoring = None;
        if !modal_open && self.dialog.is_some() {
            if ctx.memory(|mem| mem.top_modal_layer().is_some()) {
                ctx.request_repaint();
            } else {
                self.dialog = None;
                restoring = self.return_focus.take();
                if let Some(id) = restoring {
                    ctx.memory_mut(|mem| mem.request_focus(id));
                }
            }
        }
        let previous_focus = ctx.memory(|mem| mem.focused());
        self.shown = self
            .hover
            .take()
            .or(self.pinned_term)
            .unwrap_or(words::STAGE_KEYS[self.stage.min(4)]);

        let scope =
            egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::GenericContainer);
        let fallback_focus = ui
            .scope_builder(scope, |ui| {
                if modal_open {
                    ui.disable();
                    ctx.accesskit_node_builder(ui.unique_id(), |node| node.set_hidden());
                }
                self.workspace(ui)
            })
            .inner;
        if let Some(id) = restoring
            && !ctx
                .read_response(id)
                .is_some_and(|response| response.enabled())
        {
            ctx.memory_mut(|mem| mem.request_focus(fallback_focus));
            ctx.request_repaint();
        }
        if let Some(dialog) = self.current_dialog() {
            if self.dialog.is_none() {
                self.return_focus = if modal_open {
                    previous_focus
                } else {
                    ctx.memory(|mem| mem.focused()).or(previous_focus)
                };
            }
            let opening = self.dialog != Some(dialog);
            self.dialog = Some(dialog);
            self.show_dialog(&ctx, dialog, opening);
            if self.current_dialog().is_none()
                && let Some(id) = self.return_focus
            {
                ctx.memory_mut(|memory| memory.request_focus(id));
            }
        }
        let next_explanation = self
            .hover
            .or(self.pinned_term)
            .unwrap_or(words::STAGE_KEYS[self.stage.min(4)]);
        if next_explanation != self.shown {
            ctx.request_repaint();
        }
        if self.running() || self.setup.busy() || self.picker.as_ref().is_some_and(Picker::loading)
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui) -> egui::Id {
        let colors = theme::colors(ui);
        let wide = ui.available_width() >= WIDE_WORKSPACE;
        self.tour_regions.fill(Rect::NOTHING);
        let journey_focus = self.journey(ui, wide);
        self.feedback(ui);
        let story = (wide
            && (self.show_story.unwrap_or(self.snapshot.is_some()) || self.tour == Some(3)))
        .then(|| self.reserve_story(ui));
        let explain = (wide && (self.show_explain || self.tour == Some(1)))
            .then(|| self.reserve_explainer(ui));
        let central = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.bg)
                    .inner_margin(if wide { 18 } else { 10 }),
            )
            .show(ui, |ui| {
                theme::visible_scrollbars(ui);
                egui::ScrollArea::vertical()
                    .animated(false)
                    .id_salt(("stage", self.stage))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if self.stage < 3
                            && let Some(snapshot) = &self.snapshot
                        {
                            let text = super::stages::phase_words(snapshot);
                            theme::status(ui, text, colors.soft, snapshot.status == "error");
                        }
                        match self.stage {
                            0 => self.text_stage(ui),
                            1 => self.helpers_stage(ui),
                            2 => self.work_stage(ui),
                            3 => self.final_stage(ui),
                            _ => self.result_stage(ui),
                        }
                        ui.add_space(20.0);
                        theme::follow_focus(ui);
                    });
            });
        self.tour_regions[2] = central.response.rect;
        // The rails reserve their space before the main pane, then register their controls after it.
        if let Some(mut explain) = explain {
            self.explainer(&mut explain);
        }
        if let Some(mut story) = story {
            self.story(&mut story);
        }
        journey_focus
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.setup.poll();
        if let Some(picker) = &mut self.picker {
            picker.poll();
        }
        while let Some(event) = self.run.as_ref().and_then(|run| run.events.try_recv().ok()) {
            match event {
                RunEvent::Started(id) => self.start_confirmed(id),
                RunEvent::Status(status) => {
                    if let Some(run) = &mut self.run {
                        run.out_dir = Some(status.run_folder);
                    }
                    let snapshot = status.snapshot;
                    self.tracker.observe(&snapshot);
                    self.snapshot = Some(snapshot.into());
                }
                RunEvent::Finished(result) => {
                    if let Some(error) = &result.error {
                        self.notify(error.clone(), Severity::Error);
                    }
                    if let Some(run) = &mut self.run {
                        run.result = Some(result);
                    }
                    if self.quitting {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                RunEvent::StartFailed(failure) => self.start_failed(ctx, failure),
                RunEvent::Lost => {
                    self.leave_run(ctx, "The editing service no longer has this run. Your draft is ready to run again.".into());
                }
                RunEvent::RequestFailed(error) => {
                    if self.quitting {
                        self.quitting = false;
                        self.confirm_quit = true;
                    }
                    self.notify(error, Severity::Error);
                }
            }
        }
    }

    fn leave_run(&mut self, ctx: &egui::Context, problem: String) {
        self.replace_run(None);
        self.start_problem = Some(problem);
        self.stage = 1;
        self.confirm_quit = false;
        if std::mem::take(&mut self.quitting) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let command = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key));
        if command(egui::Key::K) {
            self.palette = Some(Palette::default());
            return;
        }
        let mut chosen = None;
        for (key, action) in [
            (egui::Key::O, Action::OpenFile),
            (egui::Key::N, Action::AddHelpers),
            (egui::Key::T, Action::TestHelpers),
            (egui::Key::Enter, Action::Start),
            (egui::Key::Period, Action::StopAfterRound),
            (egui::Key::S, Action::SaveResult),
            (egui::Key::Num1, Action::Step(0)),
            (egui::Key::Num2, Action::Step(1)),
            (egui::Key::Num3, Action::Step(2)),
            (egui::Key::Num4, Action::Step(3)),
            (egui::Key::Num5, Action::Step(4)),
        ] {
            if command(key) {
                chosen = Some(action);
            }
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::C,
            )
        }) {
            chosen = Some(Action::CopyResult);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            chosen = Some(Action::Tour);
        }
        if let Some(action) = chosen {
            self.act(ctx, action);
        }
    }

    fn drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let Some(path) = dropped.first().map(|file| file.path().to_path_buf()) else {
            return;
        };
        self.load_draft(&path);
    }

    pub(super) fn load_draft(&mut self, path: &Path) {
        if self.running() {
            self.notify(
                "Wait for the run to end before opening another text.",
                Severity::Warning,
            );
            return;
        }
        match read_draft(path) {
            Ok(text) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.request_draft_replacement(DraftReplacement::File {
                    text: crate::normalize_newlines(&text),
                    name,
                });
            }
            Err(message) => self.notify(message, Severity::Error),
        }
    }

    fn request_draft_replacement(&mut self, replacement: DraftReplacement) {
        if self.running() {
            return;
        }
        if self.draft.needs_confirmation(&replacement) {
            self.draft_replacement = Some(replacement);
        } else {
            self.replace_draft(replacement);
        }
    }

    fn replace_draft(&mut self, replacement: DraftReplacement) {
        let (text, mode, opened) = match replacement {
            DraftReplacement::File { text, name } => (text, DraftMode::Preview, Some(name)),
            DraftReplacement::Clear => {
                self.draft.open(String::new(), DraftMode::FocusEditor);
                self.notice = None;
                return;
            }
            DraftReplacement::Fresh => (String::new(), DraftMode::FocusEditor, None),
            DraftReplacement::Result(text) => (text, DraftMode::FocusEditor, None),
        };
        self.replace_run(None);
        self.draft.open(text, mode);
        self.notice = None;
        self.pinned_term = None;
        self.stage = 0;
        if let Some(name) = opened {
            self.notify(format!("Opened {name}."), Severity::Info);
        }
    }

    pub(super) fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::OpenFile => {
                if self.running() {
                    self.notify(
                        "Wait for the run to end before opening another text.",
                        Severity::Warning,
                    );
                    return;
                }
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Open a text file")
                    .add_filter("Text", &["txt", "md", "markdown", "text"])
                    .add_filter("All files", &["*"])
                    .pick_file()
                {
                    self.load_draft(&path);
                }
            }
            Action::ClearDraft => self.request_draft_replacement(DraftReplacement::Clear),
            Action::AddHelpers | Action::ChooseBackup => {
                if self.running() {
                    return;
                }
                if action == Action::ChooseBackup && self.price_edit.is_some() {
                    self.stage = 1;
                    self.notify(
                        "Save or cancel the price change before changing the backup helper.",
                        Severity::Warning,
                    );
                    return;
                }
                let Some(client) = self.client.clone() else {
                    self.notify("The editing API is unavailable.", Severity::Error);
                    return;
                };
                self.setup.refresh_readiness(client.clone());
                let first = crate::providers::PROVIDERS
                    .iter()
                    .position(|p| {
                        self.setup
                            .provider(p.id)
                            .is_some_and(|status| status.problem.is_none())
                    })
                    .unwrap_or(0);
                let configured = self
                    .setup
                    .unique_members()
                    .iter()
                    .map(|m| m.spec())
                    .collect();
                self.picker = Some(Picker::new(
                    action == Action::ChooseBackup,
                    configured,
                    client,
                    first,
                ));
                self.stage = 1;
            }
            Action::TestHelpers => {
                if self.running() {
                    self.notify(
                        "Wait for the run to end before testing helpers.",
                        Severity::Warning,
                    );
                    return;
                }
                if self.setup.unique_members().is_empty() {
                    self.notify("Add a helper first.", Severity::Warning);
                } else if let Some(client) = &self.client {
                    if !self.setup.testing() {
                        self.setup.test_team(client);
                    }
                    self.stage = 1;
                } else {
                    self.notify("The editing API is unavailable.", Severity::Error);
                }
            }
            Action::Start => self.start(),
            Action::StopAfterRound | Action::StopNow => {
                let (mode, message) = if action == Action::StopAfterRound {
                    (
                        StopMode::AfterRound,
                        "The run will stop when this round ends.",
                    )
                } else {
                    (
                        StopMode::Now,
                        "Stopping now. The result will be ready when the run ends.",
                    )
                };
                if self.running() && self.run.as_ref().is_some_and(|run| run.stop(mode)) {
                    self.notify(message, Severity::Info);
                }
            }
            Action::CopyResult => match self.result_text() {
                Some(text) => {
                    if !crate::clipboard::write(&text) {
                        ctx.copy_text(text);
                    }
                    self.notify("Result copied.", Severity::Info);
                }
                None => self.notify("The result is ready when the run ends.", Severity::Warning),
            },
            Action::SaveResult => self.save_result(),
            Action::EditAndRerun => {
                if let Some(text) = self.result_text() {
                    self.request_draft_replacement(DraftReplacement::Result(text));
                }
            }
            Action::StartFresh => self.request_draft_replacement(DraftReplacement::Fresh),
            Action::OpenRunFolder => {
                if let Some(folder) = self.run.as_ref().and_then(|run| run.out_dir.as_ref()) {
                    match reqwest::Url::from_file_path(folder) {
                        Ok(url) => ctx.open_url(egui::OpenUrl::new_tab(url.to_string())),
                        Err(()) => self.notify(
                            "Could not open the run folder at this path.",
                            Severity::Error,
                        ),
                    }
                }
            }
            Action::Tour => {
                self.tour = Some(0);
            }
            Action::ToggleExplain | Action::ToggleStory => {
                let dock = if action == Action::ToggleExplain {
                    Dock::Explain
                } else {
                    Dock::Story
                };
                if ctx.content_rect().width() < WIDE_WORKSPACE {
                    self.dock = Some(dock);
                } else {
                    match dock {
                        Dock::Explain => self.show_explain = !self.show_explain,
                        Dock::Story => {
                            self.show_story =
                                Some(!self.show_story.unwrap_or(self.snapshot.is_some()));
                        }
                    }
                }
            }
            Action::ToggleMotion => {
                let enabled = !theme::reduced_motion(ctx);
                theme::set_reduced_motion(ctx, enabled);
                self.notify(
                    if enabled {
                        "Reduced motion on."
                    } else {
                        "Reduced motion off."
                    },
                    Severity::Info,
                );
            }
            Action::Step(step) => {
                if self.reachable(step) {
                    self.stage = step;
                }
            }
        }
    }

    fn replace_run(&mut self, run: Option<Run>) {
        self.run = run;
        self.snapshot = None;
        self.tracker.reset();
        self.pipeline_motion = Default::default();
        self.followed = None;
        self.selected = None;
        self.focus_part = None;
        self.start_problem = None;
    }

    pub(super) fn reachable(&self, step: usize) -> bool {
        match self.snapshot.as_ref() {
            Some(snapshot) if self.run.is_some() => {
                let stage = live::run_stage(snapshot);
                step <= stage && (step >= 2 || !self.running())
            }
            _ => step <= 1,
        }
    }

    fn save_result(&mut self) {
        let Some(text) = self.result_text() else {
            self.notify("The result is ready when the run ends.", Severity::Warning);
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save the result")
            .set_file_name("deslopified.txt")
            .save_file()
        else {
            return;
        };
        let folder = self.run.as_ref().and_then(|run| run.out_dir.as_deref());
        match save_text(&path, &text, folder) {
            Ok(()) => self.notify(format!("Saved {}.", path.display()), Severity::Info),
            Err(message) => self.notify(message, Severity::Error),
        }
    }

    pub(super) fn save_team(&mut self) {
        if !self.setup.save() {
            self.notify(
                "Could not save your helpers for next time. They apply to this session.",
                Severity::Warning,
            );
        }
    }

    fn close_guard(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.running() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = !self.quitting;
        }
    }

    fn feedback(&mut self, ui: &mut egui::Ui) {
        let colors = theme::colors(ui);
        let Some(notice) = &self.notice else { return };
        let (fill, ink, prefix) = match notice.severity {
            Severity::Info => (colors.accent_wash, colors.ink, "Status"),
            Severity::Warning => (colors.warning_wash, colors.warning, "Warning"),
            Severity::Error => (colors.error_wash, colors.error, "Error"),
        };
        let mut dismiss = false;
        egui::Panel::top("feedback")
            .frame(egui::Frame::new().fill(fill).inner_margin(6))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    dismiss = ui
                        .button("Dismiss")
                        .accessible_name("Dismiss message")
                        .clicked();
                    egui::ScrollArea::vertical()
                        .id_salt("feedback-text")
                        .animated(false)
                        .max_height((ui.ctx().content_rect().height() * 0.42).clamp(72.0, 120.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            theme::status(
                                ui,
                                format!("{prefix}: {}", notice.text),
                                ink,
                                !matches!(notice.severity, Severity::Info),
                            );
                        });
                });
            });
        if dismiss {
            self.notice = None;
        }
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        Studio::ui(self, ui);
    }
}

/// Read a draft, explaining files that are not UTF-8 text.
pub(super) fn read_draft(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Err(
            "This file is not plain text. Export it as UTF-8 plain text and open the exported file."
                .into(),
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(
            "This file could not be found. Open it from its current location.".into(),
        ),
        Err(error) => Err(format!(
            "Cannot open this file. {}. Check that you can read the file, then open it again.",
            crate::os_reason(&error)
        )),
    }
}

/// Write the result, refusing to overwrite the run's own records.
pub(super) fn save_text(path: &Path, text: &str, run_folder: Option<&Path>) -> Result<(), String> {
    let failure = |reason: String| format!("Could not save {}. {reason}", path.display());
    if let Some(folder) = run_folder
        && runner::reserved_output_path(path, folder)
            .map_err(|error| failure(crate::os_reason(&error)))?
    {
        return Err(failure(
            "Choose a different place to keep the run records.".into(),
        ));
    }
    replace_file(path, text).map_err(|error| failure(crate::os_reason(&error)))
}

fn replace_file(path: &Path, content: &str) -> io::Result<()> {
    let temp = path.with_file_name(format!(".deslop-result-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o644);
        }
        let mut file = options.open(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_refuses_run_records_and_replaces_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let run = folder.path().join("run");
        std::fs::create_dir(&run).unwrap();
        std::fs::write(run.join("report.md"), "report").unwrap();
        let refused = save_text(&run.join("report.md"), "result", Some(&run));
        assert!(refused.unwrap_err().contains("run records"));
        assert_eq!(
            std::fs::read_to_string(run.join("report.md")).unwrap(),
            "report"
        );
        let target = folder.path().join("kept.txt");
        std::fs::write(&target, "old").unwrap();
        save_text(&target, "new", Some(&run)).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    }

    #[test]
    fn drafts_that_are_not_text_are_explained() {
        let folder = tempfile::tempdir().unwrap();
        let binary = folder.path().join("binary.txt");
        std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_draft(&binary).unwrap_err().contains("not plain text"));
        assert!(
            read_draft(&folder.path().join("missing.txt"))
                .unwrap_err()
                .contains("Open it from its current location")
        );
    }

    #[test]
    fn starting_fresh_discards_a_failed_runs_state() {
        let mut studio = Studio::new(&Value::Null);
        studio.start_problem = Some("The previous run could not start.".into());
        studio.snapshot = Some(Arc::new(RunProgress::default()));

        studio.act(&egui::Context::default(), Action::StartFresh);

        assert!(studio.start_problem.is_none());
        assert!(studio.snapshot.is_none());
        assert_eq!(studio.stage, 0);
    }

    #[test]
    fn every_palette_action_has_a_name() {
        assert!(ACTIONS.iter().all(|(_, name, _)| !name.is_empty()));
        assert!(
            ACTIONS
                .iter()
                .any(|(action, _, _)| *action == Action::Start)
        );
    }
}
