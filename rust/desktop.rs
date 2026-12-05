//! deslop studio: the desktop app for choosing helpers, watching a run and keeping the result.

mod live;
mod picker;
mod run;
mod setup;
mod stages;
mod studio;
mod text;
mod theme;
mod words;

#[cfg(test)]
mod accessibility_tests;

use crate::{api, runner};
use eframe::egui;
pub use studio::Studio;

const MIN_LAYOUT_SIZE: [f32; 2] = [320.0, 230.0];
const MIN_WORKSPACE: egui::Vec2 = egui::vec2(MIN_LAYOUT_SIZE[0] * 2.0, MIN_LAYOUT_SIZE[1] * 2.0);

/// Open Studio against the configured API or start its local service.
pub fn run() -> Result<(), String> {
    run_with_draft(None)
}

pub(crate) fn run_with_draft(draft: Option<&std::path::Path>) -> Result<(), String> {
    let server;
    let client = if let Some(address) = std::env::var_os("DESLOP_API_URL") {
        let token = std::env::var("DESLOP_API_TOKEN")
            .map_err(|_| "Set DESLOP_API_TOKEN for the Studio API connection.")?;
        api::Client::new(&address.to_string_lossy(), &token)?
    } else {
        server = api::LocalServer::start()?;
        server.client()
    };
    let mut studio = Studio::with_client(&runner::load_settings(), client);
    if let Some(path) = draft {
        studio.load_draft(path);
    }
    let window = Window {
        studio,
        window_scale: None,
    };
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("deslop studio")
            .with_app_id("deslop")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size(MIN_WORKSPACE),
        ..Default::default()
    };
    eframe::run_native(
        "deslop studio",
        native,
        Box::new(move |creation| {
            prepare(&creation.egui_ctx);
            Ok(Box::new(window))
        }),
    )
    .map_err(|error| format!("Studio could not open: {error}"))
}

/// Load the studio's fonts and style into a context.
pub fn prepare(ctx: &eframe::egui::Context) {
    ctx.set_fonts(theme::fonts());
    theme::style(ctx);
    theme::set_reduced_motion(
        ctx,
        std::env::var_os("DESLOP_REDUCED_MOTION")
            .map_or_else(native_theme::prefers_reduced_motion, |value| value == "1"),
    );
}

struct Window {
    studio: Studio,
    window_scale: Option<f32>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        sync_window_scale(ui.ctx(), &mut self.window_scale);
        self.studio.ui(ui);
    }
}

fn sync_window_scale(ctx: &egui::Context, previous_scale: &mut Option<f32>) {
    let display = ctx.input(|input| {
        let viewport = input.viewport();
        viewport.monitor_size.map(|size| {
            let frame = viewport
                .outer_rect
                .zip(viewport.inner_rect)
                .map_or(egui::Vec2::ZERO, |(outer, inner)| {
                    (outer.size() - inner.size()).max(egui::Vec2::ZERO)
                });
            size - frame
        })
    });
    if let Some(display) = display {
        let fit = (display.x / MIN_WORKSPACE.x).min(display.y / MIN_WORKSPACE.y);
        if (0.0..0.999).contains(&fit) {
            let current = ctx.zoom_factor();
            let bounded = (current * fit).max(0.2);
            if bounded < current {
                ctx.set_zoom_factor(bounded);
                return;
            }
        }
    }

    let scale = ctx.pixels_per_point();
    if previous_scale.replace(scale) != Some(scale) {
        // Keep the native minimum steady when egui enlarges the content.
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(
            MIN_WORKSPACE / ctx.zoom_factor(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::RunProgress,
        engine::{Candidate, RunState},
    };
    use eframe::egui;
    use serde_json::json;

    #[test]
    fn losing_a_run_keeps_the_draft_and_releases_the_window_close_guard() {
        let mut studio = studio("An unsaved draft.");
        studio.run = Some(run::Run::fixture([run::Event::Lost]));
        studio.snapshot = Some(RunProgress::default().into());
        assert!(studio.running());

        let ctx = egui::Context::default();
        prepare(&ctx);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(input, |ui| studio.ui(ui));
        output.textures_delta.clear();
        assert!(!studio.running());
        assert!(studio.snapshot.is_none());
        assert_eq!(studio.stage, 1);
        assert_eq!(studio.draft.text, "An unsaved draft.");
        assert!(studio.setup.problems(&studio.draft.text).is_empty());
        assert!(texts(&output).contains("Your draft is ready to run again."));
        assert!(
            !output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose)
        );
    }

    fn frame(studio: &mut Studio, stage: usize) -> egui::FullOutput {
        let ctx = egui::Context::default();
        prepare(&ctx);
        studio.stage = stage;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1480.0, 940.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input.clone(), |ui| studio.ui(ui));
        // Later passes lay out with the sizes the first pass measured.
        for _ in 0..2 {
            output.textures_delta.clear();
            output = ctx.run_ui(input.clone(), |ui| studio.ui(ui));
        }
        output.textures_delta.clear();
        output
    }

    fn texts(output: &egui::FullOutput) -> String {
        let mut all = String::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut all);
        }
        all
    }

    fn text_rect(output: &egui::FullOutput, label: &str) -> egui::Rect {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().rev().find_map(|shape| find(shape, label))
                }
                _ => None,
            }
        }

        output
            .shapes
            .iter()
            .rev()
            .find_map(|shape| find(&shape.shape, label))
            .unwrap_or_else(|| panic!("missing rendered label {label:?}"))
    }

    fn collect(shape: &egui::Shape, all: &mut String) {
        match shape {
            egui::Shape::Text(text) => {
                all.push_str(text.galley.text());
                all.push('\n');
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, all)),
            _ => {}
        }
    }

    fn studio(text: &str) -> Studio {
        let writer = crate::providers::Member::from_spec("groq:writer").with_price(
            Some(0.1),
            Some(0.2),
            false,
        );
        let settings = runner::editing_settings(&[writer], None);
        let mut studio = Studio::new(&settings);
        studio.draft.text = text.into();
        studio.tour = None;
        studio
    }

    fn review_frame(
        ctx: &egui::Context,
        studio: &mut Studio,
        width: f32,
        density: f32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 720.0),
            )),
            events,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(density);
        let mut output = ctx.run_ui(input, |ui| studio.ui(ui));
        output.textures_delta.clear();
        assert_eq!(output.pixels_per_point, density);
        output
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn zoom_and_density_changes_keep_the_native_window_minimum() {
        let ctx = egui::Context::default();
        let mut last_scale = None;
        let mut frame = |native_scale, size, monitor| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
            viewport.native_pixels_per_point = Some(native_scale);
            viewport.monitor_size = monitor;
            let mut output = ctx.run_ui(input, |ui| sync_window_scale(ui.ctx(), &mut last_scale));
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone()
        };
        let is_minimum = |command: &egui::ViewportCommand| matches!(command, egui::ViewportCommand::MinInnerSize(size) if *size == MIN_WORKSPACE);
        let initial = frame(1.0, MIN_WORKSPACE, None);
        assert!(initial.iter().any(is_minimum));
        assert!(!frame(1.0, MIN_WORKSPACE, None).iter().any(is_minimum));

        ctx.set_zoom_factor(1.25);
        let scaled = frame(1.0, egui::vec2(608.0, 448.0), None);
        let is_scaled_minimum = |command: &egui::ViewportCommand| {
            matches!(command, egui::ViewportCommand::MinInnerSize(size)
                if *size == MIN_WORKSPACE / 1.25)
        };
        assert!(scaled.iter().any(is_scaled_minimum));
        assert!(
            frame(2.0, MIN_WORKSPACE, None)
                .iter()
                .any(is_scaled_minimum)
        );

        frame(2.0, MIN_WORKSPACE, Some(egui::vec2(600.0, 440.0)));
        frame(2.0, MIN_WORKSPACE, None);
        assert!(ctx.zoom_factor() < 1.25);
    }

    #[test]
    fn workspace_controls_fit_across_resizes_at_native_and_retina_density() {
        let ctx = egui::Context::default();
        prepare(&ctx);
        let mut studio = studio("Keep quoted speech and the number 42.");
        studio.draft.mode = studio::DraftMode::Preview;
        for (width, density) in [
            (1480.0, 1.0),
            (760.0, 1.0),
            (760.0, 2.0),
            (1259.0, 1.25),
            (1260.0, 2.0),
            (960.0, 2.0),
        ] {
            review_frame(&ctx, &mut studio, width, density, vec![]);
            let output = review_frame(&ctx, &mut studio, width, density, vec![]);
            let journey = if width < 940.0 {
                &["1. Your text"][..]
            } else {
                &["Watch it work", "Final check", "Your result"]
            };
            for label in [
                "DRAFT",
                "Next: choose your helpers →",
                "No phrases spotted yet",
            ]
            .into_iter()
            .chain(journey.iter().copied())
            {
                let rect = text_rect(&output, label);
                assert!(
                    rect.left() > 0.0 && rect.right() <= width,
                    "{label} at {width} points and {density}x: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn palette_navigates_filtered_commands_and_isolates_global_shortcuts() {
        let ctx = egui::Context::default();
        prepare(&ctx);
        let mut studio = studio("One paragraph.");
        let mut frame = |event: Option<egui::Event>| {
            review_frame(&ctx, &mut studio, 760.0, 2.0, event.into_iter().collect())
        };
        frame(None);
        frame(Some(key(egui::Key::K, egui::Modifiers::COMMAND)));
        let idle = texts(&frame(None));
        assert!(!idle.contains("Stop now and keep the best version"));
        assert!(!idle.contains("Copy the result"));
        frame(Some(egui::Event::Text("go to step".into())));
        let blocked = frame(Some(key(egui::Key::Num2, egui::Modifiers::COMMAND)));
        assert!(texts(&blocked).contains("Find an action"));
        assert!(texts(&blocked).contains("DRAFT"));
        frame(Some(key(egui::Key::ArrowDown, egui::Modifiers::NONE)));
        let output = frame(Some(key(egui::Key::Enter, egui::Modifiers::NONE)));
        assert!(texts(&output).contains("Find an action"));
        let next = texts(&frame(None));
        assert!(
            next.contains("what is a helper?") && !next.contains("Find an action"),
            "enter: {} next: {next}",
            texts(&output)
        );
        assert_eq!(studio.stage, 1);
    }

    #[test]
    fn dismissing_palette_restores_typing_to_the_draft() {
        let ctx = egui::Context::default();
        prepare(&ctx);
        let mut studio = studio("Draft.");
        let draft_id = studio.draft.widget_id("studio-draft");
        let mut frame = |events| review_frame(&ctx, &mut studio, 760.0, 1.25, events);
        frame(vec![]);
        ctx.memory_mut(|memory| memory.request_focus(draft_id));
        assert!(ctx.memory(|memory| memory.has_focus(draft_id)));
        frame(vec![key(egui::Key::K, egui::Modifiers::COMMAND)]);
        frame(vec![]);
        assert!(!ctx.memory(|memory| memory.has_focus(draft_id)));
        frame(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        let output = frame(vec![egui::Event::Text("Continued".into())]);
        assert!(texts(&output).contains("Continued"));
        assert!(!texts(&output).contains("Find an action"));
        assert!(studio.draft.text.contains("Continued"));
    }

    #[test]
    fn tour_paints_the_instruction_card_above_the_spotlight_scrim() {
        let ctx = egui::Context::default();
        prepare(&ctx);
        let settings = runner::editing_settings(&[], None);
        let mut studio = Studio::new(&settings);
        for width in [760.0, 1480.0] {
            for _ in 0..24 {
                review_frame(&ctx, &mut studio, width, 1.25, vec![]);
            }
            let output = review_frame(&ctx, &mut studio, width, 1.25, vec![]);
            let title = text_rect(&output, "Your journey");
            fn fill_at(shape: &egui::Shape, point: egui::Pos2) -> Option<egui::Color32> {
                match shape {
                    egui::Shape::Rect(rect)
                        if rect.rect.contains(point) && rect.fill != egui::Color32::TRANSPARENT =>
                    {
                        Some(rect.fill)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().rev().find_map(|shape| fill_at(shape, point))
                    }
                    _ => None,
                }
            }
            let top_fill = output
                .shapes
                .iter()
                .rev()
                .filter(|shape| shape.clip_rect.contains(title.center()))
                .find_map(|shape| fill_at(&shape.shape, title.center()));
            assert_eq!(top_fill, Some(theme::palette(ctx.theme()).card));
        }
        review_frame(
            &ctx,
            &mut studio,
            760.0,
            1.25,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(studio.tour.is_none());
    }

    #[test]
    fn setup_stages_render_the_draft_the_split_and_the_team() {
        let mut studio =
            studio("It's important to note that the tool is robust.\n\nSecond paragraph.");
        studio.draft.mode = studio::DraftMode::Preview;
        let text_stage = texts(&frame(&mut studio, 0));
        assert!(text_stage.contains("Your text"));
        assert!(text_stage.contains("phrase"));
        assert!(text_stage.contains("Part 1"));
        let helpers = texts(&frame(&mut studio, 1));
        assert!(helpers.contains("writer@groq"));
        assert!(helpers.contains("Ready to start?"));
        assert!(helpers.contains("Backup helper"));
        assert!(helpers.contains("Checker"));
        assert!(!helpers.contains("Kind of text"));
        assert!(!helpers.contains("Everyday writing"));
        assert!(!helpers.contains("Academic paper"));
    }

    #[test]
    fn a_first_launch_shows_the_tour() {
        let settings = runner::editing_settings(&[], None);
        let mut studio = Studio::new(&settings);
        assert_eq!(studio.tour, Some(0));
        let output = texts(&frame(&mut studio, 0));
        assert!(output.contains("Tour · 1 of"));
    }

    #[test]
    fn glossary_rows_stay_under_the_pointer_when_the_explanation_changes() {
        let ctx = egui::Context::default();
        prepare(&ctx);
        let mut studio = studio("");
        let mut frame = |event: Option<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1480.0, 1190.0),
                    )),
                    events: event.into_iter().collect(),
                    ..Default::default()
                },
                |ui| studio.ui(ui),
            );
            output.textures_delta.clear();
            output
        };
        frame(None);
        let initial = frame(None);
        let heading = text_rect(&initial, "GLOSSARY");
        for entry in &words::EXPLAIN[words::STAGE_KEYS.len()..] {
            let label = entry.title;
            let row = text_rect(&initial, label);
            let moved = frame(Some(egui::Event::PointerMoved(row.center())));
            assert_eq!(text_rect(&moved, "GLOSSARY"), heading);
            assert_eq!(text_rect(&moved, label), row);
            for _ in 0..4 {
                let output = frame(None);
                assert_eq!(text_rect(&output, "GLOSSARY"), heading, "hovering {label}");
                assert_eq!(text_rect(&output, label), row);
                assert!(
                    texts(&output).contains(entry.what),
                    "hovering {label} should show its explanation"
                );
            }
        }
        frame(Some(egui::Event::PointerGone));
        frame(None);
        let output = frame(None);
        assert_eq!(text_rect(&output, "GLOSSARY"), heading);
        assert!(texts(&output).contains("Step 1 · Your text"));
    }

    #[test]
    fn run_stages_render_a_live_snapshot() {
        let mut studio = studio("One paragraph.");
        let state = RunState::new(json!({}), None, "One paragraph. It is robust.");
        {
            let mut snapshot = state.lock();
            snapshot.status = "running".into();
            snapshot.phase = "round 1".into();
            snapshot.iteration = 1;
            snapshot.units = vec![json!({
                "name": "part 1", "text": "One paragraph. It is sturdy.",
                "source": "One paragraph. It is robust.", "scores": {"stock": 0.1},
                "n_fail": 1, "passed": false, "done": false, "why": ""
            })];
            snapshot.scores.insert("stock".into(), 0.1);
            let mut scored = Candidate::new(1, "", "groq:writer", "cut filler", 0, "part 1");
            scored.status = "scored".into();
            scored.reached = "scoring".into();
            scored.text = "One paragraph. It is sturdy.".into();
            let mut working = Candidate::new(2, "", "groq:writer", "plain words", 0, "part 1");
            working.status = "faithful?".into();
            working.reached = "faithful?".into();
            snapshot.cands = vec![scored, working];
        }
        studio.snapshot = Some(RunProgress::read(&state).into());
        studio.tracker.observe(&RunProgress::read(&state));
        studio.selected = Some(0);
        let work = texts(&frame_without_poll(&mut studio, 2));
        assert!(work.contains("The attempt pipeline"));
        assert!(work.contains("Attempt 1"));
        assert!(work.contains("checking that the meaning is the same"));
        let final_check = texts(&frame_without_poll(&mut studio, 3));
        assert!(final_check.contains("Comparing the meaning"));
    }

    /// Render a stage with an injected snapshot and no run behind it.
    fn frame_without_poll(studio: &mut Studio, stage: usize) -> egui::FullOutput {
        let snapshot = studio.snapshot.clone();
        let output = frame(studio, stage);
        studio.snapshot = snapshot;
        output
    }
}
