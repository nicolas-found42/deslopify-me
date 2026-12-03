//! Model discovery, filter, sort, and marking across providers.

use super::dialog::{Menu, render_reading};
use super::edit::{Editor, input_start};
use super::setup::commas;
use super::terminal::{BACKGROUND, DamageRegion, Frame, LIGHT, SURFACE, Style, width as cells};
use crate::providers::{self, ModelInfo, PROVIDERS, ProviderError};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use crossterm::style::Color;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const MAX_ROWS: usize = 300;
const CURSOR_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Sort {
    Model,
    Context,
    Input,
    Output,
}

#[derive(Clone)]
enum Command {
    Menu,
    Providers,
    Provider(usize),
    Details,
    Sort,
    UseSort(Sort),
    Filter,
    Mark,
    Confirm,
    Help,
    Cancel,
}

enum Layer {
    Menu(Menu<Command>),
    Reading {
        title: &'static str,
        details: String,
        scroll: usize,
    },
}

type Listing = Result<Vec<ModelInfo>, ProviderError>;

pub enum PickerAction {
    None,
    Close,
    Pick(Vec<ModelInfo>),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Focus {
    Providers,
    Filter,
    Results,
}

pub struct Picker {
    pub single: bool,
    provider: usize,
    focus: Focus,
    filter: Editor,
    row: usize,
    offset: usize,
    provider_offset: usize,
    viewport: Option<Layout>,
    sort: Sort,
    reverse: bool,
    marked: Vec<ModelInfo>,
    on_team: HashSet<String>,
    cache: HashMap<usize, Vec<ModelInfo>>,
    visible: Vec<ModelInfo>,
    pending: Option<Receiver<Listing>>,
    status: String,
    layer: Option<Layer>,
    menu_revision: usize,
    mounting: bool,
    first_catalog: bool,
    pointer_mount: bool,
    cursor_visible: bool,
    blink_at: Instant,
}

impl Picker {
    pub fn focused_editor(&mut self) -> Option<&mut Editor> {
        (self.layer.is_none() && matches!(self.focus, Focus::Filter)).then_some(&mut self.filter)
    }

    pub fn refresh_filter(&mut self) {
        self.reset_cursor_blink();
        self.refresh();
    }

    pub fn new(single: bool, on_team: HashSet<String>) -> Self {
        let first = PROVIDERS
            .iter()
            .position(|p| p.key().is_some())
            .unwrap_or(0);
        let mut picker = Self {
            single,
            provider: first,
            focus: Focus::Filter,
            filter: Editor::default(),
            row: 0,
            offset: 0,
            provider_offset: 0,
            viewport: None,
            sort: Sort::Model,
            reverse: false,
            marked: Vec::new(),
            on_team,
            cache: HashMap::new(),
            visible: Vec::new(),
            pending: None,
            status: String::new(),
            layer: None,
            menu_revision: 0,
            mounting: true,
            first_catalog: true,
            pointer_mount: false,
            cursor_visible: true,
            blink_at: Instant::now() + CURSOR_INTERVAL,
        };
        picker.select_provider(first);
        picker
    }

    pub(super) fn opened_by_pointer(&mut self) {
        self.pointer_mount = true;
    }

    fn select_provider(&mut self, index: usize) {
        if self.provider == index && !self.status.is_empty() {
            return;
        }
        if !self.status.is_empty() {
            self.first_catalog = false;
        }
        self.provider = index;
        self.row = 0;
        self.offset = 0;
        self.visible.clear();
        self.pending = None;
        if self.cache.contains_key(&index) {
            self.refresh();
            return;
        }
        let provider = &PROVIDERS[index];
        self.status = format!("Loading models from {}…", provider.label);
        let (sent, received) = mpsc::channel();
        self.pending = Some(received);
        thread::spawn(move || {
            let _ = sent.send(providers::list_models(provider.id, false));
        });
    }

    fn reset_cursor_blink(&mut self) {
        self.cursor_visible = true;
        self.blink_at = Instant::now() + CURSOR_INTERVAL;
    }

    pub fn tick(&mut self) -> bool {
        let mut blinked = false;
        let now = Instant::now();
        while self.blink_at <= now {
            self.blink_at += CURSOR_INTERVAL;
            if self.focus == Focus::Filter && self.layer.is_none() {
                self.cursor_visible = !self.cursor_visible;
                blinked = true;
            } else if self.layer.is_some() && !self.cursor_visible {
                self.cursor_visible = true;
                blinked = true;
            }
        }
        let Some(result) = self
            .pending
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        else {
            return blinked;
        };
        self.pending = None;
        match result {
            Ok(models) => {
                self.cache.insert(self.provider, models);
                self.refresh();
            }
            Err(error) => {
                self.status = format!(
                    "Cannot load models from {}. {error}",
                    PROVIDERS[self.provider].label
                );
            }
        }
        true
    }

    fn refresh(&mut self) {
        let Some(models) = self.cache.get(&self.provider) else {
            return;
        };
        let current = self.visible.get(self.row).map(ModelInfo::spec);
        let needle = self.filter.text.trim().to_lowercase();
        let mut filtered: Vec<ModelInfo> = models
            .iter()
            .filter(|model| {
                model.id.to_lowercase().contains(&needle)
                    || model.name.to_lowercase().contains(&needle)
            })
            .cloned()
            .collect();
        filtered.sort_by(|a, b| {
            let order = match self.sort {
                Sort::Model => a.id.to_lowercase().cmp(&b.id.to_lowercase()),
                Sort::Context => a
                    .context
                    .unwrap_or_default()
                    .cmp(&b.context.unwrap_or_default()),
                Sort::Input => price_order(a.price_in, b.price_in),
                Sort::Output => price_order(a.price_out, b.price_out),
            };
            if self.reverse { order.reverse() } else { order }
        });
        let count = filtered.len();
        filtered.truncate(MAX_ROWS);
        self.row = current
            .and_then(|id| filtered.iter().position(|model| model.spec() == id))
            .unwrap_or(0);
        self.visible = filtered;
        self.reveal_cursor();
        let noun = if needle.is_empty() { "model" } else { "match" };
        let quantity = if count == 1 {
            noun.into()
        } else {
            format!("{noun}s")
        };
        let cutoff = if count > MAX_ROWS {
            format!(" (first {MAX_ROWS} shown)")
        } else {
            String::new()
        };
        let marks = if self.single {
            String::new()
        } else {
            format!(" · {} marked", self.marked.len())
        };
        self.status = format!(
            "{} · {count} {quantity}{cutoff}{marks}",
            PROVIDERS[self.provider].label
        );
    }

    pub fn pointer(
        &mut self,
        kind: MouseEventKind,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> bool {
        if self.layer.is_some() {
            return false;
        }
        let layout = Layout::new(width, height);
        if kind == MouseEventKind::Down(MouseButton::Left)
            && (!(layout.models_x()..layout.right()).contains(&x)
                || !(layout.filter_start()..layout.header().min(layout.footer())).contains(&y))
        {
            return false;
        }
        let content_width = layout.filter_width();
        let start = input_start(&self.filter, content_width);
        let column = x.saturating_sub(layout.filter_text_x());
        let target = self.filter.input_target(start, column);
        if self.filter.pointer(kind, target) {
            self.focus = Focus::Filter;
            self.reset_cursor_blink();
            return true;
        }
        false
    }

    pub fn select_click(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> PickerAction {
        if let Some(Layer::Menu(menu)) = &mut self.layer {
            if menu.cancel_hit(x, y, width, height) {
                self.layer = None;
                return PickerAction::None;
            }
            if let Some(action) = menu.click(x, y, width, height) {
                self.layer = None;
                return self.perform(action);
            }
            return PickerAction::None;
        }
        if self.layer.is_some() {
            let panel_w = width.min(78);
            let panel_h = height.min(30);
            if y + 1 == (height + panel_h) / 2
                && ((width - panel_w) / 2..(width - panel_w) / 2 + panel_w.min(9)).contains(&x)
            {
                self.layer = None;
            }
            return PickerAction::None;
        }
        let layout = Layout::new(width, height);
        if x < layout.left
            || x >= layout.left + layout.width
            || y < layout.top
            || y >= layout.top + layout.height
        {
            return PickerAction::None;
        }
        if layout.wide
            && x >= layout.content_x()
            && x < layout.models_x()
            && y > layout.body_start()
            && y < layout.footer().saturating_sub(1)
        {
            let selected = self.provider_offset + (y - layout.body_start() - 1) / 2;
            if selected < PROVIDERS.len() {
                self.focus = Focus::Providers;
                self.select_provider(selected);
            }
        } else if y == layout.footer() {
            let mut start = layout.content_x();
            for (label, action) in self.shortcuts(layout.screen_width) {
                if (start..start + label.len()).contains(&x) {
                    return self.perform(action);
                }
                start += label.len() + 2;
            }
        } else if x >= layout.models_x() && x < layout.right() {
            if layout.has_header() && y == layout.header() {
                let columns = self.columns(layout);
                let mut start = layout.models_x();
                for (idx, column) in columns.iter().enumerate() {
                    if (start..start + column.width + 2).contains(&x) {
                        let selected = [
                            None,
                            Some(Sort::Model),
                            Some(Sort::Context),
                            Some(Sort::Input),
                            Some(Sort::Output),
                        ][idx];
                        if let Some(sort) = selected {
                            return self.perform(Command::UseSort(sort));
                        }
                        break;
                    }
                    start += column.width + 2;
                }
            } else if let Some(i) = y
                .checked_sub(layout.rows_start())
                .map(|row| row + self.offset)
                .filter(|&i| i < self.visible.len())
            {
                self.focus = Focus::Results;
                self.row = i;
                return self.perform(Command::Confirm);
            }
        }
        PickerAction::None
    }

    pub fn key(&mut self, key: KeyEvent, height: usize) -> PickerAction {
        if let Some(layer) = &mut self.layer {
            if matches!(key.code, KeyCode::Esc | KeyCode::F(1)) {
                self.layer = None;
                return PickerAction::None;
            }
            match layer {
                Layer::Menu(menu) => {
                    if let Some(command) = menu.key(key, height) {
                        self.layer = None;
                        return self.perform(command);
                    }
                }
                Layer::Reading { scroll, .. } => match key.code {
                    KeyCode::Up => *scroll = scroll.saturating_sub(1),
                    KeyCode::Down => *scroll = scroll.saturating_add(1),
                    KeyCode::PageUp => *scroll = scroll.saturating_sub(height.saturating_sub(2)),
                    KeyCode::PageDown => *scroll = scroll.saturating_add(height.saturating_sub(2)),
                    KeyCode::Home => *scroll = 0,
                    KeyCode::End => *scroll = usize::MAX,
                    _ => {}
                },
            }
            return PickerAction::None;
        }
        if key.code == KeyCode::Esc {
            return PickerAction::Close;
        }
        if key.code == KeyCode::F(1) {
            self.menu();
            return PickerAction::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('s')
            && !self.single
        {
            return self.perform(Command::Confirm);
        }
        let previous_row = self.row;
        let previous_provider = self.provider;
        let previous_focus = self.focus;
        if previous_focus == Focus::Filter {
            self.reset_cursor_blink();
        }
        match key.code {
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Providers => Focus::Filter,
                    Focus::Filter => Focus::Results,
                    Focus::Results if self.viewport.is_some_and(|layout| layout.wide) => {
                        Focus::Providers
                    }
                    Focus::Results => Focus::Filter,
                }
            }
            KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Providers => Focus::Results,
                    Focus::Results => Focus::Filter,
                    Focus::Filter if self.viewport.is_some_and(|layout| layout.wide) => {
                        Focus::Providers
                    }
                    Focus::Filter => Focus::Results,
                }
            }
            _ => match self.focus {
                Focus::Providers => match key.code {
                    KeyCode::Up => self.select_provider(
                        self.provider.checked_sub(1).unwrap_or(PROVIDERS.len() - 1),
                    ),
                    KeyCode::Down => self.select_provider((self.provider + 1) % PROVIDERS.len()),
                    KeyCode::Home => self.select_provider(0),
                    KeyCode::End => self.select_provider(PROVIDERS.len() - 1),
                    _ => {}
                },
                Focus::Filter => {
                    if key.code == KeyCode::Enter {
                        self.focus = Focus::Results;
                    } else if self.filter.handle(key, false, usize::MAX) {
                        self.refresh();
                    }
                }
                Focus::Results => match key.code {
                    KeyCode::Up => self.row = self.row.saturating_sub(1),
                    KeyCode::Down => {
                        self.row = (self.row + 1).min(self.visible.len().saturating_sub(1))
                    }
                    KeyCode::PageUp => {
                        self.row = self
                            .row
                            .saturating_sub(self.viewport.map_or(height, Layout::row_count))
                    }
                    KeyCode::PageDown => {
                        self.row = (self.row + self.viewport.map_or(height, Layout::row_count))
                            .min(self.visible.len().saturating_sub(1))
                    }
                    KeyCode::Home => self.row = 0,
                    KeyCode::End => self.row = self.visible.len().saturating_sub(1),
                    KeyCode::Char(' ') if !self.single => return self.perform(Command::Mark),
                    KeyCode::Enter => return self.perform(Command::Confirm),
                    _ => {}
                },
            },
        }
        if previous_focus != self.focus && self.focus == Focus::Filter {
            self.reset_cursor_blink();
        }
        if previous_row != self.row {
            self.reveal_cursor();
        }
        if previous_provider != self.provider
            && let Some(layout) = self.viewport
        {
            self.provider_offset = self
                .provider_offset
                .min(self.provider)
                .max((self.provider + 1).saturating_sub(layout.provider_rows()));
        }
        PickerAction::None
    }

    pub fn scroll(&mut self, delta: isize, x: usize, y: usize) {
        match &mut self.layer {
            Some(Layer::Reading { scroll, .. }) => {
                *scroll = scroll.saturating_add_signed(delta);
            }
            Some(Layer::Menu(menu)) => menu.scroll_by(delta),
            None => {
                let Some(layout) = self.viewport else {
                    return;
                };
                if y >= layout.body_start() && y < layout.footer() {
                    if layout.wide && (layout.content_x()..layout.models_x()).contains(&x) {
                        self.provider_offset = self
                            .provider_offset
                            .saturating_add_signed(delta)
                            .min(PROVIDERS.len().saturating_sub(layout.provider_rows()));
                    } else if x >= layout.models_x() && y >= layout.header() {
                        self.offset = self
                            .offset
                            .saturating_add_signed(delta)
                            .min(self.visible.len().saturating_sub(layout.row_count()));
                    }
                }
            }
        }
    }

    fn reveal_cursor(&mut self) {
        if let Some(layout) = self.viewport {
            self.offset = self
                .offset
                .min(self.row)
                .max((self.row + 1).saturating_sub(layout.row_count()));
        }
    }

    fn is_marked(&self, model: &ModelInfo) -> bool {
        let spec = model.spec();
        self.marked.iter().any(|model| model.spec() == spec)
    }

    fn menu(&mut self) {
        let model = self.visible.get(self.row);
        let mut choices = vec![
            ("Choose provider", Command::Providers),
            (
                if model.is_some() {
                    "Read model details"
                } else {
                    "Read full status"
                },
                Command::Details,
            ),
            ("Sort models", Command::Sort),
            ("Find a model", Command::Filter),
        ];
        if let Some(model) = model.filter(|_| !self.single) {
            let label = if self.is_marked(model) {
                "Unmark model"
            } else {
                "Mark model"
            };
            choices.push((label, Command::Mark));
        }
        if model.is_some() || !self.marked.is_empty() {
            choices.push((
                if self.single {
                    "Use model"
                } else if self.marked.is_empty() {
                    "Add model"
                } else {
                    "Add marked models"
                },
                Command::Confirm,
            ));
        }
        choices.extend([
            ("Read picker help", Command::Help),
            ("Cancel", Command::Cancel),
        ]);
        self.menu_revision += 1;
        self.layer = Some(Layer::Menu(Menu::new(
            "Model picker",
            choices
                .into_iter()
                .map(|(label, action)| (label.into(), Some(action)))
                .collect(),
            0,
        )));
    }

    fn perform(&mut self, command: Command) -> PickerAction {
        match command {
            Command::Menu => self.menu(),
            Command::Providers => {
                let mut colors = Vec::with_capacity(PROVIDERS.len());
                let options = PROVIDERS
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let known = p.key().is_some();
                        colors.push(if known { GOOD } else { WARN });
                        (
                            format!(
                                "{}\n{}",
                                p.label,
                                if known {
                                    "API key found"
                                } else {
                                    "API key missing"
                                }
                            ),
                            Some(Command::Provider(i)),
                        )
                    })
                    .collect();
                self.menu_revision += 1;
                self.layer = Some(Layer::Menu(
                    Menu::new("Providers", options, self.provider).with_detail_colors(colors),
                ));
            }
            Command::Provider(i) => self.select_provider(i),
            Command::Details => self.details(),
            Command::Sort => {
                let specs = [
                    (Sort::Model, "Model ID"),
                    (Sort::Context, "Context limit"),
                    (Sort::Input, "Input price"),
                    (Sort::Output, "Output price"),
                ];
                let selected = specs
                    .iter()
                    .position(|(sort, _)| *sort == self.sort)
                    .unwrap_or(0);
                let options = specs
                    .iter()
                    .map(|&(sort, label)| {
                        let label = if sort == self.sort {
                            let direction = match (sort, self.reverse) {
                                (Sort::Model, false) => "A to Z",
                                (Sort::Model, true) => "Z to A",
                                (_, false) => "low to high",
                                (_, true) => "high to low",
                            };
                            format!("{label} ({direction})")
                        } else {
                            label.into()
                        };
                        (label, Some(Command::UseSort(sort)))
                    })
                    .collect();
                self.menu_revision += 1;
                self.layer = Some(Layer::Menu(Menu::new("Sort models", options, selected)));
            }
            Command::UseSort(sort) => {
                self.reverse = sort == self.sort && !self.reverse;
                self.sort = sort;
                self.refresh();
            }
            Command::Filter => {
                self.focus = Focus::Filter;
                self.reset_cursor_blink();
            }
            Command::Mark => {
                if let Some(model) = self.visible.get(self.row) {
                    if let Some(i) = self
                        .marked
                        .iter()
                        .position(|entry| entry.spec() == model.spec())
                    {
                        self.marked.remove(i);
                    } else {
                        self.marked.push(model.clone());
                    }
                    self.refresh();
                }
            }
            Command::Confirm => {
                let picked = if self.marked.is_empty() {
                    self.visible.get(self.row).cloned().into_iter().collect()
                } else {
                    self.marked.clone()
                };
                if !picked.is_empty() {
                    return PickerAction::Pick(picked);
                }
            }
            Command::Help => {
                let guidance = if self.single {
                    "The fallback writer makes a small edit when a unit has stopped improving."
                } else {
                    "Use Space to mark or unmark a model. Press Ctrl+S to add marked models. You can mark models from different providers. A dot shows a model already on the writer team. You can add it again."
                };
                self.layer = Some(Layer::Reading {
                    title: "Choose a writer",
                    details: format!(
                        "Choose a provider. Enter part of a name in Find a model. Press Enter in the search field to move to the models. Use ↑ and ↓ to highlight a model. Choose Details to read its complete ID, context limit, and prices. Press Enter on the model to use it or to add the marked models.\n\n{guidance}"
                    ),
                    scroll: 0,
                });
            }
            Command::Cancel => return PickerAction::Close,
        }
        PickerAction::None
    }

    fn details(&mut self) {
        let p = &PROVIDERS[self.provider];
        let help = if p.key().is_some() {
            "API key found.".to_owned()
        } else {
            format!(
                "API key missing. Set {} and open the app again from that terminal.",
                p.env_hint()
            )
        };
        let Some(model) = self.visible.get(self.row) else {
            self.layer = Some(Layer::Reading {
                title: "Picker status",
                details: format!(
                    "{}\n\n{help}",
                    if self.status.is_empty() {
                        "Choose a provider to see its models."
                    } else {
                        &self.status
                    }
                ),
                scroll: 0,
            });
            return;
        };
        let mut text = vec![format!("Full model ID\n{}", model.spec())];
        if !model.name.is_empty() && model.name != model.id {
            text.push(model.name.clone());
        }
        text.push(model.context.map_or_else(
            || "Context limit\nUnknown".to_owned(),
            |n| format!("Context limit\n{} tokens", formatted_context(Some(n))),
        ));
        if p.billing == "flat" {
            text.push("Price\nThe subscription plan covers this model.".into());
        } else {
            text.push(format!(
                "Prices per million tokens\nInput {}\nOutput {}",
                price(model.price_in),
                price(model.price_out)
            ));
            if p.billing == "reported" {
                text.push("The provider reports the cost of each call.".into());
            }
        }
        if self.on_team.contains(&model.spec()) {
            text.push("This model is already on the writer team. You can add it again.".into());
        }
        if self.is_marked(model) {
            text.push("Marked to add.".into());
        }
        text.push(help);
        self.layer = Some(Layer::Reading {
            title: "Model details",
            details: text.join("\n\n"),
            scroll: 0,
        });
    }

    fn shortcuts(&self, width: usize) -> Vec<(&'static str, Command)> {
        let mut options = vec![("F1 Menu", Command::Menu), ("Details", Command::Details)];
        if width < 35 {
            options.push(("Esc", Command::Cancel));
        }
        options.push(("Providers", Command::Providers));
        if self.visible.get(self.row).is_some() || !self.marked.is_empty() {
            options.push((
                if self.single {
                    "Enter Use"
                } else {
                    "Enter Add"
                },
                Command::Confirm,
            ));
        }
        if width >= 35 {
            options.push((
                if width >= 56 { "Esc Cancel" } else { "Esc" },
                Command::Cancel,
            ));
        }
        options.push(("Sort", Command::Sort));
        let mut used = 0;
        options.retain(|(label, _)| {
            if used + label.len() > width {
                false
            } else {
                used += label.len() + 2;
                true
            }
        });
        options
    }

    fn columns(&self, layout: Layout) -> Vec<Column> {
        let model_width = layout
            .screen_width
            .saturating_sub(if layout.wide { 75 } else { 9 })
            .clamp(5, 62);
        let mut columns = vec![
            Column {
                caption: "",
                width: 1,
            },
            Column {
                caption: "Model ID",
                width: model_width,
            },
        ];
        if layout.wide {
            let mut extra = [
                Column {
                    caption: "Context tokens",
                    width: 14,
                },
                Column {
                    caption: "Input price",
                    width: 11,
                },
                Column {
                    caption: "Output price",
                    width: 12,
                },
            ];
            for model in &self.visible {
                let (input, output) = model_prices(model);
                for (column, value) in
                    extra
                        .iter_mut()
                        .zip([formatted_context(model.context), input, output])
                {
                    column.width = column.width.max(cells(&value));
                }
            }
            columns.extend(extra);
        }
        columns
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let layout = Layout::new(frame.width, frame.height);
        if layout.width == 0 || layout.height == 0 {
            return;
        }
        if self.viewport != Some(layout) {
            self.viewport = Some(layout);
            self.reveal_cursor();
        }
        if !layout.wide && matches!(self.focus, Focus::Providers) {
            self.focus = Focus::Filter;
        }
        frame.modal_box(&DamageRegion {
            rows: layout.top..layout.top + layout.height,
            columns: layout.left..layout.left + layout.width,
        });
        let surface = Style::new(Color::Reset, SURFACE);
        frame.fill(
            layout.left,
            layout.top,
            layout.width,
            layout.height,
            surface,
        );
        if layout.border {
            round_border(frame, layout);
        }
        for y in layout.content_y()..=layout.footer() {
            frame.segment(layout.right(), y);
            frame.widget_boundary(layout.content_x(), y);
            frame.widget_boundary(layout.right(), y);
            if layout.wide && (layout.body_start()..layout.footer()).contains(&y) {
                frame.widget_boundary(layout.models_x() - 1, y);
                frame.widget_boundary(layout.models_x(), y);
            }
        }
        if layout.has_header() {
            frame.text(
                layout.content_x(),
                layout.content_y(),
                if self.single {
                    "Choose a fallback writer"
                } else {
                    "Add writers"
                },
                layout.content_width(),
                Style::new(ACCENT, SURFACE).bold(),
            );
            let status = if layout.wide
                && self.cache.contains_key(&self.provider)
                && PROVIDERS[self.provider].billing != "flat"
            {
                format!("{} · Prices per million tokens", self.status)
            } else {
                self.status.clone()
            };
            let visible = crate::observe::wrap_terminal(&status, layout.models_width());
            if let Some(status) = visible.first() {
                frame.text(
                    layout.models_x(),
                    layout.body_start(),
                    status,
                    layout.models_width(),
                    Style::new(rgb(225, 225, 225), SURFACE),
                );
            }
        }
        if layout.wide {
            self.render_providers(frame, layout, self.focus == Focus::Providers);
        }
        self.render_filter(frame, layout, self.focus == Focus::Filter);
        self.render_results(frame, layout, true);
        self.render_shortcuts(frame, layout, true);
        let mount = self
            .mounting
            .then(|| Box::new(self.render_mount(frame, layout)));
        self.mounting = false;
        let selected = self
            .visible
            .get(self.row)
            .map(|_| layout.rows_start() + self.row.saturating_sub(self.offset));
        frame.picker_geometry(Paint {
            mount,
            pointer_mount: self.pointer_mount,
            selected: selected
                .filter(|&y| y < layout.footer())
                .map(|y| DamageRegion {
                    rows: y..y + 1,
                    columns: layout.models_x()..layout.right(),
                }),
            cursor_visible: self.cursor_visible,
            blink_at: (self.focus == Focus::Filter && self.layer.is_none())
                .then_some(self.blink_at),
            first_catalog: self.first_catalog,
            title: DamageRegion {
                rows: layout.content_y()..layout.body_start(),
                columns: layout.content_x()..layout.right(),
            },
            providers: DamageRegion {
                rows: layout.body_start()..layout.footer(),
                columns: layout.content_x()..if layout.wide {
                    layout.models_x() - 1
                } else {
                    layout.content_x()
                },
            },
            filter: self.filter.text.clone(),
            input: DamageRegion {
                rows: layout.filter_start()..layout.header().min(layout.footer()),
                columns: layout.models_x()..layout.right(),
            },
            status: DamageRegion {
                rows: layout.body_start()
                    ..(layout.body_start() + usize::from(layout.has_header())).min(layout.footer()),
                columns: layout.models_x()..layout.right(),
            },
            table: DamageRegion {
                rows: layout.header().min(layout.footer())..layout.footer(),
                columns: layout.models_x()..layout.right(),
            },
            shortcuts: DamageRegion {
                rows: layout.footer()..layout.footer() + 1,
                columns: layout.content_x()..layout.right(),
            },
            results_focus: self.focus == Focus::Results,
            menu: matches!(self.layer, Some(Layer::Menu(_))).then_some(self.menu_revision),
            provider: self.provider,
            loading: self.pending.is_some(),
        });
        if let Some(layer) = &mut self.layer {
            frame.dim_for_modal();
            match layer {
                Layer::Menu(menu) => menu.render(frame),
                Layer::Reading {
                    title,
                    details,
                    scroll,
                } => render_reading(frame, title, details, scroll),
            }
        }
    }

    fn render_mount(&self, frame: &Frame, layout: Layout) -> Mount {
        let mut loading = frame.clone();
        if layout.wide {
            self.render_providers(&mut loading, layout, true);
        }
        self.render_filter(&mut loading, layout, false);
        self.render_results(&mut loading, layout, false);
        self.render_shortcuts(&mut loading, layout, false);
        let mut unfetched = loading.clone();
        if layout.has_header() {
            let x = layout.models_x();
            let y = layout.body_start();
            let w = layout.models_width();
            let status_style = Style::new(rgb(225, 225, 225), SURFACE);
            unfetched.fill(x, y, w, 1, Style::new(Color::Reset, SURFACE));
            unfetched.empty_segment(x, y, status_style);
            loading.fill(x, y, w, 1, Style::new(Color::Reset, SURFACE));
            loading.text(
                x,
                y,
                &format!("Loading models from {}…", PROVIDERS[self.provider].label),
                w,
                status_style,
            );
        }
        Mount { unfetched, loading }
    }

    fn render_providers(&self, frame: &mut Frame, layout: Layout, focused: bool) {
        let x = layout.content_x();
        let y = layout.body_start();
        let h = layout.footer().saturating_sub(y);
        if h < 2 {
            return;
        }
        let bg = if focused { FIELD_ACTIVE } else { SURFACE };
        let outline = if focused { ACTIVE } else { INACTIVE };
        let edge = Style::new(outline, SURFACE);
        let rail = Style::new(outline, bg);
        frame.text(x + 1, y, "▔ Providers ▔▔▔▔▔▔▔▔▔▔▔▔", 24, rail);
        frame.text(x + 1, y + h - 1, &"▁".repeat(24), 24, rail);
        frame.text(x + 25, y, "▎", 1, edge);
        frame.text(x + 25, y + h - 1, "▎", 1, edge);
        for boundary in [x + 2, x + 13, x + 25] {
            frame.segment(boundary, y);
        }
        frame.segment(x + 25, y + h - 1);
        frame.text(x, y, "▊", 1, edge.reverse());
        frame.text(x, y + h - 1, "▊", 1, edge.reverse());
        for iy in (y + 1)..(y + h - 1) {
            frame.fill(x + 1, iy, 24, 1, Style::new(Color::Reset, bg));
            frame.fill(x + 2, iy, 22, 1, Style::new(LIGHT, bg));
            frame.text(x, iy, "▊", 1, edge.reverse());
            frame.text(x + 25, iy, "▎", 1, edge);
            let index = self.provider_offset + (iy - y - 1) / 2;
            let Some(provider) = PROVIDERS.get(index) else {
                continue;
            };
            let selected = index == self.provider;
            let selection = if selected && focused {
                Style::new(ACTIVE_TEXT, ACTIVE).bold()
            } else if selected {
                Style::new(LIGHT, INACTIVE_SELECTION)
            } else {
                Style::new(LIGHT, bg)
            };
            frame.fill(x + 2, iy, 22, 1, selection);
            let (label, tone) = if (iy - y) % 2 == 1 {
                (provider.label, selection.fg)
            } else if provider.key().is_some() {
                ("API key found", GOOD)
            } else {
                ("API key missing", WARN)
            };
            frame.text(x + 2, iy, label, 22, Style::new(tone, selection.bg).bold());
            frame.segment(x + 2 + cells(label).min(22), iy);
        }
    }

    fn render_filter(&self, frame: &mut Frame, layout: Layout, focus: bool) {
        let w = layout.models_width();
        if w == 0 || layout.filter_start() >= layout.footer() {
            return;
        }
        let x = layout.models_x();
        let y = layout.filter_start();
        let wide_border = layout.border && w >= 4;
        let bg = if !wide_border {
            BOOST
        } else if focus {
            FIELD_ACTIVE
        } else {
            SURFACE
        };
        let text_y = y + usize::from(wide_border);
        let content_x = layout.filter_text_x();
        let content_w = layout.filter_width();
        if wide_border {
            let edge = if focus { ACTIVE } else { INACTIVE };
            let outline = Style::new(edge, SURFACE);
            for (iy, bar) in [(y, "▔"), (y + 2, "▁")] {
                frame.text(x, iy, "▊", 1, outline.reverse());
                frame.text(x + 1, iy, &bar.repeat(w - 2), w - 2, Style::new(edge, bg));
                frame.text(x + w - 1, iy, "▎", 1, outline);
                frame.segment(x + w - 1, iy);
            }
            frame.text(x, text_y, "▊", 1, outline.reverse());
            frame.fill(x + 1, text_y, w - 2, 1, Style::new(Color::Reset, bg));
            frame.text(x + w - 1, text_y, "▎", 1, outline);
        }
        let cursor = if self.filter.text.is_empty() {
            0
        } else {
            self.filter.cursor.min(self.filter.text.len())
        };
        let displayed = if self.filter.text.is_empty() {
            "Find a model"
        } else {
            &self.filter.text
        };
        let caret = cells(&displayed[..cursor]);
        let scroll = if focus {
            (caret + 1).saturating_sub(content_w)
        } else {
            0
        };
        frame.fill(content_x, text_y, content_w, 1, Style::new(LIGHT, bg));
        let text_style = Style::new(
            if self.filter.text.is_empty() {
                if wide_border {
                    let placeholder = if focus { 121 } else { 115 };
                    rgb(placeholder, placeholder, placeholder)
                } else {
                    rgb(120, 120, 120)
                }
            } else {
                LIGHT
            },
            bg,
        );
        let mut offset = 0;
        for (index, grapheme) in
            unicode_segmentation::UnicodeSegmentation::grapheme_indices(displayed, true)
        {
            let size = cells(grapheme);
            if offset >= scroll {
                let local = offset - scroll;
                if local + size > content_w {
                    break;
                }
                let style = if focus && self.cursor_visible && index == cursor {
                    Style::new(BACKGROUND, LIGHT)
                } else if self
                    .filter
                    .selection()
                    .is_some_and(|range| range.contains(&index))
                {
                    Style::new(LIGHT, ACTIVE)
                } else {
                    text_style
                };
                frame.text(content_x + local, text_y, grapheme, size, style);
            }
            offset += size;
        }
        let shown = offset.saturating_sub(scroll).min(content_w);
        if shown < content_w {
            frame.segment(content_x + shown, text_y);
        }
        if focus
            && self.cursor_visible
            && cursor == displayed.len()
            && caret >= scroll
            && caret - scroll < content_w
        {
            frame.text(
                content_x + caret - scroll,
                text_y,
                " ",
                1,
                Style::new(BACKGROUND, LIGHT),
            );
        }
        if caret >= scroll {
            let x = (content_x + caret - scroll + 1).min(layout.right().saturating_sub(1));
            frame.cursor_to(x, text_y);
        }
    }

    fn render_results(&self, frame: &mut Frame, layout: Layout, populated: bool) {
        let w = layout.models_width();
        let x = layout.models_x();
        let y = layout.header();
        let focused = populated && self.focus == Focus::Results;
        let default = Style::new(LIGHT, if focused { FIELD_ACTIVE } else { SURFACE });
        let columns = self.columns(layout);
        frame.fill(x, y, w, layout.footer().saturating_sub(y), default);
        if layout.has_header() && y < layout.footer() {
            let style = Style::new(LIGHT, if focused { ACTIVE_HEADER } else { HEADER }).bold();
            frame.fill(x, y, w, 1, style);
            let labels: Vec<_> = columns.iter().map(|column| column.caption).collect();
            put_cells(frame, x, y, w, &columns, &labels, style);
        }

        if !populated {
            return;
        }
        let rows = layout.row_count();
        let scroll = self.visible.len() > rows && w > 2 && rows > 0;
        let text_width = w - if scroll { 2 } else { 0 };
        let result_start = layout.rows_start();
        for (i, model) in self.visible.iter().enumerate().skip(self.offset).take(rows) {
            let style = if i == self.row {
                if focused {
                    Style::new(ACTIVE_TEXT, ACTIVE).bold()
                } else {
                    Style::new(LIGHT, INACTIVE_SELECTION)
                }
            } else if i % 2 == 0 {
                Style::new(LIGHT, rgb(23, 23, 23))
            } else if focused {
                Style::new(LIGHT, FIELD_ACTIVE)
            } else {
                default
            };
            let y = result_start + i - self.offset;
            frame.fill(x, y, text_width, 1, style);
            let mark = if self.is_marked(model) {
                "✓"
            } else if self.on_team.contains(&model.spec()) {
                "●"
            } else {
                " "
            };
            let context = formatted_context(model.context);
            let (input, output) = model_prices(model);
            put_cells(
                frame,
                x,
                y,
                text_width,
                &columns,
                &[mark, &model.id, &context, &input, &output],
                style,
            );
            if !mark.trim().is_empty()
                && !(i == self.row && (focused || !self.filter.text.is_empty()))
            {
                let mark_style = if mark == "✓" {
                    Style::new(GOOD, style.bg).bold()
                } else {
                    Style::new(rgb(88, 209, 235), style.bg)
                };
                frame.text(x + 1, y, mark, 1, mark_style);
            }
        }
        if scroll {
            result_scrollbar(
                frame,
                x + text_width,
                result_start,
                rows,
                self.visible.len(),
                self.offset,
            );
        }
    }

    fn render_shortcuts(&self, frame: &mut Frame, layout: Layout, populated: bool) {
        let y = layout.footer();
        let mut at = layout.content_x();
        let right = layout.right();
        let style = Style::new(rgb(226, 226, 226), BOOST);
        frame.fill(
            at,
            y,
            layout.content_width(),
            1,
            Style::new(Color::Reset, BOOST),
        );
        let shortcuts = self.shortcuts(layout.screen_width);
        for (index, (label, _)) in shortcuts
            .iter()
            .filter(|(_, action)| populated || !matches!(action, Command::Confirm))
            .enumerate()
        {
            if index != 0 {
                frame.text(at, y, "  ", right.saturating_sub(at), style);
                at += 2;
            }
            frame.text(at, y, label, right.saturating_sub(at), style.underline());
            at += cells(label);
        }
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb { r, g, b }
}
const ACCENT: Color = rgb(254, 166, 43);
const ACTIVE: Color = rgb(1, 120, 212);
const ACTIVE_TEXT: Color = rgb(221, 237, 249);
const ACTIVE_HEADER: Color = rgb(45, 55, 64);
const INACTIVE: Color = rgb(25, 25, 25);
const INACTIVE_SELECTION: Color = rgb(21, 56, 84);
const HEADER: Color = rgb(36, 47, 56);
const FIELD_ACTIVE: Color = rgb(39, 39, 39);
const BOOST: Color = rgb(38, 38, 38);
const GOOD: Color = rgb(135, 215, 135);
const WARN: Color = rgb(255, 215, 95);

#[derive(Clone)]
pub(super) struct Paint {
    pub cursor_visible: bool,
    pub blink_at: Option<Instant>,
    pub mount: Option<Box<Mount>>,
    pub first_catalog: bool,
    pub pointer_mount: bool,
    pub selected: Option<DamageRegion>,
    pub title: DamageRegion,
    pub providers: DamageRegion,
    pub filter: String,
    pub input: DamageRegion,
    pub status: DamageRegion,
    pub table: DamageRegion,
    pub shortcuts: DamageRegion,
    pub results_focus: bool,
    pub menu: Option<usize>,
    pub provider: usize,
    pub loading: bool,
}

#[derive(Clone)]
pub(super) struct Mount {
    pub unfetched: Frame,
    pub loading: Frame,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Layout {
    screen_width: usize,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    wide: bool,
    border: bool,
}
impl Layout {
    fn new(screen_width: usize, screen_height: usize) -> Self {
        let width = screen_width.min(168);
        let height = screen_height.min(54);
        Self {
            screen_width,
            left: (screen_width - width) / 2,
            top: (screen_height - height) / 2,
            width,
            height,
            wide: screen_width >= 96,
            border: screen_height >= 16 && width >= 4,
        }
    }
    fn content_x(self) -> usize {
        self.left + if self.border { 2 } else { 0 }
    }
    fn content_y(self) -> usize {
        self.top + usize::from(self.border)
    }
    fn content_width(self) -> usize {
        self.width.saturating_sub(if self.border { 4 } else { 0 })
    }
    fn right(self) -> usize {
        self.content_x() + self.content_width()
    }
    fn has_header(self) -> bool {
        self.height >= 7
    }
    fn body_start(self) -> usize {
        self.content_y() + usize::from(self.has_header())
    }
    fn models_x(self) -> usize {
        self.content_x() + if self.wide { 27 } else { 0 }
    }
    fn models_width(self) -> usize {
        self.right().saturating_sub(self.models_x())
    }
    fn filter_start(self) -> usize {
        self.body_start() + usize::from(self.has_header())
    }
    fn filter_text_x(self) -> usize {
        self.models_x()
            + if self.border && self.models_width() >= 4 {
                3
            } else {
                0
            }
    }
    fn filter_width(self) -> usize {
        let width = self.models_width();
        if self.border && width >= 4 {
            width.saturating_sub(6)
        } else {
            width
        }
    }
    fn header(self) -> usize {
        self.filter_start()
            + if self.border && self.models_width() >= 4 {
                3
            } else {
                1
            }
    }
    fn rows_start(self) -> usize {
        self.header() + usize::from(self.has_header())
    }
    fn footer(self) -> usize {
        self.top + self.height.saturating_sub(1 + usize::from(self.border))
    }
    fn row_count(self) -> usize {
        self.footer().saturating_sub(self.rows_start())
    }
    fn provider_rows(self) -> usize {
        self.footer().saturating_sub(self.body_start() + 2) / 2
    }
}

struct Column {
    caption: &'static str,
    width: usize,
}
fn put_cells(
    frame: &mut Frame,
    x: usize,
    y: usize,
    width: usize,
    columns: &[Column],
    labels: &[&str],
    style: Style,
) {
    let mut offset = 0;
    for (column, label) in columns.iter().zip(labels) {
        if offset >= width {
            break;
        }
        frame.segment(x + offset, y);
        let start = x + offset + 1;
        let available = width.saturating_sub(offset + 1);
        let label = ellipsis(label, column.width);
        frame.text(start, y, &label, available, style);
        offset += column.width + 2;
    }
    if offset < width {
        frame.segment(x + offset, y);
    }
}

fn round_border(frame: &mut Frame, layout: Layout) {
    let edge = Style::new(ACCENT, SURFACE);
    let mid = "─".repeat(layout.width - 2);
    frame.text(
        layout.left,
        layout.top,
        &format!("╭{mid}╮"),
        layout.width,
        edge,
    );
    for iy in layout.top + 1..layout.top + layout.height - 1 {
        frame.text(layout.left, iy, "│", 1, edge);
        frame.text(layout.left + layout.width - 1, iy, "│", 1, edge);
    }
    frame.text(
        layout.left,
        layout.top + layout.height - 1,
        &format!("╰{mid}╯"),
        layout.width,
        edge,
    );
    for y in [layout.top, layout.top + layout.height - 1] {
        frame.segment(layout.left + 1, y);
        frame.segment(layout.left + layout.width - 1, y);
    }
}

pub(super) fn ellipsis(value: &str, width: usize) -> String {
    if cells(value) <= width {
        return value.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut used = 0;
    let mut visible = String::new();
    for letter in unicode_segmentation::UnicodeSegmentation::graphemes(value, true) {
        let size = cells(letter);
        if used + size >= width {
            break;
        }
        visible.push_str(letter);
        used += size;
    }
    visible.push('…');
    visible
}

fn formatted_context(value: Option<i64>) -> String {
    value.map_or_else(
        || "Unknown".to_owned(),
        |number| {
            format!(
                "{}{}",
                if number < 0 { "-" } else { "" },
                commas(number.unsigned_abs() as usize)
            )
        },
    )
}

fn model_prices(model: &ModelInfo) -> (String, String) {
    if providers::provider(&model.provider).is_some_and(|p| p.billing == "flat") {
        ("Plan".to_owned(), "Plan".to_owned())
    } else {
        (price(model.price_in), price(model.price_out))
    }
}

pub(super) fn fixed_decimal(mantissa: &str, exponent: i32) -> String {
    let (sign, mantissa) = mantissa
        .strip_prefix('-')
        .map_or(("", mantissa), |text| ("-", text));
    let dot = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits = mantissa.replace('.', "");
    let at = dot + exponent;
    if at <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat(at.unsigned_abs() as usize))
    } else if at as usize >= digits.len() {
        format!("{sign}{digits}{}", "0".repeat(at as usize - digits.len()))
    } else {
        let (whole, fraction) = digits.split_at(at as usize);
        format!("{sign}{whole}.{fraction}")
    }
}

fn price(value: Option<f64>) -> String {
    value.map_or_else(
        || "Unknown".to_owned(),
        |number| {
            let value = crate::json::float(number);
            let decimal = value.split_once('e').map_or_else(
                || value.clone(),
                |(mantissa, exponent)| {
                    fixed_decimal(mantissa, exponent.parse().unwrap_or_default())
                },
            );
            format!("${decimal}")
        },
    )
}

fn result_scrollbar(
    frame: &mut Frame,
    x: usize,
    y: usize,
    rows: usize,
    content: usize,
    offset: usize,
) {
    let thumb = (rows as f64 * rows as f64 / content as f64).max(1.0);
    let first = ((rows as f64 - thumb) * offset as f64 / (content - rows) as f64 * 8.0) as usize;
    let end = first + (thumb * 8.0).ceil() as usize;
    let blocks = [" ", "▇", "▆", "▅", "▄", "▃", "▂", "▁"];
    let track = rgb(0, 0, 0);
    let grip = rgb(0, 48, 84);
    for row in 0..rows {
        let (glyph, style) = if row == first / 8 && !first.is_multiple_of(8) {
            (blocks[first % 8], Style::new(grip, track))
        } else if (first / 8..end / 8).contains(&row) {
            (" ", Style::new(grip, SURFACE).reverse())
        } else if row == end / 8 && !end.is_multiple_of(8) {
            (blocks[end % 8], Style::new(grip, track).reverse())
        } else {
            (" ", Style::new(LIGHT, track))
        };
        frame.text(x, y + row, &glyph.repeat(2), 2, style);
    }
}

fn price_order(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_keeps_catalog_prices_and_unknown_labels() {
        assert_eq!(price(Some(0.000001)), "$0.000001");
        assert_eq!(price(Some(1.234567)), "$1.234567");
        assert_eq!(price(Some(0.0)), "$0.0");
        assert_eq!(price(None), "Unknown");
        assert_eq!(formatted_context(Some(-4096)), "-4,096");
        assert_eq!(ellipsis("test/very-long-id", 9), "test/ver…");
    }
}
