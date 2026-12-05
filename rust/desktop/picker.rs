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
            client: None,
            provider: 0,
            filter: String::new(),
            page: 0,
            cache: HashMap::from([(0, Ok(models))]),
            pending: None,
            marked: Vec::new(),
            on_team: HashSet::new(),
        }
    }

    pub fn new(backup: bool, on_team: HashSet<String>, client: Client, first: usize) -> Self {
        let mut picker = Self {
            backup,
            client: Some(client),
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
        let Some(client) = self.client.clone() else {
            return;
        };
        let provider = PROVIDERS[index].id;
        self.cache.remove(&index);
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(client.models(provider, refresh));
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

    pub fn ui<'a>(
        &mut self,
        ui: &mut egui::Ui,
        opening: bool,
        readiness: impl Fn(&str) -> Option<&'a ProviderReadiness>,
    ) -> Choice {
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
                .add_enabled(!self.loading(), egui::Button::new("Reload list"))
                .clicked()
            {
                self.select(self.provider, true);
            }
        });
        if provider != self.provider {
            self.select(provider, false);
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
        let provider = &PROVIDERS[self.provider];
        if !provider.note.is_empty() {
            theme::caption(ui, provider.note);
        }
        if let Some(help) = readiness(provider.id).and_then(|status| status.sign_in_help.as_deref())
        {
            theme::caption(ui, help);
        }
        theme::caption(
            ui,
            if self.backup {
                "Pick one stronger model. It edits single sentences when a part is stuck for two rounds."
            } else {
                "Prices are dollars per million tokens read and written."
            },
        );
        ui.separator();
        self.models(ui, &mut choice);
        choice
    }

    fn picker_actions(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        let colors = theme::colors(ui);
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
                    .add_enabled(count > 0, theme::primary(&label, colors.accent))
                    .clicked()
                {
                    *choice = Choice::Use(std::mem::take(&mut self.marked));
                }
            }
        });
    }

    fn models(&mut self, ui: &mut egui::Ui, choice: &mut Choice) {
        let colors = theme::colors(ui);
        let provider = &PROVIDERS[self.provider];
        match self.cache.get(&self.provider) {
            None => theme::status(
                ui,
                format!("Loading models from {}…", provider.label),
                colors.soft,
                false,
            ),
            Some(Err(problem)) => theme::status(ui, problem, colors.error, false),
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
                theme::status(ui, "No listed models match.", colors.soft, false);
            }
            return;
        }
        const PER_PAGE: usize = 12;
        let pages = total.div_ceil(PER_PAGE);
        self.page = self.page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            let previous = ui.add_enabled(self.page > 0, egui::Button::new("Previous models"));
            let next = ui.add_enabled(self.page + 1 < pages, egui::Button::new("Next models"));
            if previous.clicked() {
                self.page -= 1;
                if self.page == 0 {
                    next.request_focus();
                }
            } else if next.clicked() {
                self.page += 1;
                if self.page + 1 == pages {
                    previous.request_focus();
                }
            }
        });
        let start = self.page * PER_PAGE;
        let end = (start + PER_PAGE).min(total);
        theme::status(
            ui,
            format!("Models {} to {end} of {total}", start + 1),
            colors.soft,
            false,
        );
        for model in &models[start..end] {
            let spec = model.spec();
            ui.push_id(&spec, |ui| {
                if ui.available_width() >= 390.0 {
                    if self.model_row(ui, model, 45.0).clicked() {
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
    fn model_row(&self, ui: &mut egui::Ui, model: &ModelInfo, height: f32) -> egui::Response {
        let colors = theme::colors(ui);
        use egui::{FontId, Sense, Stroke, pos2, vec2};
        let spec = model.spec();
        let marked = self.marked.iter().any(|candidate| candidate.spec() == spec);
        let on_team = self.on_team.contains(&spec);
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
        let detail = if on_team { "On your team" } else { distinct_id };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let description = [
            label,
            distinct_id,
            &price,
            &context,
            if on_team { "On your team" } else { "" },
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
        let metadata_limit = rect.width() * 0.48;
        let price_galley = fit(&price, FontId::monospace(11.0), colors.ink, metadata_limit);
        let context_galley = fit(
            &context,
            FontId::proportional(12.0),
            colors.soft,
            metadata_limit,
        );
        let name_x = rect.left() + if self.backup { 9.0 } else { 32.0 };
        let meta_width = price_galley.size().x.max(context_galley.size().x);
        let name_width = (right - meta_width - 12.0 - name_x).max(0.0);
        let name_ink = if on_team { colors.success } else { colors.ink };
        painter.galley(
            pos2(name_x, rect.top() + 5.0),
            fit(label, FontId::proportional(14.0), name_ink, name_width),
            name_ink,
        );
        painter.galley(
            pos2(name_x, rect.top() + 24.0),
            fit(detail, FontId::proportional(11.5), colors.soft, name_width),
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
        if !self.backup {
            let center = pos2(rect.left() + 16.0, rect.center().y);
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
            pending: None,
            marked: vec![],
            on_team: HashSet::new(),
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
                picker.model_row(ui, &model, 45.0);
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
