//! PROTOTYPE — small pieces every variant reuses (text diff rendering, the
//! model picker list, the actions list). Each variant frames them its own way.

use crate::state::*;
use eframe::egui::{self, Color32, FontId, Stroke, text::LayoutJob, TextFormat};

pub fn diff_job(old: &str, new: &str, font: FontId, base: Color32, add: Color32, del: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (k, chunk) in word_diff(old, new) {
        let mut f = TextFormat { font_id: font.clone(), color: base, ..Default::default() };
        match k {
            DiffKind::Same => {}
            DiffKind::Added => {
                f.color = add;
                f.underline = Stroke::new(1.5, add);
            }
            DiffKind::Removed => {
                f.color = del;
                f.strikethrough = Stroke::new(1.2, del);
            }
        }
        job.append(&chunk, 0.0, f.clone());
        job.append(" ", 0.0, TextFormat { font_id: font.clone(), ..Default::default() });
    }
    job
}

pub fn plain_job(text: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, TextFormat { font_id: font, color, ..Default::default() });
    job
}

/// The text a unit shows in the current view.
pub fn unit_job(st: &State, u: &Unit, font: FontId, base: Color32, add: Color32, del: Color32) -> LayoutJob {
    if u.frozen {
        return plain_job(u.best(), FontId::monospace(font.size * 0.85), base);
    }
    match st.view {
        TextView::FromInput => diff_job(u.original(), u.best(), font, base, add, del),
        TextView::FromLast => diff_job(u.previous(), u.best(), font, base, add, del),
        TextView::Clean => plain_job(u.best(), font, base),
    }
}

/// The text of one try against its parent.
pub fn try_job(st: &State, t: &Try, font: FontId, base: Color32, add: Color32, del: Color32) -> LayoutJob {
    let u = &st.units[t.unit];
    let parent_level = t.parent.map(|p| st.tries[p].text_level).unwrap_or(0);
    let lvl = if t.improved { t.text_level } else { (parent_level + 1).min(u.versions.len() - 1) };
    diff_job(&u.versions[parent_level], &u.versions[lvl], font, base, add, del)
}

pub fn ending_color(e: Ending) -> Color32 {
    match e {
        Ending::WriterError => Color32::from_rgb(150, 150, 160),
        Ending::Gates => Color32::from_rgb(230, 110, 80),
        Ending::Duplicate => Color32::from_rgb(120, 125, 140),
        Ending::Screened => Color32::from_rgb(235, 170, 60),
        Ending::Meaning => Color32::from_rgb(190, 110, 230),
        Ending::Scored => Color32::from_rgb(90, 200, 130),
        Ending::NoVariant => Color32::from_rgb(110, 110, 120),
    }
}

pub fn stage_color(s: Stage) -> Color32 {
    match s {
        Stage::Done(e) => ending_color(e),
        _ => Color32::from_rgb(90, 160, 240),
    }
}

pub fn provider_color(p: &str) -> Color32 {
    match p {
        "groq" => Color32::from_rgb(245, 120, 60),
        "openrouter" => Color32::from_rgb(110, 140, 250),
        "cerebras" => Color32::from_rgb(240, 90, 150),
        "together" => Color32::from_rgb(60, 200, 200),
        "ollama" => Color32::from_rgb(200, 200, 200),
        _ => Color32::from_rgb(220, 180, 90),
    }
}

#[derive(Default)]
pub struct PickerState {
    pub open: bool,
    pub filter: String,
    pub provider: usize,
    pub marked: Vec<usize>,
    pub for_fallback: bool,
}

/// The model list with filter and provider choice. Returns true when it should close.
pub fn picker_body(ui: &mut egui::Ui, st: &mut State, ps: &mut PickerState) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut ps.filter).hint_text("Type part of a model name").desired_width(260.0));
        egui::ComboBox::from_id_salt("picker-provider")
            .selected_text(format!("Provider: {}", PROVIDERS[ps.provider]))
            .show_ui(ui, |ui| {
                for (i, p) in PROVIDERS.iter().enumerate() {
                    ui.selectable_value(&mut ps.provider, i, *p);
                }
            });
    });
    ui.add_space(6.0);
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        egui::Grid::new("picker-grid").striped(true).num_columns(5).spacing([14.0, 6.0]).show(ui, |ui| {
            ui.strong("");
            ui.strong("Model");
            ui.strong("Provider");
            ui.strong("Context");
            ui.strong("$ / M in / out");
            ui.end_row();
            for (i, m) in CATALOG.iter().enumerate() {
                if ps.provider != 0 && m.provider != PROVIDERS[ps.provider] {
                    continue;
                }
                if !ps.filter.is_empty() && !m.model.to_lowercase().contains(&ps.filter.to_lowercase()) {
                    continue;
                }
                let mut marked = ps.marked.contains(&i);
                if ui.checkbox(&mut marked, "").changed() {
                    if marked { ps.marked.push(i) } else { ps.marked.retain(|x| *x != i) }
                }
                let on_team = st.writers.iter().any(|w| w.model == m.model);
                let label = if on_team { format!("● {}", m.model) } else { m.model.to_string() };
                if ui.selectable_label(marked, label).double_clicked() {
                    ps.marked = vec![i];
                    close = true;
                }
                ui.label(m.provider);
                ui.label(m.context);
                ui.label(m.price.unwrap_or("no listed price"));
                ui.end_row();
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let n = ps.marked.len();
        let verb = if ps.for_fallback { "Set fallback" } else { "Add" };
        if ui.add_enabled(n > 0, egui::Button::new(format!("{verb} {n} marked  (Ctrl+S)"))).clicked() {
            close = true;
        }
        if ui.button("Cancel  (Esc)").clicked() {
            ps.marked.clear();
            close = true;
        }
        ui.weak("● already on the team · double-click adds one");
    });
    if close {
        for i in ps.marked.drain(..) {
            if ps.for_fallback {
                st.fallback = Some(Writer::new(CATALOG[i].model, CATALOG[i].price));
            } else {
                st.add_writer(&CATALOG[i]);
            }
        }
        ps.open = false;
    }
    close
}

/// Filterable action list. Returns the chosen action, if any.
pub fn palette_body(ui: &mut egui::Ui, query: &mut String) -> Option<ActionId> {
    let r = ui.add(egui::TextEdit::singleline(query).hint_text("Find an action by name or key").desired_width(f32::INFINITY));
    r.request_focus();
    let q = query.to_lowercase();
    let mut chosen = None;
    let matches: Vec<&Action> = ACTIONS
        .iter()
        .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q) || a.key.to_lowercase().contains(&q))
        .collect();
    for a in &matches {
        ui.horizontal(|ui| {
            if ui.selectable_label(false, a.name).clicked() {
                chosen = Some(a.id);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.weak(a.key));
        });
    }
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        chosen = matches.first().map(|a| a.id);
    }
    chosen
}

pub fn fmt_cost(c: f32) -> String {
    format!("${c:.4}")
}

pub fn fmt_time(t: f32) -> String {
    format!("{:02}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32)
}

/// Shortcuts that mean the same thing in every variant.
pub fn global_keys(ctx: &egui::Context, st: &mut State) -> Option<ActionId> {
    use egui::{Key, Modifiers};
    let mut out = None;
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::COMMAND, Key::R) {
            out = Some(ActionId::StartRun);
        } else if i.consume_key(Modifiers::COMMAND, Key::N) {
            out = Some(ActionId::AddWriter);
        } else if i.consume_key(Modifiers::COMMAND, Key::T) {
            out = Some(ActionId::TestTeam);
        } else if i.consume_key(Modifiers::NONE, Key::F1) {
            out = Some(ActionId::Help);
        } else if i.consume_key(Modifiers::NONE, Key::F8) {
            out = Some(ActionId::WritingDesk);
        }
    });
    if !ctx.egui_wants_keyboard_input() && st.phase != Phase::Setup {
        ctx.input(|i| {
            if i.key_pressed(Key::S) { out = Some(ActionId::StopAfterRound) }
            if i.key_pressed(Key::X) { out = Some(ActionId::StopNow) }
            if i.key_pressed(Key::V) { out = Some(ActionId::ToggleView) }
            if st.phase == Phase::Result {
                if i.key_pressed(Key::C) { out = Some(ActionId::Copy) }
                if i.key_pressed(Key::W) { out = Some(ActionId::Save) }
                if i.key_pressed(Key::U) { out = Some(ActionId::Reuse) }
                if i.key_pressed(Key::B) { out = Some(ActionId::BackToSetup) }
            }
        });
    }
    out
}

/// Whether the command palette shortcut (Cmd+K or F2) was pressed this frame.
pub fn palette_key(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K) || i.consume_key(egui::Modifiers::NONE, egui::Key::F2))
}

// ---------------------------------------------------------------------------
// Plain-language layer for beginners (used by the round-2 variants)

/// Beginner name and one-line meaning for each parameter id.
pub fn plain_check(id: &str) -> (&'static str, &'static str) {
    match id {
        "rule_of_three" => ("No padded lists of three", "Lists like 'fast, simple, and powerful' where one or two words would do."),
        "list_overuse" => ("Reasoning kept as sentences", "Connected ideas aren't chopped into bullet points."),
        "paragraph_uniformity" => ("Paragraphs not cookie-cutter", "Paragraphs don't all follow the same template."),
        "opener_repetition" => ("Varied sentence starts", "Sentences don't keep opening the same way."),
        "bold_leadin" => ("No decorative bold labels", "No 'Key point:' in bold before every paragraph."),
        "bold_emphasis" => ("Bold used sparingly", "Bold only where it truly helps."),
        "heading_style" => ("Plain, fitting headings", "Headings are simple and sized to the text."),
        "format_mismatch" => ("Layout fits the kind of text", "An email reads like an email, not a slide deck."),
        "stock" => ("No buzzwords", "Words like 'seamless', 'robust', 'landscape' replaced by specific ones."),
        "plain" => ("Plain, precise words", "Simple words where fancy ones add nothing."),
        "copula_avoid" => ("Simple 'is' and 'has'", "Says 'is' instead of 'serves as' or 'stands as'."),
        "participle" => ("No empty trailing phrases", "No '…, highlighting its importance' tacked on the end."),
        "both_sides" => ("No fake balance", "Doesn't add 'on the other hand' when there is no other hand."),
        "challenges_formula" => ("No 'challenges remain, but…' formula", "Skips the stock 'despite challenges, the future is bright'."),
        "enumeration_scaffold" => ("No 'not only… but also' scaffolding", "Points made directly, without list frames."),
        "transition_overuse" => ("Transitions with a purpose", "Fewer 'Moreover', 'Furthermore', 'Ultimately'."),
        "urgency_frame" => ("No manufactured urgency", "No 'in today's fast-paced world, it's never been more important'."),
        "reader_address" => ("No scripted 'you' talk", "No 'Have you ever wondered…?' openers."),
        "positive_skew" => ("Balanced, not salesy", "Problems are not glossed over with cheerfulness."),
        "generic_content" => ("No filler statements", "Every sentence says something a reader could check."),
        "chatbot" => ("No chatbot leftovers", "No 'Certainly! Here is…' or 'I hope this helps'."),
        "ai_disclosure" => ("No AI disclaimers", "No 'As an AI language model…'."),
        "meta" => ("No pointless signposting", "No 'It's important to note that…'."),
        "throat" => ("Gets to the point", "Starts with the point, not with scene-setting."),
        "closer" => ("Useful ending", "Ends on substance, not an upbeat moral."),
        "section_summary" => ("No needless recaps", "No 'In summary…' repeating what was just said."),
        "paragraph_wrapup" => ("No wrap-up lines", "Paragraphs don't end with a tidy moral."),
        "puffery" => ("No overblown claims", "No 'revolutionary', 'game-changing' without proof."),
        "pep" => ("Calm, fitting tone", "No forced excitement or exclamation marks."),
        "voice" => ("Consistent voice", "Sounds like one person wrote it."),
        "faithful" => ("Meaning kept", "Every fact, number, condition and source from your text is still there."),
        _ => ("Check", ""),
    }
}

pub fn plain_group(g: &str) -> &'static str {
    match g {
        "structure" => "Structure",
        "format" => "Formatting",
        "lexical" => "Word choice",
        "rhetoric" => "Tone & argument",
        "style" => "Style",
        "meaning" => "Meaning",
        _ => "Other",
    }
}

/// Where an attempt stopped, in words a non-coder understands.
pub fn plain_ending(e: Ending) -> &'static str {
    match e {
        Ending::WriterError => "the helper couldn't answer",
        Ending::Gates => "it changed something that must stay exact (a number or code)",
        Ending::Duplicate => "it didn't really change anything",
        Ending::Screened => "a quick check found the problem was still there",
        Ending::Meaning => "it changed what your text means",
        Ending::Scored => "it passed the safety checks and was scored",
        Ending::NoVariant => "there was nothing to suggest",
    }
}

pub fn plain_stage(s: Stage) -> &'static str {
    match s {
        Stage::Writing => "writing a new version",
        Stage::Gates => "checking numbers and code are untouched",
        Stage::Screen => "quick check",
        Stage::Audit => "checking the meaning is the same",
        Stage::Scoring => "scoring all 31 checks",
        Stage::Done(e) => plain_ending(e),
    }
}

/// Phrases in the sample draft that the checks would flag, with a plain reason.
pub const TELLS: &[(&str, &str, &str)] = &[
    ("In today's fast-paced digital landscape", "Scene-setting opener", "Delays the point. Readers skip it."),
    ("a myriad of challenges", "Buzzword", "Vague and grand. Say which challenges, or just 'many'."),
    ("comprehensive", "Buzzword", "Claims a lot, shows nothing."),
    ("seamless, robust, and intuitive", "Padded list of three", "Three vague words where none adds a fact."),
    ("empowers every stakeholder", "Buzzword", "Corporate filler. Who does what, exactly?"),
    ("It's important to note that", "Filler signpost", "If it's important, just say it."),
    ("Not only does it save time, but it also", "'Not only… but also' frame", "A formula that makes points sound bigger."),
    ("fosters a culture of innovation", "Overblown claim", "Unsupported and generic."),
    ("Of course, challenges remain.", "'Challenges remain' formula", "A stock move before a cheerful ending."),
    ("committed to excellence", "Buzzword", "Says nothing a reader can check."),
    ("Ultimately, the future of reporting is bright", "Upbeat moral", "An ending that adds no information."),
    ("we're excited to embark on this journey together!", "Forced cheer", "Exclamation and 'journey' make it sound like an ad."),
];

/// Text with flagged phrases highlighted.
pub fn tell_job(text: &str, font: FontId, base: Color32, mark: Color32) -> LayoutJob {
    let mut spans: Vec<(usize, usize)> = TELLS.iter().filter_map(|(p, _, _)| text.find(p).map(|i| (i, i + p.len()))).collect();
    spans.sort();
    let mut job = LayoutJob::default();
    let mut at = 0;
    for (s, e) in spans {
        if s < at {
            continue;
        }
        job.append(&text[at..s], 0.0, TextFormat { font_id: font.clone(), color: base, ..Default::default() });
        job.append(&text[s..e], 0.0, TextFormat { font_id: font.clone(), color: base, background: mark, underline: Stroke::new(1.5, base.gamma_multiply(0.4)), ..Default::default() });
        at = e;
    }
    job.append(&text[at..], 0.0, TextFormat { font_id: font, color: base, ..Default::default() });
    job
}

pub fn tells_in(text: &str) -> Vec<&'static (&'static str, &'static str, &'static str)> {
    TELLS.iter().filter(|t| text.contains(t.0)).collect()
}

/// Friendly tag for a catalog model, from its price.
pub fn model_tag(m: &CatalogModel) -> &'static str {
    match m.price {
        None => "price unknown",
        Some("free") => "free, runs on your computer",
        Some("plan") => "included in your plan",
        Some(p) if p.starts_with("$0.0") => "very cheap, quick",
        Some(p) if p.starts_with("$0.1") => "cheap, good all-rounder",
        Some(_) => "pricier, stronger",
    }
}
