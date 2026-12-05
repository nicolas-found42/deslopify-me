//! The draft editor and draft analysis.

use crate::desktop::studio::{Action, DraftMode, Studio};
use crate::desktop::text;
use crate::desktop::theme::{self, AMBER, INDIGO, INDIGO_WASH, INK, LINE, SOFT};
use crate::desktop::words;
use eframe::egui::{self, RichText, Stroke, vec2};

impl Studio {
    pub(in crate::desktop) fn text_stage(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        self.cache.refresh(&self.draft.text);
        theme::title(ui, "Your text");
        theme::caption(
            ui,
            "Open, drop, or paste a draft. Highlights show phrases the checks may flag.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.draft.text.is_empty(),
                    egui::Button::selectable(!self.draft.is_editing(), "Show spotted phrases"),
                )
                .clicked()
            {
                self.draft.mode = DraftMode::Preview;
            }
            if ui
                .add_enabled(
                    !running,
                    egui::Button::selectable(self.draft.is_editing(), "Edit text"),
                )
                .clicked()
            {
                self.draft.mode = DraftMode::FocusEditor;
            }
            if ui
                .add_enabled(!running, egui::Button::new("Open a file…"))
                .clicked()
            {
                self.act(ui.ctx(), Action::OpenFile);
            }
            if ui
                .add_enabled(
                    !running && !self.draft.text.is_empty(),
                    egui::Button::new("Clear"),
                )
                .clicked()
            {
                self.act(ui.ctx(), Action::ClearDraft);
            }
        });
        ui.add_space(8.0);
        if ui.available_width() >= 690.0 {
            let paper_width = (ui.available_width() * 0.65).min(710.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(paper_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(paper_width);
                        self.draft_sheet(ui, running);
                    },
                );
                ui.vertical(|ui| self.spotted_phrases(ui));
            });
        } else {
            self.draft_sheet(ui, running);
        }
        ui.add_space(8.0);
        let ready = !crate::preservation::is_blank(&self.draft.text);
        if ui
            .add_enabled(
                ready && !running,
                theme::primary("Next: choose your helpers →", INDIGO),
            )
            .clicked()
        {
            self.draft.mode = DraftMode::Preview;
            self.stage = 1;
        }
        if ui.available_width() < 690.0 {
            ui.add_space(8.0);
            self.spotted_phrases(ui);
        }
        ui.add_space(12.0);
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                theme::heading(ui, "How your text will be split");
                self.term(ui, "parts", "part");
                self.term(ui, "protected text", "protected");
            });
            if self.cache.parts.is_empty() {
                ui.label(RichText::new("Parts appear here once there is text.").color(SOFT));
            }
            ui.horizontal_wrapped(|ui| {
                for (index, part) in self.cache.parts.iter().enumerate() {
                    let fill = if part.frozen {
                        egui::Color32::from_gray(236)
                    } else {
                        INDIGO_WASH
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(8)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("Part {}", index + 1))
                                        .strong()
                                        .color(if part.frozen { SOFT } else { INDIGO }),
                                );
                                let words = crate::preservation::word_count(&part.text);
                                ui.label(theme::small(if part.frozen {
                                    format!(
                                        "protected · {} · kept exactly",
                                        words::count(words, "word")
                                    )
                                } else {
                                    format!(
                                        "{} · {} spotted",
                                        words::count(words, "word"),
                                        part.spotted
                                    )
                                }));
                            });
                        });
                }
            });
        });
    }

    fn draft_sheet(&mut self, ui: &mut egui::Ui, running: bool) {
        theme::sheet(ui, |ui| {
            theme::eyebrow(
                ui,
                if self.draft.is_editing() {
                    "DRAFT · EDITING"
                } else {
                    "DRAFT"
                },
            );
            ui.separator();
            ui.add_space(8.0);
            let height = (ui.ctx().content_rect().height() * 0.28).clamp(110.0, 245.0);
            egui::ScrollArea::vertical()
                .id_salt(self.draft.widget_id("manuscript"))
                .animated(false)
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.draft_text(ui, running, height);
                    theme::follow_focus(ui);
                });
        });
    }

    fn draft_text(&mut self, ui: &mut egui::Ui, running: bool, height: f32) {
        let font = theme::manuscript(21.0);
        let editor = self.draft.widget_id("studio-draft");
        if self.draft.is_editing() || self.draft.text.is_empty() {
            let mut layouter = |ui: &egui::Ui, draft: &dyn egui::TextBuffer, width: f32| {
                let mut job = text::plain_job(draft.as_str(), font.clone(), INK);
                job.wrap.max_width = width;
                ui.fonts_mut(|fonts| fonts.layout_job(job))
            };
            let response = egui::Frame::NONE
                .inner_margin(6)
                .show(ui, |ui| {
                    let edit = egui::TextEdit::multiline(&mut self.draft.text)
                        .id(editor)
                        .font(font.clone())
                        .layouter(&mut layouter)
                        .hint_text("Paste or type the text you want to improve…")
                        .desired_rows(1)
                        .min_size(vec2(0.0, height - 12.0))
                        .desired_width(ui.available_width())
                        .frame(egui::Frame::NONE);
                    ui.add_enabled(!running, edit).accessible_name("Draft text")
                })
                .inner;
            if matches!(self.draft.mode, DraftMode::FocusEditor)
                && response.enabled()
                && ui.memory(|memory| memory.top_modal_layer().is_none())
            {
                self.draft.mode = DraftMode::Edit;
                response.request_focus();
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    response.rect.expand(5.0),
                    6,
                    Stroke::new(1.5, theme::FOCUS),
                    egui::StrokeKind::Outside,
                );
            }
        } else {
            let spans: Vec<_> = self
                .cache
                .spotted
                .iter()
                .map(|phrase| (phrase.start, phrase.end))
                .collect();
            let job = text::marked_job(&self.draft.text, &spans, font);
            let response = ui.add(egui::Label::new(job).wrap().sense(egui::Sense::click()));
            let activate = response.clicked() && response.interact_pointer_pos().is_none();
            if !running && (response.double_clicked() || activate) {
                self.draft.mode = DraftMode::FocusEditor;
            }
            response.on_hover_text("Double-click to edit");
        }
    }

    fn spotted_phrases(&self, ui: &mut egui::Ui) {
        let count = self.cache.spotted.len();
        theme::card_with(ui, theme::DOCK, LINE, |ui| {
            let heading = if count == 0 {
                "No phrases spotted yet".into()
            } else {
                format!("{} spotted", words::count(count, "phrase"))
            };
            theme::heading(ui, &heading);
            theme::caption(
                ui,
                "Quick checks flag these phrases. The checker reads them in context during a run.",
            );
            egui::ScrollArea::vertical()
                .id_salt("spotted-phrases")
                .max_height(300.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for phrase in self.cache.spotted.iter().take(200) {
                        let name = words::check_name(&phrase.check, &phrase.check);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("●").small().color(AMBER));
                            ui.label(RichText::new(&phrase.text).strong().color(INK));
                            ui.label(theme::small(format!("· {name}")));
                        });
                    }
                    if count > 200 {
                        ui.label(theme::small(format!("and {} more", count - 200)));
                    }
                });
        });
    }
}
