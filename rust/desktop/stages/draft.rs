//! The draft editor and draft analysis.

use crate::desktop::studio::{Action, Studio};
use crate::desktop::text;
use crate::desktop::theme::{self, AMBER, INDIGO, INDIGO_WASH, INK, LINE, SOFT};
use crate::desktop::words;
use eframe::egui::{self, RichText, Stroke, vec2};

impl Studio {
    pub(in crate::desktop) fn text_stage(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        self.cache.refresh(&self.setup.draft);
        theme::title(ui, "Your text");
        theme::caption(
            ui,
            "Paste it, type it, open a file, or drop a file on this window. Highlighted phrases are what the checks will most likely flag.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.editing, "Show spotted phrases")
                .clicked()
            {
                self.editing = false;
            }
            if ui
                .add_enabled(
                    !running,
                    egui::Button::selectable(self.editing, "Edit text"),
                )
                .clicked()
            {
                self.editing = true;
                self.focus_editor = true;
            }
            if ui
                .add_enabled(!running, egui::Button::new("Open a file…"))
                .clicked()
            {
                self.act(ui.ctx(), Action::OpenFile);
            }
            if ui
                .add_enabled(
                    !running && !self.setup.draft.is_empty(),
                    egui::Button::new("Clear"),
                )
                .clicked()
            {
                self.setup.draft.clear();
                self.editing = true;
                self.focus_editor = true;
            }
            let ready = !crate::preservation::is_blank(&self.setup.draft);
            if ui
                .add_enabled(ready, theme::primary("Next: choose your helpers →", INDIGO))
                .clicked()
            {
                self.editing = false;
                self.stage = 1;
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

    // ---- step 2: your helpers -----------------------------------------------------------

    fn draft_sheet(&mut self, ui: &mut egui::Ui, running: bool) {
        theme::sheet(ui, |ui| {
            theme::eyebrow(
                ui,
                if self.editing {
                    "DRAFT · EDITING"
                } else {
                    "DRAFT"
                },
            );
            ui.separator();
            ui.add_space(8.0);
            let font = theme::manuscript(21.0);
            let editor = egui::Id::unique("studio-draft");
            if self.editing || self.setup.draft.is_empty() {
                let edit = egui::TextEdit::multiline(&mut self.setup.draft)
                    .id(editor)
                    .font(font)
                    .hint_text("Paste or type the text you want to improve…")
                    .desired_rows(12)
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE);
                let response = ui.add_enabled(!running, edit).accessible_name("Draft text");
                if std::mem::take(&mut self.focus_editor) {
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
                ui.set_min_height(230.0);
                let spans: Vec<_> = self
                    .cache
                    .spotted
                    .iter()
                    .map(|phrase| (phrase.start, phrase.end))
                    .collect();
                let job = text::marked_job(&self.setup.draft, &spans, font);
                let response = ui.add(egui::Label::new(job).wrap().sense(egui::Sense::click()));
                if response.double_clicked() && !running {
                    self.editing = true;
                    ui.memory_mut(|memory| memory.request_focus(editor));
                }
                response.on_hover_text("Double-click to edit");
            }
        });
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
