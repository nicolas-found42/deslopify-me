//! Choose helpers from each provider's model list.

use super::theme::{self, INDIGO, ROSE, SOFT};
use crate::providers::{self, ModelInfo, PROVIDERS, ProviderError};
use eframe::egui;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

type Listing = Receiver<Result<Vec<ModelInfo>, ProviderError>>;

pub struct Picker {
    pub backup: bool,
    provider: usize,
    filter: String,
    page: usize,
    cache: HashMap<usize, Result<Vec<ModelInfo>, String>>,
    pending: Option<(usize, Listing)>,
    marked: Vec<ModelInfo>,
    on_team: HashSet<String>,
}

pub enum Choice {
    Keep,
    Cancel,
    Use(Vec<ModelInfo>),
}

impl Picker {
    #[cfg(test)]
    pub(super) fn fixture(backup: bool, models: Vec<ModelInfo>) -> Self {
        Self {
            backup,
            provider: 0,
            filter: String::new(),
            page: 0,
            cache: HashMap::from([(0, Ok(models))]),
            pending: None,
            marked: Vec::new(),
            on_team: HashSet::new(),
        }
    }

    pub fn new(backup: bool, on_team: HashSet<String>) -> Self {
        let first = PROVIDERS.iter().position(|p| p.ready()).unwrap_or(0);
        let mut picker = Self {
            backup,
            provider: first,
            filter: String::new(),
            page: 0,
            cache: HashMap::new(),
            pending: None,
            marked: Vec::new(),
            on_team,
        };
        picker.select(first, false);
        picker
    }

    fn select(&mut self, index: usize, refresh: bool) {
        self.provider = index;
        self.page = 0;
        if !refresh && self.cache.contains_key(&index) {
            return;
        }
        let provider = &PROVIDERS[index];
        if let Some(problem) = provider.setup_problem() {
            self.cache.insert(index, Err(problem));
            return;
        }
        self.cache.remove(&index);
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(providers::list_models(provider.id, refresh));
        });
        self.pending = Some((index, receive));
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn poll(&mut self) -> bool {
        let Some((index, receive)) = &self.pending else {
            return false;
        };
        let result = match receive.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(models)) => Ok(models),
            Ok(Err(error)) => Err(error.to_string()),
            Err(TryRecvError::Disconnected) => Err("The model list did not load.".into()),
        };
        self.cache.insert(*index, result);
        self.pending = None;
        true
    }

    fn visible(&self) -> Vec<ModelInfo> {
        let needle = self.filter.trim().to_lowercase();
        let Some(Ok(models)) = self.cache.get(&self.provider) else {
            return Vec::new();
        };
        models
            .iter()
            .filter(|model| {
                needle.is_empty()
                    || model.id.to_lowercase().contains(&needle)
                    || model.name.to_lowercase().contains(&needle)
            })
            .cloned()
            .collect()
    }

    fn typed_model(&self) -> Option<ModelInfo> {
        let typed = self.filter.trim();
        if typed.is_empty() || typed.chars().any(char::is_whitespace) {
            return None;
        }
        let provider = PROVIDERS[self.provider].id;
        let exists = matches!(self.cache.get(&self.provider), Some(Ok(models)) if models.iter().any(|m| m.id == typed));
        (!exists).then(|| ModelInfo::new(provider, typed.to_owned()))
    }

    fn toggle(&mut self, model: &ModelInfo) {
        let spec = model.spec();
        if let Some(index) = self.marked.iter().position(|m| m.spec() == spec) {
            self.marked.remove(index);
        } else {
            self.marked.push(model.clone());
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, opening: bool) -> Choice {
        let mut choice = Choice::Keep;
        theme::caption(
            ui,
            if self.backup {
                "Pick one stronger model. It edits single sentences when a part is stuck for two rounds."
            } else {
                "Choose models from any provider. Prices are dollars per million tokens read and written."
            },
        );
        let mut provider = self.provider;
        ui.horizontal_wrapped(|ui| {
            let id = ui.make_persistent_id("picker-provider");
            let escape = egui::ComboBox::is_open(ui.ctx(), id)
                && ui.input(|input| input.key_pressed(egui::Key::Escape));
            let chooser = egui::ComboBox::from_id_salt("picker-provider")
                .selected_text(PROVIDERS[self.provider].label)
                .width(ui.available_width().min(210.0))
                .show_ui(ui, |ui| {
                    for (index, option) in PROVIDERS.iter().enumerate() {
                        ui.selectable_value(
                            &mut provider,
                            index,
                            format!("{} · {}", option.label, option.connection_label()),
                        );
                    }
                })
                .response
                .accessible_name(format!(
                    "Model provider: {}",
                    PROVIDERS[self.provider].label
                ));
            if provider != self.provider || escape {
                chooser.request_focus();
            }
            if ui
                .add_enabled(!self.loading(), egui::Button::new("Reload list"))
                .clicked()
            {
                self.select(self.provider, true);
            }
        });
        if provider != self.provider {
            self.select(provider, false);
        }
        let provider = &PROVIDERS[self.provider];
        if !provider.note.is_empty() {
            theme::caption(ui, provider.note);
        }
        if provider.show_connection_help() {
            theme::caption(ui, provider.connection_help());
        }
        let filter = ui
            .add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Find a model, or type a model ID")
                    .desired_width(f32::INFINITY),
            )
            .accessible_name("Find a model or enter a model ID");
        if opening {
            filter.request_focus();
        }
        if filter.changed() {
            self.page = 0;
        }
        self.picker_actions(ui, &mut choice);
        ui.separator();
        self.models(ui, &mut choice);
        choice
    }

    fn picker_actions(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Cancel").clicked() {
                *choice = Choice::Cancel;
            }
            if !self.backup {
                let count = self.marked.len();
                let label = match count {
                    0 => "Select models to add".to_owned(),
                    1 => "Add 1 helper".to_owned(),
                    n => format!("Add {n} helpers"),
                };
                if ui
                    .add_enabled(count > 0, theme::primary(&label, INDIGO))
                    .clicked()
                {
                    *choice = Choice::Use(std::mem::take(&mut self.marked));
                }
            }
        });
    }

    fn models(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        let provider = &PROVIDERS[self.provider];
        match self.cache.get(&self.provider) {
            None => theme::status(
                ui,
                format!("Loading models from {}…", provider.label),
                SOFT,
                false,
            ),
            Some(Err(problem)) => theme::status(ui, problem, ROSE, false),
            Some(Ok(_)) => {}
        }
        if let Some(typed) = self.typed_model() {
            let marked = self.marked.iter().any(|m| m.spec() == typed.spec());
            let label = format!("Use model ID {}", typed.id);
            if self.model_action(ui, label, marked) {
                self.choose_model(typed, choice);
            }
        }
        let models = self.visible();
        let total = models.len();
        if total == 0 {
            if matches!(self.cache.get(&self.provider), Some(Ok(_))) {
                theme::status(ui, "No listed models match.", SOFT, false);
            }
            return;
        }
        const PER_PAGE: usize = 12;
        let pages = total.div_ceil(PER_PAGE);
        self.page = self.page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous models"))
                .clicked()
            {
                self.page -= 1;
            }
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Next models"))
                .clicked()
            {
                self.page += 1;
            }
        });
        let start = self.page * PER_PAGE;
        let end = (start + PER_PAGE).min(total);
        theme::status(
            ui,
            format!("Models {} to {end} of {total}", start + 1),
            SOFT,
            false,
        );
        for model in &models[start..end] {
            let spec = model.spec();
            ui.push_id(&spec, |ui| {
                let marked = self.marked.iter().any(|m| m.spec() == spec);
                let name = if model.name.is_empty() || model.name == model.id {
                    model.id.clone()
                } else {
                    format!("{} · {}", model.name, model.id)
                };
                let mut details = price_text(model);
                if let Some(context) = model.context {
                    details.push_str(&format!(" · {} context", context_text(context)));
                }
                if self.on_team.contains(&spec) {
                    details.push_str(" · on your team");
                }
                if self.model_action(ui, format!("{name}\n{details}"), marked) {
                    self.choose_model(model.clone(), choice);
                }
            });
        }
    }

    fn model_action(&self, ui: &mut egui::Ui, label: String, marked: bool) -> bool {
        if self.backup {
            ui.button(label).clicked()
        } else {
            let mut tick = marked;
            ui.checkbox(&mut tick, label).changed()
        }
    }

    fn choose_model(&mut self, model: ModelInfo, choice: &mut Choice) {
        if self.backup {
            *choice = Choice::Use(vec![model]);
        } else {
            self.toggle(&model);
        }
    }
}

pub fn context_text(tokens: i64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1e6).replace(".0M", "M")
    } else if tokens >= 1000 {
        format!("{}k", tokens / 1000)
    } else {
        tokens.to_string()
    }
}

fn price_text(model: &ModelInfo) -> String {
    let list = matches!(
        providers::provider(&model.provider).map(|p| p.billing),
        Some("flat" | "external" | "local")
    );
    match (model.price_in, model.price_out) {
        (Some(input), Some(output)) if input == 0.0 && output == 0.0 => "free".into(),
        (Some(input), Some(output)) => format!(
            "${input} / ${output}{}",
            if list { " list price" } else { "" }
        ),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_and_prices_read_plainly() {
        assert_eq!(context_text(128_000), "128k");
        assert_eq!(context_text(1_000_000), "1M");
        assert_eq!(context_text(1_500_000), "1.5M");
        let mut model = ModelInfo::new(providers::OPENROUTER, "a/b".into());
        assert_eq!(price_text(&model), "");
        model.price_in = Some(0.1);
        model.price_out = Some(0.4);
        assert_eq!(price_text(&model), "$0.1 / $0.4");
    }

    #[test]
    fn a_typed_id_is_offered_only_when_the_list_lacks_it() {
        let mut picker = Picker {
            backup: false,
            provider: 0,
            filter: "vendor/new-model".into(),
            page: 0,
            cache: HashMap::new(),
            pending: None,
            marked: Vec::new(),
            on_team: HashSet::new(),
        };
        assert!(picker.typed_model().is_some());
        picker.cache.insert(
            0,
            Ok(vec![ModelInfo::new(
                PROVIDERS[0].id,
                "vendor/new-model".into(),
            )]),
        );
        assert!(picker.typed_model().is_none());
        assert_eq!(picker.visible().len(), 1);
        picker.filter = "two words".into();
        assert!(picker.typed_model().is_none());
    }
}
