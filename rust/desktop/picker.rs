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
        let bounds = ui.ctx().content_rect();
        let width = 860.0_f32.min(bounds.width() - 48.0);
        let list_height = (bounds.height() - 280.0).clamp(140.0, 420.0);
        let rail_width = if width < 790.0 { 165.0 } else { 210.0 };
        ui.set_width(width);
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
                ui.set_width(rail_width);
                theme::eyebrow(ui, "PROVIDERS");
                egui::ScrollArea::vertical()
                    .id_salt("picker-providers")
                    .max_height(list_height)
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
                            let response = ui.add_sized(
                                [rail_width, 40.0],
                                egui::Button::selectable(selected, text),
                            );
                            if response.clicked() && !selected {
                                self.select(index, false);
                            }
                        }
                    });
            });
            // A vertical separator here would grow to the modal's unbounded height.
            ui.add_space(12.0);
            ui.vertical(|ui| {
                self.models(ui, &mut choice, list_height);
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
                    let summary = self
                        .marked
                        .iter()
                        .map(|m| providers::short(&m.spec()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.add(egui::Label::new(theme::small(&summary)).truncate())
                        .on_hover_text(summary);
                }
            }
        });
        choice
    }

    fn models(&mut self, ui: &mut egui::Ui, choice: &mut Choice, list_height: f32) {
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
        let row_height = 45.0;
        egui::ScrollArea::vertical()
            .id_salt(("picker-models", self.provider))
            .max_height(list_height)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, models.len(), |ui, rows| {
                for model in &models[rows] {
                    let response = self.model_row(ui, model, row_height);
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
    fn model_row(&self, ui: &mut egui::Ui, model: &ModelInfo, height: f32) -> egui::Response {
        use egui::{Align2, FontId, Sense, Stroke, pos2, vec2};
        let spec = model.spec();
        let marked = self.marked.iter().any(|candidate| candidate.spec() == spec);
        let on_team = self.on_team.contains(&spec);
        let label = if model.name.is_empty() {
            model.id.as_str()
        } else {
            model.name.as_str()
        };
        let price = price_text(model);
        let context = model
            .context
            .map(|tokens| format!("{} context", context_text(tokens)))
            .unwrap_or_default();
        let detail = if on_team {
            "On your team"
        } else if label != model.id {
            &model.id
        } else {
            ""
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let response = ui.interact(rect, ui.scope_id().with(&spec), Sense::click());
        let description = [
            label,
            &model.id,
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
            INDIGO_WASH
        } else {
            theme::CARD.lerp_to_gamma(theme::DOCK, hover)
        };
        painter.rect_filled(rect, 7, fill);
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                7,
                Stroke::new(1.5, theme::FOCUS),
                egui::StrokeKind::Inside,
            );
        }

        let right = rect.right() - 9.0;
        let fit = |text: &str, font, color, width| {
            let mut job = theme::plain_job(text, font, color);
            job.wrap.max_width = width;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            painter.layout_job(job)
        };
        let metadata_limit = rect.width() * 0.48;
        let price_galley = fit(&price, FontId::monospace(11.0), INK, metadata_limit);
        let context_galley = fit(&context, FontId::proportional(12.0), SOFT, metadata_limit);
        let name_x = rect.left() + if self.backup { 9.0 } else { 32.0 };
        let meta_width = price_galley.size().x.max(context_galley.size().x);
        let name_width = (right - meta_width - 12.0 - name_x).max(0.0);
        let name_ink = if on_team { TEAL } else { INK };
        painter.galley(
            pos2(name_x, rect.top() + 5.0),
            fit(label, FontId::proportional(14.0), name_ink, name_width),
            name_ink,
        );
        painter.galley(
            pos2(name_x, rect.top() + 24.0),
            fit(detail, FontId::proportional(11.5), SOFT, name_width),
            SOFT,
        );
        painter.galley(
            pos2(right - price_galley.size().x, rect.top() + 6.0),
            price_galley,
            INK,
        );
        painter.galley(
            pos2(right - context_galley.size().x, rect.top() + 24.0),
            context_galley,
            SOFT,
        );
        if !self.backup {
            painter.text(
                pos2(rect.left() + 16.0, rect.center().y),
                Align2::CENTER_CENTER,
                if marked { "✓" } else { "○" },
                FontId::proportional(14.0),
                if marked { INDIGO } else { SOFT },
            );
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
            provider: 0,
            filter: String::new(),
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
