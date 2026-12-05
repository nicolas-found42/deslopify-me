//! deslop studio: the desktop app for choosing helpers, watching a run and keeping the result.

mod live;
mod picker;
mod setup;
mod stages;
mod studio;
mod theme;
mod words;

#[cfg(test)]
mod accessibility_tests;

use crate::{output, runner};
use serde_json::Value;

const MIN_LAYOUT_SIZE: [f32; 2] = [320.0, 230.0];
use std::{cell::RefCell, rc::Rc};
pub use studio::Studio;

/// Open the studio window. With text, the run starts at once. Returns the exit code.
pub fn run(settings: Value, text: &str, options: &Value) -> i32 {
    let studio = Rc::new(RefCell::new(Some(Studio::new(
        &settings,
        text,
        options.clone(),
    ))));
    let window = Window(studio.clone());
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("deslop studio")
            .with_app_id("deslop")
            .with_inner_size([1480.0, 940.0])
            .with_min_inner_size(MIN_LAYOUT_SIZE.map(|points| points * 2.0)),
        ..Default::default()
    };
    let opened = eframe::run_native(
        "deslop studio",
        native,
        Box::new(move |creation| {
            prepare(&creation.egui_ctx);
            Ok(Box::new(window))
        }),
    );
    if let Err(error) = opened {
        output::print_stderr(format_args!(
            "The app could not open a window. {error}. Give a file to run without the app: deslop draft.txt -o edited.txt"
        ));
        return 2;
    }
    let Some(studio) = studio.borrow_mut().take() else {
        return 0;
    };
    let (run, delivery) = studio.into_run();
    let Some(run) = run else {
        return 0;
    };
    report(run, delivery, options)
}

/// Load the studio's fonts and style into a context.
pub fn prepare(ctx: &eframe::egui::Context) {
    ctx.set_fonts(theme::fonts());
    theme::style(ctx);
}

struct Window(Rc<RefCell<Option<Studio>>>);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(studio) = self.0.borrow_mut().as_mut() {
            studio.ui(ui);
        }
    }
}

/// After the window closes: finish the run, deliver the result and print where it is.
fn report(mut run: runner::Run, delivery: Option<Result<bool, String>>, options: &Value) -> i32 {
    if run.alive() {
        run.state.request_abort();
    }
    let result = run.finish();
    let snapshot = run.state.snapshot();
    if let Err(error) = result {
        output::print_stderr(format_args!("{error}"));
        return 1;
    }
    if snapshot.status == "error" {
        output::print_stderr(format_args!(
            "{}",
            if snapshot.outcome.is_empty() {
                "Editing failed; no output was written."
            } else {
                &snapshot.outcome
            }
        ));
        return 1;
    }
    match delivery.unwrap_or_else(|| runner::deliver(&run, options)) {
        Ok(true) => {}
        Ok(false) => {
            output::print_stderr(format_args!(
                "no result: {}",
                if snapshot.outcome.is_empty() {
                    &snapshot.status
                } else {
                    &snapshot.outcome
                }
            ));
            return 1;
        }
        Err(error) => {
            output::print_stderr(format_args!("{error}"));
            return 1;
        }
    }
    if options["output"].is_null()
        && options["copy"] != true
        && let Err(error) = output::write_edit(&run.output())
    {
        output::print_stdio_stderr(&error.to_string());
        return 1;
    }
    output::print_stderr(format_args!(
        "{}\nreport: {}  cost: ${:.4}",
        snapshot.outcome,
        crate::arguments::backslash_replace(&crate::arguments::display(
            &run.out_dir.join("report.md")
        )),
        snapshot.cost_jev + snapshot.cost_gen
    ));
    i32::from(!snapshot.success)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Candidate, RunState};
    use eframe::egui;
    use serde_json::json;

    fn frame(studio: &mut Studio, stage: usize) -> egui::FullOutput {
        let ctx = egui::Context::default();
        theme::style(&ctx);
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
        let mut studio = Studio::new(&settings, "", json!({}));
        studio.setup.draft = text.into();
        studio.tour = None;
        studio
    }

    #[test]
    fn setup_stages_render_the_draft_the_split_and_the_team() {
        let mut studio =
            studio("It's important to note that the tool is robust.\n\nSecond paragraph.");
        studio.editing = false;
        let text_stage = texts(&frame(&mut studio, 0));
        assert!(text_stage.contains("Your text"));
        assert!(text_stage.contains("phrase"));
        assert!(text_stage.contains("Part 1"));
        let helpers = texts(&frame(&mut studio, 1));
        assert!(helpers.contains("writer@groq"));
        assert!(helpers.contains("Ready to start?"));
        assert!(helpers.contains("Backup helper"));
    }

    #[test]
    fn a_first_launch_shows_the_tour() {
        let settings = runner::editing_settings(&[], None);
        let mut studio = Studio::new(&settings, "", json!({}));
        assert_eq!(studio.tour, Some(0));
        let output = texts(&frame(&mut studio, 0));
        assert!(output.contains("Tour · 1 of"));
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
        studio.snapshot = Some(state.snapshot());
        studio.tracker.observe(&state.snapshot());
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
