//! Native terminal app for setup, editing runs, and keeping the result.

mod dashboard;
mod dialog;
mod edit;
mod guide;
mod picker;
mod policy;
mod setup;
mod summary;
pub(crate) mod terminal;

use crate::{
    clipboard,
    providers::{self, ChatGenerator, Member},
    runner,
};
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use dashboard::{Action, Dashboard};
use dialog::{Menu, Prompt, PromptAction, PromptKind};
use guide::Guide;
use picker::{Picker, PickerAction};
use serde_json::{Value, json};
use setup::{Control, Setup};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use terminal::{DamageRegion, Frame, LIGHT, Style, Terminal, rgb};

const TEST_PROMPT: &str = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else.";

enum Layer {
    None,
    Guide(Guide),
    Prompt(Prompt),
    Picker(Picker),
    Sections(Menu<Action>),
    Replace(Menu<Replace>),
    Choices(usize, Menu<String>),
}

#[derive(Clone)]
enum Replace {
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
    pending_notices: usize,
    local_clipboard: String,
    writer_checks: Option<Receiver<(Member, String)>>,
    judges: Option<Receiver<Vec<String>>>,
    running: bool,
    setup_height: Option<usize>,
    reused_result: bool,
    picker_button_press: Option<Frame>,
    picker_price: bool,
    accepted_picker_price: bool,
}

impl<'a> App<'a> {
    fn new(settings: Value, text: &str, options: &'a Value) -> Self {
        let judges = providers::provider(providers::OPENROUTER)
            .filter(|p| p.key().is_some())
            .map(|_| {
                let (send, receive) = mpsc::channel();
                thread::spawn(move || {
                    if let Ok(models) = providers::list_models(providers::OPENROUTER, false) {
                        let _ = send.send(
                            models
                                .into_iter()
                                .filter(|model| model.id.starts_with("typesafe/"))
                                .map(|model| model.id)
                                .collect(),
                        );
                    }
                });
                receive
            });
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
            pending_notices: 0,
            local_clipboard: String::new(),
            writer_checks: None,
            judges,
            running: true,
            setup_height: None,
            reused_result: false,
            picker_button_press: None,
            picker_price: false,
            accepted_picker_price: false,
        }
    }

    fn start(&mut self, save: bool) {
        let settings = if save {
            let settings = match self.setup.collect() {
                Ok(settings) => settings,
                Err((i, problem)) => {
                    self.setup.show_field_problem(i, problem);
                    return;
                }
            };
            let problems = self.setup.problems(&settings);
            self.setup.problems_open = !problems.is_empty();
            if !problems.is_empty() {
                self.setup.refresh_validation = true;
                if self.setup.draft.text.trim().is_empty() {
                    self.setup.select(Control::Draft);
                } else {
                    self.setup.reveal_problems = true;
                }
                return;
            }
            runner::save_settings(&settings);
            self.setup.settings = settings.clone();
            settings
        } else {
            self.setup.settings.clone()
        };
        let mut settings = settings;
        settings["endless"] = json!(true);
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
            Err(message) => self.setup.start_problem = Some(message),
        }
    }

    fn tick(&mut self) {
        if let Some(checks) = &self.writer_checks {
            for (member, status) in checks.try_iter() {
                if self
                    .setup
                    .team
                    .iter()
                    .chain(self.setup.fallback.iter())
                    .any(|candidate| candidate == &member)
                {
                    self.setup.writer_status.insert(member.spec(), status);
                }
            }
        }
        if let Some(models) = self.judges.as_ref().and_then(|recv| recv.try_recv().ok()) {
            for model in models {
                if !self.setup.judge_options.contains(&model) {
                    self.setup.judge_options.push(model);
                }
            }
            self.judges = None;
        }
        if let Layer::Picker(picker) = &mut self.layer {
            picker.tick();
        }
        let now = Instant::now();
        self.notices.retain(|notice| now < notice.expires);
        let Some(run) = self
            .last_run
            .as_mut()
            .filter(|run| !run.alive() && !self.has_finished)
        else {
            return;
        };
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
        if self.options["no_hold"] == true {
            self.running = false;
        }
    }

    fn notify(&mut self, text: impl Into<String>, severity: Severity) {
        self.notices.push(Notice {
            text: text.into(),
            severity,
            expires: Instant::now() + Duration::from_secs(5),
        });
        self.pending_notices += 1;
    }

    fn event(&mut self, event: Event, width: usize, height: usize) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key, width, height),
            Event::Paste(text) if !text.is_empty() => match &mut self.layer {
                Layer::None if !self.showing_run => self.setup.paste(&text),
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
            Event::Mouse(mouse) => self.mouse(mouse, width, height),
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent, width: usize, height: usize) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('q') {
            self.running = false;
            return;
        }
        if self.edit_clipboard(key) {
            return;
        }
        match &mut self.layer {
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
            Layer::Sections(menu) => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('g')) {
                    self.layer = Layer::None;
                } else if let Some(action) = menu.key(key, height) {
                    self.layer = Layer::None;
                    self.action(action);
                }
                return;
            }
            Layer::Replace(menu) => {
                if key.code == KeyCode::Esc {
                    self.layer = Layer::None;
                } else if let Some(action) = menu.key(key, height) {
                    self.replace_action(action);
                }
                return;
            }
            Layer::Choices(index, menu) => {
                if key.code == KeyCode::Esc {
                    self.layer = Layer::None;
                } else if let Some(selection) = menu.key(key, height) {
                    self.setup.choose(*index, selection);
                    self.layer = Layer::None;
                }
                return;
            }
            Layer::None => {}
        }
        if self.showing_run {
            if let Some(run) = &self.last_run {
                let action = self.dashboard.key(key, height, &run.state, run.alive());
                self.action(action);
            }
            return;
        }
        match key.code {
            KeyCode::F(1) => self.layer = Layer::Guide(Guide::default()),
            KeyCode::Char('o') if ctrl => self.activate(Control::Load),
            KeyCode::Char('n') if ctrl => self.activate(Control::Add),
            KeyCode::Char('t') if ctrl => self.activate(Control::Test),
            KeyCode::Char('r') if ctrl => self.start(true),
            KeyCode::Tab => self.setup.tab(false),
            KeyCode::BackTab => self.setup.tab(true),
            KeyCode::PageUp => self.setup.page(-1, height),
            KeyCode::PageDown => self.setup.page(1, height),
            KeyCode::Enter | KeyCode::Up | KeyCode::Down | KeyCode::Char(' ')
                if matches!(self.setup.focus, Control::Field(0 | 3)) =>
            {
                self.activate(self.setup.focus)
            }
            KeyCode::Enter if !matches!(self.setup.focus, Control::Draft | Control::Field(_)) => {
                self.activate(self.setup.focus)
            }
            KeyCode::Char('a') if self.setup.focus == Control::Team && !ctrl => {
                self.activate(Control::Add)
            }
            KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete
                if self.setup.focus == Control::Team =>
            {
                self.activate(Control::Remove)
            }
            KeyCode::Char('p') if self.setup.focus == Control::Team && !ctrl => {
                self.activate(Control::Price)
            }
            KeyCode::Char('t') if self.setup.focus == Control::Team => self.activate(Control::Test),
            _ => self.setup.key(key),
        }
    }

    fn edit_clipboard(&mut self, key: KeyEvent) -> bool {
        if !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
            || !matches!(key.code, KeyCode::Char('c' | 'x' | 'v'))
        {
            return false;
        }
        let focused = match &mut self.layer {
            Layer::None if !self.showing_run => self.setup.focused_editor(),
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
            KeyCode::Char('v') => editor.insert(&self.local_clipboard),
            _ => unreachable!(),
        }
        if let Layer::Picker(picker) = &mut self.layer {
            picker.refresh_filter();
        }
        true
    }

    fn mouse(&mut self, mouse: MouseEvent, width: usize, height: usize) {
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
            return;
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
                Layer::Sections(menu) => menu.scroll_by(distance),
                Layer::Replace(menu) => menu.scroll_by(distance),
                Layer::Choices(_, menu) => menu.scroll_by(distance),
            }
            return;
        }
        let editor_handled = match &mut self.layer {
            Layer::None if !self.showing_run => self.setup.pointer(mouse.kind, x, y, width),
            Layer::Prompt(prompt) => prompt.pointer(mouse.kind, x, y, width, height),
            Layer::Picker(picker) => picker.pointer(mouse.kind, x, y, width, height),
            _ => false,
        };
        if editor_handled {
            return;
        }
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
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
            Layer::Sections(menu) => {
                if menu.cancel_hit(x, y, width, height) {
                    self.layer = Layer::None;
                } else if let Some(action) = menu.click(x, y, width, height) {
                    self.layer = Layer::None;
                    self.action(action);
                }
            }
            Layer::Replace(menu) => {
                if menu.cancel_hit(x, y, width, height) {
                    self.layer = Layer::None;
                } else if let Some(action) = menu.click(x, y, width, height) {
                    self.replace_action(action);
                }
            }
            Layer::Choices(index, menu) => {
                if menu.cancel_hit(x, y, width, height) {
                    self.layer = Layer::None;
                } else if let Some(selection) = menu.click(x, y, width, height) {
                    self.setup.choose(*index, selection);
                    self.layer = Layer::None;
                }
            }
            Layer::None if self.showing_run => self.action(self.dashboard.click(x, y)),
            Layer::None => {
                if let Some(control) = self.setup.click(x, y) {
                    if !matches!(control, Control::Draft | Control::Team) {
                        if control == Control::PickFallback {
                            let mut pressed = Frame::new(width, height);
                            self.setup.render_fallback_press(&mut pressed);
                            self.picker_button_press = Some(pressed);
                        }
                        self.activate(control);
                        if control == Control::PickFallback
                            && let Layer::Picker(picker) = &mut self.layer
                        {
                            picker.opened_by_pointer();
                        }
                    }
                }
            }
        }
    }

    fn apply_picker(&mut self, action: PickerAction, single: bool) {
        match action {
            PickerAction::Close => self.layer = Layer::None,
            PickerAction::Pick(models) => {
                self.setup.pick_models(models, single);
                self.layer = Layer::None;
                if single
                    && self
                        .setup
                        .fallback
                        .as_ref()
                        .is_some_and(|member| member.problem().is_some())
                {
                    self.activate(Control::PriceFallback);
                    self.picker_price = matches!(self.layer, Layer::Prompt(_));
                }
            }
            PickerAction::None => {}
        }
    }

    fn activate(&mut self, control: Control) {
        match control {
            Control::Help => self.layer = Layer::Guide(Guide::default()),
            Control::Load => self.layer = Layer::Prompt(Prompt::open()),
            Control::Paste => match clipboard::read() {
                Some(text) if !text.is_empty() => {
                    self.setup.draft.insert(&text);
                    self.setup.select(Control::Draft);
                }
                Some(_) => self.notify("The clipboard is empty.", Severity::Warning),
                None => self.notify(
                    "No clipboard tool found. Paste with your terminal's paste shortcut instead.",
                    Severity::Warning,
                ),
            },
            Control::Clear => self.setup.replace_draft(String::new()),
            Control::Start => self.start(true),
            Control::Writers | Control::Providers | Control::Settings | Control::Readiness => {
                self.setup.toggle(control)
            }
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
            Control::Remove => {
                if self.setup.team_row < self.setup.team.len() {
                    let member = self.setup.team.remove(self.setup.team_row);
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
            Control::ClearFallback => self.setup.set_fallback(None),
            Control::Field(index @ (0 | 3)) => {
                let choices = self.setup.choices(index);
                let selected = self.setup.selected_choice(index);
                let cursor = choices
                    .iter()
                    .position(|(_, value)| value == selected)
                    .unwrap_or(0);
                let title = if index == 0 { "Profile" } else { "Judge" };
                self.layer = Layer::Choices(
                    index,
                    Menu::new(
                        title,
                        choices
                            .into_iter()
                            .map(|(label, value)| (label, Some(value)))
                            .collect(),
                        cursor,
                    ),
                );
            }
            Control::Field(_) | Control::Draft | Control::Team => {}
        }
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
            let Some(key) = provider.key() else {
                self.setup.writer_status.insert(
                    spec,
                    format!(
                        "Test skipped\nSet {} and restart the app.",
                        provider.env_hint()
                    ),
                );
                continue;
            };
            if member.problem().is_some() {
                self.setup.writer_status.insert(
                    spec,
                    "Test skipped\nChoose Set price and test again.".into(),
                );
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
            Action::Sections => {
                self.layer = Layer::Sections(self.dashboard.menu(&run.state.snapshot(), alive))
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
                self.layer = Layer::Prompt(Prompt::save(&run.out_dir, "deslopified.txt".into()))
            }
            Action::Reuse if !alive => {
                self.setup.replace_draft(run.output());
                self.showing_run = false;
                self.reused_result = true;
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
                    self.accepted_picker_price = self.picker_price;
                    self.picker_price = false;
                    self.layer = Layer::None;
                }
                Err(_) => prompt.error(
                    "Invalid price",
                    "Enter two prices of zero or more, free, or skip.",
                ),
            },
        }
    }

    fn replace_action(&mut self, action: Replace) {
        self.layer = Layer::None;
        match action {
            Replace::Rename(path) => {
                if let Some(run) = &self.last_run {
                    self.layer = Layer::Prompt(Prompt::save(
                        &run.out_dir,
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }
            Replace::Replace(path) => self.save(path, true),
            Replace::Cancel => {}
        }
    }

    fn save(&mut self, path: PathBuf, replace: bool) {
        let Some(run) = self.last_run.as_ref() else {
            return;
        };
        let result = run.output();
        let run_dir = run.out_dir.clone();
        let path = match crate::expand_home(&path) {
            Ok(expanded) => expanded,
            Err(reason) => {
                let name = path.display().to_string();
                self.notify(format!("Could not save {name}. {reason}"), Severity::Error);
                self.layer = Layer::Prompt(Prompt::save(&run_dir, name));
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
        let folder = fs::canonicalize(&run_dir).unwrap_or(run_dir.clone());
        let reserved = resolved.as_ref().is_ok_and(|resolved| {
            resolved.starts_with(folder.join("requests"))
                || (resolved.parent() == Some(folder.as_path())
                    && resolved
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            [
                                "input.txt",
                                "best.txt",
                                "report.md",
                                "evaluation.json",
                                "history.json",
                                "events.jsonl",
                                "requests",
                            ]
                            .iter()
                            .any(|reserved| focaccia::CaseFold::Full.case_eq(name, reserved))
                        }))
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
                self.layer = Layer::Replace(Menu::new(
                    "File already exists",
                    vec![
                        (name, None),
                        (
                            "Choose another name".into(),
                            Some(Replace::Rename(path.clone())),
                        ),
                        ("Replace this file".into(), Some(Replace::Replace(path))),
                        ("Cancel".into(), Some(Replace::Cancel)),
                    ],
                    1,
                ));
            } else {
                let reason = if error.kind() == io::ErrorKind::AlreadyExists {
                    "Choose a file name.".into()
                } else {
                    dialog::reason(&error)
                };
                let name = path.display().to_string();
                self.notify(format!("Could not save {name}. {reason}"), Severity::Error);
                self.layer = Layer::Prompt(Prompt::save(&run_dir, name));
            }
            return;
        }
        self.layer = Layer::None;
        self.notify(
            format!("Saved to {}", path.display()),
            Severity::Information,
        );
    }

    fn frame(&mut self, width: usize, height: usize) -> Frame {
        let mut frame = Frame::new(width, height);
        let mut resized_setup = None;
        if let Some(run) = self.last_run.as_ref().filter(|_| self.showing_run) {
            self.dashboard.render(
                &mut frame,
                &run.state.snapshot(),
                run.alive(),
                &run.output(),
            );
            let setup = self.setup_height.is_none().then(|| {
                self.setup_height = Some(height);
                self.setup
                    .render_with_style_height(width, height, height, false)
            });
            frame.dashboard(setup.as_ref());
        } else {
            let suspended = !matches!(self.layer, Layer::None);
            if let Some(old_height) = self
                .setup_height
                .replace(height)
                .filter(|&old| old != height)
            {
                resized_setup = Some(
                    self.setup
                        .render_with_style_height(width, height, old_height, suspended),
                );
            }
            self.setup.render(&mut frame, suspended);
        }
        if !matches!(self.layer, Layer::None) {
            frame.cover_setup();
            frame.dim_for_modal();
        }
        match &mut self.layer {
            Layer::None => {}
            Layer::Guide(guide) => guide.render(&mut frame),
            Layer::Prompt(prompt) => prompt.render(&mut frame),
            Layer::Picker(picker) => picker.render(&mut frame),
            Layer::Sections(menu) => menu.render(&mut frame),
            Layer::Replace(menu) => menu.render(&mut frame),
            Layer::Choices(_, menu) => menu.render(&mut frame),
        }
        if let Some(before_resize) = resized_setup {
            frame.resize_underlay(before_resize);
        }
        if let Some(pressed) = self.picker_button_press.take() {
            frame.picker_setup_press(pressed);
        }
        if matches!(self.layer, Layer::Prompt(_)) && self.picker_price {
            frame.mark_picker_price();
        } else {
            self.picker_price = false;
        }
        if std::mem::take(&mut self.accepted_picker_price) {
            frame.mark_accepted_picker_price();
        }
        let pending = std::mem::take(&mut self.pending_notices);
        if std::mem::take(&mut self.reused_result) {
            frame.mark_reused_result();
        } else if pending > 0 && matches!(self.layer, Layer::None) {
            let mut underlay = frame.clone();
            Self::paint_notices(
                &mut underlay,
                &self.notices[..self.notices.len().saturating_sub(pending)],
            );
            frame.before_notices(underlay);
        }
        self.notice_hits = Self::paint_notices(&mut frame, &self.notices);
        frame
    }

    fn paint_notices(frame: &mut Frame, notices: &[Notice]) -> Vec<(usize, DamageRegion)> {
        use crossterm::style::Color;

        let mut hits = Vec::new();
        let width = 60.min(frame.width.saturating_sub(2) / 2);
        if width < 4 {
            return hits;
        }
        let x = frame.width - width - 2;
        let content_width = width - 3;
        let background = rgb(52, 63, 73);
        let fill = Style::new(Color::Reset, background);
        let text = Style::new(LIGHT, background);
        let mut bottom = frame.height.saturating_sub(1);
        for (index, notice) in notices.iter().enumerate().rev() {
            if bottom == 0 {
                break;
            }
            let lines = crate::observe::wrap_terminal(&notice.text, content_width);
            let height = lines.len() + 2;
            let top = bottom.saturating_sub(height);
            let clip = height.saturating_sub(bottom);
            let area = DamageRegion {
                columns: x..x + width,
                rows: top..bottom,
            };
            frame.modal_box(&area);
            frame.fill(x, top, width, bottom - top, fill);
            let color = match notice.severity {
                Severity::Information => rgb(78, 191, 113),
                Severity::Warning => rgb(255, 166, 43),
                Severity::Error => rgb(186, 60, 91),
            };
            for row in top..bottom {
                frame.text(x, row, "▌", 1, Style::new(color, background));
                frame.segment(x + width, row);
                if let Some(line) = (row - top + clip)
                    .checked_sub(1)
                    .and_then(|line| lines.get(line))
                {
                    frame.segment(x + width - 1, row);
                    frame.text(x + 2, row, line.trim_end(), content_width, text);
                }
            }
            frame.notice_geometry(area.clone());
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
        _ => "Check the provider message and try again.",
    };
    if reason.is_empty() {
        format!("Test failed\n{guidance}")
    } else {
        format!("Test failed\n{guidance}\n{reason}")
    }
}

fn terminal_copy(text: &str) -> io::Result<()> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(text.len().div_ceil(3) * 4);
    for bytes in text.as_bytes().chunks(3) {
        let a = bytes[0];
        let b = bytes.get(1).copied().unwrap_or(0);
        let c = bytes.get(2).copied().unwrap_or(0);
        encoded.push(ALPHABET[(a >> 2) as usize] as char);
        encoded.push(ALPHABET[((a & 3) << 4 | (b >> 4)) as usize] as char);
        encoded.push(if bytes.len() >= 2 {
            ALPHABET[((b & 15) << 2 | (c >> 6)) as usize] as char
        } else {
            '='
        });
        encoded.push(if bytes.len() == 3 {
            ALPHABET[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    let mut stderr = io::stderr().lock();
    write!(stderr, "\x1b]52;c;{encoded}\x07")?;
    stderr.flush()
}

pub fn run(settings: Value, text: &str, options: &Value) -> i32 {
    let mut app = App::new(settings, text, options);
    if !text.is_empty() {
        app.start(false);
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
    let reported_size = crossterm::terminal::size().unwrap_or_default();
    let fallback_dimensions = reported_size.0 == 0 || reported_size.1 == 0;
    let mut dimensions = terminal_size(reported_size);
    while app.running {
        app.tick();
        if !app.running {
            break;
        }
        let (width, height) = (usize::from(dimensions.0), usize::from(dimensions.1));
        let initial_layout = terminal
            .needs_initial_layout(fallback_dimensions, dimensions)
            .then(|| app.setup.initial_layout(width, height));
        let frame = app.frame(width, height);
        if initial_layout.is_some() {
            app.setup.settle_initial_layout();
        }
        terminal.draw(frame, initial_layout.as_ref())?;
        let poll = Duration::from_millis(90);
        let poll = terminal
            .time_until_refresh()
            .map_or(poll, |blink| blink.min(poll));
        if event::poll(poll)? {
            loop {
                let event = event::read()?;
                if let Event::Resize(width, height) = event {
                    dimensions = terminal_size((width, height));
                }
                let width = usize::from(dimensions.0);
                let height = usize::from(dimensions.1);
                if !app.showing_run
                    && matches!(app.layer, Layer::None)
                    && app.setup.focus == Control::Draft
                    && matches!(event, Event::Key(key) if key.kind != KeyEventKind::Release && (key.code == KeyCode::F(1) || key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('n' | 'o'))))
                    && terminal.reveal_setup_caret_before_modal()
                {
                    terminal.draw(app.frame(width, height), None)?;
                }
                app.event(event, width, height);
                if !app.running || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
    Ok(())
}
