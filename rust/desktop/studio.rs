//! The studio window: journey bar, Explain panel, live story, modals and the tour.

use super::{
    live::{self, Tracker},
    picker::{Choice, Picker},
    setup::Setup,
    theme::{self, AMBER, BG, CARD, INDIGO, INDIGO_WASH, INK, LINE, ROSE, SOFT, TEAL},
    words,
};
use crate::{engine::Snapshot, runner};
use eframe::egui::{self, Color32, Rect, Response, RichText, Stroke, pos2, vec2};
use serde_json::Value;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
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
    (Action::Step(0), "Go to step 1 · Your text", "⌘1"),
    (Action::Step(1), "Go to step 2 · Your helpers", "⌘2"),
    (Action::Step(2), "Go to step 3 · Watch it work", "⌘3"),
    (Action::Step(3), "Go to step 4 · Final check", "⌘4"),
    (Action::Step(4), "Go to step 5 · Your result", "⌘5"),
];

pub struct Studio {
    pub(super) setup: Setup,
    pub(super) options: Value,
    pub(super) run: Option<runner::Run>,
    pub(super) delivery: Option<Result<bool, String>>,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) tracker: Tracker,
    pub(super) stage: usize,
    followed: Option<usize>,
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
    palette: Option<String>,
    pub(super) price_edit: Option<(String, String, Option<String>)>,
    pub(super) start_problem: Option<String>,
    notices: Vec<Notice>,
    pub(super) cache: super::stages::Cache,
    confirm_quit: bool,
    quitting: bool,
}

impl Studio {
    pub fn new(settings: &Value, text: &str, options: Value) -> Self {
        let setup = Setup::new(settings, text);
        let first_time = setup.team.is_empty();
        let mut studio = Self {
            setup,
            options,
            run: None,
            delivery: None,
            snapshot: None,
            tracker: Tracker::default(),
            stage: 0,
            followed: None,
            hover: None,
            shown: words::STAGE_KEYS[0],
            tour: first_time.then_some(0),
            regions: [Rect::NOTHING; 4],
            filter: StoryFilter::All,
            editing: text.is_empty(),
            show_changes: true,
            selected: None,
            focus_part: None,
            picker: None,
            palette: None,
            price_edit: None,
            start_problem: None,
            notices: Vec::new(),
            cache: Default::default(),
            confirm_quit: false,
            quitting: false,
        };
        if !text.is_empty() {
            studio.start();
        }
        studio
    }

    /// The run, once the window closes, for the command line to report on.
    pub fn into_run(self) -> (Option<runner::Run>, Option<Result<bool, String>>) {
        (self.run, self.delivery)
    }

    pub(super) fn running(&self) -> bool {
        self.run.as_ref().is_some_and(runner::Run::alive)
    }

    pub(super) fn finished(&self) -> bool {
        self.run.is_some() && self.delivery.is_some()
    }

    pub(super) fn result_text(&self) -> Option<String> {
        self.run
            .as_ref()
            .filter(|_| self.finished())
            .map(runner::Run::output)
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
        if response.hovered() {
            self.hover = Some(key);
        }
    }

    /// An underlined term that explains itself on hover.
    pub(super) fn term(&mut self, ui: &mut egui::Ui, text: &str, key: &'static str) {
        let response = ui.add(
            egui::Label::new(RichText::new(format!("{text} ⓘ")).color(INDIGO).underline())
                .sense(egui::Sense::hover()),
        );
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
            .unwrap_or(words::STAGE_KEYS[self.stage.min(4)]);

        self.journey(ui);
        self.story(ui);
        self.explainer(ui);
        let central = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(18))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("stage", self.stage))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        match self.stage {
                            0 => self.text_stage(ui),
                            1 => self.helpers_stage(ui),
                            2 => self.work_stage(ui),
                            3 => self.final_stage(ui),
                            _ => self.result_stage(ui),
                        }
                        ui.add_space(60.0);
                    });
            });
        self.regions[2] = central.response.rect;
        self.modals(&ctx);
        self.toasts(&ctx);
        self.tour_overlay(&ctx);
        self.close_guard(&ctx);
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
        let Some(run) = &mut self.run else {
            return;
        };
        let snapshot = run.state.snapshot();
        self.tracker.observe(&snapshot);
        if self.delivery.is_none() && !run.alive() {
            let delivery = run
                .finish()
                .and_then(|_| runner::deliver(run, &self.options));
            if let Err(error) = &delivery {
                let error = error.clone();
                self.delivery = Some(delivery);
                self.notify(error, Severity::Error);
            } else {
                self.delivery = Some(delivery);
            }
            if self.options["no_hold"] == true {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        let snapshot = self
            .run
            .as_ref()
            .map(|run| run.state.snapshot())
            .unwrap_or(snapshot);
        let stage = live::run_stage(&snapshot);
        if self.followed != Some(stage) {
            self.followed = Some(stage);
            self.stage = stage;
            self.tour = None;
        }
        self.snapshot = Some(snapshot);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let command = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key));
        let mut chosen = None;
        if command(egui::Key::K) {
            self.palette = if self.palette.is_some() {
                None
            } else {
                Some(String::new())
            };
        }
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
                self.delivery = None;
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
                if let Some(run) = self.run.as_ref().filter(|run| run.alive()) {
                    run.state.request_stop();
                    self.notify(
                        "The run will stop when this round ends and keep the best version.",
                        Severity::Info,
                    );
                }
            }
            Action::StopNow => {
                if let Some(run) = self.run.as_ref().filter(|run| run.alive()) {
                    run.state.request_abort();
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
                if let Some(run) = &self.run {
                    ctx.open_url(egui::OpenUrl::new_tab(format!(
                        "file://{}",
                        run.out_dir.display()
                    )));
                }
            }
            Action::Tour => {
                self.tour = Some(0);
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
        self.delivery = None;
        self.snapshot = None;
        self.tracker.reset();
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
        let directory = if self.run.is_none() && self.delivery.is_none() {
            self.options["out_dir"].as_str().map(crate::arguments::path)
        } else {
            None
        };
        let settings = self.setup.settings();
        match runner::start(&settings, &self.setup.draft, directory.as_deref()) {
            Ok(run) => {
                if !self.setup.save() {
                    self.notify(
                        "Could not save your helpers for next time. They apply to this session.",
                        Severity::Warning,
                    );
                }
                self.options["out_dir"] = Value::Null;
                self.run = Some(run);
                self.delivery = None;
                self.snapshot = None;
                self.tracker.reset();
                self.followed = None;
                self.selected = None;
                self.focus_part = None;
                self.start_problem = None;
                self.tour = None;
            }
            Err(message) => {
                self.start_problem = Some(message);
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
        let folder = self.run.as_ref().map(|run| run.out_dir.clone());
        match save_text(&path, &text, folder.as_deref()) {
            Ok(()) => self.notify(format!("Saved {}.", path.display()), Severity::Info),
            Err(message) => self.notify(message, Severity::Error),
        }
    }

    // ---- top: the journey ------------------------------------------------------------

    fn journey(&mut self, ui: &mut egui::Ui) {
        let panel = egui::Panel::top("journey")
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("deslop studio")
                            .size(19.0)
                            .strong()
                            .color(INDIGO),
                    );
                    ui.add_space(12.0);
                    let subtitles = self.subtitles();
                    for step in 0..5 {
                        let current = step == self.stage;
                        let done = self.step_done(step);
                        let warn =
                            step == 1 && !self.setup.problems().is_empty() && self.run.is_none();
                        let (fill, ink) = if current {
                            (INDIGO, Color32::WHITE)
                        } else if done {
                            (theme::TEAL_WASH, TEAL)
                        } else {
                            (BG, SOFT)
                        };
                        let mark = if done && !current {
                            "✓".to_owned()
                        } else {
                            (step + 1).to_string()
                        };
                        let text = RichText::new(format!(
                            "{mark}  {}\n{}",
                            words::STAGE_NAMES[step],
                            subtitles[step]
                        ))
                        .color(if warn && !current { AMBER } else { ink });
                        let button = egui::Button::new(text)
                            .fill(fill)
                            .min_size(vec2(148.0, 44.0));
                        let response = ui.add_enabled(self.reachable(step), button);
                        self.tip(&response, words::STAGE_KEYS[step]);
                        if response.clicked() {
                            self.stage = step;
                        }
                        if step < 4 {
                            ui.label(RichText::new("→").color(SOFT));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(words::keys("⌘K"))
                            .on_hover_text("Find any action")
                            .clicked()
                        {
                            self.palette = Some(String::new());
                        }
                        if ui.button("Take the tour").clicked() {
                            self.tour = Some(0);
                        }
                    });
                });
            });
        self.regions[0] = panel.response.rect;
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
            .exact_size(286.0)
            .frame(egui::Frame::new().fill(BG).inner_margin(14))
            .show(ui, |ui| {
                theme::eyebrow(ui, "EXPLAIN THIS");
                if let Some(entry) = words::explanation(self.shown) {
                    egui::Frame::new()
                        .fill(INDIGO_WASH)
                        .corner_radius(12)
                        .inner_margin(14)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(entry.title).size(17.0).strong().color(INDIGO));
                            ui.add(egui::Label::new(RichText::new(entry.what).color(INK)).wrap());
                            ui.add_space(4.0);
                            theme::eyebrow(ui, "Why it matters");
                            ui.add(egui::Label::new(RichText::new(entry.why).color(SOFT)).wrap());
                        });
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
                                RichText::new(entry.title).color(if selected {
                                    INDIGO
                                } else {
                                    INK
                                }),
                            );
                            self.tip(&response, entry.key);
                        }
                        ui.add_space(10.0);
                        theme::eyebrow(ui, "SHORTCUTS");
                        for (action, name, keys) in
                            ACTIONS.iter().filter(|(_, _, keys)| !keys.is_empty())
                        {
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
            });
        self.regions[1] = panel.response.rect;
    }

    // ---- right: the live story ---------------------------------------------------------

    fn story(&mut self, ui: &mut egui::Ui) {
        let panel = egui::Panel::right("story")
            .exact_size(336.0)
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(14)
                    .stroke(Stroke::new(1.0, LINE)),
            )
            .show(ui, |ui| {
                let heading = ui.add(
                    egui::Label::new(RichText::new("Live story").size(17.0).strong().color(INK))
                        .sense(egui::Sense::hover()),
                );
                self.tip(&heading, "story");
                ui.horizontal(|ui| {
                    for (filter, name) in [
                        (StoryFilter::All, "Everything"),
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
            });
        self.regions[3] = panel.response.rect;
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
                                    egui::Label::new(RichText::new(body).color(INK).size(13.0))
                                        .wrap(),
                                );
                            });
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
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
        if let Some(query) = &mut self.palette {
            let mut chosen = None;
            let modal = egui::Modal::new(egui::Id::unique("palette")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(
                    RichText::new("Find an action")
                        .size(18.0)
                        .strong()
                        .color(INK),
                );
                let field = ui.add(
                    egui::TextEdit::singleline(query)
                        .hint_text("Type what you want to do")
                        .desired_width(f32::INFINITY),
                );
                field.request_focus();
                let needle = query.to_lowercase();
                let matching: Vec<_> = ACTIONS
                    .iter()
                    .filter(|(_, name, _)| name.to_lowercase().contains(&needle))
                    .collect();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    chosen = matching.first().map(|(action, _, _)| *action);
                }
                for (action, name, keys) in matching {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(false, *name).clicked() {
                            chosen = Some(*action);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(words::keys(keys)).color(SOFT));
                        });
                    });
                }
            });
            if modal.should_close() {
                self.palette = None;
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
                        if let Some(run) = &self.run {
                            run.state.request_abort();
                        }
                        self.confirm_quit = false;
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
        if ctx.input(|i| i.viewport().close_requested()) && self.running() && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = true;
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
        let target = self.regions[region];
        if target == Rect::NOTHING {
            ctx.request_repaint();
            return;
        }
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("tour-dim"),
        ));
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
        let width = 360.0;
        let anchor = if target.height() < 140.0 {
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
        egui::Area::new(egui::Id::unique("tour"))
            .order(egui::Order::Tooltip)
            .fixed_pos(anchor)
            .show(ctx, |ui| {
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
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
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
    let resolved = resolve(path);
    if let (Some(folder), Some(resolved)) = (run_folder, resolved.as_ref()) {
        let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let reserved = resolved.starts_with(folder.join("requests"))
            || (resolved.parent() == Some(folder.as_path())
                && resolved
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(runner::reserved_run_name));
        if reserved {
            return Err(failure(
                "Choose a different place to keep the run records.".into(),
            ));
        }
    }
    replace_file(path, text).map_err(|error| failure(crate::os_reason(&error)))
}

fn resolve(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().or_else(|| {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())?;
        Some(std::fs::canonicalize(parent).ok()?.join(path.file_name()?))
    })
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
