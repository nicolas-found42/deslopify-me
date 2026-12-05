//! The studio window: journey bar, Explain panel, live story, modals and the tour.

use super::{
    live::{self, Tracker},
    picker::{Choice, Picker},
    run::{Event as RunEvent, Run},
    setup::Setup,
    theme::{self, AMBER, BG, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, SOFT, TEAL},
    words,
};
use crate::{
    api::{Client, StartRun, StopMode},
    engine::Snapshot,
    runner,
};
use eframe::egui::{self, Color32, Rect, Response, RichText, Stroke, pos2, vec2};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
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
    until: Instant,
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
    opened: bool,
    navigated: bool,
    return_focus: Option<egui::Id>,
}

const WIDE_WORKSPACE: f32 = 1260.0;

pub struct Studio {
    pub(super) setup: Setup,
    client: Option<Client>,
    pub(super) run: Option<Run>,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) tracker: Tracker,
    pub(super) stage: usize,
    followed: Option<usize>,
    pinned_term: Option<&'static str>,
    hover: Option<&'static str>,
    pub(super) shown: &'static str,
    pub(super) tour: Option<usize>,
    regions: [Rect; 4],
    pub(super) filter: StoryFilter,
    pub(super) editing: bool,
    pub(super) show_changes: bool,
    pub(super) selected: Option<usize>,
    pub(super) focus_part: Option<String>,
    pub(super) picker: Option<Picker>,
    palette: Option<Palette>,
    dock: Option<Dock>,
    show_explain: bool,
    show_story: Option<bool>,
    pub(super) price_edit: Option<(String, String, Option<String>)>,
    pub(super) start_problem: Option<String>,
    notices: Vec<Notice>,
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
            regions: [Rect::NOTHING; 4],
            filter: StoryFilter::All,
            editing: true,
            show_changes: true,
            selected: None,
            focus_part: None,
            picker: None,
            palette: None,
            dock: None,
            show_explain: true,
            show_story: None,
            price_edit: None,
            start_problem: None,
            notices: Vec::new(),
            cache: Default::default(),
            pipeline_motion: Default::default(),
            confirm_quit: false,
            quitting: false,
        }
    }

    pub(super) fn with_client(settings: &Value, client: Client) -> Self {
        Self {
            client: Some(client),
            ..Self::new(settings)
        }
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
        self.notices.push(Notice {
            text: text.into(),
            severity,
            until: Instant::now() + Duration::from_secs(5),
        });
    }

    /// Mark a widget as explainable: hovering it fills the Explain panel.
    pub(super) fn tip(&mut self, response: &Response, key: &'static str) {
        if response.hovered() || response.has_focus() {
            self.hover = Some(key);
        }
    }

    /// An underlined term that explains itself on hover.
    pub(super) fn term(&mut self, ui: &mut egui::Ui, text: &str, key: &'static str) {
        let response = ui.add(
            egui::Label::new(RichText::new(format!("{text} ⓘ")).color(INDIGO).underline())
                .sense(egui::Sense::click()),
        );
        if response.clicked() {
            self.pinned_term = if self.pinned_term == Some(key) {
                None
            } else {
                Some(key)
            };
            self.open_explanation(ui.ctx());
        }
        self.tip(&response, key);
    }

    // ---- the frame ------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.keys(&ctx);
        self.drops(&ctx);
        self.shown = self
            .hover
            .take()
            .or(self.pinned_term)
            .unwrap_or(words::STAGE_KEYS[self.stage.min(4)]);

        let wide = ui.available_width() >= WIDE_WORKSPACE;
        let tour_region = self
            .tour
            .and_then(|step| words::TOUR.get(step))
            .map(|entry| entry.2);
        self.regions.fill(Rect::NOTHING);
        self.journey(ui, wide);
        if wide {
            if self.show_story.unwrap_or(self.snapshot.is_some()) || tour_region == Some(3) {
                self.story(ui);
            }
            if self.show_explain || tour_region == Some(1) {
                self.explainer(ui);
            }
        } else if self.tour.is_none() {
            self.dock_dialog(&ctx);
        }
        let central = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(24))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("stage", self.stage))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.set_max_width(ui.available_width().min(1100.0));
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                match self.stage {
                                    0 => self.text_stage(ui),
                                    1 => self.helpers_stage(ui),
                                    2 => self.work_stage(ui),
                                    3 => self.final_stage(ui),
                                    _ => self.result_stage(ui),
                                }
                                ui.add_space(36.0);
                            });
                        });
                    });
            });
        self.regions[2] = central.response.rect;
        self.modals(&ctx);
        self.toasts(&ctx);
        self.tour_overlay(&ctx);
        self.close_guard(&ctx);
        // The panel displays hover information collected in the previous pass.
        if self
            .hover
            .or(self.pinned_term)
            .unwrap_or(words::STAGE_KEYS[self.stage.min(4)])
            != self.shown
        {
            ctx.request_repaint();
        }
        let busy = self.running()
            || self.setup.busy()
            || self.picker.as_ref().is_some_and(Picker::loading)
            || !self.notices.is_empty();
        if busy {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.setup.poll();
        if let Some(picker) = &mut self.picker {
            picker.poll();
        }
        self.notices.retain(|notice| notice.until > Instant::now());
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
                    let stage = live::run_stage(&snapshot);
                    if self.followed != Some(stage) {
                        self.followed = Some(stage);
                        self.stage = stage;
                        self.tour = None;
                    }
                    self.snapshot = Some(snapshot);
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
                    self.run = None;
                    self.start_problem = Some(error);
                    self.stage = 1;
                    if self.quitting {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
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

    fn open_palette(&mut self, ctx: &egui::Context) {
        self.dock = None;
        self.palette = Some(Palette {
            return_focus: ctx.memory(|memory| memory.focused()),
            ..Palette::default()
        });
    }

    fn dismiss_palette(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.palette.take().and_then(|palette| palette.return_focus) {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let command = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key));
        if self.confirm_quit || self.picker.is_some() || self.price_edit.is_some() {
            return;
        }
        if self.tour.is_some() {
            return;
        }
        if command(egui::Key::K) {
            if self.palette.is_some() {
                self.dismiss_palette(ctx);
            } else {
                self.open_palette(ctx);
            }
            return;
        }
        if self.palette.is_some()
            || (self.dock.is_some() && ctx.content_rect().width() < WIDE_WORKSPACE)
        {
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
                let on_team = self
                    .setup
                    .unique_members()
                    .iter()
                    .map(|m| m.spec())
                    .collect();
                self.picker = Some(Picker::new(action == Action::ChooseBackup, on_team));
                self.stage = 1;
            }
            Action::TestHelpers => {
                if self.setup.unique_members().is_empty() {
                    self.notify("Add a helper first.", Severity::Warning);
                } else {
                    self.setup.test_team();
                    self.stage = 1;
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
                    ctx.open_url(egui::OpenUrl::new_tab(format!(
                        "file://{}",
                        folder.display()
                    )));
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

    fn journey(&mut self, ui: &mut egui::Ui, wide: bool) {
        let panel = egui::Panel::top("journey")
            .frame(
                egui::Frame::new()
                    .fill(theme::CHROME)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| {
                let background = ui.painter().add(egui::Shape::Noop);
                let origin = ui.min_rect().min;
                ui.horizontal(|ui| {
                    theme::studio_mark(ui);
                    ui.label(
                        RichText::new("deslop studio")
                            .font(theme::manuscript(27.0))
                            .color(theme::ON_CHROME),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::chrome_button(ui, "Tour", false)
                            .on_hover_text("Take the tour · F1")
                            .clicked()
                        {
                            self.tour = Some(0);
                        }
                        if theme::chrome_button(
                            ui,
                            &format!("Actions  {}", words::keys("⌘K")),
                            self.palette.is_some(),
                        )
                        .clicked()
                        {
                            self.open_palette(ui.ctx());
                        }
                        if theme::chrome_button(
                            ui,
                            "Live story",
                            if wide {
                                self.show_story.unwrap_or(self.snapshot.is_some())
                            } else {
                                self.dock == Some(Dock::Story)
                            },
                        )
                        .clicked()
                        {
                            if wide {
                                self.show_story =
                                    Some(!self.show_story.unwrap_or(self.snapshot.is_some()));
                            } else {
                                self.toggle_dock(Dock::Story);
                            }
                        }
                        if theme::chrome_button(
                            ui,
                            "Explain",
                            if wide {
                                self.show_explain
                            } else {
                                self.dock == Some(Dock::Explain)
                            },
                        )
                        .clicked()
                        {
                            if wide {
                                self.show_explain = !self.show_explain;
                            } else {
                                self.toggle_dock(Dock::Explain);
                            }
                        }
                    });
                });
                ui.add_space(2.0);
                let subtitles = self.subtitles();
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 4.0 * ui.spacing().item_spacing.x) / 5.0;
                    for (step, subtitle) in subtitles.iter().enumerate() {
                        let current = step == self.stage;
                        let done = self.step_done(step);
                        let warn =
                            step == 1 && !self.setup.problems().is_empty() && self.run.is_none();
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
            });
        self.regions[0] = panel.response.rect;
    }

    fn toggle_dock(&mut self, dock: Dock) {
        self.dock = (self.dock != Some(dock)).then_some(dock);
    }

    fn open_explanation(&mut self, ctx: &egui::Context) {
        if ctx.content_rect().width() >= WIDE_WORKSPACE {
            self.show_explain = true;
        } else {
            self.dock = Some(Dock::Explain);
        }
    }

    fn dock_dialog(&mut self, ctx: &egui::Context) {
        let Some(dock) = self.dock else { return };
        let modal = egui::Modal::new(egui::Id::unique("studio-dock")).show(ctx, |ui| {
            ui.set_width(350.0_f32.min(ctx.content_rect().width() - 40.0));
            let close = ui.button("Close").clicked();
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 120.0).max(160.0))
                .show(ui, |ui| match dock {
                    Dock::Explain => self.explainer_content(ui),
                    Dock::Story => self.story_content(ui),
                });
            close
        });
        if modal.inner || modal.should_close() {
            self.dock = None;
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
            .frame(
                egui::Frame::new()
                    .fill(theme::DOCK)
                    .inner_margin(14)
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| self.explainer_content(ui));
        self.regions[1] = panel.response.rect;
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
        theme::eyebrow(ui, "GLOSSARY");
        egui::ScrollArea::vertical()
            .id_salt("glossary")
            .show(ui, |ui| {
                for entry in words::EXPLAIN.iter().skip(5) {
                    let selected = self.shown == entry.key;
                    let response = ui.selectable_label(
                        selected,
                        RichText::new(entry.title).color(if selected { INDIGO } else { INK }),
                    );
                    self.tip(&response, entry.key);
                    if response.clicked() {
                        self.pinned_term = if self.pinned_term == Some(entry.key) {
                            None
                        } else {
                            Some(entry.key)
                        };
                    }
                }
                ui.add_space(10.0);
                theme::eyebrow(ui, "SHORTCUTS");
                for (action, name, keys) in ACTIONS.iter().filter(|(_, _, keys)| !keys.is_empty()) {
                    if matches!(action, Action::Step(step) if *step > 0) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(words::keys(keys)).strong().color(INDIGO));
                        ui.label(theme::small(
                            name.replace("Go to step 1 · Your text", "Go to a step (1–5)"),
                        ));
                    });
                }
            });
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
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(14)
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| self.story_content(ui));
        self.regions[3] = panel.response.rect;
    }

    fn story_content(&mut self, ui: &mut egui::Ui) {
        let heading = ui.add(
            egui::Label::new(RichText::new("Live story").size(17.0).strong().color(INK))
                .sense(egui::Sense::hover()),
        );
        self.tip(&heading, "story");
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
                    let ending = live::ending(candidate);
                    let (icon, ink) = match ending {
                        Some(live::Ending::Scored) if became_best => ("★", TEAL),
                        Some(live::Ending::Scored) => ("✓", TEAL),
                        Some(live::Ending::Interrupted) => ("■", SOFT),
                        Some(_) => ("×", ROSE),
                        None => ("…", INDIGO),
                    };
                    let selected = self.selected == Some(attempt.id);
                    let body = live::story(candidate, became_best, fails_after);
                    let response = egui::Frame::new()
                        .fill(if selected { INDIGO_WASH } else { CARD })
                        .corner_radius(8)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(vec2(8.0, 18.0), egui::Sense::hover());
                                ui.painter().circle_filled(
                                    dot.center(),
                                    4.0,
                                    theme::writer_color(&candidate.model),
                                );
                                ui.label(RichText::new(icon).strong().color(ink));
                                ui.add(
                                    egui::Label::new(RichText::new(&body).color(INK).size(13.0))
                                        .wrap(),
                                );
                            });
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, selected, &body)
                    });
                    if response.has_focus() || response.hovered() {
                        ui.painter().rect_stroke(
                            response.rect,
                            8,
                            Stroke::new(
                                if response.has_focus() { 2.0 } else { 1.0 },
                                if response.has_focus() {
                                    theme::FOCUS
                                } else {
                                    LINE
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() {
                        select = Some((attempt.id, candidate.unit.clone()));
                    }
                }
            });
        if let Some((id, unit)) = select {
            self.selected = Some(id);
            self.focus_part = Some(unit);
            if self.stage < 2 {
                self.stage = 2;
            }
        }
    }

    // ---- modals ----------------------------------------------------------------------------

    fn modals(&mut self, ctx: &egui::Context) {
        if let Some(picker) = &mut self.picker {
            let mut choice = Choice::Keep;
            let modal = egui::Modal::new(egui::Id::unique("picker")).show(ctx, |ui| {
                choice = picker.ui(ui);
            });
            if modal.should_close() {
                choice = Choice::Cancel;
            }
            match choice {
                Choice::Keep => {}
                Choice::Cancel => self.picker = None,
                Choice::Use(models) => {
                    let backup = picker.backup;
                    self.setup.add_models(&models, backup);
                    self.picker = None;
                    self.save_team();
                }
            }
        }
        let reachable: [bool; 5] = std::array::from_fn(|step| self.reachable(step));
        let running = self.running();
        let finished = self.finished();
        let has_run = self.run.is_some();
        if let Some(palette) = &mut self.palette {
            let mut chosen = None;
            let modal = egui::Modal::new(egui::Id::unique("palette")).show(ctx, |ui| {
                ui.set_width(460.0_f32.min(ctx.content_rect().width() - 40.0));
                theme::title(ui, "Find an action");
                let input_id = ui.scope_id().with("palette-search");
                let focused = ui.memory(|memory| memory.has_focus(input_id));
                let key = |key| {
                    focused && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
                };
                let up = key(egui::Key::ArrowUp);
                let down = key(egui::Key::ArrowDown);
                let enter = key(egui::Key::Enter);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut palette.query)
                        .id(input_id)
                        .hint_text("Type what you want to do")
                        .desired_width(f32::INFINITY),
                );
                if !palette.opened {
                    field.request_focus();
                    palette.opened = true;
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
                            Action::CopyResult | Action::SaveResult | Action::EditAndRerun => {
                                finished
                            }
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
                if matching.is_empty() {
                    theme::caption(ui, "No matching actions.");
                    return;
                }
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
                if enter && has_selection {
                    chosen = Some(matching[palette.selected].0);
                }
                theme::caption(ui, "↑ ↓ to select · Enter to run · Esc to close");
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 205.0).max(120.0))
                    .show(ui, |ui| {
                        for (index, (action, name, keys)) in matching.into_iter().enumerate() {
                            let selected = has_selection && index == palette.selected;
                            let row = ui.horizontal(|ui| {
                                if ui.selectable_label(selected, *name).clicked() {
                                    chosen = Some(*action);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(theme::small(words::keys(keys)));
                                    },
                                );
                            });
                            if selected && (up || down || field.changed()) {
                                row.response.scroll_to_me(None);
                            }
                        }
                    });
            });
            if modal.should_close() {
                self.dismiss_palette(ctx);
            }
            if let Some(action) = chosen {
                self.palette = None;
                self.act(ctx, action);
            }
        }
        if self.confirm_quit {
            let modal = egui::Modal::new(egui::Id::unique("quit")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new("Stop the run and quit?").size(18.0).strong().color(INK));
                theme::caption(ui, "The helpers are still working. Quitting stops them now and keeps the best version so far in the run folder.");
                ui.horizontal(|ui| {
                    if ui.button("Keep working").clicked() {
                        self.confirm_quit = false;
                    }
                    if ui.add(theme::primary("Stop and quit", ROSE)).clicked() {
                        if self.run.as_ref().is_some_and(|run| run.stop(StopMode::Now)) {
                            self.confirm_quit = false;
                            self.quitting = true;
                            self.notify("Stopping the run before closing Studio…", Severity::Info);
                        }
                    }
                });
            });
            if modal.should_close() {
                self.confirm_quit = false;
            }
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

    fn toasts(&mut self, ctx: &egui::Context) {
        if self.notices.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for notice in &self.notices {
                    let (fill, ink) = match notice.severity {
                        Severity::Info => (INK, Color32::WHITE),
                        Severity::Warning => (theme::AMBER_WASH, AMBER),
                        Severity::Error => (theme::ROSE_WASH, ROSE),
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(14, 9))
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 16,
                            spread: 0,
                            color: Color32::from_black_alpha(50),
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(560.0);
                            ui.add(egui::Label::new(RichText::new(&notice.text).color(ink)).wrap());
                        });
                    ui.add_space(6.0);
                }
            });
    }

    // ---- the tour ------------------------------------------------------------------------

    fn tour_overlay(&mut self, ctx: &egui::Context) {
        let Some(step) = self.tour else {
            return;
        };
        let Some(&(title, body, region)) = words::TOUR.get(step) else {
            self.tour = None;
            return;
        };
        let screen = ctx.content_rect();
        let preferred = self.regions[region];
        let target = if preferred == Rect::NOTHING {
            self.regions[0]
        } else {
            preferred
        };
        if target == Rect::NOTHING {
            ctx.request_repaint();
            return;
        }
        let width = 360.0_f32.min(screen.width() - 24.0);
        let anchor = if preferred == Rect::NOTHING
            || target.width() > screen.width() * 0.74 && target.height() >= 140.0
        {
            pos2(screen.center().x - width * 0.5, screen.top() + 142.0)
        } else if target.height() < 140.0 {
            pos2(
                (target.center().x - width / 2.0)
                    .clamp(screen.min.x + 12.0, screen.max.x - width - 12.0),
                target.max.y + 16.0,
            )
        } else if target.center().x < screen.center().x {
            target.right_top() + vec2(20.0, 40.0)
        } else {
            target.left_top() + vec2(-width - 40.0, 40.0)
        };
        let id = egui::Id::unique("tour");
        let area = egui::Area::new(id)
            .kind(egui::UiKind::Modal)
            .sense(egui::Sense::hover())
            .order(egui::Order::Foreground)
            .fixed_pos(anchor);
        let dialog = egui::Modal::new(id)
            .area(area)
            .backdrop_color(Color32::TRANSPARENT)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let painter = ctx.layer_painter(ui.layer_id());
                let dim = Color32::from_black_alpha(120);
                for rect in [
                    Rect::from_min_max(screen.min, pos2(screen.max.x, target.min.y)),
                    Rect::from_min_max(pos2(screen.min.x, target.max.y), screen.max),
                    Rect::from_min_max(
                        pos2(screen.min.x, target.min.y),
                        pos2(target.min.x, target.max.y),
                    ),
                    Rect::from_min_max(
                        pos2(target.max.x, target.min.y),
                        pos2(screen.max.x, target.max.y),
                    ),
                ] {
                    painter.rect_filled(rect, 0, dim);
                }
                painter.rect_stroke(
                    target.shrink(2.0),
                    12,
                    Stroke::new(3.0, Color32::from_rgb(255, 196, 60)),
                    egui::StrokeKind::Inside,
                );

                egui::Frame::new()
                    .fill(CARD)
                    .corner_radius(14)
                    .inner_margin(18)
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(60),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 36.0);
                        ui.label(theme::small(format!(
                            "Tour · {} of {}",
                            step + 1,
                            words::TOUR.len()
                        )));
                        ui.label(RichText::new(title).size(19.0).strong().color(INDIGO));
                        ui.add(
                            egui::Label::new(RichText::new(words::keys(body)).color(INK)).wrap(),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if step > 0 && ui.button("← Back").clicked() {
                                self.tour = Some(step - 1);
                            }
                            let last = step + 1 == words::TOUR.len();
                            let next = egui::Button::new(
                                RichText::new(if last { "Start using it" } else { "Next →" })
                                    .color(Color32::WHITE),
                            )
                            .fill(INDIGO);
                            if ui.add(next).clicked() {
                                self.tour = if last { None } else { Some(step + 1) };
                            }
                            if !last && ui.link("Skip the tour").clicked() {
                                self.tour = None;
                            }
                        });
                    });
            });
        if dialog.should_close() {
            self.tour = None;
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
