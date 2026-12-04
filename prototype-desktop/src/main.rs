//! PROTOTYPE — throwaway. Three radically different desktop shells for deslop.
//!
//! Question: "What should a native desktop deslop look like?"
//! Plan: three variants of the whole app (setup, writer team, model picker,
//! run, parameters, tries, log, result, actions, help) on one window,
//! switchable with the floating bar at the bottom or the ← / → keys.
//!
//!   cargo run --manifest-path prototype-desktop/Cargo.toml -- --variant B
//!
//! All state is in memory and the run is simulated (src/state.rs).

mod common;
mod state;
mod variant_a;
mod variant_b;
mod variant_c;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};
use state::State;
use std::sync::Arc;

const VARIANTS: &[(&str, &str)] = &[("A", "Control Room"), ("B", "Simple Steps"), ("C", "Guided Studio")];

/// `--shot out.png --at 3 [--run] [--speed 4] [--select 5]`: render, save a PNG, quit.
struct Shot {
    path: String,
    at: f32,
    select: Option<usize>,
    sent: bool,
    done: Arc<std::sync::atomic::AtomicBool>,
}

struct App {
    shot: Option<Shot>,
    st: State,
    variant: usize,
    a: variant_a::ControlRoom,
    b: variant_b::SimpleSteps,
    c: variant_c::GuidedStudio,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.st.tick();
        ctx.request_repaint_after(std::time::Duration::from_millis(33));

        match self.variant {
            0 => {
                ctx.set_theme(egui::Theme::Dark);
                ctx.set_visuals_of(egui::Theme::Dark, variant_a::visuals());
                self.a.ui(ui, &mut self.st);
            }
            1 => {
                ctx.set_theme(egui::Theme::Light);
                ctx.set_visuals_of(egui::Theme::Light, variant_b::visuals());
                self.b.ui(ui, &mut self.st);
            }
            _ => {
                ctx.set_theme(egui::Theme::Light);
                ctx.set_visuals_of(egui::Theme::Light, variant_c::visuals());
                self.c.ui(ui, &mut self.st);
            }
        }

        self.toast(&ctx);
        self.switcher(&ctx);
        self.shoot(&ctx);
    }
}

impl App {
    fn shoot(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        if let Some(i) = shot.select {
            if self.st.tries.len() > i && self.st.selected_try.is_none() {
                self.st.selected_try = Some(i);
            }
        }
        if shot.done.load(std::sync::atomic::Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !shot.sent && self.st.wall() >= shot.at {
            shot.sent = true;
            let path = shot.path.clone();
            let done = shot.done.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let file = std::fs::File::create(&path).unwrap();
                let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.size()[0] as u32, img.size()[1] as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(img.as_raw()).unwrap();
                println!("[prototype] saved {path}");
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            })));
        }
        ctx.request_repaint();
    }

    fn set_variant(&mut self, ctx: &egui::Context, v: usize) {
        self.variant = v;
        let (k, name) = VARIANTS[v];
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("deslop — PROTOTYPE variant {k} ({name})")));
        println!("[prototype] variant {k} ({name}) · phase {} · round {} · {} tries", self.st.phase_label(), self.st.round, self.st.tries.len());
    }

    /// The floating bar that is obviously not part of any design.
    fn switcher(&mut self, ctx: &egui::Context) {
        let n = VARIANTS.len();
        if !ctx.egui_wants_keyboard_input() {
            let (l, r) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
            if l {
                self.set_variant(ctx, (self.variant + n - 1) % n);
            }
            if r {
                self.set_variant(ctx, (self.variant + 1) % n);
            }
        }
        egui::Area::new(egui::Id::new("prototype-switcher"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(255, 46, 136))
                    .corner_radius(20)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(120) })
                    .show(ui, |ui| {
                        ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_rgb(200, 20, 100);
                        ui.visuals_mut().widgets.hovered.weak_bg_fill = Color32::from_rgb(170, 10, 80);
                        ui.horizontal(|ui| {
                            if ui.button(" ◀ ").clicked() {
                                self.set_variant(ctx, (self.variant + n - 1) % n);
                            }
                            let (k, name) = VARIANTS[self.variant];
                            ui.label(egui::RichText::new(format!("PROTOTYPE  {k} · {name}")).strong().monospace());
                            if ui.button(" ▶ ").clicked() {
                                self.set_variant(ctx, (self.variant + 1) % n);
                            }
                            ui.separator();
                            let st = &self.st;
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · round {} · {} tries ({} live) · {}/31 below floor · {}",
                                    st.phase_label(),
                                    st.round,
                                    st.tries.len(),
                                    st.active_tries(),
                                    st.failing_params(),
                                    common::fmt_cost(st.cost)
                                ))
                                .small()
                                .monospace(),
                            );
                        });
                    });
            });
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let now = self.st.wall();
        if let Some((msg, t)) = &self.st.toast {
            if now - t > 3.0 {
                self.st.toast = None;
                return;
            }
            egui::Area::new(egui::Id::new("prototype-toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -90.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(msg.as_str()));
                });
        }
    }
}

fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let mut serif = vec![];
    for (name, path) in [
        ("georgia", "/System/Library/Fonts/Supplemental/Georgia.ttf"),
        ("newyork", "/System/Library/Fonts/NewYork.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            serif.push(name.to_string());
        }
    }
    let fallback = defs.families[&FontFamily::Proportional].clone();
    serif.extend(fallback);
    defs.families.insert(FontFamily::Name("serif".into()), serif);
    defs
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let variant = args
        .iter()
        .position(|a| a == "--variant")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| VARIANTS.iter().position(|(k, _)| k.eq_ignore_ascii_case(v)))
        .unwrap_or(0);
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let shot = arg("--shot").map(|path| Shot {
        path,
        at: arg("--at").and_then(|v| v.parse().ok()).unwrap_or(1.5),
        select: arg("--select").and_then(|v| v.parse().ok()),
        sent: false,
        done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    });
    let start = args.iter().any(|a| a == "--run");
    let speed: f32 = arg("--speed").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_title(format!("deslop — PROTOTYPE variant {} ({})", VARIANTS[variant].0, VARIANTS[variant].1)),
        ..Default::default()
    };
    eframe::run_native(
        "deslop-desktop-prototype",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts());
            let mut st = State::new();
            st.speed = speed;
            if start {
                st.writers[2].price = Some("$0.27 / $1.10".into());
                st.start_run();
            }
            Ok(Box::new(App {
                shot,
                st,
                variant,
                a: variant_a::ControlRoom::default(),
                b: variant_b::SimpleSteps::default(),
                c: variant_c::GuidedStudio::default(),
            }))
        }),
    )
}
