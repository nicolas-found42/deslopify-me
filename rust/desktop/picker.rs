//! Choose helpers from each provider's model list.

use super::theme::{self, INDIGO, INDIGO_WASH, INK, SOFT, TEAL};
use crate::providers::{self, ModelInfo, PROVIDERS, ProviderError};
use eframe::egui::{self, RichText};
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
    pub fn new(backup: bool, on_team: HashSet<String>) -> Self {
        let first = PROVIDERS.iter().position(|p| p.ready()).unwrap_or(0);
        let mut picker = Self {
            backup,
            provider: first,
            filter: String::new(),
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

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Choice {
        let mut choice = Choice::Keep;
        ui.set_width(860.0);
        let heading = if self.backup {
            "Choose a backup helper"
        } else {
            "Add helpers"
        };
        ui.label(RichText::new(heading).size(21.0).strong().color(INK));
        theme::caption(
            ui,
            if self.backup {
                "Pick one stronger model. It edits single sentences when a part is stuck for two rounds."
            } else {
                "Tick one or more models. Context is how much text a model reads at once. Prices are dollars per million tokens read and written."
            },
        );
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(220.0);
                theme::eyebrow(ui, "PROVIDERS");
                egui::ScrollArea::vertical()
                    .id_salt("picker-providers")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for (index, provider) in PROVIDERS.iter().enumerate() {
                            let ready = provider.ready();
                            let selected = index == self.provider;
                            let text = RichText::new(format!(
                                "{}\n{}",
                                provider.label,
                                provider.connection_label()
                            ))
                            .color(if ready { INK } else { SOFT });
                            let response = ui
                                .add_sized([210.0, 40.0], egui::Button::selectable(selected, text));
                            if response.clicked() && !selected {
                                self.select(index, false);
                            }
                        }
                    });
            });
            // A vertical separator here would grow to the modal's unbounded height.
            ui.add_space(12.0);
            ui.vertical(|ui| {
                self.models(ui, &mut choice);
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                choice = Choice::Cancel;
            }
            if !self.backup {
                let count = self.marked.len();
                let label = match count {
                    0 => "Tick models to add".to_owned(),
                    1 => "Add 1 helper".to_owned(),
                    n => format!("Add {n} helpers"),
                };
                if ui
                    .add_enabled(count > 0, theme::primary(&label, INDIGO))
                    .clicked()
                {
                    choice = Choice::Use(std::mem::take(&mut self.marked));
                }
                if count > 0 {
                    ui.label(theme::small(
                        self.marked
                            .iter()
                            .map(|m| providers::short(&m.spec()))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ));
                }
            }
        });
        choice
    }

    fn models(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        let provider = &PROVIDERS[self.provider];
        ui.horizontal(|ui| {
            ui.label(RichText::new(provider.label).size(16.0).strong().color(INK));
            if !provider.note.is_empty() {
                ui.label(theme::small(provider.note));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.loading(), egui::Button::new("Reload list"))
                    .clicked()
                {
                    self.select(self.provider, true);
                }
            });
        });
        if provider.show_connection_help() {
            ui.add(
                egui::Label::new(
                    RichText::new(provider.connection_help()).color(if provider.ready() {
                        SOFT
                    } else {
                        theme::AMBER
                    }),
                )
                .wrap(),
            );
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Find a model, or type a model ID")
                .desired_width(f32::INFINITY),
        );
        match self.cache.get(&self.provider) {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(format!("Loading models from {}…", provider.label))
                            .color(SOFT),
                    );
                });
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(RichText::new(problem).color(theme::ROSE)).wrap());
            }
            Some(Ok(_)) => {}
        }
        if let Some(typed) = self.typed_model() {
            ui.horizontal(|ui| {
                ui.label(theme::small("Not in the list?"));
                let label = format!("Use “{}”", typed.id);
                if ui.button(label).clicked() {
                    if self.backup {
                        *choice = Choice::Use(vec![typed]);
                    } else {
                        self.toggle(&typed);
                    }
                }
            });
        }
        let models = self.visible();
        if models.is_empty() {
            return;
        }
        let row_height = 34.0;
        egui::ScrollArea::vertical()
            .id_salt(("picker-models", self.provider))
            .max_height(360.0)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, models.len(), |ui, rows| {
                for model in &models[rows] {
                    let spec = model.spec();
                    let marked = self.marked.iter().any(|m| m.spec() == spec);
                    let on_team = self.on_team.contains(&spec);
                    let fill = if marked { INDIGO_WASH } else { theme::CARD };
                    let response = egui::Frame::new()
                        .fill(fill)
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_height(row_height - 10.0);
                            ui.horizontal(|ui| {
                                if !self.backup {
                                    let mut tick = marked;
                                    if ui.checkbox(&mut tick, "").changed() {
                                        self.toggle(model);
                                    }
                                }
                                let name = if model.name.is_empty() {
                                    &model.id
                                } else {
                                    &model.name
                                };
                                ui.label(RichText::new(name).color(INK));
                                if model.name != model.id && !model.name.is_empty() {
                                    ui.label(theme::small(&model.id));
                                }
                                if on_team {
                                    ui.label(RichText::new("on your team").small().color(TEAL));
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(theme::small(price_text(model)));
                                        if let Some(context) = model.context {
                                            ui.label(theme::small(format!(
                                                "{} context",
                                                context_text(context)
                                            )));
                                        }
                                    },
                                );
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if response.clicked() {
                        if self.backup {
                            *choice = Choice::Use(vec![model.clone()]);
                        } else {
                            self.toggle(model);
                        }
                    }
                }
            });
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
