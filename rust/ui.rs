//! Native terminal app for setup, editing runs, and keeping the result.

mod commands;
mod dashboard;
mod dialog;
mod edit;
mod picker;
mod policy;
mod setup;
mod summary;
pub(crate) mod terminal;
pub(crate) mod text;

use crate::{
    clipboard,
    providers::{self, ChatGenerator, Member, ModelInfo, ProviderError, ReasoningEffort},
    runner,
};
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::style::Color;
use dashboard::{Action, Dashboard, Section};
use dialog::{Guide, Menu, ModalSurface, Prompt, PromptAction, PromptKind};

use picker::{Picker, PickerAction};
use serde_json::Value;
use setup::{Control, Setup};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use terminal::{AMBER, DamageRegion, Frame, LIGHT, MINT, SURFACE, Style, Terminal, rgb};

const BACKGROUND_POLL: Duration = Duration::from_millis(90);
const IDLE_WAIT: Duration = Duration::from_secs(3600);
const INPUT_BATCH: usize = 32;
const INPUT_COALESCE: Duration = Duration::from_millis(1);
const MOTION_FRAME: Duration = Duration::from_millis(30);
const MOTION_FRAMES: u32 = 5;

pub(super) fn reduced_motion() -> bool {
    std::env::var("TEXTUAL_ANIMATIONS").is_ok_and(|value| value.trim().eq_ignore_ascii_case("none"))
        || std::env::var("DESLOP_REDUCED_MOTION").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
        || std::env::var("TERM").is_ok_and(|value| matches!(value.as_str(), "dumb" | "unknown"))
}

struct EasedReveal {
    reduced: bool,
    started: Option<Instant>,
}

impl EasedReveal {
    fn new(reduced: bool) -> Self {
        Self {
            reduced,
            started: None,
        }
    }

    fn step(started: Instant, now: Instant) -> u32 {
        let elapsed = now.saturating_duration_since(started);
        (elapsed.as_millis() / MOTION_FRAME.as_millis()).min(u128::from(MOTION_FRAMES)) as u32
    }

    fn value(&self, now: Instant) -> f32 {
        let Some(started) = self.started else {
            return 1.0;
        };
        let step = Self::step(started, now);
        let remaining = 1.0 - step as f32 / MOTION_FRAMES as f32;
        1.0 - remaining.powi(3)
    }

    fn reveal(&mut self, now: Instant) {
        self.started = (!self.reduced).then_some(now);
    }

    fn settle(&mut self) {
        self.started = None;
    }

    fn refresh_at(&self, now: Instant) -> Option<Instant> {
        let started = self.started?;
        let step = Self::step(started, now);
        (step < MOTION_FRAMES).then(|| started + MOTION_FRAME * (step + 1))
    }
}

/// Paint over an existing rule row. The label and its hit area stay in place.
pub(super) fn focus_rule(
    frame: &mut Frame,
    x: usize,
    y: usize,
    columns: usize,
    progress: f32,
    background: Color,
    ink: Color,
) {
    use terminal::blend_color;

    let columns = columns.min(frame.width.saturating_sub(x));
    let revealed = (columns as f32 * progress.clamp(0.0, 1.0)).round() as usize;
    let quiet = blend_color(ink, background, 0.75);
    frame.text(
        x,
        y,
        &"─".repeat(columns),
        columns,
        Style::new(quiet, background),
    );
    frame.text(
        x,
        y,
        &"━".repeat(revealed),
        revealed,
        Style::new(ink, background),
    );
}

const TEST_PROMPT: &str = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else.";

/// Move through a list or reading pane. Rendering clamps unbounded reading offsets.
fn navigate(row: usize, key: KeyCode, page: usize, last: usize) -> usize {
    match key {
        KeyCode::Up => row.saturating_sub(1),
        KeyCode::Down => row.saturating_add(1).min(last),
        KeyCode::PageUp => row.saturating_sub(page),
        KeyCode::PageDown => row.saturating_add(page).min(last),
        KeyCode::Home => 0,
        KeyCode::End => last,
        _ => row,
    }
}

/// Scroll just far enough to keep the selected rows in view.
fn reveal(offset: usize, rows: std::ops::Range<usize>, height: usize) -> usize {
    offset.min(rows.start).max(rows.end.saturating_sub(height))
}

enum Layer {
    None,
    Commands(commands::Commands),
    Guide(Guide),
    Prompt(Prompt),
    Picker(Picker),
    EffortLookup(EffortLookup),
    Menu {
        items: Menu<MenuAction>,
        toggle: Option<KeyCode>,
    },
}

struct EffortLookup {
    target: Control,
    spec: String,
    provider_label: &'static str,
    reply: Receiver<Result<Option<ModelInfo>, ProviderError>>,
    items: Menu<MenuAction>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    Setup(Control),
    Run(Option<Section>),
}

#[derive(Clone)]
enum MenuAction {
    WritingDesk,
    OpenFile,
    Setup(Control),
    SetEffort(String, Option<ReasoningEffort>),
    CheckEffort(Control, bool),
    Help,
    Dashboard(Action),
    Rename(PathBuf),
    Replace(PathBuf),
    Cancel,
}

struct Notice {
    text: String,
    severity: Severity,
    expires: Instant,
}

enum Severity {
    Information,
    Warning,
    Error,
}

struct App<'a> {
    setup: Setup,
    options: &'a Value,
    layer: Layer,
    dashboard: Dashboard,
    last_run: Option<runner::Run>,
    showing_run: bool,
    has_finished: bool,
    delivery: Option<Result<bool, String>>,
    notices: Vec<Notice>,
    notice_hits: Vec<(usize, DamageRegion)>,
    local_clipboard: String,
    writer_checks: Option<Receiver<(Member, String)>>,
    running: bool,
}

impl<'a> App<'a> {
    fn new(settings: Value, text: &str, options: &'a Value) -> Self {
        Self {
            setup: Setup::new(settings, text),
            options,
            layer: Layer::None,
            dashboard: Dashboard::default(),
            last_run: None,
            showing_run: false,
            has_finished: false,
            delivery: None,
            notices: Vec::new(),
            notice_hits: Vec::new(),
            local_clipboard: String::new(),
            writer_checks: None,
            running: true,
        }
    }

    fn start(&mut self) {
        self.setup.exit_writing_mode();
        let settings = self.setup.settings();
        let problems = self.setup.problems(&settings);
        self.setup.problems_open = !problems.is_empty();
        if !problems.is_empty() {
            if self.setup.draft.text.trim().is_empty() {
                self.setup.select(Control::Draft);
            } else {
                self.setup.reveal_problems = true;
            }
            return;
        }
        let directory = if self.last_run.is_none() {
            self.options["out_dir"].as_str().map(crate::arguments::path)
        } else {
            None
        };
        match runner::start(&settings, &self.setup.draft.text, directory.as_deref()) {
            Ok(run) => {
                self.last_run = Some(run);
                self.showing_run = true;
                self.dashboard = Dashboard::default();
                self.has_finished = false;
                self.delivery = None;
                self.setup.start_problem = None;
            }
            Err(message) => {
                self.setup.start_problem = Some(message);
                self.setup.reveal_problems = true;
            }
        }
    }

    fn waiting_for_background(&self) -> bool {
        self.writer_checks.is_some()
            || (self.last_run.is_some() && !self.has_finished)
            || matches!(&self.layer, Layer::Picker(picker) if picker.loading())
            || matches!(&self.layer, Layer::EffortLookup(_))
    }

    fn focus_target(&self) -> FocusTarget {
        if self.showing_run {
            FocusTarget::Run(self.dashboard.active_pane())
        } else {
            FocusTarget::Setup(self.setup.focus)
        }
    }

    fn poll_writer_checks(&mut self) -> bool {
        let mut changed = false;
        while let Some(checks) = &self.writer_checks {
            match checks.try_recv() {
                Ok((member, status)) => {
                    let spec = member.spec();
                    let still_testing = self
                        .setup
                        .writer_status
                        .get(&spec)
                        .is_some_and(|status| status == "Testing");
                    if still_testing
                        && self
                            .setup
                            .team
                            .iter()
                            .chain(self.setup.fallback.iter())
                            .any(|candidate| candidate == &member)
                    {
                        self.setup.writer_status.insert(spec, status);
                        changed = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.writer_checks = None,
            }
        }
        changed
    }

    fn poll_run(&mut self) -> bool {
        let Some(run) = self.last_run.as_mut().filter(|_| !self.has_finished) else {
            return false;
        };
        if run.alive() {
            return self.showing_run;
        }
        self.has_finished = true;
        let delivery = run
            .finish()
            .and_then(|_| runner::deliver(run, self.options));
        let error = delivery.as_ref().err().cloned();
        self.delivery = Some(delivery);
        if let Some(error) = error {
            self.notify(error, Severity::Error);
        } else if !self.dashboard.finish() {
            self.notify(
                "The run ended. Press t to view the result.",
                Severity::Information,
            );
        }
        if matches!(self.layer, Layer::Commands(_)) {
            // Available actions change at completion; dismiss stale live-run commands.
            self.layer = Layer::None;
        }
        if self.options["no_hold"] == true {
            self.running = false;
        }
        true
    }

    fn notify(&mut self, text: impl Into<String>, severity: Severity) {
        self.notices.push(Notice {
            text: text.into(),
            severity,
            expires: Instant::now() + Duration::from_secs(5),
        });
    }

    fn event(&mut self, event: Event, width: usize, height: usize) -> bool {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key, width, height),
            Event::Paste(text) if !text.is_empty() => match &mut self.layer {
                Layer::None if !self.showing_run => self.setup.paste_draft(&text),
                Layer::Commands(commands) => commands.paste(&text),
                Layer::Prompt(prompt) => {
                    if let Some(editor) = prompt.focused_editor() {
                        editor.insert(edit::first_line(&text));
                    }
                }
                Layer::Picker(picker) => {
                    if let Some(editor) = picker.focused_editor() {
                        editor.insert(edit::first_line(&text));
                        picker.refresh_filter();
                    }
                }
                _ => {}
            },
            Event::Mouse(mouse) => return self.mouse(mouse, width, height),
            _ => return false,
        }
        true
    }

    fn key(&mut self, key: KeyEvent, width: usize, height: usize) {
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        let plain = key.modifiers.is_empty();
        if ctrl && key.code == KeyCode::Char('q') {
            self.running = false;
            return;
        }
        if self.edit_clipboard(key) {
            return;
        }
        match &mut self.layer {
            Layer::Commands(commands) => {
                if let Some(action) = commands.key(key, height) {
                    self.menu_action(action);
                }
                return;
            }
            Layer::Guide(guide) => {
                if guide.key(key, height.saturating_sub(1)) {
                    self.layer = Layer::None;
                }
                return;
            }
            Layer::Prompt(prompt) => {
                match prompt.key(key, width, height) {
                    PromptAction::Submit => self.submit_prompt(),
                    PromptAction::Close => self.layer = Layer::None,
                    PromptAction::None => {}
                }
                return;
            }
            Layer::Picker(picker) => {
                let single = picker.single;
                let action = picker.key(key, height);
                self.apply_picker(action, single);
                return;
            }
            Layer::EffortLookup(_) => {
                if key.code == KeyCode::Esc && plain {
                    self.layer = Layer::None;
                }
                return;
            }
            Layer::Menu { items, toggle } => {
                if key.code == KeyCode::Esc || Some(key.code) == *toggle {
                    self.layer = Layer::None;
                } else if let Some(action) = items.key(key, height) {
                    self.menu_action(action);
                }
                return;
            }
            Layer::None => {}
        }
        if key.code == KeyCode::F(2) && plain && key.kind == KeyEventKind::Press {
            self.open_commands();
            return;
        }
        if self.showing_run {
            if let Some(run) = &self.last_run {
                let action = self.dashboard.key(key, height, &run.state, run.alive());
                self.action(action);
            }
            return;
        }
        match key.code {
            KeyCode::F(8) if plain && key.kind == KeyEventKind::Press => {
                self.setup.toggle_writing_mode()
            }
            KeyCode::Esc if plain && self.setup.exit_writing_mode() => {}
            KeyCode::F(1) if plain => self.layer = Layer::Guide(Guide::default()),
            KeyCode::Char('o') if ctrl => self.layer = Layer::Prompt(Prompt::open()),
            KeyCode::Char('n') if ctrl => self.activate(Control::Add),
            KeyCode::Char('t') if ctrl => self.activate(Control::Test),
            KeyCode::Char('r') if ctrl => self.start(),
            KeyCode::Tab => self.setup.tab(false),
            KeyCode::BackTab => self.setup.tab(true),
            KeyCode::PageUp => self.setup.page(-1, height),
            KeyCode::PageDown => self.setup.page(1, height),
            KeyCode::Enter
                if plain
                    && key.kind == KeyEventKind::Press
                    && !matches!(self.setup.focus, Control::Draft) =>
            {
                self.activate(self.setup.focus)
            }
            KeyCode::Char('a') if self.setup.focus == Control::Team && plain => {
                self.activate(Control::Add)
            }
            KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete
                if self.setup.focus == Control::Team
                    && plain
                    && key.kind == KeyEventKind::Press =>
            {
                self.activate(Control::Remove)
            }
            KeyCode::Char('p') if self.setup.focus == Control::Team && plain => {
                self.activate(Control::Price)
            }
            KeyCode::Char('e')
                if self.setup.focus == Control::Team
                    && plain
                    && key.kind == KeyEventKind::Press =>
            {
                self.activate(Control::Effort)
            }
            KeyCode::Char('t') if self.setup.focus == Control::Team && plain => {
                self.activate(Control::Test)
            }
            _ => self.setup.key(key),
        }
    }

    fn open_commands(&mut self) {
        let rows = if let Some(run) = self.last_run.as_ref().filter(|_| self.showing_run) {
            self.dashboard.menu(&run.state.snapshot(), run.alive()).rows
        } else {
            let desk = if self.setup.writing_mode() {
                "F8  Back to setup"
            } else {
                "F8  Open writing desk"
            };
            let mut commands = vec![
                (desk, MenuAction::WritingDesk),
                ("Ctrl+O  Open text file", MenuAction::OpenFile),
                ("Ctrl+N  Add writers", MenuAction::Setup(Control::Add)),
                ("Ctrl+R  Start run", MenuAction::Setup(Control::Start)),
                ("F1  Help and keyboard shortcuts", MenuAction::Help),
            ];
            if !self.setup.team.is_empty() || self.setup.fallback.is_some() {
                commands.push(("Ctrl+T  Test writer team", MenuAction::Setup(Control::Test)));
            }
            if self
                .setup
                .team
                .get(self.setup.team_row)
                .is_some_and(Self::effort_editable)
            {
                let label = if self.setup.focus == Control::Team {
                    "e  Set writer reasoning effort"
                } else {
                    "Set writer reasoning effort"
                };
                commands.push((label, MenuAction::Setup(Control::Effort)));
            }
            if self
                .setup
                .fallback
                .as_ref()
                .is_some_and(Self::effort_editable)
            {
                commands.push((
                    "Set fallback reasoning effort",
                    MenuAction::Setup(Control::EffortFallback),
                ));
            }
            commands
                .into_iter()
                .map(|(label, action)| (label.into(), Some(action)))
                .collect()
        };
        self.layer = Layer::Commands(commands::Commands::new(rows));
    }

    fn edit_clipboard(&mut self, key: KeyEvent) -> bool {
        if !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
            || !matches!(key.code, KeyCode::Char('c' | 'x' | 'v'))
        {
            return false;
        }
        if key.code == KeyCode::Char('v') && !self.showing_run && matches!(self.layer, Layer::None)
        {
            if let Some(text) = clipboard::read()
                .filter(|text| !text.is_empty())
                .or_else(|| {
                    (!self.local_clipboard.is_empty()).then(|| self.local_clipboard.clone())
                })
            {
                self.setup.paste_draft(&text);
            }
            return true;
        }
        let focused = match &mut self.layer {
            Layer::None if !self.showing_run => self.setup.focused_editor(),
            Layer::Commands(commands) => Some((commands.editor(), false)),
            Layer::Prompt(prompt) => prompt.focused_editor().map(|editor| (editor, false)),
            Layer::Picker(picker) => picker.focused_editor().map(|editor| (editor, false)),
            _ => None,
        };
        let Some((editor, multiline)) = focused else {
            return false;
        };
        match key.code {
            KeyCode::Char('c') => {
                if let Some(selection) = editor.selected_text() {
                    self.local_clipboard = selection.to_owned();
                    let _ = terminal_copy(&self.local_clipboard);
                }
            }
            KeyCode::Char('x') => {
                self.local_clipboard = editor.cut(multiline);
                let _ = terminal_copy(&self.local_clipboard);
            }
            KeyCode::Char('v') => {
                let text = if multiline {
                    &self.local_clipboard
                } else {
                    edit::first_line(&self.local_clipboard)
                };
                editor.insert(text);
            }
            _ => unreachable!(),
        }
        if let Layer::Commands(commands) = &mut self.layer {
            commands.filter();
        }
        if let Layer::Picker(picker) = &mut self.layer {
            picker.refresh_filter();
        }
        true
    }

    fn mouse(&mut self, mouse: MouseEvent, width: usize, height: usize) -> bool {
        let x = mouse.column as usize;
        let y = mouse.row as usize;
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((index, _)) = self
                .notice_hits
                .iter()
                .find(|(_, area)| area.rows.contains(&y) && area.columns.contains(&x))
        {
            self.notices.remove(*index);
            self.notice_hits.clear();
            return true;
        }
        if matches!(
            mouse.kind,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
        ) {
            let distance = if mouse.kind == MouseEventKind::ScrollUp {
                -2
            } else {
                2
            };
            match &mut self.layer {
                Layer::None if self.showing_run => self.dashboard.scroll(distance),
                Layer::None => self.setup.scroll_at(distance, x, y, height),
                Layer::Guide(guide) => guide.scroll_by(distance),
                Layer::Prompt(prompt) => prompt.scroll_by(distance, x, y, width, height),
                Layer::Picker(picker) => picker.scroll(distance, x, y),
                Layer::Menu { items, .. } => items.scroll_by(distance),
                Layer::EffortLookup(lookup) => lookup.items.scroll_by(distance),
                Layer::Commands(commands) => commands.step(distance),
            }
            return true;
        }
        let editor_handled = match &mut self.layer {
            Layer::None if !self.showing_run => self.setup.pointer(mouse.kind, x, y, width),
            Layer::Prompt(prompt) => prompt.pointer(mouse.kind, x, y, width, height),
            Layer::Picker(picker) => picker.pointer(mouse.kind, x, y, width, height),
            _ => false,
        };
        if editor_handled {
            return true;
        }
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return false;
        }
        match &mut self.layer {
            Layer::Guide(guide) => {
                if guide.click(x, y, width, height) {
                    self.layer = Layer::None;
                }
            }
            Layer::Prompt(prompt) => match prompt.click(x, y, width, height) {
                PromptAction::Submit => self.submit_prompt(),
                PromptAction::Close => self.layer = Layer::None,
                PromptAction::None => {}
            },
            Layer::Picker(picker) => {
                let single = picker.single;
                let action = picker.select_click(x, y, width, height);
                self.apply_picker(action, single);
            }
            Layer::Commands(commands) => {
                if let Some(action) = commands.click(x, y) {
                    self.menu_action(action);
                }
            }
            Layer::Menu { items, .. } => {
                if items.cancel_hit(x, y, width, height) {
                    self.layer = Layer::None;
                } else if let Some(action) = items.click(x, y, width, height) {
                    self.menu_action(action);
                }
            }
            Layer::EffortLookup(lookup) => {
                if lookup.items.cancel_hit(x, y, width, height) {
                    self.layer = Layer::None;
                }
            }
            Layer::None if self.showing_run => self.action(self.dashboard.click(x, y)),
            Layer::None => {
                if let Some(control) = self.setup.click(x, y)
                    && !matches!(control, Control::Draft | Control::Team)
                {
                    self.activate(control);
                }
            }
        }
        true
    }

    fn apply_picker(&mut self, action: PickerAction, single: bool) {
        match action {
            PickerAction::Close => self.layer = Layer::None,
            PickerAction::Pick(models) => {
                self.setup.pick_models(models, single);
                self.save_writer_settings();
                self.layer = Layer::None;
                if single && let Some(member) = self.setup.fallback.as_ref() {
                    if member.reasoning_effort_problem().is_some() {
                        self.activate(Control::EffortFallback);
                    } else if member.billing() == "unpriced" {
                        self.activate(Control::PriceFallback);
                    }
                }
            }
            PickerAction::None => {}
        }
    }

    fn save_writer_settings(&mut self) {
        if !runner::save_settings(&self.setup.settings()) {
            self.notify(
                "Could not save writer settings. Change applies to this session.",
                Severity::Warning,
            );
        }
    }

    fn activate(&mut self, control: Control) {
        self.setup.exit_writing_mode();
        match control {
            Control::Start => self.start(),
            Control::Writers | Control::Providers => self.setup.toggle(control),
            Control::Add | Control::PickFallback => {
                let single = control == Control::PickFallback;
                let models = if single {
                    self.setup.fallback.iter().map(Member::spec).collect()
                } else {
                    self.setup.team.iter().map(Member::spec).collect()
                };
                self.layer = Layer::Picker(Picker::new(single, models));
            }
            Control::Price | Control::PriceFallback => {
                let member = if control == Control::Price {
                    self.setup.team.get(self.setup.team_row)
                } else {
                    self.setup.fallback.as_ref()
                };
                if let Some(member) = member {
                    if providers::provider(&member.provider).is_some_and(|p| p.billing == "metered")
                    {
                        self.layer = Layer::Prompt(Prompt::price(member));
                    } else {
                        self.notify(setup::price_text(member), Severity::Information);
                    }
                }
            }
            Control::Team | Control::Effort | Control::EffortFallback => {
                self.open_effort(control);
            }
            Control::Remove => {
                if self.setup.team_row < self.setup.team.len() {
                    let member = self.setup.team.remove(self.setup.team_row);
                    self.save_writer_settings();
                    if !self
                        .setup
                        .team
                        .iter()
                        .chain(self.setup.fallback.iter())
                        .any(|m| m.spec() == member.spec())
                    {
                        self.setup.writer_status.remove(&member.spec());
                    }
                    self.setup.team_row = self
                        .setup
                        .team_row
                        .min(self.setup.team.len().saturating_sub(1));
                }
            }
            Control::Test => self.test_team(),
            Control::ClearFallback => {
                self.setup.set_fallback(None);
                self.save_writer_settings();
            }
            Control::Draft => {}
        }
    }

    fn effort_editable(member: &Member) -> bool {
        member.reasoning_effort.is_some()
            || !member.reasoning_effort_options().is_empty()
            || setup::effort_unknown(member)
    }

    fn effort_member(&self, target: Control) -> Option<&Member> {
        if target == Control::EffortFallback {
            self.setup.fallback.as_ref()
        } else {
            self.setup.team.get(self.setup.team_row)
        }
    }

    fn open_effort(&mut self, target: Control) {
        let Some(member) = self.effort_member(target) else {
            return;
        };
        if let Some(items) = Self::effort_menu(member, target) {
            self.layer = Layer::Menu {
                items,
                toggle: None,
            };
        } else if setup::effort_unknown(member) {
            self.check_effort(target, false);
        }
    }

    fn effort_menu(member: &Member, target: Control) -> Option<Menu<MenuAction>> {
        let efforts = member.reasoning_effort_options();
        if efforts.is_empty() && member.reasoning_effort.is_none() {
            return None;
        }
        let spec = member.spec();
        let mut rows = vec![(spec.clone(), None)];
        if let Some(effort) = member
            .reasoning_effort
            .filter(|effort| !efforts.contains(effort))
        {
            rows.push((format!("{} is saved and unavailable", effort.label()), None));
        }
        let mut selected = rows.len();
        for effort in std::iter::once(None).chain(efforts.into_iter().map(Some)) {
            let label = effort.map_or("Default", |effort| effort.label());
            let display = if effort == member.reasoning_effort {
                selected = rows.len();
                format!("{label} · current")
            } else {
                label.to_owned()
            };
            rows.push((display, Some(MenuAction::SetEffort(spec.clone(), effort))));
        }
        if setup::effort_unknown(member) {
            rows.push((
                "Check available efforts".into(),
                Some(MenuAction::CheckEffort(target, false)),
            ));
        }
        rows.push(("More thinking may use more tokens.".into(), None));
        Some(Menu::new("Reasoning effort", rows, selected))
    }

    fn check_effort(&mut self, target: Control, refresh: bool) {
        let Some(member) = self
            .effort_member(target)
            .filter(|member| setup::effort_unknown(member))
        else {
            return;
        };
        let spec = member.spec();
        let model = member.model.clone();
        let Some(provider) = providers::provider(&member.provider) else {
            return;
        };
        let (send, reply) = mpsc::channel();
        thread::spawn(move || {
            let result = providers::lookup_model_reasoning(provider.id, &model, refresh);
            let _ = send.send(result);
        });
        let items = Menu::new(
            "Reasoning effort",
            vec![
                (
                    format!("Checking {} for effort choices…", provider.label),
                    None,
                ),
                (spec.clone(), None),
            ],
            0,
        );
        self.layer = Layer::EffortLookup(EffortLookup {
            target,
            spec,
            provider_label: provider.label,
            reply,
            items,
        });
    }

    fn poll_effort_lookup(&mut self) -> bool {
        let Layer::EffortLookup(lookup) = &self.layer else {
            return false;
        };
        let result = lookup.reply.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return false;
        }
        let spec = lookup.spec.clone();
        let target = lookup.target;
        let provider_label = lookup.provider_label;
        self.layer = Layer::None;
        if self
            .effort_member(target)
            .is_none_or(|member| member.spec() != spec)
        {
            return true;
        }
        let (message, retry) = match result {
            Ok(Ok(Some(info))) => {
                self.setup.update_model_reasoning(&info);
                let member = self
                    .effort_member(target)
                    .expect("same model after metadata update");
                if member.reasoning_capabilities_known() {
                    if let Some(items) = Self::effort_menu(member, target) {
                        self.layer = Layer::Menu {
                            items,
                            toggle: None,
                        };
                        return true;
                    }
                    ("This model has no reasoning effort choices.".into(), false)
                } else {
                    (
                        "The provider did not report reasoning effort choices for this model."
                            .into(),
                        true,
                    )
                }
            }
            Ok(Ok(None)) => (format!("{provider_label} did not return this model."), true),
            Ok(Err(error)) => (error.to_string(), true),
            Err(_) => ("The provider lookup did not finish.".into(), true),
        };
        let mut rows = vec![(message, None)];
        if retry {
            rows.push((
                "Retry lookup".into(),
                Some(MenuAction::CheckEffort(target, true)),
            ));
        }
        rows.push((spec, None));
        self.layer = Layer::Menu {
            items: Menu::new("Reasoning effort unavailable", rows, usize::from(retry)),
            toggle: None,
        };
        true
    }

    fn test_team(&mut self) {
        if self.setup.team.is_empty() && self.setup.fallback.is_none() {
            self.notify("Add a writer first.", Severity::Warning);
            return;
        }
        self.setup.writers_open = true;
        if !self.setup.team.is_empty() {
            self.setup.select(Control::Team);
        }
        let (send, receive) = mpsc::channel();
        let mut unique = HashSet::new();
        for member in self.setup.team.iter().chain(self.setup.fallback.iter()) {
            let spec = member.spec();
            if !unique.insert(spec.clone()) {
                continue;
            }
            let Some(provider) = providers::provider(&member.provider) else {
                continue;
            };
            if let Some(problem) = provider.setup_problem() {
                self.setup
                    .writer_status
                    .insert(spec, format!("Test skipped\n{problem}"));
                continue;
            }
            let key = provider.key().unwrap_or_default();
            if let Some(problem) = member.call_problem() {
                self.setup
                    .writer_status
                    .insert(spec, format!("Test skipped\n{problem}"));
                continue;
            }
            self.setup.writer_status.insert(spec, "Testing".into());
            let member = member.clone();
            let send = send.clone();
            thread::spawn(move || {
                let started = Instant::now();
                let answer = ChatGenerator::for_member(&member, &key, None, "general")
                    .and_then(|writer| writer.rewrite(TEST_PROMPT, 0.2, |_| {}));
                let status = match answer {
                    Ok(reply) => format!(
                        "Test passed\nReply took {:.1} seconds and had {} words.",
                        started.elapsed().as_secs_f64(),
                        setup::word_count(&reply.text)
                    ),
                    Err(error) => test_error(&error, &key),
                };
                let _ = send.send((member, status));
            });
        }
        self.writer_checks = Some(receive);
    }

    fn action(&mut self, action: Action) {
        let Some(run) = &self.last_run else {
            return;
        };
        let alive = run.alive();
        match action {
            Action::Commands => self.open_commands(),
            Action::Sections => {
                self.layer = Layer::Menu {
                    items: self.dashboard.menu(&run.state.snapshot(), alive),
                    toggle: Some(KeyCode::Char('g')),
                }
            }
            Action::Guide => self.layer = Layer::Guide(Guide::default()),
            Action::Copy if !alive => {
                let result = run.output();
                if clipboard::write(&result) {
                    self.notify("Result copied to the clipboard.", Severity::Information);
                } else {
                    let _ = terminal_copy(&result);
                    self.local_clipboard = result;
                    self.notify("The app asked the terminal to copy the result. If paste fails, press w to save it.", Severity::Warning);
                }
            }
            Action::Save if !alive => {
                self.layer = Layer::Prompt(Prompt::save("deslopified.txt".into()))
            }
            Action::Reuse if !alive => {
                self.setup.replace_draft(run.output());
                self.showing_run = false;
            }
            Action::Back if !alive => {
                self.showing_run = false;
            }
            _ => self.dashboard.apply(action, &run.state, alive),
        }
    }

    fn submit_prompt(&mut self) {
        let Layer::Prompt(prompt) = &mut self.layer else {
            return;
        };
        match &prompt.kind {
            PromptKind::Open => match dialog::read_draft(&prompt.value.text) {
                Ok(text) => {
                    self.setup.replace_draft(text);
                    self.layer = Layer::None;
                }
                Err(message) => prompt.error("File did not open", &message),
            },
            PromptKind::Save => {
                let target = prompt
                    .value
                    .text
                    .trim_matches(crate::preservation::is_space);
                if target.is_empty() {
                    self.layer = Layer::None;
                } else {
                    let path = dialog::prompt_path(target);
                    self.save(path, false);
                }
            }
            PromptKind::Price(spec) => match providers::parse_price(&prompt.value.text) {
                Ok(price) => {
                    self.setup.price(spec, price);
                    self.save_writer_settings();
                    self.layer = Layer::None;
                }
                Err(_) => prompt.error(
                    "Invalid price",
                    "Enter two prices of zero or more, free, or skip.",
                ),
            },
        }
    }

    fn menu_action(&mut self, action: MenuAction) {
        self.layer = Layer::None;
        match action {
            MenuAction::WritingDesk => self.setup.toggle_writing_mode(),
            MenuAction::OpenFile => self.layer = Layer::Prompt(Prompt::open()),
            MenuAction::Setup(control) => self.activate(control),
            MenuAction::SetEffort(spec, effort) => {
                self.setup.set_reasoning_effort(&spec, effort);
                self.save_writer_settings();
            }
            MenuAction::CheckEffort(target, refresh) => self.check_effort(target, refresh),
            MenuAction::Help => self.layer = Layer::Guide(Guide::default()),
            MenuAction::Dashboard(action) => self.action(action),
            MenuAction::Rename(path) => {
                if self.last_run.is_some() {
                    self.layer = Layer::Prompt(Prompt::save(path.to_string_lossy().into_owned()));
                }
            }
            MenuAction::Replace(path) => self.save(path, true),
            MenuAction::Cancel => {}
        }
    }

    fn save(&mut self, path: PathBuf, replace: bool) {
        let Some(run) = self.last_run.as_ref() else {
            return;
        };
        let result = run.output();
        let path = match crate::expand_home(&path) {
            Ok(expanded) => expanded,
            Err(reason) => {
                let name = path.display().to_string();
                self.notify(format!("Could not save {name}. {reason}"), Severity::Error);
                self.layer = Layer::Prompt(Prompt::save(name));
                return;
            }
        };
        let resolved = fs::canonicalize(&path).or_else(|_| {
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                let parent = if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                };
                fs::canonicalize(parent).map(|folder| folder.join(name))
            } else {
                fs::canonicalize(&path)
            }
        });
        let folder = fs::canonicalize(&run.out_dir).unwrap_or_else(|_| run.out_dir.clone());
        let reserved = resolved.as_ref().is_ok_and(|resolved| {
            resolved.starts_with(folder.join("requests"))
                || (resolved.parent() == Some(folder.as_path())
                    && resolved
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(runner::reserved_run_name))
        });
        let write = if path.as_os_str().as_encoded_bytes().contains(&0) {
            Err(io::Error::other("embedded null byte"))
        } else if reserved {
            Err(io::Error::other(
                "Choose a different path to keep the run records.",
            ))
        } else if replace {
            replace_file(&path, &result)
        } else {
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
                .and_then(|mut target| target.write_all(result.as_bytes()))
        };
        if let Err(error) = write {
            if error.kind() == io::ErrorKind::AlreadyExists && path.is_file() && !replace {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.layer = Layer::Menu {
                    toggle: None,
                    items: Menu::new(
                        "File already exists",
                        vec![
                            (name, None),
                            (
                                "Choose another name".into(),
                                Some(MenuAction::Rename(path.clone())),
                            ),
                            ("Replace this file".into(), Some(MenuAction::Replace(path))),
                            ("Cancel".into(), Some(MenuAction::Cancel)),
                        ],
                        1,
                    ),
                };
            } else {
                let reason = if error.kind() == io::ErrorKind::AlreadyExists {
                    "Choose a file name.".into()
                } else {
                    crate::os_reason(&error)
                };
                let name = path.display().to_string();
                self.notify(format!("Could not save {name}. {reason}"), Severity::Error);
                self.layer = Layer::Prompt(Prompt::save(name));
            }
            return;
        }
        self.layer = Layer::None;
        self.notify(
            format!("Saved to {}", path.display()),
            Severity::Information,
        );
    }

    fn modal_surface(&self) -> Option<ModalSurface> {
        match &self.layer {
            Layer::None => None,
            Layer::Guide(guide) => Some(guide.modal_surface()),
            Layer::Prompt(prompt) => Some(prompt.modal_surface()),
            Layer::Picker(picker) => Some(picker.modal_surface()),
            Layer::Commands(_) | Layer::Menu { .. } | Layer::EffortLookup(_) => {
                Some(ModalSurface::Menu)
            }
        }
    }

    fn frame(
        &mut self,
        width: usize,
        height: usize,
        modal_progress: f32,
        focus_progress: f32,
    ) -> Frame {
        let mut frame = Frame::new(width, height);
        if let Some(run) = self.last_run.as_ref().filter(|_| self.showing_run) {
            self.dashboard.render(
                &mut frame,
                &run.state.snapshot(),
                run.alive(),
                &run.output(),
                focus_progress,
            );
        } else {
            self.setup.render(&mut frame, focus_progress);
        }
        if !matches!(self.layer, Layer::None) {
            frame.cover_setup();
            frame.shade_for_modal(1.0);
        }
        match &mut self.layer {
            Layer::None => {}
            Layer::Guide(guide) => guide.render(&mut frame, modal_progress),
            Layer::Prompt(prompt) => prompt.render(&mut frame, modal_progress),
            Layer::Picker(picker) => picker.render(&mut frame, modal_progress),
            Layer::Menu { items, .. } => items.render(&mut frame, modal_progress),
            Layer::EffortLookup(lookup) => lookup.items.render(&mut frame, modal_progress),
            Layer::Commands(commands) => commands.render(&mut frame, modal_progress),
        }
        self.notice_hits = Self::paint_notices(&mut frame, &self.notices);
        frame
    }

    fn paint_notices(frame: &mut Frame, notices: &[Notice]) -> Vec<(usize, DamageRegion)> {
        let mut hits = Vec::new();
        let width = (frame.width / 2)
            .clamp(30, 56)
            .min(frame.width.saturating_sub(2));
        if width < 8 {
            return hits;
        }
        let x = frame.width - width - 1;
        let content_width = width - 4;
        let text = Style::new(LIGHT, SURFACE);
        let mut bottom = frame.height.saturating_sub(1);
        for (index, notice) in notices.iter().enumerate().rev() {
            if bottom < 2 {
                break;
            }
            let lines = crate::observe::wrap_terminal(&notice.text, content_width);
            let body = lines.len().min(bottom - 1);
            let padding = usize::from(bottom > body + 1);
            let top = bottom - body - 1 - padding;
            let area = DamageRegion::new(x..x + width, top..bottom);
            frame.cover_cursor_in(&area);
            frame.fill(x, top, width, bottom - top, text);
            let (label, color) = match notice.severity {
                Severity::Information => ("Status", MINT),
                Severity::Warning => ("Attention", AMBER),
                Severity::Error => ("Error", rgb(247, 152, 151)),
            };
            frame.text(
                x + 2,
                top,
                label,
                content_width,
                Style::new(color, SURFACE).bold(),
            );
            for (line, value) in lines.iter().take(body).enumerate() {
                let value = value.trim_end();
                if line + 1 == body && body < lines.len() {
                    let prefix = terminal::cell_prefix(value, content_width - 1);
                    frame.text(
                        x + 2,
                        top + 1 + line,
                        &format!("{prefix}…"),
                        content_width,
                        text,
                    );
                } else {
                    frame.text(x + 2, top + 1 + line, value, content_width, text);
                }
            }
            hits.push((index, area));
            bottom = top.saturating_sub(1);
        }
        hits
    }
}

fn replace_file(path: &Path, content: &str) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let temp = path.with_file_name(format!(".deslop-result-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(content.as_bytes())?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn test_error(error: &providers::ProviderError, key: &str) -> String {
    if error.name == "AuthenticationError" && error.status_code.is_none() {
        return format!("Sign-in needed\n{}", error.message);
    }
    if error.name == "TimeoutError" {
        return "Test timed out\nNo reply in 45 seconds. Try again.".into();
    }
    let mut secrets: Vec<_> = providers::PROVIDERS
        .iter()
        .filter_map(|provider| provider.key())
        .collect();
    secrets.push(key.into());
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    secrets.dedup();
    let mut reason = error.to_string();
    for secret in secrets.into_iter().filter(|secret| !secret.is_empty()) {
        reason = reason.replace(&secret, "[key hidden]");
    }
    let lower = reason.to_lowercase();
    let guidance = match error.status_code {
        Some(401) => "Check the API key and restart the app.",
        Some(402) => "Check the provider account for credit or usage limits.",
        _ if lower.contains("balance") || lower.contains("quota") => {
            "Check the provider account for credit or usage limits."
        }
        Some(403 | 404) => "Check if your provider account can use this model.",
        Some(429) => "The provider limited this call. Wait and try again.",
        _ if error.name == "RateLimitError" => {
            "The provider limited this call. Wait and try again."
        }
        _ => "Check the provider message and try again.",
    };
    if reason.is_empty() {
        format!("Test failed\n{guidance}")
    } else {
        format!("Test failed\n{guidance}\n{reason}")
    }
}

fn terminal_copy(text: &str) -> io::Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let encoded = STANDARD.encode(text);
    let mut stderr = io::stderr().lock();
    write!(stderr, "\x1b]52;c;{encoded}\x07")?;
    stderr.flush()
}

pub fn run(settings: Value, text: &str, options: &Value) -> i32 {
    let mut app = App::new(settings, text, options);
    if !text.is_empty() {
        app.start();
    }
    if let Err(error) = event_loop(&mut app) {
        eprintln!("The app could not use the terminal. {error}");
        return 2;
    }
    let Some(mut run) = app.last_run else {
        return 0;
    };
    if run.alive() {
        run.state.request_stop();
    }
    let result = run.finish();
    let snapshot = run.state.snapshot();
    summary::print(&snapshot, &run.out_dir);
    if let Err(error) = result {
        eprintln!("{error}");
        return 1;
    }
    if snapshot.status == "error" {
        eprintln!(
            "{}",
            if snapshot.outcome.is_empty() {
                "Editing failed; no output was written."
            } else {
                &snapshot.outcome
            }
        );
        return 1;
    }
    let delivered = app
        .delivery
        .unwrap_or_else(|| runner::deliver(&run, options));
    match delivered {
        Ok(true) => {}
        Ok(false) => {
            eprintln!(
                "no result: {}",
                if snapshot.outcome.is_empty() {
                    &snapshot.status
                } else {
                    &snapshot.outcome
                }
            );
            return 1;
        }
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    }
    if options["output"].is_null() && options["copy"] != true {
        print!("{}", run.output());
    }
    eprintln!(
        "{}\nreport: {}  cost: ${:.4}",
        snapshot.outcome,
        run.out_dir.join("report.md").display(),
        snapshot.cost_jev + snapshot.cost_gen
    );
    i32::from(!snapshot.success)
}

fn event_loop(app: &mut App<'_>) -> io::Result<()> {
    let mut terminal = Terminal::open()?;
    let terminal_size = |(width, height): (u16, u16)| {
        (
            if width == 0 { 80 } else { width },
            if height == 0 { 24 } else { height },
        )
    };
    let current_size = || {
        crossterm::terminal::window_size()
            .ok()
            .map(|size| terminal_size((size.columns, size.rows)))
    };
    let mut dimensions = terminal_size(crossterm::terminal::size().unwrap_or_default());
    let mut background_at = Instant::now();
    let reduced_motion = reduced_motion();
    let mut modal_motion = EasedReveal::new(reduced_motion || !terminal.supports_color_motion());
    let mut focus_motion = EasedReveal::new(reduced_motion);
    let mut modal = None;
    let mut focused = app.focus_target();
    let mut last_modal_progress = 1.0;
    let mut last_focus_progress = 1.0;
    let mut dirty = true;
    let mut pending_input = None;
    while app.running {
        let now = Instant::now();
        let terminal_due = terminal
            .time_until_refresh()
            .is_some_and(|wait| wait.is_zero());
        let background_due = app.waiting_for_background() && now >= background_at;
        if background_due {
            dirty |= app.poll_writer_checks();
            dirty |= app.poll_effort_lookup();
            dirty |= app.poll_run();
            background_at = now + BACKGROUND_POLL;
        }
        if !app.running {
            break;
        }
        if (background_due || terminal_due)
            && let Layer::Picker(picker) = &mut app.layer
        {
            dirty |= picker.tick();
        }
        let notice_count = app.notices.len();
        app.notices.retain(|notice| now < notice.expires);
        dirty |= app.notices.len() != notice_count;
        let active_modal = app.modal_surface();
        if active_modal != modal {
            if active_modal.is_some() {
                modal_motion.reveal(now);
            } else {
                modal_motion.settle();
            }
            modal = active_modal;
        }
        let modal_progress = modal_motion.value(now);
        let target = app.focus_target();
        if target != focused {
            focus_motion.reveal(now);
            focused = target;
        }
        let focus_progress = focus_motion.value(now);

        let (width, height) = (usize::from(dimensions.0), usize::from(dimensions.1));
        if dirty
            || terminal_due
            || modal_progress != last_modal_progress
            || focus_progress != last_focus_progress
        {
            terminal.draw(app.frame(width, height, modal_progress, focus_progress))?;
            dirty = false;
            last_modal_progress = modal_progress;
            last_focus_progress = focus_progress;
        }

        let before_poll = Instant::now();
        let poll = [
            app.waiting_for_background().then_some(background_at),
            modal_motion.refresh_at(now),
            focus_motion.refresh_at(now),
            app.notices.iter().map(|notice| notice.expires).min(),
        ]
        .into_iter()
        .flatten()
        .map(|deadline| deadline.saturating_duration_since(before_poll))
        .chain(terminal.time_until_refresh())
        .min()
        .unwrap_or(IDLE_WAIT);
        if pending_input.is_none() && !event::poll(poll)? {
            continue;
        }
        if let Some(size) = current_size().filter(|&size| size != dimensions) {
            // Crossterm can return queued keys before the matching resize signal.
            dimensions = size;
            dirty = true;
        }
        let (width, height) = (usize::from(dimensions.0), usize::from(dimensions.1));
        for _ in 0..INPUT_BATCH {
            let input = pending_input.take().map_or_else(event::read, Ok)?;
            match input {
                Event::Resize(columns, rows) => {
                    let size = current_size().unwrap_or_else(|| terminal_size((columns, rows)));
                    dirty |= size != dimensions;
                    dimensions = size;
                    // A resize changes the geometry used to interpret pointer input.
                    break;
                }
                Event::Key(key)
                    if dirty
                        && !app.showing_run
                        && matches!(app.layer, Layer::None)
                        && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) =>
                {
                    // The setup tab order comes from the last rendered set of controls.
                    pending_input = Some(input);
                    break;
                }
                Event::Mouse(_) if dirty => {
                    // A preceding event changed the layout. Paint its hit areas first.
                    pending_input = Some(input);
                    break;
                }
                _ => dirty |= app.event(input, width, height),
            }
            // The Unix input source needs a positive timeout to return buffered events.
            if !app.running || !event::poll(INPUT_COALESCE)? {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{EasedReveal, MOTION_FRAME, MOTION_FRAMES};
    use std::time::Instant;

    #[test]
    fn reveal_eases_out_then_stops_scheduling_frames() {
        let start = Instant::now();
        let mut motion = EasedReveal::new(false);
        assert_eq!(motion.value(start), 1.0);
        motion.reveal(start);
        assert_eq!(motion.value(start), 0.0);
        assert_eq!(motion.refresh_at(start), Some(start + MOTION_FRAME));

        let first = motion.value(start + MOTION_FRAME);
        let second = motion.value(start + MOTION_FRAME * 2);
        assert!(0.0 < first && first < second && second < 1.0);
        assert!(second - first < first);

        let settled = start + MOTION_FRAME * MOTION_FRAMES;
        assert_eq!(motion.value(settled), 1.0);
        assert_eq!(motion.refresh_at(settled), None);

        motion.reveal(settled);
        motion.settle();
        assert_eq!(motion.value(settled), 1.0);
        assert_eq!(motion.refresh_at(settled), None);
    }

    #[test]
    fn reduced_motion_never_schedules_an_in_between_frame() {
        let start = Instant::now();
        let mut motion = EasedReveal::new(true);
        motion.reveal(start);
        assert_eq!(motion.value(start), 1.0);
        assert_eq!(motion.refresh_at(start), None);
    }

    #[test]
    fn drained_writer_channel_stops_background_polling() {
        use super::App;
        use serde_json::json;
        use std::sync::mpsc;

        let options = json!({});
        let mut app = App::new(json!({}), "", &options);
        let (send, receive) = mpsc::channel();
        app.writer_checks = Some(receive);
        assert!(app.waiting_for_background());
        drop(send);
        assert!(!app.poll_writer_checks());
        assert!(!app.waiting_for_background());
    }

    #[test]
    fn cli_rate_limits_get_rate_limit_guidance_without_a_status_code() {
        let error = crate::providers::ProviderError::new(
            "RateLimitError",
            "Cursor Agent reached a rate limit.",
        );
        assert_eq!(
            super::test_error(&error, ""),
            "Test failed\nThe provider limited this call. Wait and try again.\nCursor Agent reached a rate limit."
        );
    }

    #[test]
    fn test_result_cannot_restore_a_cleared_writer_status() {
        use super::{App, Member};
        use serde_json::json;
        use std::sync::mpsc;

        let options = json!({});
        let member = Member::from_spec("openrouter:editor");
        let spec = member.spec();
        let mut app = App::new(json!({"team": [member]}), "", &options);
        let (send, receive) = mpsc::channel();
        app.writer_checks = Some(receive);
        // The current writer can match the tested configuration again after an
        // edit and revert. The response still belongs to the earlier test.
        send.send((member.clone(), "Test passed".to_owned()))
            .unwrap();
        assert!(!app.poll_writer_checks());
        assert!(!app.setup.writer_status.contains_key(&spec));

        app.setup
            .writer_status
            .insert(spec.clone(), "Testing".to_owned());
        send.send((member, "Test passed".to_owned())).unwrap();
        assert!(app.poll_writer_checks());
        assert_eq!(app.setup.writer_status[&spec], "Test passed");
    }

    #[test]
    fn closing_effort_lookup_discards_late_catalog_reply() {
        use super::{App, Control, EffortLookup, Layer, Member, Menu};
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use serde_json::json;
        use std::sync::mpsc;

        let options = json!({});
        let member = Member::from_spec("openrouter:fixture/unlisted");
        let mut app = App::new(json!({"team": [member]}), "", &options);
        app.setup.select(Control::Team);
        let (send, reply) = mpsc::channel();
        app.layer = Layer::EffortLookup(EffortLookup {
            target: Control::Team,
            spec: member.spec(),
            provider_label: "OpenRouter",
            items: Menu::new("Reasoning effort", Vec::new(), 0),
            reply,
        });
        assert!(app.waiting_for_background());
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 27, 7);
        assert!(matches!(app.layer, Layer::None));
        assert!(!app.waiting_for_background());
        assert!(send.send(Ok(None)).is_err());
        assert!(!app.poll_effort_lookup());
        assert_eq!(app.setup.team[0], member);
        assert_eq!(app.setup.focus, Control::Team);
    }
}
