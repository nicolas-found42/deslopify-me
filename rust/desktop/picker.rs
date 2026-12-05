//! Choose helpers from each provider's model list.

use super::{text, theme};
use crate::{
    api::{Client, ClientError, ProviderReadiness},
    providers::{self, ModelInfo, PROVIDERS},
};
use eframe::egui;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

type Listing = Receiver<Result<Vec<ModelInfo>, ClientError>>;

pub struct Picker {
    pub backup: bool,
    client: Option<Client>,
    provider: usize,
    filter: String,
    page: usize,
    cache: HashMap<usize, Result<Vec<ModelInfo>, String>>,
    pending: HashMap<usize, Listing>,
    marked: Vec<ModelInfo>,
    configured: HashSet<String>,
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
            client: None,
            provider: 0,
            filter: String::new(),
            page: 0,
            cache: HashMap::from([(0, Ok(models))]),
            pending: HashMap::new(),
            marked: Vec::new(),
            configured: HashSet::new(),
        }
    }

    pub fn new(backup: bool, configured: HashSet<String>, client: Client, first: usize) -> Self {
        let mut picker = Self {
            backup,
            client: Some(client),
            provider: first,
            filter: String::new(),
            page: 0,
            cache: HashMap::new(),
            pending: HashMap::new(),
            marked: Vec::new(),
            configured,
        };
        picker.select(first, false);
        picker
    }

    fn select(&mut self, index: usize, refresh: bool) {
        self.provider = index;
        self.page = 0;
        if self.pending.contains_key(&index) || (!refresh && self.cache.contains_key(&index)) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let provider = PROVIDERS[index].id;
        self.cache.remove(&index);
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(client.models(provider, refresh));
        });
        self.pending.insert(index, receive);
    }

    pub fn loading(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn has_selection(&self) -> bool {
        !self.marked.is_empty()
    }

    pub fn poll(&mut self) -> bool {
        let count = self.pending.len();
        self.pending.retain(|index, receive| {
            let result = match receive.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(mut models)) => {
                    let mut distinct = HashSet::new();
                    models.retain(|model| distinct.insert(model.id.clone()));
                    Ok(models)
                }
                Ok(Err(error)) => Err(error.to_string()),
                Err(TryRecvError::Disconnected) => Err("The model list did not load.".into()),
            };
            if let Ok(models) = &result {
                let provider = PROVIDERS[*index].id;
                for selected in self
                    .marked
                    .iter_mut()
                    .filter(|model| model.provider == provider)
                {
                    if let Some(model) = models.iter().find(|model| model.id == selected.id) {
                        *selected = model.clone();
                    }
                }
            }
            self.cache.insert(*index, result);
            false
        });
        self.pending.len() != count
    }

    fn visible(&self) -> Vec<&ModelInfo> {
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

    pub fn ui<'a>(
        &mut self,
        ui: &mut egui::Ui,
        opening: bool,
        readiness: impl Fn(&str) -> Option<&'a ProviderReadiness>,
    ) -> Choice {
        let short = theme::is_short_workspace(ui);
        if short {
            ui.spacing_mut().item_spacing.y = 4.0;
        }
        let mut choice = Choice::Keep;
        let mut provider = self.provider;
        ui.horizontal_wrapped(|ui| {
            let id = ui.make_persistent_id(egui::IdSalt::new("picker-provider"));
            let escape = egui::ComboBox::is_open(ui.ctx(), id)
                && ui.input(|input| input.key_pressed(egui::Key::Escape));
            let mut chosen = false;
            let chooser = egui::ComboBox::from_id_salt("picker-provider")
                .selected_text(PROVIDERS[self.provider].label)
                .width((ui.available_width() - 98.0).clamp(100.0, 210.0))
                .truncate()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    for (index, option) in PROVIDERS.iter().enumerate() {
                        let selected = provider == index;
                        let option = ui.selectable_label(
                            selected,
                            readiness(option.id).map_or_else(
                                || option.label.to_owned(),
                                |status| format!("{} · {}", option.label, status.connection),
                            ),
                        );
                        ui.ctx().accesskit_node_builder(option.id, |node| {
                            node.set_role(egui::Role::ListBoxOption);
                            node.set_selected(selected);
                            node.clear_toggled();
                        });
                        if option.clicked() {
                            provider = index;
                            chosen = true;
                            ui.close();
                        }
                    }
                })
                .response
                .accessible_name(format!(
                    "Model provider: {}",
                    PROVIDERS[self.provider].label
                ));
            let expanded = egui::ComboBox::is_open(ui.ctx(), chooser.id);
            ui.ctx().accesskit_node_builder(chooser.id, |node| {
                node.set_expanded(expanded);
                node.set_has_popup(egui::accesskit::HasPopup::Listbox);
            });
            if chosen || escape {
                chooser.request_focus();
            }
            if ui
                .add_enabled(
                    !self.pending.contains_key(&self.provider),
                    egui::Button::new("Reload list"),
                )
                .clicked()
            {
                self.select(self.provider, true);
            }
        });
        if provider != self.provider {
            self.select(provider, false);
        }
        let mut search = |ui: &mut egui::Ui| {
            let label = ui.label("Model name or ID");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .id(egui::Id::unique("picker-model-search"))
                    .desired_width(ui.available_width()),
            )
            .labelled_by(label.id)
            .accessible_name("Model name or ID")
        };
        let filter = if short {
            ui.horizontal(&mut search).inner
        } else {
            search(ui)
        };
        if opening {
            filter.request_focus();
        }
        if filter.changed() {
            self.page = 0;
        }
        self.picker_actions(ui, filter.id, short, &mut choice);
        let provider = &PROVIDERS[self.provider];
        if !provider.note.is_empty() && provider.id != providers::OPENROUTER {
            theme::caption(ui, provider.note);
        }
        if let Some(help) = readiness(provider.id).and_then(|status| status.sign_in_help.as_deref())
        {
            theme::caption(ui, help);
        }
        let details = if self.backup {
            "Choose one model. It edits one sentence at a time after two rounds without progress."
        } else {
            "Prices are dollars per million tokens read and written."
        };
        if !short {
            theme::caption(ui, details);
        }
        ui.separator();
        self.models(ui, &mut choice);
        if short {
            theme::caption(ui, details);
        }
        choice
    }

    fn picker_actions(
        &mut self,
        ui: &mut egui::Ui,
        search: egui::Id,
        short: bool,
        choice: &mut Choice,
    ) {
        let colors = theme::colors(ui);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Cancel").clicked() {
                *choice = Choice::Cancel;
            }
            if !self.backup {
                let count = self.marked.len();
                let label = match count {
                    0 => "Add helpers".to_owned(),
                    1 => "Add 1 helper".to_owned(),
                    n => format!("Add {n} helpers"),
                };
                let add = if short {
                    ui.add_enabled(count > 0, egui::Button::new(&label))
                } else {
                    ui.add_enabled(count > 0, theme::primary(&label, colors.accent))
                };
                if add.clicked() {
                    *choice = Choice::Use(std::mem::take(&mut self.marked));
                }
            }
        });
        if !self.marked.is_empty() {
            egui::CollapsingHeader::new("Selected models")
                .id_salt("picker-selection")
                .show(ui, |ui| {
                    self.marked.retain(|model| {
                        let provider = providers::provider(&model.provider)
                            .map_or(model.provider.as_str(), |provider| provider.label);
                        let mut selected = true;
                        let response = ui
                            .scope_builder(
                                egui::UiBuilder::new().scope_id(egui::Id::unique((
                                    "picker-selected-model",
                                    model.spec(),
                                ))),
                                |ui| {
                                    theme::checkbox(
                                        ui,
                                        &mut selected,
                                        &format!("{provider} · {}", model.id),
                                    )
                                },
                            )
                            .inner;
                        if !selected && response.has_focus() {
                            ui.memory_mut(|memory| memory.request_focus(search));
                        }
                        selected
                    });
                });
        }
    }

    fn models(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        let colors = theme::colors(ui);
        let provider = &PROVIDERS[self.provider];
        match self.cache.get(&self.provider) {
            None => theme::status(
                ui,
                format!("Loading {} models…", provider.label),
                colors.soft,
                false,
            ),
            Some(Err(problem)) => theme::status(
                ui,
                format!("{problem}\nReload the list or enter an exact model ID."),
                colors.error,
                false,
            ),
            Some(Ok(_)) => {}
        }
        if let Some(typed) = self.typed_model() {
            let spec = typed.spec();
            let marked = self.marked.iter().any(|m| m.spec() == spec);
            let label = format!("Use model ID {} from {}", typed.id, provider.label);
            let scope = egui::Id::unique(("picker-model", &spec));
            let clicked = ui
                .scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                    self.model_action(ui, label, marked)
                })
                .inner;
            if clicked {
                self.choose_model(typed, choice);
            }
        }
        let models = self.visible();
        let total = models.len();
        if total == 0 {
            if let Some(Ok(list)) = self.cache.get(&self.provider) {
                let message = if list.is_empty() {
                    format!(
                        "No models are listed for {}. Reload the list or enter an exact model ID.",
                        provider.label
                    )
                } else {
                    "No listed models match. Change the search or enter an exact model ID.".into()
                };
                theme::status(ui, message, colors.soft, false);
            }
            return;
        }
        const PER_PAGE: usize = 12;
        let pages = total.div_ceil(PER_PAGE);
        let mut page = self.page.min(pages - 1);
        let (start, end) = ui
            .horizontal_wrapped(|ui| {
                if pages > 1 {
                    let previous = ui
                        .add_enabled(page > 0, egui::Button::new("Previous"))
                        .accessible_name("Previous models");
                    let next = ui
                        .add_enabled(page + 1 < pages, egui::Button::new("Next"))
                        .accessible_name("Next models");
                    if previous.clicked() {
                        page -= 1;
                        if page == 0 {
                            next.request_focus();
                        }
                    } else if next.clicked() {
                        page += 1;
                        if page + 1 == pages {
                            previous.request_focus();
                        }
                    }
                }
                let start = page * PER_PAGE;
                let end = (start + PER_PAGE).min(total);
                theme::status(
                    ui,
                    format!("Models {} to {end} of {total}", start + 1),
                    colors.soft,
                    false,
                );
                (start, end)
            })
            .inner;
        let page_models: Vec<_> = models[start..end]
            .iter()
            .map(|model| (*model).clone())
            .collect();
        self.page = page;
        for model in &page_models {
            let spec = model.spec();
            let scope = egui::Id::unique(("picker-model", &spec));
            ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                let wide = ui.available_width() >= 390.0;
                if wide || theme::is_short_workspace(ui) {
                    let clicked = ui
                        .scope(|ui| self.model_row(ui, model, !wide).clicked())
                        .inner;
                    if clicked {
                        self.choose_model(model.clone(), choice);
                    }
                    return;
                }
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
                if self.configured.contains(&spec) {
                    if !details.is_empty() {
                        details.push_str(" · ");
                    }
                    details.push_str("Already configured");
                }
                let label = if details.is_empty() {
                    name
                } else {
                    format!("{name}\n{details}")
                };
                if self.model_action(ui, label, marked) {
                    self.choose_model(model.clone(), choice);
                }
            });
        }
    }

    fn model_action(&self, ui: &mut egui::Ui, label: String, marked: bool) -> bool {
        if self.backup {
            ui.scope(|ui| ui.button(label).clicked()).inner
        } else {
            let mut tick = marked;
            theme::checkbox(ui, &mut tick, &label).changed()
        }
    }

    fn choose_model(&mut self, model: ModelInfo, choice: &mut Choice) {
        if self.backup {
            *choice = Choice::Use(vec![model]);
        } else {
            self.toggle(&model);
        }
    }
    fn model_row(&self, ui: &mut egui::Ui, model: &ModelInfo, compact: bool) -> egui::Response {
        let colors = theme::colors(ui);
        use egui::{FontId, Sense, Stroke, pos2, vec2};
        let spec = model.spec();
        let marked = self.marked.iter().any(|candidate| candidate.spec() == spec);
        let configured = self.configured.contains(&spec);
        let label = if model.name.is_empty() {
            model.id.as_str()
        } else {
            model.name.as_str()
        };
        let distinct_id = if label == model.id { "" } else { &model.id };
        let price = price_text(model);
        let context = model
            .context
            .map(|tokens| format!("{} context", context_text(tokens)))
            .unwrap_or_default();
        let detail = if configured && distinct_id.is_empty() {
            "Already configured".to_owned()
        } else if configured {
            format!("{distinct_id} · Already configured")
        } else {
            distinct_id.to_owned()
        };
        let height = if compact { 36.0 } else { 45.0 };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let description = [
            label,
            distinct_id,
            &price,
            &context,
            if configured { "Already configured" } else { "" },
        ]
        .into_iter()
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        if self.backup {
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &description));
        } else {
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, marked, &description)
            });
        }

        let painter = ui.painter_at(rect);
        let hover = theme::feedback(ui.ctx(), response.id, response.hovered(), 0.12);
        let fill = if marked {
            colors.accent_wash
        } else {
            colors.card.lerp_to_gamma(colors.dock, hover)
        };
        painter.rect_filled(rect, 7, fill);
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                7,
                Stroke::new(1.5, colors.focus),
                egui::StrokeKind::Inside,
            );
        }

        let right = rect.right() - 9.0;
        let fit = |text: &str, font, color, width| {
            let mut job = text::plain_job(text, font, color);
            job.wrap.max_width = width;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            painter.layout_job(job)
        };
        let name_x = rect.left() + if self.backup { 9.0 } else { 32.0 };
        let name_width = if compact {
            let metadata = [&price, &context, &detail]
                .into_iter()
                .filter(|item| !item.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" · ");
            let width = right - name_x;
            painter.galley(
                pos2(name_x, rect.top() + 21.0),
                fit(&metadata, FontId::proportional(12.0), colors.soft, width),
                colors.soft,
            );
            width
        } else {
            let limit = rect.width() * 0.48;
            let price_galley = fit(&price, FontId::monospace(12.0), colors.ink, limit);
            let context_galley = fit(&context, FontId::proportional(12.0), colors.soft, limit);
            let meta_width = price_galley.size().x.max(context_galley.size().x);
            let width = (right - meta_width - 12.0 - name_x).max(0.0);
            painter.galley(
                pos2(name_x, rect.top() + 24.0),
                fit(&detail, FontId::proportional(12.0), colors.soft, width),
                colors.soft,
            );
            painter.galley(
                pos2(right - price_galley.size().x, rect.top() + 6.0),
                price_galley,
                colors.ink,
            );
            painter.galley(
                pos2(right - context_galley.size().x, rect.top() + 24.0),
                context_galley,
                colors.soft,
            );
            width
        };
        painter.galley(
            pos2(name_x, rect.top() + 5.0),
            fit(label, FontId::proportional(14.0), colors.ink, name_width),
            colors.ink,
        );
        if !self.backup {
            let y = if compact {
                rect.top() + 13.0
            } else {
                rect.center().y
            };
            let center = pos2(rect.left() + 16.0, y);
            let color = if marked { colors.accent } else { colors.soft };
            painter.rect_stroke(
                egui::Rect::from_center_size(center, vec2(14.0, 14.0)),
                3,
                Stroke::new(1.25, color),
                egui::StrokeKind::Inside,
            );
            if marked {
                painter.add(egui::Shape::line(
                    vec![
                        center + vec2(-3.0, 0.0),
                        center + vec2(-0.5, 2.5),
                        center + vec2(4.0, -3.0),
                    ],
                    Stroke::new(1.5, color),
                ));
            }
        }
        response
            .on_hover_text(description)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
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
    fn compact_model_row_keeps_the_output_price_and_context() {
        let picker = Picker {
            backup: false,
            client: None,
            provider: 0,
            filter: String::new(),
            page: 0,
            cache: HashMap::new(),
            pending: HashMap::new(),
            marked: vec![],
            configured: HashSet::new(),
        };
        let mut model = ModelInfo::new(
            "openrouter",
            "vendor/a-very-long-model-identifier-for-the-compact-picker".into(),
        );
        model.name =
            "An unusually long display name that must yield to price and context information"
                .into();
        model.price_in = Some(0.083333);
        model.price_out = Some(1.2555);
        model.context = Some(256_000);

        let ctx = egui::Context::default();
        crate::desktop::prepare(&ctx);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(430.0, 320.0),
                )),
                ..Default::default()
            },
            |ui| {
                picker.model_row(ui, &model, false);
            },
        );
        output.textures_delta.clear();
        for expected in ["$0.083333 / $1.2555", "256k context"] {
            let visible = output.shapes.iter().any(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    return text.galley.text() == expected && shape.clip_rect.contains_rect(rect);
                }
                false
            });
            assert!(visible, "missing visible model metadata: {expected}");
        }
    }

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
            client: None,
            provider: 0,
            filter: "vendor/new-model".into(),
            page: 0,
            cache: HashMap::new(),
            pending: HashMap::new(),
            marked: Vec::new(),
            configured: HashSet::new(),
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

    #[test]
    fn switching_providers_keeps_each_catalog_request() {
        let mut picker = Picker::fixture(false, vec![]);
        let (first_sender, first) = mpsc::channel();
        let (second_sender, second) = mpsc::channel();
        picker.pending.extend([(0, first), (1, second)]);
        picker.filter = "fixture".into();
        let typed = picker.typed_model().unwrap();
        picker.toggle(&typed);
        picker.select(1, true);
        assert!(picker.typed_model().is_some());

        let mut model = ModelInfo::new(PROVIDERS[0].id, "fixture".into());
        model.price_in = Some(0.5);
        first_sender.send(Ok(vec![model.clone()])).unwrap();
        assert!(picker.poll());
        assert!(picker.loading());
        assert_eq!(picker.marked, vec![model.clone()]);
        picker.select(0, false);
        assert_eq!(picker.visible(), vec![&model]);

        drop(second_sender);
        assert!(picker.poll());
        assert!(!picker.loading());
        assert!(picker.cache[&1].is_err());
        assert_eq!(picker.visible(), vec![&model]);
    }
}
