//! Colors, fonts, reusable widgets for the studio.

use eframe::egui::accesskit::{Live, Role};
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) bg: Color32,
    pub(super) card: Color32,
    pub(super) ink: Color32,
    pub(super) soft: Color32,
    pub(super) line: Color32,
    pub(super) accent: Color32,
    pub(super) accent_wash: Color32,
    pub(super) success: Color32,
    pub(super) success_wash: Color32,
    pub(super) warning: Color32,
    pub(super) warning_wash: Color32,
    pub(super) error: Color32,
    pub(super) error_wash: Color32,
    pub(super) mark: Color32,
    pub(super) paper: Color32,
    pub(super) dock: Color32,
    pub(super) focus: Color32,
    pub(super) neutral_control: Color32,
    selection_fill: Color32,
    selection_ink: Color32,
}

const LIGHT: Colors = Colors {
    bg: Color32::from_rgb(242, 239, 230),
    card: Color32::from_rgb(252, 250, 244),
    ink: Color32::from_rgb(34, 43, 39),
    soft: Color32::from_rgb(86, 94, 83),
    line: Color32::from_rgb(215, 212, 201),
    accent: Color32::from_rgb(137, 62, 43),
    accent_wash: Color32::from_rgb(247, 231, 220),
    success: Color32::from_rgb(24, 105, 81),
    success_wash: Color32::from_rgb(225, 240, 229),
    warning: Color32::from_rgb(135, 80, 18),
    warning_wash: Color32::from_rgb(250, 237, 208),
    error: Color32::from_rgb(157, 43, 63),
    error_wash: Color32::from_rgb(250, 229, 232),
    mark: Color32::from_rgb(255, 226, 153),
    paper: Color32::from_rgb(255, 253, 246),
    dock: Color32::from_rgb(234, 233, 222),
    focus: Color32::from_rgb(63, 103, 148),
    neutral_control: Color32::from_rgb(129, 133, 121),
    selection_fill: Color32::from_rgb(160, 127, 103),
    selection_ink: Color32::from_rgb(25, 30, 27),
};

const DARK: Colors = Colors {
    bg: Color32::from_rgb(29, 34, 31),
    card: Color32::from_rgb(37, 43, 39),
    ink: Color32::from_rgb(239, 235, 219),
    soft: Color32::from_rgb(189, 195, 179),
    line: Color32::from_rgb(67, 76, 68),
    accent: Color32::from_rgb(244, 176, 148),
    accent_wash: Color32::from_rgb(70, 48, 39),
    success: Color32::from_rgb(139, 210, 176),
    success_wash: Color32::from_rgb(32, 64, 51),
    warning: Color32::from_rgb(248, 202, 125),
    warning_wash: Color32::from_rgb(69, 54, 36),
    error: Color32::from_rgb(250, 161, 168),
    error_wash: Color32::from_rgb(74, 41, 49),
    mark: Color32::from_rgb(84, 62, 31),
    paper: Color32::from_rgb(40, 45, 38),
    dock: Color32::from_rgb(33, 39, 35),
    focus: Color32::from_rgb(155, 195, 246),
    neutral_control: Color32::from_rgb(122, 134, 123),
    selection_fill: Color32::from_rgb(150, 108, 89),
    selection_ink: Color32::WHITE,
};

pub(super) fn palette(theme: egui::Theme) -> &'static Colors {
    match theme {
        egui::Theme::Light => &LIGHT,
        egui::Theme::Dark => &DARK,
    }
}

pub(super) fn colors(ui: &egui::Ui) -> &'static Colors {
    palette(ui.ctx().theme())
}

pub const CHROME: Color32 = Color32::from_rgb(25, 46, 40);
pub const CHROME_EDGE: Color32 = Color32::from_rgb(42, 65, 52);
pub const ON_CHROME: Color32 = Color32::from_rgb(242, 243, 225);
pub const CHROME_MUTED: Color32 = Color32::from_rgb(178, 198, 180);

pub fn manuscript(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("manuscript".into()))
}

pub fn reduced_motion(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp(egui::Id::unique("studio-reduced-motion"))
            .unwrap_or(false)
    })
}

pub fn set_reduced_motion(ctx: &egui::Context, enabled: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("studio-reduced-motion"), enabled));
}

pub fn feedback(ctx: &egui::Context, id: egui::Id, target: bool, duration: f32) -> f32 {
    let time = if reduced_motion(ctx) { 0.0 } else { duration };
    ctx.animate_bool_with_time_and_easing(id, target, time, egui::emath::easing::cubic_in_out)
}

pub fn gradient(rect: egui::Rect, colors: [Color32; 4]) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

pub fn studio_mark(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(27.0, 27.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 7, ON_CHROME);
    let origin = rect.min.to_vec2();
    let point = |x, y| egui::pos2(x, y) + origin;
    for (y, width) in [(7.5, 13.0), (13.5, 10.0), (19.5, 13.0)] {
        let y = painter.round_to_pixel_center(rect.top() + y);
        painter.line_segment(
            [
                egui::pos2(rect.left() + 7.0, y),
                egui::pos2(rect.left() + 7.0 + width, y),
            ],
            Stroke::new(1.0, CHROME),
        );
    }
    painter.line_segment(
        [point(9.0, 21.0), point(21.0, 6.0)],
        Stroke::new(2.0, LIGHT.accent),
    );
}

pub fn chrome_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let ink = if selected { CHROME } else { ON_CHROME };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), ink);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(text.size().x + 20.0, 28.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let hover = feedback(ui.ctx(), response.id, response.hovered(), 0.14);
    let fill = if selected {
        ON_CHROME
    } else {
        CHROME_EDGE.lerp_to_gamma(Color32::from_rgb(66, 91, 71), hover)
    };
    ui.painter().rect_filled(rect, 7, fill);
    ui.painter()
        .galley(rect.center() - text.size() * 0.5, text, ink);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            9,
            Stroke::new(1.5, ON_CHROME),
            egui::StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn info_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let ink = colors(ui).accent;
    let icon = egui::Atom::paint(egui::Vec2::splat(12.0), move |ui, atom| {
        let center = atom.rect.center();
        let painter = ui.painter();
        let stroke = Stroke::new(1.15, ink);
        painter.circle_stroke(center, 5.1, stroke);
        painter.circle_filled(center - egui::vec2(0.0, 2.35), 0.7, ink);
        painter.line_segment(
            [
                center - egui::vec2(0.0, 0.30),
                center + egui::vec2(0.0, 2.6),
            ],
            stroke,
        );
    });
    ui.add(egui::Button::new((RichText::new(label).color(ink), icon)).gap(4.0))
}

pub struct Chapter<'a> {
    pub marker: &'a str,
    pub complete: bool,
    pub current: bool,
    pub warning: bool,
    pub reachable: bool,
}

pub fn chapter(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    subtitle: &str,
    Chapter {
        marker,
        complete,
        current,
        warning,
        reachable,
    }: Chapter<'_>,
) -> egui::Response {
    let colors = colors(ui);
    let sense = if reachable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 52.0), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Tab,
            reachable,
            current,
            format!("{label}, {subtitle}"),
        )
    });
    let p = ui.painter_at(rect);
    let hover = feedback(
        ui.ctx(),
        response.id.with("hover"),
        reachable && response.hovered(),
        0.14,
    );
    let active = feedback(ui.ctx(), response.id.with("current"), current, 0.19);
    let fill = CHROME.lerp_to_gamma(CHROME_EDGE, hover * 0.9);
    p.rect_filled(rect, 8, if current { colors.paper } else { fill });
    let rect_ink = if current {
        colors.ink
    } else if reachable {
        ON_CHROME
    } else {
        CHROME_MUTED
    };
    let metadata = if current { colors.soft } else { CHROME_MUTED };
    let marker_ink = if current { colors.accent } else { CHROME_MUTED };
    if complete && !current {
        let center = rect.left_top() + egui::vec2(14.0, 16.0);
        p.add(egui::Shape::line(
            vec![
                center + egui::vec2(-4.0, 0.0),
                center + egui::vec2(-1.2, 2.9),
                center + egui::vec2(4.2, -3.3),
            ],
            Stroke::new(1.35, marker_ink),
        ));
    } else {
        p.text(
            rect.left_top() + egui::vec2(8.0, 10.0),
            egui::Align2::LEFT_TOP,
            marker,
            FontId::monospace(10.5),
            marker_ink,
        );
    }
    p.text(
        rect.left_top() + egui::vec2(29.0, 7.0),
        egui::Align2::LEFT_TOP,
        label,
        FontId::proportional(14.0),
        rect_ink,
    );
    let subtitle_color = if warning {
        if current {
            colors.warning
        } else {
            Color32::from_rgb(255, 210, 133)
        }
    } else {
        metadata
    };
    p.text(
        rect.left_top() + egui::vec2(29.0, 27.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(12.0),
        subtitle_color,
    );
    if current {
        let y = p.round_to_pixel_center(rect.bottom() - 3.0);
        let half = (rect.width() * 0.5 - 9.0) * (0.55 + active * 0.45);
        p.line_segment(
            [
                egui::pos2(rect.center().x - half, y),
                egui::pos2(rect.center().x + half, y),
            ],
            Stroke::new(1.0, colors.accent),
        );
    }
    if response.has_focus() {
        p.rect_stroke(
            rect.shrink(2.0),
            7,
            Stroke::new(2.0, if current { colors.focus } else { ON_CHROME }),
            egui::StrokeKind::Inside,
        );
    }
    if reachable {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn visuals(theme: egui::Theme) -> egui::Visuals {
    let colors = palette(theme);
    let mut visuals = theme.default_visuals();
    visuals.panel_fill = colors.bg;
    visuals.window_fill = colors.card;
    visuals.faint_bg_color = colors.dock;
    visuals.extreme_bg_color = colors.paper;
    visuals.weak_text_color = Some(colors.soft);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.line);
    visuals.widgets.noninteractive.fg_stroke.color = colors.ink;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.neutral_control);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors.accent);
    visuals.widgets.active.bg_stroke = Stroke::new(2.0, colors.focus);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, colors.accent);
    visuals.selection.bg_fill = colors.selection_fill;
    visuals.selection.stroke = Stroke::new(1.0, colors.selection_ink);
    visuals.text_cursor.stroke.color = colors.focus;
    visuals.hyperlink_color = colors.accent;
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    for (widget, fill) in [
        (&mut visuals.widgets.inactive, colors.bg),
        (&mut visuals.widgets.hovered, colors.accent_wash),
        (&mut visuals.widgets.active, colors.accent_wash),
        (&mut visuals.widgets.open, colors.accent_wash),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.corner_radius = egui::CornerRadius::same(8);
        widget.fg_stroke.color = colors.ink;
    }
    visuals
}

/// System fonts that read well at length, with egui's fonts as fallback for symbols.
pub fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    defs.font_data.insert(
        "instrument".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "assets/InstrumentSans.ttf"
        ))),
    );
    defs.font_data.insert(
        "newsreader".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "assets/Newsreader.ttf"
        ))),
    );
    let mut body = vec!["instrument".to_owned()];
    for (name, path) in [
        ("sf", "/System/Library/Fonts/SFNS.ttf"),
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf"),
        (
            "noto",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ),
        ("dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data
                .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            body.push(name.to_owned());
            break;
        }
    }
    // Symbols such as ⌘ and ⓘ are missing from most text fonts.
    let mut symbols = Vec::new();
    for (name, path) in [
        ("apple-symbols", "/System/Library/Fonts/Apple Symbols.ttf"),
        (
            "arial-unicode",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        ),
        ("segoe-symbol", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
    ] {
        if body.iter().any(|loaded| loaded == name) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data
                .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            symbols.push(name.to_owned());
        }
    }
    if let Some(family) = defs.families.get_mut(&FontFamily::Proportional) {
        for (index, name) in body.iter().enumerate() {
            family.insert(index, name.clone());
        }
        family.extend(symbols.iter().cloned());
    }
    if let Some(family) = defs.families.get_mut(&FontFamily::Monospace) {
        family.extend(body);
        family.extend(symbols);
    }
    let mut manuscript = vec!["newsreader".to_owned()];
    manuscript.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families
        .insert(FontFamily::Name("manuscript".into()), manuscript);
    defs
}

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::System);
    ctx.options_mut(|options| {
        options.fallback_theme = egui::Theme::Light;
        options.zoom_with_keyboard = false;
    });
    ctx.set_visuals_of(egui::Theme::Light, visuals(egui::Theme::Light));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(egui::Theme::Dark));
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(11.0, 5.0);
        style.spacing.interact_size.y = 27.0;
        for (text_style, size) in [
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            if let Some(font) = style.text_styles.get_mut(&text_style) {
                font.size = size;
            }
        }
    });
}

pub fn visible_scrollbars(ui: &mut egui::Ui) {
    ui.style_mut().spacing.scroll = egui::style::ScrollStyle {
        foreground_color: true,
        ..egui::style::ScrollStyle::solid()
    };
}

pub(super) fn is_short_workspace(ui: &egui::Ui) -> bool {
    ui.ctx().content_rect().height() <= 340.0
}

pub(super) fn zoom_limit(unscaled_size: egui::Vec2) -> f32 {
    (unscaled_size / egui::Vec2::from(super::MIN_LAYOUT_SIZE))
        .min_elem()
        .clamp(1.0, 5.0)
}

pub fn zoom(ctx: &egui::Context) {
    use egui::gui_zoom::kb_shortcuts::{ZOOM_IN, ZOOM_IN_SECONDARY, ZOOM_OUT, ZOOM_RESET};
    let current = ctx.zoom_factor();
    let next = ctx.input_mut(|input| {
        if input.consume_shortcut(&ZOOM_RESET) {
            1.0
        } else if input.consume_shortcut(&ZOOM_IN) || input.consume_shortcut(&ZOOM_IN_SECONDARY) {
            ((current + 0.1) * 10.0).round() / 10.0
        } else if input.consume_shortcut(&ZOOM_OUT) {
            ((current - 0.1) * 10.0).round() / 10.0
        } else {
            current
        }
    });
    let next = next.clamp(0.2, zoom_limit(ctx.viewport_rect().size() * current));
    if (next - current).abs() > 0.001 {
        ctx.set_zoom_factor(next);
    }
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let colors = colors(ui);
    card_with(ui, colors.card, colors.line, add)
}

pub fn card_with<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    stroke: Color32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(16)
        .stroke(Stroke::new(1.0, stroke))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Columns lay out justified, which would stretch the gaps in wrapped text.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), add)
                .inner
        })
}

pub fn sheet<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let colors = colors(ui);
    egui::Frame::new()
        .fill(colors.paper)
        .corner_radius(12)
        .inner_margin(24)
        .stroke(Stroke::new(1.0, colors.line))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
}

pub fn title(ui: &mut egui::Ui, text: &str) {
    title_at(ui, text, 38.0);
}

pub(super) fn compact_title(ui: &mut egui::Ui, text: &str) {
    title_at(ui, text, 30.0);
}

fn title_at(ui: &mut egui::Ui, text: &str, size: f32) {
    let colors = colors(ui);
    let response = ui.label(RichText::new(text).font(manuscript(size)).color(colors.ink));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_level(1);
        node.set_label(text);
    });
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    heading_at(ui, text, 17.0, 2);
}

fn heading_at(ui: &mut egui::Ui, text: &str, points: f32, level: u8) {
    let colors = colors(ui);
    let response = ui.label(RichText::new(text).size(points).strong().color(colors.ink));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(text);
        node.set_level(usize::from(level));
    });
}

pub fn status(ui: &mut egui::Ui, text: impl Into<String>, ink: Color32, urgent: bool) {
    let text = text.into();
    let response = ui.add(egui::Label::new(RichText::new(&text).color(ink)).wrap());
    live_status(&response, text, urgent);
}

pub fn live_status(response: &egui::Response, text: impl Into<String>, urgent: bool) {
    let role = if urgent { Role::Alert } else { Role::Status };
    let live = if urgent {
        Live::Assertive
    } else {
        Live::Polite
    };
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(role);
        node.set_label(text);
        node.set_live(live);
        node.set_live_atomic();
    });
}

pub fn dialog<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    max_width: f32,
    content: impl FnOnce(&mut egui::Ui) -> T,
) -> egui::ModalResponse<T> {
    dialog_with_spotlight(ctx, id, title, max_width, None, content)
}

pub fn dialog_with_spotlight<T>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    max_width: f32,
    spotlight: Option<egui::Rect>,
    content: impl FnOnce(&mut egui::Ui) -> T,
) -> egui::ModalResponse<T> {
    let id = egui::Id::unique(("studio-dialog", id));
    let screen = ctx.content_rect();
    let area = egui::Modal::default_area(id).accessible_name(title);
    let modal = egui::Modal::new(id).area(area);
    let body = |ui: &mut egui::Ui| {
        let max_height = (screen.height() - 30.0).max(44.0);
        ui.set_width((screen.width() - 32.0).clamp(40.0, max_width));
        // The area defaults to its previous height. Let a longer result set grow up to the viewport limit.
        ui.set_max_height(max_height);
        visible_scrollbars(ui);
        egui::ScrollArea::vertical()
            .animated(false)
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                heading(ui, title);
                let result = content(ui);
                ui.add_space(8.0);
                follow_focus(ui);
                result
            })
            .inner
    };
    let modal = if let Some(target) = spotlight.filter(|target| target.intersects(screen)) {
        modal
            .backdrop_color(Color32::TRANSPARENT)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let target = target.intersect(screen);
                let painter = ctx.layer_painter(ui.layer_id());
                let dim = Color32::from_black_alpha(120);
                for rect in [
                    egui::Rect::from_min_max(screen.min, egui::pos2(screen.max.x, target.min.y)),
                    egui::Rect::from_min_max(egui::pos2(screen.min.x, target.max.y), screen.max),
                    egui::Rect::from_min_max(
                        egui::pos2(screen.min.x, target.min.y),
                        egui::pos2(target.min.x, target.max.y),
                    ),
                    egui::Rect::from_min_max(
                        egui::pos2(target.max.x, target.min.y),
                        egui::pos2(screen.max.x, target.max.y),
                    ),
                ] {
                    painter.rect_filled(rect, 0, dim);
                }
                painter.rect_stroke(
                    target.shrink(2.0),
                    12,
                    Stroke::new(3.0, Color32::from_rgb(255, 196, 60)),
                    egui::StrokeKind::Inside,
                );
                egui::Frame::popup(ui.style()).show(ui, body).inner
            })
    } else {
        modal.show(ctx, body)
    };
    ctx.accesskit_node_builder(id, |node| node.set_modal());
    modal
}

/// Keep a newly focused control in view without overriding subsequent manual scrolling.
pub fn follow_focus(ui: &egui::Ui) {
    let clip = ui.clip_rect();
    let owns_scroll = ui.min_rect().height() > clip.height();
    if owns_scroll && ui.is_enabled() {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(Role::ScrollView);
            node.add_action(egui::accesskit::Action::ScrollUp);
            node.add_action(egui::accesskit::Action::ScrollDown);
        });
    }
    let Some(id) = ui.memory(|mem| mem.focused()) else {
        return;
    };
    let Some(response) = ui.ctx().read_response(id) else {
        return;
    };
    if response.layer_id != ui.layer_id() || !ui.min_rect().contains(response.rect.center()) {
        return;
    }
    if owns_scroll
        && ui.is_enabled()
        && egui::TextEdit::load_state(ui.ctx(), id).is_none()
        && !egui::Popup::is_any_open(ui.ctx())
    {
        let page = (clip.height() - 24.0).max(24.0);
        let delta = ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
                -page
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
                page
            } else {
                0.0
            }
        });
        if delta != 0.0 {
            ui.scroll_with_delta_animation(
                egui::vec2(0.0, delta),
                egui::style::ScrollAnimation::none(),
            );
            return;
        }
    }
    let focused = (id, clip.top(), clip.bottom());
    let previous = ui.scope_id().with("last-focused");
    let changed = ui.data_mut(|data| {
        let old = data.get_temp::<(egui::Id, f32, f32)>(previous);
        data.insert_temp(previous, focused);
        old != Some(focused)
    });
    if changed && !clip.contains_rect(response.rect) {
        let rect = response.rect;
        let gap = ui.spacing().item_spacing.y;
        let delta = if rect.height() >= clip.height() || rect.top() < clip.top() {
            clip.top() - rect.top() + gap
        } else {
            clip.bottom() - rect.bottom() - gap
        };
        ui.scroll_with_delta_animation(
            egui::vec2(0.0, delta),
            egui::style::ScrollAnimation::none(),
        );
    }
}

/// Fill as many columns as each card can use at this window width.
pub fn columns(
    ui: &mut egui::Ui,
    group: &'static str,
    count: usize,
    max_columns: usize,
    min_width: f32,
    mut cell: impl FnMut(&mut egui::Ui, usize),
) {
    let gap = ui.spacing().item_spacing.x;
    let columns =
        (((ui.available_width() + gap) / (min_width + gap)) as usize).clamp(1, max_columns);
    let group = egui::Id::unique(("studio-cards", group));
    let mut render = |ui: &mut egui::Ui, index| {
        ui.scope_builder(
            egui::UiBuilder::new()
                .scope_id(group.with(index))
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| cell(ui, index),
        );
    };
    for start in (0..count).step_by(columns) {
        let cells = columns.min(count - start);
        if cells == 1 {
            render(ui, start);
        } else {
            ui.columns(cells, |row| {
                for (offset, column) in row.iter_mut().enumerate() {
                    render(column, start + offset);
                }
            });
        }
        ui.add_space(6.0);
    }
}

pub fn checkbox(ui: &mut egui::Ui, checked: &mut bool, text: &str) -> egui::Response {
    let colors = colors(ui);
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, colors.soft);
        ui.checkbox(checked, text)
    })
    .inner
}

pub fn caption(ui: &mut egui::Ui, text: impl Into<String>) {
    let colors = colors(ui);
    ui.add(egui::Label::new(RichText::new(text).color(colors.soft)).wrap());
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).small().weak()
}

pub fn eyebrow(ui: &mut egui::Ui, text: &str) {
    let colors = colors(ui);
    ui.label(
        RichText::new(text)
            .monospace()
            .size(11.5)
            .color(colors.soft),
    );
}

fn primary_ink(theme: egui::Theme) -> Color32 {
    match theme {
        egui::Theme::Light => Color32::WHITE,
        egui::Theme::Dark => DARK.bg,
    }
}

fn primary_surface(fill: Color32, colors: &Colors, hover: f32, pressed: f32) -> Color32 {
    fill.lerp_to_gamma(colors.ink, hover * 0.12 + pressed * 0.17)
}

pub fn primary<'a>(text: &'a str, fill: Color32) -> impl egui::Widget + 'a {
    move |ui: &mut egui::Ui| {
        let colors = colors(ui);
        let ink = primary_ink(ui.ctx().theme());
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(15.0), ink);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(galley.size().x + 32.0, 38.0),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
        if ui.is_rect_visible(rect) {
            let hover = feedback(ui.ctx(), response.id, response.hovered(), 0.14);
            let pressed = feedback(
                ui.ctx(),
                response.id.with("press"),
                response.is_pointer_button_down_on(),
                0.09,
            );
            let surface = primary_surface(fill, colors, hover, pressed);
            ui.painter().rect_filled(rect, 8, surface);
            let shift = if reduced_motion(ui.ctx()) {
                0.0
            } else {
                pressed
            };
            let pos = rect.center() - galley.size() * 0.5 + egui::vec2(0.0, shift);
            ui.painter().galley(pos, galley, ink);
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    10,
                    Stroke::new(2.0, colors.focus),
                    egui::StrokeKind::Outside,
                );
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

pub fn chip(ui: &mut egui::Ui, text: impl Into<String>, fill: Color32, ink: Color32) {
    let text = text.into();
    // A frame cannot tell a wrapping row its size in advance, so measure it here.
    if ui.layout().main_wrap {
        let width = egui::WidgetText::from(RichText::new(&text).small())
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Small,
            )
            .size()
            .x
            + 16.0;
        // In a wrapping row, available_width() is the full width; this is what is left.
        let left = ui.available_size_before_wrap().x;
        if width > left && left < ui.max_rect().width() - 1.0 {
            ui.end_row();
        }
    }
    egui::Frame::new()
        .fill(fill)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).small().color(ink)).wrap());
        });
}

/// A stable color for each writer spec, so the same helper looks the same everywhere.
pub fn writer_color(spec: &str) -> Color32 {
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(88, 86, 214),
        Color32::from_rgb(232, 112, 56),
        Color32::from_rgb(16, 150, 140),
        Color32::from_rgb(214, 70, 140),
        Color32::from_rgb(60, 130, 230),
        Color32::from_rgb(150, 110, 40),
        Color32::from_rgb(120, 160, 40),
        Color32::from_rgb(140, 80, 200),
    ];
    let hash = spec.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    PALETTE[hash as usize % PALETTE.len()]
}

pub fn money(value: f64) -> String {
    if value <= 0.0 {
        "$0.00".into()
    } else if value < 0.01 {
        format!("${value:.4}")
    } else {
        format!("${value:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_colors_are_stable() {
        assert_eq!(writer_color("groq:a"), writer_color("groq:a"));
        assert_eq!(money(0.0), "$0.00");
        assert_eq!(money(0.004), "$0.0040");
        assert_eq!(money(1.234), "$1.23");
    }

    #[test]
    fn semantic_colors_meet_contrast_in_both_appearances() {
        fn luminance(color: Color32) -> f64 {
            [color.r(), color.g(), color.b()]
                .into_iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(channel, weight)| {
                    let srgb = f64::from(channel) / 255.0;
                    weight
                        * if srgb <= 0.04045 {
                            srgb / 12.92
                        } else {
                            ((srgb + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum()
        }

        fn verify(ink: Color32, fill: Color32, minimum: f64) {
            let (a, b) = (luminance(ink), luminance(fill));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(
                ratio >= minimum,
                "{ink:?} on {fill:?} = {ratio:.2} (minimum {minimum})"
            );
        }

        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let colors = palette(theme);
            let visuals = visuals(theme);
            for surface in [
                colors.bg,
                colors.card,
                colors.paper,
                colors.dock,
                colors.accent_wash,
            ] {
                for ink in [
                    colors.ink,
                    colors.soft,
                    colors.accent,
                    colors.success,
                    colors.warning,
                    colors.error,
                ] {
                    verify(ink, surface, 4.5);
                }
                verify(colors.focus, surface, 3.0);
                verify(colors.neutral_control, surface, 3.0);
            }
            for surface in [colors.bg, colors.card, colors.paper, colors.dock] {
                verify(visuals.selection.bg_fill, surface, 3.0);
                verify(visuals.selection.stroke.color, surface, 3.0);
            }
            for (ink, surface) in [
                (colors.success, colors.success_wash),
                (colors.warning, colors.warning_wash),
                (colors.error, colors.error_wash),
                (colors.ink, colors.mark),
                (colors.warning, colors.mark),
                (visuals.selection.stroke.color, visuals.selection.bg_fill),
                (CHROME, ON_CHROME),
                (ON_CHROME, CHROME_EDGE),
                (CHROME_MUTED, CHROME_EDGE),
            ] {
                verify(ink, surface, 4.5);
            }
            for widget in [
                visuals.widgets.inactive,
                visuals.widgets.hovered,
                visuals.widgets.active,
                visuals.widgets.open,
            ] {
                for ink in [colors.ink, colors.accent, colors.error] {
                    verify(ink, widget.weak_bg_fill, 4.5);
                }
                verify(widget.bg_stroke.color, widget.weak_bg_fill, 3.0);
            }
            for fill in [colors.accent, colors.success, colors.error] {
                for (hover, pressed) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
                    verify(
                        primary_ink(theme),
                        primary_surface(fill, colors, hover, pressed),
                        4.5,
                    );
                }
            }
        }
    }
}
