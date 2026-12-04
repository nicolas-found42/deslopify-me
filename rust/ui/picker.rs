//! Model discovery, filter, sort, and marking across providers.

use super::dialog::{
    Menu, ModalSurface, modal_border, modal_heading, reading_close_hit, render_reading,
};
use super::edit::{Editor, input_start};
use super::terminal::CARET_INTERVAL;
use super::terminal::{
    AMBER, BACKGROUND, FOCUS, Frame, INK, LIGHT, MINT, MUTED, PAPER, PAPER_MUTED, PAPER_RULE, RULE,
    SURFACE, Style, centered_box, width as cells,
};
use crate::math::thousands;
use crate::providers::{self, ModelInfo, PROVIDERS, ProviderError};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Instant,
};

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
    Results,
    Mark,
    Confirm,
    TypedModel,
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
    cursor_visible: bool,
    blink_at: Instant,
}

impl Picker {
    pub(super) fn modal_surface(&self) -> ModalSurface {
        match &self.layer {
            None => ModalSurface::Picker,
            Some(Layer::Menu(menu)) => ModalSurface::PickerMenu(menu.title()),
            Some(Layer::Reading { title, .. }) => ModalSurface::PickerReading(title),
        }
    }

    pub fn focused_editor(&mut self) -> Option<&mut Editor> {
        (self.layer.is_none() && matches!(self.focus, Focus::Filter)).then_some(&mut self.filter)
    }

    pub fn refresh_filter(&mut self) {
        self.reset_cursor_blink();
        self.refresh();
    }

    pub fn new(single: bool, on_team: HashSet<String>) -> Self {
        let first = PROVIDERS.iter().position(|p| p.ready()).unwrap_or(0);
        let mut picker = Self::with_provider(single, on_team, first);
        picker.select_provider(first);
        picker
    }

    fn with_provider(single: bool, on_team: HashSet<String>, provider: usize) -> Self {
        Self {
            single,
            provider,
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
            cursor_visible: true,
            blink_at: Instant::now() + CARET_INTERVAL,
        }
    }

    pub(super) fn loading(&self) -> bool {
        self.pending.is_some()
    }

    fn select_provider(&mut self, index: usize) {
        if self.provider == index && !self.status.is_empty() {
            return;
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
        self.blink_at = Instant::now() + CARET_INTERVAL;
    }

    pub fn tick(&mut self) -> bool {
        let mut blinked = false;
        let now = Instant::now();
        if !super::reduced_motion() && self.blink_at <= now {
            self.blink_at = now + CARET_INTERVAL;
            if self.focus == Focus::Filter && self.layer.is_none() {
                self.cursor_visible = !self.cursor_visible;
                blinked = true;
            } else if self.layer.is_some() && !self.cursor_visible {
                self.cursor_visible = true;
                blinked = true;
            }
        }
        let Some(result) = self.pending.as_ref().map(Receiver::try_recv) else {
            return blinked;
        };
        if matches!(result, Err(TryRecvError::Empty)) {
            return blinked;
        }
        self.pending = None;
        match result {
            Ok(Ok(models)) => {
                self.cache.insert(self.provider, models);
                self.refresh();
            }
            Ok(Err(error)) => {
                self.status = format!(
                    "Cannot load models from {}. {error}",
                    PROVIDERS[self.provider].label
                );
            }
            Err(_) => {
                self.status = format!(
                    "Cannot load models from {}.",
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
        let marks = if self.single || self.marked.is_empty() {
            String::new()
        } else {
            format!(" · {} marked", self.marked.len())
        };
        self.status = format!(
            "{} · {count} {quantity}{marks}",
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
            && (!(layout.models_x()..layout.catalog_right()).contains(&x)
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
        if let Some(Layer::Reading { details, .. }) = &self.layer {
            if reading_close_hit(x, y, width, height, details) {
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
            && x < layout.models_x() - 3
            && y > layout.body_start()
            && y < layout.footer()
        {
            let selected = self.provider_offset + y - layout.body_start() - 1;
            if selected < PROVIDERS.len() {
                self.focus = Focus::Providers;
                self.select_provider(selected);
            }
        } else if y == layout.footer() {
            let mut start = layout.content_x();
            for (label, action) in self.shortcuts(layout.content_width()) {
                if (start..start + cells(label)).contains(&x) {
                    return self.perform(action);
                }
                start += cells(label) + 2;
            }
        } else if x >= layout.models_x() && x < layout.catalog_right() {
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
                Layer::Reading { scroll, .. } => {
                    *scroll = super::navigate(
                        *scroll,
                        key.code,
                        height.min(26).saturating_sub(2),
                        usize::MAX,
                    );
                }
            }
            return PickerAction::None;
        }
        if key.code == KeyCode::Esc {
            return PickerAction::Close;
        }
        match key.code {
            KeyCode::F(1) => return self.perform(Command::Menu),
            KeyCode::F(2) => return self.perform(Command::Providers),
            KeyCode::F(3) => return self.perform(Command::Details),
            KeyCode::F(4) => return self.perform(Command::Sort),
            _ => {}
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
        let results_visible = self.viewport.is_none_or(|layout| layout.row_count() > 0);
        if previous_focus == Focus::Filter {
            self.reset_cursor_blink();
        }
        match key.code {
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Providers => Focus::Filter,
                    Focus::Filter if results_visible => Focus::Results,
                    Focus::Filter => Focus::Filter,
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
                    Focus::Filter if results_visible => Focus::Results,
                    Focus::Filter => Focus::Filter,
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
                    if key.code == KeyCode::Enter && results_visible {
                        self.focus = Focus::Results;
                    } else if self.filter.handle(key, false, usize::MAX) {
                        self.refresh();
                    }
                }
                Focus::Results => match key.code {
                    KeyCode::Char(' ') if !self.single => return self.perform(Command::Mark),
                    KeyCode::Enter => return self.perform(Command::Confirm),
                    code => {
                        self.row = super::navigate(
                            self.row,
                            code,
                            self.viewport.map_or(height, Layout::row_count),
                            self.visible.len().saturating_sub(1),
                        )
                    }
                },
            },
        }
        if previous_focus != self.focus && self.focus == Focus::Filter {
            self.reset_cursor_blink();
        }
        if previous_row != self.row
            || (previous_focus != self.focus && self.focus == Focus::Results)
        {
            self.reveal_cursor();
        }
        if (previous_provider != self.provider
            || (previous_focus != self.focus && self.focus == Focus::Providers))
            && let Some(layout) = self.viewport
        {
            self.provider_offset = super::reveal(
                self.provider_offset,
                self.provider..self.provider + 1,
                layout.provider_rows(),
            );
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
                    } else if (layout.models_x()..layout.catalog_right()).contains(&x)
                        && y >= layout.header()
                    {
                        let rows = layout.row_count();
                        self.offset = self
                            .offset
                            .saturating_add_signed(delta)
                            .min(self.visible.len().saturating_sub(rows));
                        if self.focus == Focus::Results && rows > 0 && !self.visible.is_empty() {
                            self.row = self.row.clamp(
                                self.offset,
                                (self.offset + rows - 1).min(self.visible.len() - 1),
                            );
                        }
                    }
                }
            }
        }
    }

    fn reveal_cursor(&mut self) {
        if let Some(layout) = self.viewport {
            self.offset = super::reveal(self.offset, self.row..self.row + 1, layout.row_count());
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
            ("Use typed model ID", Command::TypedModel),
            ("Read picker help", Command::Help),
            ("Cancel", Command::Cancel),
        ]);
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
            Command::TypedModel => {
                let model = self.filter.text.trim();
                if !model.is_empty()
                    && !model.chars().any(|c| c.is_whitespace() || c == ',')
                    && !model.starts_with('-')
                {
                    let mut picked = std::mem::take(&mut self.marked);
                    let model = self
                        .cache
                        .get(&self.provider)
                        .and_then(|entries| entries.iter().find(|entry| entry.id == model))
                        .cloned()
                        .unwrap_or_else(|| {
                            ModelInfo::new(PROVIDERS[self.provider].id, model.to_owned())
                        });
                    if self.single
                        || !picked
                            .iter()
                            .any(|existing| existing.spec() == model.spec())
                    {
                        picked.push(model);
                    }
                    return PickerAction::Pick(picked);
                }
                self.status =
                    "Type a model ID in Find a model, then choose Use typed model ID.".into();
            }
            Command::Menu => self.menu(),
            Command::Providers => {
                let mut colors = Vec::with_capacity(PROVIDERS.len());
                let options = PROVIDERS
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let known = p.ready();
                        colors.push(if known { MINT } else { AMBER });
                        (
                            format!("{}\n{}", p.label, p.connection_label()),
                            Some(Command::Provider(i)),
                        )
                    })
                    .collect();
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
            Command::Results => {
                self.focus = Focus::Results;
                self.reveal_cursor();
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
                        "Choose a provider with F2. Enter part of a name in Find a model. Tab moves between sections, and Enter in search moves to the model list. Use ↑ and ↓ to highlight a model. F3 opens its complete ID, context limit, and prices. F4 changes the sort order. To add a model by ID, type it into Find a model and pick Use typed model ID from the F1 menu. Press Enter on the model to use it or to add the marked models.\n\n{guidance}"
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
        let help = p.connection_help();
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
        if let Some(label) = billing_label(p.billing) {
            text.push(format!("Price\n{label}"));
            if model.price_in.is_some() && model.price_out.is_some() {
                text.push(format!(
                    "List prices per million tokens\nInput {}\nOutput {}\nYour plan or CLI account sets what you pay. List prices show each model's relative cost.",
                    price(model.price_in),
                    price(model.price_out)
                ));
            }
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
        let mut options = vec![
            ("Esc", Command::Cancel),
            ("F2 Providers", Command::Providers),
        ];
        match self.focus {
            Focus::Results if self.visible.get(self.row).is_some() || !self.marked.is_empty() => {
                options.push((
                    if self.single {
                        "Enter Use"
                    } else {
                        "Enter Add"
                    },
                    Command::Confirm,
                ));
                if !self.single && self.visible.get(self.row).is_some() {
                    options.push(("Space Mark", Command::Mark));
                }
            }
            Focus::Filter if self.viewport.is_some_and(|layout| layout.row_count() > 0) => {
                options.push(("Enter Results", Command::Results));
            }
            _ => {}
        }
        if !self.single && !self.marked.is_empty() {
            options.push(("Ctrl+S Add marked", Command::Confirm));
        }
        options.extend([
            ("F3 Details", Command::Details),
            ("F1 Menu", Command::Menu),
            ("F4 Sort", Command::Sort),
        ]);
        let mut used = 0;
        options.retain(|(label, _)| {
            let span = cells(label);
            if used + span > width {
                false
            } else {
                used += span + 2;
                true
            }
        });
        options
    }

    fn columns(&self, layout: Layout) -> Vec<Column> {
        // Reserve the last two cells for the scrollbar, even when a list fits.
        let available = layout.models_width().saturating_sub(2);
        let mut columns = vec![
            Column {
                caption: "",
                width: 1,
            },
            Column {
                caption: "Model ID",
                width: available.saturating_sub(5),
            },
        ];
        if layout.wide {
            let extra = [
                Column {
                    caption: "Context",
                    width: 10,
                },
                Column {
                    caption: "Input/1M",
                    width: 11,
                },
                Column {
                    caption: "Output/1M",
                    width: 11,
                },
            ];
            let compare = if layout.side_inspector() {
                &extra[..1]
            } else {
                &extra[..]
            };
            columns[1].width = columns[1]
                .width
                .saturating_sub(compare.iter().map(|c| c.width + 2).sum::<usize>());
            columns.extend(compare.iter().cloned());
        }
        columns
    }

    pub fn render(&mut self, frame: &mut Frame, progress: f32) {
        let layout = Layout::new(frame.width, frame.height);
        if layout.width == 0 || layout.height == 0 {
            return;
        }
        if self.viewport != Some(layout) {
            self.viewport = Some(layout);
            self.reveal_cursor();
            self.provider_offset = super::reveal(
                self.provider_offset,
                self.provider..self.provider + 1,
                layout.provider_rows(),
            )
            .min(PROVIDERS.len().saturating_sub(layout.provider_rows()));
        }
        if (!layout.wide && self.focus == Focus::Providers)
            || (layout.row_count() == 0 && self.focus == Focus::Results)
        {
            self.focus = Focus::Filter;
            self.reset_cursor_blink();
        }
        if let Some(layer) = &mut self.layer {
            match layer {
                Layer::Menu(menu) => menu.render(frame, progress),
                Layer::Reading {
                    title,
                    details,
                    scroll,
                } => render_reading(frame, title, details, scroll, progress),
            }
            return;
        }
        frame.hide_cursor();
        let surface = Style::new(LIGHT, SURFACE);
        frame.fill(
            layout.left,
            layout.top,
            layout.width,
            layout.height,
            surface,
        );
        if layout.border {
            modal_border(frame, layout.left, layout.top, layout.width, layout.height);
        }
        if layout.has_title() {
            let heading = if self.single {
                "Choose a fallback writer"
            } else {
                "Add writers"
            };
            frame.text(
                layout.content_x(),
                layout.content_y(),
                heading,
                layout.content_width(),
                modal_heading(LIGHT, SURFACE, progress),
            );
        }
        if layout.has_status() {
            let status_style = Style::new(
                if self.status.starts_with("Cannot") {
                    AMBER
                } else {
                    MUTED
                },
                SURFACE,
            );
            let status = ellipsis(&self.status, layout.models_width());
            frame.text(
                layout.models_x(),
                layout.body_start(),
                &status,
                layout.models_width(),
                status_style,
            );
        }
        if layout.wide {
            self.render_providers(frame, layout, self.focus == Focus::Providers);
        }
        let filter = self.focus == Focus::Filter;
        self.render_filter(frame, layout, filter);
        if filter && !super::reduced_motion() {
            frame.caret_deadline = Some(self.blink_at);
        }
        self.render_results(frame, layout);
        if let Some(inspector) = layout.inspector(self.visible.len()) {
            self.render_inspector(frame, inspector);
        }
        self.render_shortcuts(frame, layout);
    }

    fn render_providers(&self, frame: &mut Frame, layout: Layout, focused: bool) {
        let x = layout.content_x();
        let y = layout.body_start();
        let divider = layout.models_x() - 2;
        for row in y..layout.footer() {
            frame.text(divider, row, "│", 1, Style::new(RULE, SURFACE));
        }
        frame.text(
            x,
            y,
            "Providers",
            20,
            Style::new(if focused { MINT } else { MUTED }, SURFACE).bold(),
        );
        let w = (divider - x).saturating_sub(1);
        for (i, provider) in PROVIDERS
            .iter()
            .enumerate()
            .skip(self.provider_offset)
            .take(layout.provider_rows())
        {
            let row = y + 1 + i - self.provider_offset;
            let selected = i == self.provider;
            let style = if selected && focused {
                Style::new(MINT, FOCUS).bold()
            } else if selected {
                Style::new(LIGHT, BACKGROUND).bold()
            } else {
                Style::new(LIGHT, SURFACE)
            };
            let marker = if selected { "›" } else { " " };
            let token = match provider.connection_label() {
                "API key found" => "key ✓",
                "API key missing" => "no key",
                "CLI installed" => "CLI ✓",
                "CLI missing" => "no CLI",
                "URL set" => "URL ✓",
                "URL needed" => "no URL",
                _ => "local",
            };
            let connected = provider.ready();
            let token_w = cells(token);
            frame.fill(x, row, w, 1, style);
            frame.text(x, row, marker, 1, style);
            let label_w = w.saturating_sub(token_w + 3);
            frame.text(
                x + 2,
                row,
                &ellipsis(provider.label, label_w),
                label_w,
                style,
            );
            frame.text(
                x + w - token_w,
                row,
                token,
                token_w,
                Style::new(if connected { MINT } else { AMBER }, style.bg),
            );
        }
    }

    fn render_filter(&self, frame: &mut Frame, layout: Layout, focus: bool) {
        let w = layout.models_width();
        if w == 0 || layout.filter_start() >= layout.footer() {
            return;
        }
        let x = layout.models_x();
        let text_y = layout.filter_start();
        let bg = if focus { FOCUS } else { BACKGROUND };
        let content_x = layout.filter_text_x();
        let content_w = layout.filter_width();
        frame.fill(x, text_y, w, 1, Style::new(LIGHT, bg));
        if w >= 12 {
            frame.text(
                x,
                text_y,
                if focus { "›" } else { "/" },
                1,
                Style::new(MINT, bg).bold(),
            );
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
        let start = input_start(&self.filter, content_w);
        let scroll = cells(&self.filter.text[..start]);
        let caret_visible = focus && (super::reduced_motion() || self.cursor_visible);
        let text_style = if self.filter.text.is_empty() {
            Style::new(if focus { LIGHT } else { MUTED }, bg).italic()
        } else {
            Style::new(LIGHT, bg)
        };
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
                let style = if caret_visible && index == cursor {
                    Style::new(BACKGROUND, MINT)
                } else if focus
                    && self
                        .filter
                        .selection()
                        .is_some_and(|range| range.contains(&index))
                {
                    Style::new(MINT, BACKGROUND)
                } else {
                    text_style
                };
                frame.text(content_x + local, text_y, grapheme, size, style);
            }
            offset += size;
        }
        if caret_visible
            && cursor == displayed.len()
            && caret >= scroll
            && caret - scroll < content_w
        {
            frame.text(
                content_x + caret - scroll,
                text_y,
                " ",
                1,
                Style::new(BACKGROUND, MINT),
            );
        }
        if focus && caret >= scroll {
            let x = (content_x + caret - scroll).min(layout.catalog_right().saturating_sub(1));
            frame.cursor_to(x, text_y);
        }
    }

    fn render_results(&self, frame: &mut Frame, layout: Layout) {
        let w = layout.models_width();
        let x = layout.models_x();
        let y = layout.header();
        let focused = self.focus == Focus::Results;
        let default = Style::new(LIGHT, SURFACE);
        let columns = self.columns(layout);
        frame.fill(x, y, w, layout.footer().saturating_sub(y), default);
        if layout.has_header() && y < layout.footer() {
            let style = Style::new(if focused { MINT } else { MUTED }, SURFACE).bold();
            frame.fill(x, y, w, 1, style);
            let labels: Vec<_> = columns.iter().map(|column| column.caption).collect();
            put_cells(frame, x, y, w, &columns, &labels, style);
        }

        let rows = layout.row_count();
        if self.visible.is_empty() && rows > 0 {
            let (label, ink) = if self.loading() {
                (
                    if layout.has_status() {
                        ""
                    } else {
                        "Loading models…"
                    },
                    MUTED,
                )
            } else if self.cache.contains_key(&self.provider) {
                ("No matches. Try another search.", MUTED)
            } else if layout.has_status() {
                ("F3  Read the full error", MINT)
            } else {
                ("Catalog unavailable. F3 Details", AMBER)
            };
            frame.text(x, layout.rows_start(), label, w, Style::new(ink, SURFACE));
        }
        let scroll = self.visible.len() > rows && w > 2 && rows > 0;
        let text_width = w.saturating_sub(2);
        let result_start = layout.rows_start();
        for (i, model) in self.visible.iter().enumerate().skip(self.offset).take(rows) {
            let selected = i == self.row;
            let style = if selected && focused {
                Style::new(MINT, FOCUS).bold()
            } else if selected {
                Style::new(LIGHT, BACKGROUND).bold()
            } else {
                default
            };
            let y = result_start + i - self.offset;
            frame.fill(x, y, text_width, 1, style);
            let mark = if self.is_marked(model) {
                "✓"
            } else if self.on_team.contains(&model.spec()) {
                "●"
            } else if selected && focused {
                "›"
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
                    Style::new(MINT, style.bg).bold()
                } else {
                    Style::new(MUTED, style.bg)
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

    fn render_inspector(&self, frame: &mut Frame, panel: Inspector) {
        let ink = Style::new(INK, PAPER);
        let muted = Style::new(PAPER_MUTED, PAPER);
        let rule = Style::new(PAPER_RULE, PAPER);
        frame.fill(panel.x, panel.y, panel.width, panel.height, ink);
        let x = panel.x + 2;
        let y = panel.y + 1;
        let inner = panel.width - 4;
        let right = if panel.side { x } else { x + inner * 3 / 5 };
        let rule_y = y + 1;
        frame.text(x, y, "Selected model", inner, ink.bold());
        frame.text(x, rule_y, &"─".repeat(inner), inner, rule);
        let Some(model) = self.visible.get(self.row) else {
            let heading = if self.loading() {
                "Reading the provider catalog"
            } else if self.cache.contains_key(&self.provider) {
                "No model matches this search"
            } else {
                "The catalog is unavailable"
            };
            frame.text(x, y + 2, heading, inner, ink);
            frame.text(x, y + 4, "F2 Switch provider", inner, muted);
            frame.text(x, y + 5, "F3 Read full status", inner, muted);
            return;
        };

        let spec = model.spec();
        let provider = &PROVIDERS[self.provider];
        let token_status = provider.connection_label();
        let identity_w = if panel.side { inner } else { right - x - 2 };
        let id_lines = if panel.side {
            panel.height.saturating_sub(9).clamp(2, 4)
        } else {
            3
        };
        let lines = crate::observe::wrap_terminal(&spec, identity_w);
        for (i, line) in lines.iter().take(id_lines).enumerate() {
            let text = if i + 1 == id_lines && lines.len() > id_lines {
                ellipsis(&format!("{}…", line.trim_end()), identity_w)
            } else {
                line.trim_end().to_owned()
            };
            frame.text(x, y + 2 + i, &text, identity_w, ink.bold());
        }
        let status_y = y + 2 + lines.len().min(id_lines) + usize::from(lines.len() < id_lines);
        let status = format!("{}  ·  {token_status}", provider.label);
        frame.text(
            x,
            status_y,
            &ellipsis(&status, identity_w),
            identity_w,
            muted,
        );
        let added = self.on_team.contains(&spec);
        let marked = self.is_marked(model);
        let selection = match (marked, added) {
            (true, true) => "On team · marked again",
            (true, false) => "Marked to add",
            (false, true) => "Already on team",
            (false, false) => "",
        };
        if !selection.is_empty() {
            frame.text(x, status_y + 1, selection, identity_w, ink.bold());
        }

        let stats_y = if panel.side { status_y + 2 } else { y + 2 };
        let stats_w = panel.x + panel.width - 2 - right;
        let context = format!(
            "Context  {}",
            model.context.map_or_else(
                || "Unknown".to_owned(),
                |n| format!("{} tokens", formatted_context(Some(n)))
            )
        );
        frame.text(right, stats_y, &context, stats_w, ink);
        let list_price = model.price_in.is_some() && model.price_out.is_some();
        if let Some(label) = billing_label(provider.billing) {
            frame.text(right, stats_y + 1, label, stats_w, muted);
            if list_price {
                let input = format!("List in  {}", price(model.price_in));
                let output = format!("List out {}", price(model.price_out));
                frame.text(right, stats_y + 2, &input, stats_w, ink);
                frame.text(right, stats_y + 3, &output, stats_w, ink);
            }
        } else {
            let input = format!("Input    {}", price(model.price_in));
            let output = format!("Output   {}", price(model.price_out));
            frame.text(right, stats_y + 1, &input, stats_w, ink);
            frame.text(right, stats_y + 2, &output, stats_w, ink);
            frame.text(right, stats_y + 3, "USD per million tokens", stats_w, muted);
        }
    }

    fn render_shortcuts(&self, frame: &mut Frame, layout: Layout) {
        let y = layout.footer();
        let mut at = layout.content_x();
        let right = layout.right();
        let style = Style::new(MUTED, SURFACE);
        frame.fill(at, y, layout.content_width(), 1, style);
        for (label, _) in self.shortcuts(layout.content_width()) {
            let key_w = label
                .split_once(' ')
                .map_or(cells(label), |(key, _)| cells(key));
            frame.text(at, y, label, right.saturating_sub(at), style);
            frame.text(at, y, label, key_w, Style::new(MINT, SURFACE).bold());
            at += cells(label) + 2;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Layout {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    wide: bool,
    border: bool,
}

impl Layout {
    fn new(screen_width: usize, screen_height: usize) -> Self {
        let max_height = if (92..118).contains(&screen_width) {
            21
        } else {
            18
        };
        let (left, top, width, height) = centered_box(screen_width, screen_height, 134, max_height);
        Self {
            left,
            top,
            width,
            height,
            wide: width >= 92 && height >= 7,
            border: height >= 12 && width >= 32,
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
    fn has_title(self) -> bool {
        self.height >= 5
    }
    fn has_status(self) -> bool {
        self.height >= 7
    }
    fn body_start(self) -> usize {
        self.content_y() + usize::from(self.has_title())
    }
    fn models_x(self) -> usize {
        self.content_x() + if self.wide { 29 } else { 0 }
    }
    fn side_inspector(self) -> bool {
        self.width >= 118 && self.height >= 16
    }
    fn catalog_right(self) -> usize {
        self.right() - if self.side_inspector() { 37 } else { 0 }
    }
    fn models_width(self) -> usize {
        self.catalog_right().saturating_sub(self.models_x())
    }
    fn inspector(self, results: usize) -> Option<Inspector> {
        if self.side_inspector() {
            return Some(Inspector {
                x: self.catalog_right() + 2,
                y: self.body_start(),
                width: 35,
                height: (self.footer() - self.body_start() - 1).min(13),
                side: true,
            });
        }
        let y = self
            .rows_start()
            .saturating_add(results.max(3))
            .saturating_add(1);
        let height = self.footer().saturating_sub(y + 1);
        if self.models_width() >= 68 && height >= 8 {
            return Some(Inspector {
                x: self.models_x(),
                y,
                width: self.models_width(),
                height: height.min(9),
                side: false,
            });
        }
        None
    }
    fn filter_start(self) -> usize {
        self.body_start() + usize::from(self.has_status())
    }
    fn filter_inset(self) -> usize {
        if self.models_width() >= 12 { 2 } else { 0 }
    }
    fn filter_text_x(self) -> usize {
        self.models_x() + self.filter_inset()
    }
    fn filter_width(self) -> usize {
        self.models_width().saturating_sub(2 * self.filter_inset())
    }
    fn header(self) -> usize {
        self.filter_start() + 1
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
        self.footer().saturating_sub(self.body_start() + 1)
    }
}

struct Inspector {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    side: bool,
}

#[derive(Clone)]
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
        let start = x + offset + 1;
        let available = width.saturating_sub(offset + 1);
        let label = ellipsis(label, column.width);
        frame.text(start, y, &label, available, style);
        offset += column.width + 2;
    }
    if offset < width {}
}

pub(super) fn ellipsis(value: &str, width: usize) -> String {
    if cells(value) <= width {
        return value.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    format!("{}…", super::terminal::cell_prefix(value, width - 1))
}

fn formatted_context(value: Option<i64>) -> String {
    value.map_or_else(
        || "Unknown".to_owned(),
        |number| {
            format!(
                "{}{}",
                if number < 0 { "-" } else { "" },
                thousands(number.unsigned_abs() as usize)
            )
        },
    )
}

fn billing_label(billing: &str) -> Option<&'static str> {
    match billing {
        "flat" => Some("Subscription plan"),
        "external" => Some("Billed by your CLI account"),
        "local" => Some("Runs locally"),
        _ => None,
    }
}

fn model_prices(model: &ModelInfo) -> (String, String) {
    match providers::provider(&model.provider).map(|p| p.billing) {
        Some("flat") => ("Plan".to_owned(), "Plan".to_owned()),
        Some("external") => ("CLI".to_owned(), "CLI".to_owned()),
        Some("local") => ("Local".to_owned(), "Local".to_owned()),
        _ => (price(model.price_in), price(model.price_out)),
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
    // The picker rounds its model-list thumb after scaling the offset.
    let position = (rows as f64 - thumb) * offset as f64 / (content - rows) as f64;
    let cells = super::terminal::ScrollThumb::at(position, thumb).cells(rows, SURFACE);
    for (row, (glyph, style)) in cells.enumerate() {
        frame.text(x, y + row, &glyph.to_string().repeat(2), 2, style);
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

    fn fixture_picker() -> Picker {
        let mut picker = Picker::with_provider(false, HashSet::new(), 0);
        picker.visible = (0..12)
            .map(|i| ModelInfo {
                provider: PROVIDERS[0].id.to_owned(),
                id: format!("fixture/model-{i}"),
                name: String::new(),
                context: Some(128_000),
                price_in: Some(0.000123),
                price_out: Some(1.25),
                reasoning_capabilities: None,
            })
            .collect();
        picker
    }

    #[test]
    fn compact_picker_footer_moves_into_results_before_it_can_add() {
        let mut picker = fixture_picker();
        let mut frame = Frame::new(32, 8);
        picker.render(&mut frame, 1.0);
        let layout = picker.viewport.unwrap();
        let keys = picker.shortcuts(layout.content_width());
        let results_x = keys
            .iter()
            .take_while(|(_, action)| !matches!(action, Command::Results))
            .map(|(label, _)| cells(label) + 2)
            .sum::<usize>();
        assert!(
            keys.iter()
                .any(|(_, action)| matches!(action, Command::Results))
        );
        assert!(matches!(
            picker.select_click(layout.content_x() + results_x, layout.footer(), 32, 8),
            PickerAction::None
        ));
        assert!(picker.focus == Focus::Results);
        assert!(matches!(
            picker.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 8),
            PickerAction::Pick(_)
        ));
        picker.render(&mut Frame::new(32, 2), 1.0);
        assert!(picker.focus == Focus::Filter);
        assert!(matches!(
            picker.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 2),
            PickerAction::None
        ));
        assert!(picker.focus == Focus::Filter);
    }

    #[test]
    fn pricing_columns_and_interactive_footer_fit_bounded_layout() {
        let picker = fixture_picker();
        for (w, h) in [(92, 12), (108, 31), (200, 60)] {
            let layout = Layout::new(w, h);
            let columns = picker.columns(layout);
            assert_eq!(columns.len(), if layout.side_inspector() { 3 } else { 5 });
            let column_width = columns.iter().map(|column| column.width + 2).sum::<usize>();
            assert!(column_width <= layout.models_width() - 2);
            let keys = picker.shortcuts(layout.content_width());
            let length =
                keys.iter().map(|(label, _)| cells(label)).sum::<usize>() + 2 * (keys.len() - 1);
            assert!(length <= layout.content_width());
        }
    }

    #[test]
    fn profile_uses_side_or_spare_vertical_space_without_hiding_catalog_rows() {
        let mut picker = fixture_picker();
        let wide = Layout::new(132, 30);
        let side = wide.inspector(picker.visible.len()).unwrap();
        assert!(side.side && side.x > wide.catalog_right());
        picker.render(&mut Frame::new(132, 30), 1.0);
        assert!(matches!(
            picker.select_click(side.x + 2, wide.rows_start(), 132, 30),
            PickerAction::None
        ));

        let medium = Layout::new(108, 31);
        assert!(medium.inspector(picker.visible.len()).is_none());
        picker.visible.truncate(3);
        let below = medium.inspector(picker.visible.len()).unwrap();
        assert!(!below.side && below.y >= medium.rows_start() + 3);
        picker.render(&mut Frame::new(108, 31), 1.0);
        assert!(matches!(
            picker.select_click(below.x + 2, below.y + 2, 108, 31),
            PickerAction::None
        ));
        assert!(Layout::new(44, 12).inspector(3).is_none());
        let PickerAction::Pick(models) =
            picker.select_click(medium.models_x() + 3, medium.rows_start() + 2, 108, 31)
        else {
            panic!("The third model should remain clickable above its profile");
        };
        assert_eq!(models[0].id, "fixture/model-2");
    }

    #[test]
    fn hidden_result_after_mouse_scroll_is_never_submitted() {
        let mut picker = fixture_picker();
        picker.render(&mut Frame::new(32, 8), 1.0);
        let layout = picker.viewport.unwrap();
        picker.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE), 8);
        picker.scroll(3, 3, layout.rows_start());
        assert!(picker.row >= picker.offset);
        let PickerAction::Pick(models) =
            picker.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 8)
        else {
            panic!("Enter should pick a visible model");
        };
        assert_eq!(models[0].id, "fixture/model-3");
    }

    #[test]
    fn disconnected_catalog_stops_listing_and_reports_failure() {
        let mut picker = Picker::with_provider(true, HashSet::new(), 0);
        let (sender, receiver) = mpsc::channel();
        picker.pending = Some(receiver);
        picker.tick();
        assert!(picker.loading());
        drop(sender);
        picker.tick();
        assert!(!picker.loading());
        assert!(picker.status.starts_with("Cannot load models"));
    }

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
