//! The studio window: journey bar, Explain panel, live story, modals and the tour.

use super::{
    live::{self, Tracker},
    picker::{Choice, Picker},
    run::{Event as RunEvent, Run},
    setup::Setup,
    theme::{self, AMBER, BG, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, SOFT},
    words,
};
use crate::{
    api::{Client, RunProgress, StartRun, StopMode},
    runner,
};
use eframe::egui::{self, Rect, Response, RichText, Stroke, vec2};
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
    Tour,
    Explanation,
    Attempt,
    Dock,
}

/// Everything the palette and the keyboard can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    OpenFile,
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
    (Action::StopNow, "Stop now and keep the best version", ""),
    (Action::CopyResult, "Copy the result", "⌘⇧C"),
    (Action::SaveResult, "Save the result as a file", "⌘S"),
    (Action::EditAndRerun, "Edit the result and run again", ""),
    (Action::StartFresh, "Start fresh with new text", ""),
    (Action::OpenRunFolder, "Open the run folder", ""),
    (Action::Tour, "Take the tour", "F1"),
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
    return_focus: Option<egui::Id>,
    pub(super) filter: StoryFilter,
    pub(super) editing: bool,
    pub(super) focus_editor: bool,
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
    pub(super) start_problem: Option<String>,
    notice: Option<Notice>,
    pub(super) cache: super::stages::Cache,
    pub(super) pipeline_motion: super::stages::PipelineMotion,
    confirm_quit: bool,
    quitting: bool,
}

impl Studio {
    pub fn new(settings: &Value) -> Self {
        let setup = Setup::new(settings, "");
        let first_time = setup.team.is_empty();
        Self {
            setup,
            client: None,
            run: None,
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
            return_focus: None,
            filter: StoryFilter::All,
            editing: true,
            focus_editor: false,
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

    pub(super) fn tip(&mut self, response: &Response, key: &'static str) {
        if response.hovered() || response.has_focus() {
            self.hover = Some(key);
        }
    }

    pub(super) fn term(&mut self, ui: &mut egui::Ui, text: &str, key: &'static str) {
        let response = ui.button(RichText::new(format!("{text} ⓘ")).color(INDIGO));
        self.tip(&response, key);
        if response.clicked() {
            self.pinned_term = Some(key);
            self.explanation = Some(key);
        }
    }

    fn current_dialog(&self) -> Option<Dialog> {
        if self.confirm_quit {
            Some(Dialog::Quit)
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
        let wide = ui.available_width() >= WIDE_WORKSPACE;
        self.tour_regions.fill(Rect::NOTHING);
        let journey_focus = self.journey(ui, wide);
        self.feedback(ui);
        if wide && (self.show_story.unwrap_or(self.snapshot.is_some()) || self.tour == Some(3)) {
            self.story(ui);
        }
        if wide && (self.show_explain || self.tour == Some(1)) {
            self.explainer(ui);
        }
        let central = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(if wide { 18 } else { 10 }),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .animated(false)
                    .id_salt(("stage", self.stage))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if self.stage != 4
                            && let Some(snapshot) = &self.snapshot
                        {
                            let text = super::stages::phase_words(snapshot);
                            theme::status(ui, text, SOFT, snapshot.status == "error");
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
        journey_focus
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.setup.poll();
        if let Some(picker) = &mut self.picker {
            picker.poll();
        }
        while let Some(event) = self.run.as_ref().and_then(|run| run.events.try_recv().ok()) {
            match event {
                RunEvent::Started(id) => {
                    if let Some(run) = &mut self.run {
                        run.id = Some(id);
                    }
                    self.save_team();
                }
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
                RunEvent::StartFailed(error) => {
                    self.leave_run(ctx, error);
                }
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
        self.run = None;
        self.snapshot = None;
        self.tracker.reset();
        self.followed = None;
        self.selected = None;
        self.focus_part = None;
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
                self.setup.draft = crate::normalize_newlines(&text);
                self.editing = false;
                self.stage = 0;
                self.followed = None;
                self.run = None;
                self.snapshot = None;
                self.start_problem = None;
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.notify(format!("Opened {name}."), Severity::Info);
            }
            Err(message) => self.notify(message, Severity::Error),
        }
    }

    pub(super) fn act(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::OpenFile => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Open a text file")
                    .add_filter("Text", &["txt", "md", "markdown", "text"])
                    .add_filter("All files", &["*"])
                    .pick_file()
                {
                    self.load_draft(&path);
                }
            }
            Action::AddHelpers | Action::ChooseBackup => {
                if self.running() {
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
                let on_team = self
                    .setup
                    .unique_members()
                    .iter()
                    .map(|m| m.spec())
                    .collect();
                self.picker = Some(Picker::new(
                    action == Action::ChooseBackup,
                    on_team,
                    client,
                    first,
                ));
                self.stage = 1;
            }
            Action::TestHelpers => {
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
            Action::StopAfterRound => {
                if self.running()
                    && self
                        .run
                        .as_ref()
                        .is_some_and(|run| run.stop(StopMode::AfterRound))
                {
                    self.notify(
                        "The run will stop when this round ends and keep the best version.",
                        Severity::Info,
                    );
                }
            }
            Action::StopNow => {
                if self.running() && self.run.as_ref().is_some_and(|run| run.stop(StopMode::Now)) {
                    self.notify(
                        "Stopping now. The best version so far is kept.",
                        Severity::Info,
                    );
                }
            }
            Action::CopyResult => match self.result_text() {
                Some(text) if crate::clipboard::write(&text) => {
                    self.notify("Result copied.", Severity::Info);
                }
                Some(text) => {
                    ctx.copy_text(text);
                    self.notify("Result copied.", Severity::Info);
                }
                None => self.notify("The result is ready when the run ends.", Severity::Warning),
            },
            Action::SaveResult => self.save_result(),
            Action::EditAndRerun => {
                if let Some(text) = self.result_text() {
                    self.reset(text);
                    self.editing = true;
                }
            }
            Action::StartFresh => {
                if !self.running() {
                    self.reset(String::new());
                    self.editing = true;
                }
            }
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

    fn reset(&mut self, draft: String) {
        self.setup.draft = draft;
        self.focus_editor = true;
        self.run = None;
        self.snapshot = None;
        self.tracker.reset();
        self.pipeline_motion = Default::default();
        self.pinned_term = None;
        self.followed = None;
        self.selected = None;
        self.focus_part = None;
        self.stage = 0;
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

    pub(super) fn start(&mut self) {
        if self.running() {
            return;
        }
        let problems = self.setup.problems();
        if !problems.is_empty() {
            self.stage = if crate::preservation::is_blank(&self.setup.draft) {
                0
            } else {
                1
            };
            self.start_problem = None;
            self.notify(problems[0].clone(), Severity::Warning);
            return;
        }
        let Some(client) = self.client.clone() else {
            self.start_problem = Some("The editing API is unavailable.".into());
            self.stage = 1;
            return;
        };
        let request = StartRun {
            text: self.setup.draft.clone(),
            team: Some(self.setup.team.clone()),
            backup: self.setup.fallback.clone(),
        };
        match Run::start(client, request) {
            Ok(run) => {
                self.run = Some(run);
                self.snapshot = None;
                self.tracker.reset();
                self.pipeline_motion = Default::default();
                self.followed = None;
                self.selected = None;
                self.focus_part = None;
                self.start_problem = None;
                self.tour = None;
            }
            Err(error) => {
                self.start_problem = Some(error);
                self.stage = 1;
            }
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

    // ---- top: the journey ------------------------------------------------------------

    fn journey(&mut self, ui: &mut egui::Ui, wide: bool) -> egui::Id {
        let panel = egui::Panel::top("journey")
            .frame(
                egui::Frame::new()
                    .fill(theme::CHROME)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| {
                let background = ui.painter().add(egui::Shape::Noop);
                let origin = ui.min_rect().min;
                let commands = ui
                    .horizontal_wrapped(|ui| {
                        theme::studio_mark(ui);
                        ui.label(
                            RichText::new("deslop studio")
                                .font(theme::manuscript(27.0))
                                .color(theme::ON_CHROME),
                        );
                        let commands = theme::chrome_button(
                            ui,
                            &format!("Actions  {}", words::keys("⌘K")),
                            self.palette.is_some(),
                        )
                        .accessible_name("Find an action");
                        if commands.clicked() {
                            self.palette = Some(Palette::default());
                        }
                        if theme::chrome_button(ui, "Tour", false)
                            .on_hover_text("Take the tour · F1")
                            .clicked()
                        {
                            self.tour = Some(0);
                        }
                        if theme::chrome_button(ui, "Explain", wide && self.show_explain).clicked()
                        {
                            if wide {
                                self.show_explain = !self.show_explain;
                            } else {
                                self.dock = Some(Dock::Explain);
                            }
                        }
                        if theme::chrome_button(
                            ui,
                            "Live story",
                            wide && self.show_story.unwrap_or(self.snapshot.is_some()),
                        )
                        .clicked()
                        {
                            if wide {
                                self.show_story =
                                    Some(!self.show_story.unwrap_or(self.snapshot.is_some()));
                            } else {
                                self.dock = Some(Dock::Story);
                            }
                        }
                        commands.id
                    })
                    .inner;
                ui.add_space(2.0);
                let subtitles = self.subtitles();
                if ui.available_width() < 900.0 {
                    let mut chosen = false;
                    let id = ui.make_persistent_id("compact-journey");
                    let escape = egui::ComboBox::is_open(ui.ctx(), id)
                        && ui.input(|input| input.key_pressed(egui::Key::Escape));
                    let journey = egui::ComboBox::from_id_salt("compact-journey")
                        .selected_text(format!(
                            "{}. {}",
                            self.stage + 1,
                            words::STAGE_NAMES[self.stage]
                        ))
                        .width(ui.available_width().min(275.0))
                        .show_ui(ui, |ui| {
                            for (step, subtitle) in subtitles.iter().enumerate() {
                                if ui
                                    .add_enabled(
                                        self.reachable(step),
                                        egui::Button::selectable(
                                            self.stage == step,
                                            self.step_label(step, subtitle),
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.stage = step;
                                    chosen = true;
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .accessible_name(format!(
                            "Journey. Step {} of 5. {}",
                            self.stage + 1,
                            words::STAGE_NAMES[self.stage]
                        ));
                    if chosen || escape {
                        journey.request_focus();
                    }
                } else {
                    ui.horizontal(|ui| {
                        let width =
                            (ui.available_width() - 4.0 * ui.spacing().item_spacing.x) / 5.0;
                        for (step, subtitle) in subtitles.iter().enumerate() {
                            let current = step == self.stage;
                            let done = self.step_done(step);
                            let warn = step == 1
                                && !self.setup.problems().is_empty()
                                && self.run.is_none();
                            let marker = if done && !current {
                                "✓".into()
                            } else {
                                format!("{:02}", step + 1)
                            };
                            let response = theme::chapter(
                                ui,
                                width,
                                words::STAGE_NAMES[step],
                                subtitle,
                                theme::Chapter {
                                    marker: &marker,
                                    current,
                                    warning: warn,
                                    reachable: self.reachable(step),
                                },
                            );
                            self.tip(&response, words::STAGE_KEYS[step]);
                            if response.clicked() {
                                self.stage = step;
                            }
                        }
                    });
                }
                let rect = Rect::from_min_max(origin, ui.min_rect().max).expand2(vec2(20.0, 10.0));
                ui.painter().set(
                    background,
                    theme::gradient(
                        rect,
                        [
                            theme::CHROME,
                            theme::CHROME,
                            theme::CHROME_EDGE,
                            theme::CHROME,
                        ],
                    ),
                );
                commands
            });
        self.tour_regions[0] = panel.response.rect;
        panel.inner
    }

    fn step_label(&self, step: usize, subtitle: &str) -> String {
        let state = if step == self.stage {
            "Current · "
        } else if self.step_done(step) {
            "Done · "
        } else {
            ""
        };
        format!(
            "{}. {}\n{state}{subtitle}",
            step + 1,
            words::STAGE_NAMES[step]
        )
    }

    fn dock_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(dock) = self.dock else { return };
        let title = match dock {
            Dock::Explain => "Explain",
            Dock::Story => "Live story",
        };
        if !opening && let Some(id) = self.focus_in_dock.take() {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        let modal = theme::dialog(ctx, "studio-dock", title, 350.0, |ui| {
            let close = ui.button("Close");
            if opening {
                close.request_focus();
            }
            match dock {
                Dock::Explain => self.explainer_content(ui),
                Dock::Story => self.story_content(ui),
            }
            close.clicked()
        });
        if modal.inner || modal.should_close() {
            self.dock = None;
            self.focus_in_dock = None;
        }
    }

    fn step_done(&self, step: usize) -> bool {
        let finished = self.finished();
        match step {
            0 => {
                !crate::preservation::is_blank(&self.setup.draft)
                    && (self.stage > 0 || self.run.is_some())
            }
            1 => self.run.is_some(),
            2 => self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| live::run_stage(snapshot) > step),
            3 => self.snapshot.as_ref().is_some_and(|snapshot| {
                live::run_stage(snapshot) > step && self.tracker.final_check_ran(snapshot)
            }),
            _ => finished,
        }
    }

    fn subtitles(&self) -> [String; 5] {
        let words_in_draft = crate::preservation::word_count(&self.setup.draft);
        let problems = self.setup.problems().len();
        let helpers = self.setup.team.len();
        let snapshot = self.snapshot.as_ref();
        [
            words::count(words_in_draft, "word"),
            if self.run.is_some() || problems == 0 {
                format!(
                    "{helpers} {}",
                    if helpers == 1 { "helper" } else { "helpers" }
                )
            } else {
                format!("{problems} to fix")
            },
            snapshot.map_or_else(
                || "not started".into(),
                |s| format!("round {}", s.iteration.max(1)),
            ),
            match snapshot {
                Some(s) if live::run_stage(s) == 3 => "checking…".into(),
                Some(s) if live::run_stage(s) == 4 && self.tracker.final_check_ran(s) => {
                    "done".into()
                }
                Some(s) if live::run_stage(s) == 4 => "skipped".into(),
                _ => "waiting".into(),
            },
            match snapshot {
                Some(s) if s.is_finished() => match (s.outcome_code.as_str(), s.status.as_str()) {
                    (_, "error") => "problem".into(),
                    ("PASS", _) => "passed".into(),
                    (_, "stopped") => "stopped".into(),
                    _ => "best so far".into(),
                },
                _ => "—".into(),
            },
        ]
    }

    // ---- left: Explain this -----------------------------------------------------------

    fn explainer(&mut self, ui: &mut egui::Ui) {
        let panel = egui::Panel::left("explain")
            .exact_size(238.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::DOCK)
                    .inner_margin(14)
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .animated(false)
                    .id_salt("explain-sidebar")
                    .show(ui, |ui| {
                        self.explainer_content(ui);
                        theme::follow_focus(ui);
                    });
            });
        self.tour_regions[1] = panel.response.rect;
    }

    fn explainer_content(&mut self, ui: &mut egui::Ui) {
        theme::eyebrow(ui, "EXPLAIN THIS");
        if let Some(entry) = words::explanation(self.shown) {
            egui::Frame::new()
                .fill(INDIGO_WASH)
                .corner_radius(12)
                .inner_margin(14)
                .show(ui, |ui| Self::explanation_card(ui, entry));
        }
        ui.add_space(10.0);
        self.guide(ui);
    }

    fn guide(&mut self, ui: &mut egui::Ui) {
        theme::eyebrow(ui, "GLOSSARY");
        for entry in words::EXPLAIN.iter().skip(5) {
            let response = ui.button(entry.title);
            self.tip(&response, entry.key);
            if response.clicked() {
                self.pinned_term = Some(entry.key);
                self.explanation = Some(entry.key);
                if self.dock.is_some() {
                    self.focus_in_dock = Some(response.id);
                }
            }
        }
        ui.add_space(10.0);
        theme::eyebrow(ui, "KEYBOARD SHORTCUTS");
        for (action, name, keys) in ACTIONS.iter().filter(|(_, _, keys)| !keys.is_empty()) {
            if matches!(action, Action::Step(step) if *step > 0) {
                continue;
            }
            let name = name.replace("Go to step 1 · Your text", "Go to a step (1–5)");
            ui.label(format!("{} · {name}", words::keys(keys)));
        }
        ui.label(words::keys("⌘+ / ⌘− / ⌘0 · Zoom in, out, or reset"));
    }

    fn explanation_card(ui: &mut egui::Ui, entry: &words::Explanation) {
        let width = ui.available_width();
        ui.set_width(width);
        let layout = |entry: &words::Explanation| {
            [
                RichText::new(entry.title).size(17.0).strong().color(INDIGO),
                RichText::new(entry.what).color(INK),
                theme::small("Why it matters").strong(),
                RichText::new(entry.why).color(SOFT),
            ]
            .map(|text| {
                egui::WidgetText::from(text).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Wrap),
                    width,
                    egui::FontSelection::Default,
                )
            })
        };
        let rows = layout(entry);
        // Reserve room for the tallest explanation so hover cannot move its
        // own glossary row. Use the current fonts and wrap width.
        let tallest = words::EXPLAIN
            .iter()
            .map(|entry| layout(entry).iter().map(|row| row.size().y).sum())
            .fold(0.0_f32, f32::max);
        let section_gap = 4.0;
        ui.set_min_height(tallest + 3.0 * ui.spacing().item_spacing.y + section_gap);
        let [title, what, why_title, why] = rows;
        ui.label(title);
        ui.label(what);
        ui.add_space(section_gap);
        ui.label(why_title);
        ui.label(why);
    }

    // ---- right: the live story ---------------------------------------------------------

    fn story(&mut self, ui: &mut egui::Ui) {
        let panel = egui::Panel::right("story")
            .exact_size(300.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(12)
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| {
                theme::heading(ui, "Live story");
                self.story_content(ui);
            });
        self.tour_regions[3] = panel.response.rect;
    }

    fn story_content(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (filter, name) in [
                (StoryFilter::All, "All"),
                (StoryFilter::Improvements, "Improvements"),
                (StoryFilter::Problems, "Problems"),
            ] {
                if ui.selectable_label(self.filter == filter, name).clicked() {
                    self.filter = filter;
                }
            }
        });
        ui.separator();
        self.story_entries(ui);
    }

    fn story_entries(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            ui.add(
                egui::Label::new(RichText::new(
                    "Nothing yet. When the helpers start, each attempt appears here as a short story.",
                ).color(SOFT))
                .wrap(),
            );
            return;
        };
        let checks = live::checks(Some(snapshot));
        let entries: Vec<_> = self
            .tracker
            .attempts()
            .filter(|attempt| {
                let ending = live::ending(&attempt.candidate);
                match self.filter {
                    StoryFilter::All => true,
                    StoryFilter::Improvements => {
                        ending == Some(live::Ending::Scored) && attempt.became_best
                    }
                    StoryFilter::Problems => matches!(
                        ending,
                        Some(
                            live::Ending::WriterFailed
                                | live::Ending::BrokeRule
                                | live::Ending::MeaningChanged
                        )
                    ),
                }
            })
            .collect();
        const SHOWN: usize = 300;
        let hidden = entries.len().saturating_sub(SHOWN);
        let mut select = None;
        egui::ScrollArea::vertical()
            .animated(false)
            .id_salt("story-list")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if entries.is_empty() {
                    ui.label(RichText::new("No attempts match this filter yet.").color(SOFT));
                }
                if hidden > 0 {
                    ui.label(theme::small(format!(
                        "{hidden} earlier attempts are in the run folder."
                    )));
                }
                let mut last_round = 0;
                for attempt in entries.iter().skip(hidden) {
                    let candidate = &attempt.candidate;
                    let round = attempt.round;
                    if round != last_round {
                        last_round = round;
                        ui.add_space(4.0);
                        theme::eyebrow(ui, &format!("ROUND {round}"));
                    }
                    let became_best = attempt.became_best;
                    let fails_after = candidate
                        .scores
                        .as_ref()
                        .map(|scores| live::failing(scores, &checks).len())
                        .or(candidate.n_fail);
                    let selected = self.selected == Some(attempt.id);
                    let body = live::story(candidate, became_best, fails_after);
                    let label = format!("Attempt {}: {body}", attempt.id + 1);
                    ui.push_id(attempt.id, |ui| {
                        let response = ui.selectable_label(selected, label);
                        if response.clicked() {
                            if self.dock.is_some() {
                                self.focus_in_dock = Some(response.id);
                            }
                            select = Some((attempt.id, candidate.unit.clone()));
                        }
                    });
                }
                theme::follow_focus(ui);
            });
        if let Some((id, unit)) = select {
            self.selected = Some(id);
            self.focus_part = Some(unit);
        }
    }

    // ---- modals ----------------------------------------------------------------------------

    fn show_dialog(&mut self, ctx: &egui::Context, dialog: Dialog, opening: bool) {
        match dialog {
            Dialog::Picker => self.picker_dialog(ctx, opening),
            Dialog::Palette => self.palette_dialog(ctx, opening),
            Dialog::Quit => self.quit_dialog(ctx, opening),
            Dialog::Tour => self.tour_dialog(ctx, opening),
            Dialog::Explanation => self.explanation_dialog(ctx, opening),
            Dialog::Attempt => self.attempt_dialog(ctx, opening),
            Dialog::Dock => self.dock_dialog(ctx, opening),
        }
    }

    fn picker_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let title = if picker.backup {
            "Choose a backup helper"
        } else {
            "Add helpers"
        };
        let modal = theme::dialog(ctx, "picker", title, 860.0, |ui| {
            picker.ui(ui, opening, |id| self.setup.provider(id))
        });
        match if modal.should_close() {
            Choice::Cancel
        } else {
            modal.inner
        } {
            Choice::Keep => {}
            Choice::Cancel => self.picker = None,
            Choice::Use(models) => {
                self.setup.add_models(&models, picker.backup);
                self.picker = None;
                self.save_team();
            }
        }
    }

    fn palette_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let reachable: [bool; 5] = std::array::from_fn(|step| self.reachable(step));
        let running = self.running();
        let finished = self.finished();
        let has_run = self.run.as_ref().is_some_and(|run| run.out_dir.is_some());
        let Some(palette) = &mut self.palette else {
            return;
        };
        let search = egui::Id::unique("studio-command-search");
        let search_focused = ctx.memory(|memory| memory.has_focus(search));
        let consume = |key| {
            search_focused && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
        };
        let up = consume(egui::Key::ArrowUp);
        let down = consume(egui::Key::ArrowDown);
        let enter = consume(egui::Key::Enter);
        let modal = theme::dialog(ctx, "palette", "Find an action", 460.0, |ui| {
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut palette.query)
                        .id(search)
                        .hint_text("Type what you want to do")
                        .desired_width(f32::INFINITY),
                )
                .accessible_name("Search commands");
            if opening {
                field.request_focus();
            }
            if field.changed() {
                palette.selected = 0;
                palette.navigated = false;
            }
            let needle = palette.query.to_lowercase();
            let matching: Vec<_> = ACTIONS
                .iter()
                .filter(|(action, name, _)| {
                    let available = match action {
                        Action::Step(step) => reachable[*step],
                        Action::StopAfterRound | Action::StopNow => running,
                        Action::CopyResult | Action::SaveResult | Action::EditAndRerun => finished,
                        Action::OpenRunFolder => has_run,
                        Action::OpenFile
                        | Action::AddHelpers
                        | Action::ChooseBackup
                        | Action::StartFresh => !running,
                        _ => true,
                    };
                    available && name.to_lowercase().contains(&needle)
                })
                .collect();
            let mut chosen = None;
            if matching.is_empty() {
                theme::status(ui, "No matching commands.", SOFT, false);
            } else {
                let had_selection = palette.navigated || !needle.trim().is_empty();
                if up || down {
                    palette.selected = if had_selection {
                        (palette.selected + matching.len() + usize::from(down) - usize::from(up))
                            % matching.len()
                    } else if up {
                        matching.len() - 1
                    } else {
                        0
                    };
                    palette.navigated = true;
                } else {
                    palette.selected = palette.selected.min(matching.len() - 1);
                }
                let has_selection = palette.navigated || !needle.trim().is_empty();
                if has_selection && enter {
                    chosen = Some(matching[palette.selected].0);
                }
                theme::caption(ui, "↑ ↓ to select · Enter to run · Esc to close");
                for (index, (action, name, keys)) in matching.into_iter().enumerate() {
                    let label = if keys.is_empty() {
                        (*name).to_owned()
                    } else {
                        format!("{name} · {}", words::keys(keys))
                    };
                    let selected = has_selection && index == palette.selected;
                    let response = ui.selectable_label(selected, label);
                    if response.clicked() {
                        chosen = Some(*action);
                    }
                    if selected && (up || down || field.changed()) {
                        response.scroll_to_me(None);
                    }
                }
            }
            (chosen, ui.button("Close").clicked())
        });
        let (chosen, close) = modal.inner;
        let shortcut = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        if modal.should_close() || close || shortcut {
            self.palette = None;
        } else if let Some(action) = chosen {
            self.palette = None;
            self.act(ctx, action);
        }
    }

    fn quit_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let modal = theme::dialog(ctx, "quit", "Stop the run and quit?", 420.0, |ui| {
            theme::caption(
                ui,
                "The helpers are still working. Quitting stops them now and keeps the best version so far in the run folder.",
            );
            ui.horizontal_wrapped(|ui| {
                let keep = ui.button("Keep working");
                if opening {
                    keep.request_focus();
                }
                let stop = ui.add(theme::primary("Stop and quit", ROSE));
                (keep.clicked(), stop.clicked())
            })
            .inner
        });
        let (keep, stop) = modal.inner;
        if stop {
            if self.run.as_ref().is_some_and(|run| run.stop(StopMode::Now)) {
                self.confirm_quit = false;
                self.quitting = true;
            } else {
                self.notify("Could not ask the editing API to stop.", Severity::Error);
            }
        } else if keep || modal.should_close() {
            self.confirm_quit = false;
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
        let Some(notice) = &self.notice else { return };
        let (fill, ink, prefix) = match notice.severity {
            Severity::Info => (INDIGO_WASH, INK, "Status"),
            Severity::Warning => (theme::AMBER_WASH, AMBER, "Warning"),
            Severity::Error => (theme::ROSE_WASH, ROSE, "Error"),
        };
        let mut dismiss = false;
        egui::Panel::top("feedback")
            .frame(egui::Frame::new().fill(fill).inner_margin(6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    dismiss = ui
                        .button("Dismiss")
                        .accessible_name("Dismiss message")
                        .clicked();
                    egui::ScrollArea::vertical()
                        .id_salt("feedback-text")
                        .max_height(62.0)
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

    fn tour_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(step) = self.tour else { return };
        let (title, body) = words::TOUR[step];
        let target = self.tour_regions[if step < self.tour_regions.len() {
            step
        } else {
            0
        }];
        let target = if target.is_positive() {
            target
        } else {
            self.tour_regions[0]
        };
        let modal = theme::dialog_with_spotlight(ctx, "tour", title, 400.0, Some(target), |ui| {
            theme::status(
                ui,
                format!("Tour · {} of {}", step + 1, words::TOUR.len()),
                SOFT,
                false,
            );
            ui.label(words::keys(body));
            ui.horizontal_wrapped(|ui| {
                let last = step + 1 == words::TOUR.len();
                let next = ui.add(theme::primary(
                    if last { "Start using it" } else { "Next" },
                    INDIGO,
                ));
                if opening {
                    next.request_focus();
                }
                if next.clicked() {
                    self.tour = if last { None } else { Some(step + 1) };
                    self.focus_editor = last && self.return_focus.is_none();
                }
                if step > 0 && ui.button("Back").clicked() {
                    self.tour = Some(step - 1);
                }
                if ui.button("Skip the tour").clicked() {
                    self.tour = None;
                    self.focus_editor = self.return_focus.is_none();
                }
            });
        });
        if modal.should_close() {
            self.tour = None;
            self.focus_editor = self.return_focus.is_none();
        }
    }

    fn explanation_dialog(&mut self, ctx: &egui::Context, opening: bool) {
        let Some(entry) = self.explanation.and_then(words::explanation) else {
            return;
        };
        let modal = theme::dialog(ctx, "definition", entry.title, 420.0, |ui| {
            ui.label(entry.what);
            theme::eyebrow(ui, "Why it matters");
            theme::caption(ui, entry.why);
            let close = ui.button("Close");
            if opening {
                close.request_focus();
            }
            close.clicked()
        });
        if modal.should_close() || modal.inner {
            self.explanation = None;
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
        Err(error) => Err(format!(
            "Cannot open this file. {}.",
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
                .contains("Cannot open")
        );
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
