//! Exercise the real Studio frame and its native AccessKit output without a window.

use super::{
    Studio,
    picker::Picker,
    prepare,
    run::{Event as RunEvent, Run},
    studio::Severity,
    theme,
};
use crate::{
    api::{RunProgress, RunResult, RunStatus},
    engine::{Candidate, RunState},
    providers::{Member, ModelInfo, PROVIDERS},
    runner,
};
use eframe::egui::{
    self, Event, Key, Modifiers,
    accesskit::{self, Node, NodeId, Role, TreeUpdate},
};
use serde_json::json;

struct Headless {
    ctx: egui::Context,
    studio: Studio,
    size: [f32; 2],
    system_theme: Option<egui::Theme>,
}

impl Headless {
    fn new(size: [f32; 2], first_launch: bool) -> Self {
        let ctx = egui::Context::default();
        prepare(&ctx);
        ctx.enable_accesskit();
        let settings = if first_launch {
            json!({})
        } else {
            let members = ["groq:first-fixture", "groq:second-fixture"]
                .map(|spec| Member::from_spec(spec).with_price(Some(0.1), Some(0.2), false));
            runner::editing_settings(&members, None)
        };
        Self {
            ctx,
            studio: Studio::new(&settings),
            size,
            system_theme: None,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> TreeUpdate {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                self.size.into(),
            )),
            events,
            system_theme: self.system_theme,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| self.studio.ui(ui));
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }

    fn settled(&mut self) -> TreeUpdate {
        self.frame(vec![]);
        self.frame(vec![])
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> TreeUpdate {
        self.frame(vec![
            Event::ModifiersChanged(modifiers),
            Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ]);
        self.frame(vec![
            Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers,
            },
            Event::ModifiersChanged(Modifiers::NONE),
        ])
    }

    fn act(&mut self, id: NodeId, action: accesskit::Action) -> TreeUpdate {
        self.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id,
                data: None,
            },
        )]);
        self.settled()
    }

    fn use_fixture(&mut self, finished: bool) {
        let text = "A sturdy fixture keeps collaboration simple.";
        let source = "A robust fixture keeps collaboration simple.";
        let state = RunState::new(json!({}), None, source);
        {
            let mut snapshot = state.lock();
            snapshot.status = if finished { "done" } else { "running" }.into();
            snapshot.phase = if finished { "done" } else { "round 1" }.into();
            snapshot.outcome_code = if finished { "PASS" } else { "" }.into();
            snapshot.text = text.into();
            snapshot.iteration = 1;
            snapshot.scores.insert("stock".into(), 0.1);
            snapshot.baseline.insert("stock".into(), 0.4);
            snapshot.units = vec![json!({
                "name": "part 1", "text": text, "source": source, "scores": {"stock": 0.1},
                "n_fail": 1, "passed": false, "done": false, "why": ""
            })];
            let mut candidate =
                Candidate::new(1, "", "groq:synthetic-writer", "plain words", 0, "part 1");
            candidate.reached = "faithful?".into();
            candidate.status = if finished { "scored" } else { "faithful?" }.into();
            candidate.text = text.into();
            if finished {
                snapshot.accepted_attempts.total = 1;
                snapshot
                    .accepted_attempts
                    .keys
                    .push(crate::engine::AttemptKey {
                        round: 1,
                        candidate: candidate.k,
                    });
            }
            snapshot.cands = vec![candidate];
        }
        let status = RunEvent::Status(Box::new(RunStatus {
            snapshot: RunProgress::read(&state),
            running: !finished,
            run_folder: std::env::temp_dir(),
        }));
        let result = finished.then(|| {
            RunEvent::Finished(RunResult {
                text: text.into(),
                error: None,
            })
        });
        self.studio.run = Some(Run::fixture(std::iter::once(status).chain(result)));
        self.settled();
    }
}

fn find<'a>(tree: &'a TreeUpdate, role: Role, label: &str) -> (NodeId, &'a Node) {
    tree.nodes
        .iter()
        .find(|(_, node)| matches_node(node, role, label))
        .map(|(id, node)| (*id, node))
        .unwrap_or_else(|| {
            panic!(
                "Missing {role:?} {label:?}. Nodes: {:?}",
                tree.nodes
                    .iter()
                    .filter_map(|(_, n)| n.label())
                    .collect::<Vec<_>>()
            )
        })
}

fn matches_node(node: &Node, role: Role, label: &str) -> bool {
    node.role() == role
        && node
            .label()
            .or(node.value())
            .is_some_and(|text| text.contains(label))
}

fn focus(tree: &TreeUpdate) -> &Node {
    &tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .expect("focus is present in tree")
        .1
}

fn within_width(node: &Node, width: f32) {
    let bounds = node.bounds().unwrap();
    assert!(
        bounds.x0 >= -0.5 && bounds.x1 <= f64::from(width) + 0.5,
        "{:?} {bounds:?} exceeds {width}",
        node.label()
    );
}

#[test]
fn first_launch_tour_is_modal_and_completes_at_narrow_width() {
    let mut h = Headless::new([320.0, 450.0], true);
    let tree = h.settled();
    assert!(find(&tree, Role::Dialog, "Your journey").1.is_modal());
    assert!(matches_node(focus(&tree), Role::Button, "Next"));
    h.key(Key::Num2, Modifiers::COMMAND);
    assert_eq!(h.studio.stage, 0);
    for step in 1..=5 {
        let tree = h.settled();
        assert!(
            find(&tree, Role::Status, &format!("Tour · {step} of 5"))
                .1
                .bounds()
                .is_some()
        );
        within_width(focus(&tree), 320.0);
        h.key(Key::Enter, Modifiers::NONE);
    }
    let tree = h.settled();
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Dialog)
    );
    assert!(matches_node(
        focus(&tree),
        Role::MultilineTextInput,
        "Draft text"
    ));
}

#[test]
fn narrow_tour_skip_is_keyboard_reachable() {
    let mut h = Headless::new([320.0, 450.0], true);
    h.settled();
    let tree = h.key(Key::Tab, Modifiers::NONE);
    let node = focus(&tree);
    assert!(matches_node(node, Role::Button, "Skip the tour"));
    within_width(node, 320.0);
    h.key(Key::Space, Modifiers::NONE);
    assert!(h.studio.tour.is_none());
}

#[test]
fn helper_test_button_announces_the_potential_provider_charge() {
    let mut h = Headless::new([760.0, 590.0], false);
    h.studio.stage = 1;
    let tree = h.settled();
    let (_, button) = find(&tree, Role::Button, "Test my helpers");
    let (disclosure, label) = find(&tree, Role::Label, "Providers may charge for tests.");
    assert_eq!(button.described_by(), &[disclosure]);
    within_width(label, 760.0);
}

#[test]
fn command_dialog_keeps_tabbing_and_rejects_background_actions() {
    let mut h = Headless::new([1480.0, 940.0], false);
    let tree = h.settled();
    let (draft, _) = find(&tree, Role::MultilineTextInput, "Draft text");
    let (helpers, _) = find(&tree, Role::Tab, "Your helpers");
    assert_eq!(h.act(draft, accesskit::Action::Focus).focus, draft);
    let tree = h.key(Key::K, Modifiers::COMMAND);
    assert!(find(&tree, Role::Dialog, "Find an action").1.is_modal());
    assert!(matches_node(
        focus(&tree),
        Role::TextInput,
        "Search commands"
    ));
    h.act(helpers, accesskit::Action::Click);
    h.key(Key::Num2, Modifiers::COMMAND);
    assert_eq!(h.studio.stage, 0);
    let tree = h.key(Key::Tab, Modifiers::NONE);
    assert!(matches_node(focus(&tree), Role::Button, "Open a text file"));
    let tree = h.key(Key::Tab, Modifiers::SHIFT);
    assert!(matches_node(
        focus(&tree),
        Role::TextInput,
        "Search commands"
    ));
    h.key(Key::Escape, Modifiers::NONE);
    let tree = h.settled();
    assert_eq!(tree.focus, draft, "restored focus: {:?}", focus(&tree));
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Dialog)
    );
}

#[test]
fn picker_names_model_controls_and_pages_to_the_end() {
    let mut h = Headless::new([320.0, 370.0], false);
    let models = (0..14)
        .map(|i| {
            let mut model = ModelInfo::new(
                PROVIDERS[0].id,
                format!("fixture/model-{i:02}-{}", "long".repeat(20)),
            );
            model.name = "Shared model name".into();
            model
        })
        .collect();
    h.studio.picker = Some(Picker::fixture(false, models));
    let tree = h.settled();
    assert!(matches_node(
        focus(&tree),
        Role::TextInput,
        "Model name or ID"
    ));
    find(&tree, Role::Status, "Models 1 to 12 of 14");
    let (id, _) = find(&tree, Role::Button, "Next models");
    let tree = h.act(id, accesskit::Action::Click);
    find(&tree, Role::Status, "Models 13 to 14 of 14");
    let (id, model) = find(&tree, Role::CheckBox, "fixture/model-13");
    within_width(model, 320.0);
    let tree = h.act(id, accesskit::Action::Click);
    assert_eq!(
        find(&tree, Role::CheckBox, "fixture/model-13").1.toggled(),
        Some(accesskit::Toggled::True)
    );
    find(&tree, Role::Button, "Add 1 helper");
}

#[test]
fn picker_keeps_focus_when_reselecting_the_current_provider() {
    let mut h = Headless::new([640.0, 560.0], false);
    h.studio.picker = Some(Picker::fixture(false, vec![]));
    let tree = h.settled();
    let (chooser, _) = find(&tree, Role::ComboBox, "Model provider");
    h.act(chooser, accesskit::Action::Focus);
    let tree = h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(
        find(&tree, Role::ComboBox, "Model provider")
            .1
            .is_expanded(),
        Some(true)
    );
    let (option, node) = find(&tree, Role::ListBoxOption, PROVIDERS[0].label);
    assert_eq!(node.is_selected(), Some(true));
    h.act(option, accesskit::Action::Focus);
    h.key(Key::Enter, Modifiers::NONE);
    let tree = h.settled();
    assert_eq!(tree.focus, chooser);
    assert_eq!(focus(&tree).is_expanded(), Some(false));
    let tree = h.key(Key::Enter, Modifiers::NONE);
    let (option, _) = find(&tree, Role::ListBoxOption, PROVIDERS[0].label);
    h.act(option, accesskit::Action::Focus);
    let tree = h.key(Key::Escape, Modifiers::NONE);
    assert!(find(&tree, Role::Dialog, "Add helpers").1.is_modal());
    assert_eq!(tree.focus, chooser);
}

#[test]
fn picker_pagination_keeps_a_keyboard_target_when_reaching_either_end() {
    let mut h = Headless::new([390.0, 500.0], false);
    let models = (0..14)
        .map(|i| ModelInfo::new(PROVIDERS[0].id, format!("fixture/model-{i:02}")))
        .collect();
    h.studio.picker = Some(Picker::fixture(false, models));
    let tree = h.settled();
    let (next, _) = find(&tree, Role::Button, "Next models");
    let (previous, _) = find(&tree, Role::Button, "Previous models");
    h.act(next, accesskit::Action::Focus);
    h.key(Key::Enter, Modifiers::NONE);
    let tree = h.settled();
    find(&tree, Role::Status, "Models 13 to 14 of 14");
    assert_eq!(tree.focus, previous);
    assert!(!focus(&tree).is_disabled());
    h.key(Key::Enter, Modifiers::NONE);
    let tree = h.settled();
    find(&tree, Role::Status, "Models 1 to 12 of 14");
    assert_eq!(tree.focus, next);
    assert!(!focus(&tree).is_disabled());
}

#[test]
fn picker_keeps_the_focused_model_when_rows_reflow() {
    let mut h = Headless::new([800.0, 560.0], false);
    let models = vec![ModelInfo::new(PROVIDERS[0].id, "fixture/model".into())];
    h.studio.picker = Some(Picker::fixture(false, models));
    let (model, _) = find(&h.settled(), Role::CheckBox, "fixture/model");
    assert_eq!(h.act(model, accesskit::Action::Focus).focus, model);
    h.size[0] = 390.0;
    let tree = h.settled();
    assert_eq!(tree.focus, model);
    assert!(matches_node(focus(&tree), Role::CheckBox, "fixture/model"));
    let tree = h.key(Key::Space, Modifiers::NONE);
    assert_eq!(focus(&tree).toggled(), Some(accesskit::Toggled::True));

    let mut h = Headless::new([800.0, 560.0], false);
    let models = vec![ModelInfo::new(PROVIDERS[0].id, "fixture/backup".into())];
    h.studio.picker = Some(Picker::fixture(true, models));
    let (backup, _) = find(&h.settled(), Role::Button, "fixture/backup");
    assert_eq!(h.act(backup, accesskit::Action::Focus).focus, backup);
    h.size[0] = 390.0;
    let tree = h.settled();
    assert_eq!(tree.focus, backup);
    assert!(matches_node(focus(&tree), Role::Button, "fixture/backup"));
}

#[test]
fn compact_picker_keeps_heading_search_and_cancel_in_view() {
    let mut h = Headless::new([320.0, 230.0], false);
    let models = (0..14)
        .map(|i| {
            let mut model = ModelInfo::new(PROVIDERS[0].id, format!("fixture/model-{i:02}"));
            model.name = "A model whose published display name wraps across several lines at the minimum window size".into();
            model.context = Some(128_000);
            model.price_in = Some(0.04);
            model.price_out = Some(0.15);
            model
        })
        .collect();
    h.studio.picker = Some(Picker::fixture(false, models));
    let tree = h.settled();
    for (role, label) in [
        (Role::Heading, "Add helpers"),
        (Role::TextInput, "Model name or ID"),
        (Role::Button, "Cancel"),
        (Role::CheckBox, "fixture/model-00"),
    ] {
        let (_, node) = find(&tree, role, label);
        let bounds = node.bounds().unwrap();
        assert!(
            bounds.y0 >= 10.0 && bounds.y1 <= 220.0,
            "{label}: {bounds:?}"
        );
        within_width(node, 320.0);
    }
}

#[test]
fn start_shortcut_preserves_the_pending_price_change() {
    let mut h = Headless::new([760.0, 600.0], false);
    h.studio.stage = 1;
    let (opener, _) = find(&h.settled(), Role::Button, "Change price for first-fixture");
    h.act(opener, accesskit::Action::Click);
    let tree = h.key(Key::Enter, Modifiers::COMMAND);
    find(
        &tree,
        Role::Alert,
        "Save or cancel the price change before starting",
    );
    assert!(h.studio.price_edit.is_some());
    assert!(!h.studio.running());
}

#[test]
fn stage_frames_expose_controls_and_run_data_at_multiple_widths() {
    for width in [
        320.0, 390.0, 640.0, 740.0, 899.0, 900.0, 1239.0, 1240.0, 1480.0,
    ] {
        let mut h = Headless::new([width, 490.0], false);
        h.studio.draft.text = "Draft words.
"
        .repeat(12);
        let tree = h.settled();
        within_width(
            find(&tree, Role::Button, "Next: choose your helpers").1,
            width,
        );
        h.studio.stage = 1;
        let tree = h.settled();
        within_width(find(&tree, Role::Button, "Remove first-fixture").1, width);
        h.use_fixture(false);
        h.studio.stage = 2;
        let tree = h.settled();
        find(&tree, Role::Heading, "The attempt pipeline");
        find(&tree, Role::Label, "synthetic-writer");
        find(&tree, Role::Label, "score 0.10 · pass line");
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("No buzzwords"))
        );
        h.studio.stage = 3;
        let tree = h.settled();
        find(
            &tree,
            Role::Status,
            "Waiting for the parts to pass their checks.",
        );
        find(&tree, Role::Label, "Comparing the meaning");
        h.use_fixture(true);
        h.studio.stage = 4;
        let tree = h.settled();
        within_width(find(&tree, Role::Button, "Copy result").1, width);
        find(&tree, Role::Label, "Removed: robust");
        find(&tree, Role::Label, "Added: sturdy");
    }
}

#[test]
fn opening_and_clearing_a_draft_require_an_explicit_discard() {
    let local = tempfile::tempdir().unwrap();
    let original = local.path().join("original.txt");
    let replacement = local.path().join("replacement.txt");
    std::fs::write(&original, "Original text.").unwrap();
    std::fs::write(&replacement, "Replacement text.").unwrap();

    let mut h = Headless::new([320.0, 450.0], false);
    h.studio.load_draft(&original);
    let (edit, _) = find(&h.settled(), Role::Button, "Edit text");
    h.act(edit, accesskit::Action::Click);
    h.frame(vec![Event::Text(" Unsaved edit.".into())]);
    let draft = h.studio.draft.text.clone();
    assert!(draft.contains("Unsaved edit."));

    h.studio.load_draft(&replacement);
    let tree = h.settled();
    assert!(
        find(&tree, Role::Dialog, "Replace the current draft?")
            .1
            .is_modal()
    );
    assert_eq!(focus(&tree).label(), Some("Keep draft"));
    h.key(Key::Escape, Modifiers::NONE);
    h.settled();
    assert_eq!(h.studio.draft.text, draft);

    h.studio.load_draft(&replacement);
    let (discard, _) = find(&h.settled(), Role::Button, "Discard edits and open");
    h.act(discard, accesskit::Action::Click);
    assert_eq!(h.studio.draft.text, "Replacement text.");

    let (clear, _) = find(&h.settled(), Role::Button, "Clear");
    let tree = h.act(clear, accesskit::Action::Click);
    assert!(
        find(&tree, Role::Dialog, "Clear the current draft?")
            .1
            .is_modal()
    );
    assert_eq!(h.studio.draft.text, "Replacement text.");
    let (confirm, _) = find(&tree, Role::Button, "Clear draft");
    h.act(confirm, accesskit::Action::Click);
    assert!(h.studio.draft.text.is_empty());

    h.frame(vec![Event::Text("New draft.".into())]);
    assert_eq!(h.studio.draft.text, "New draft.");
    h.studio.act(&h.ctx, super::studio::Action::StartFresh);
    let tree = h.settled();
    find(&tree, Role::Dialog, "Discard your draft and start fresh?");
    assert_eq!(h.studio.draft.text, "New draft.");
}

#[test]
fn confirmed_replacement_starts_a_new_undo_history() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.txt");
    let second = directory.path().join("second.txt");
    std::fs::write(&first, "An earlier document.").unwrap();
    std::fs::write(&second, "An unrelated document.").unwrap();
    let mut h = Headless::new([820.0, 640.0], false);

    h.studio.load_draft(&first);
    let (edit, _) = find(&h.settled(), Role::Button, "Edit text");
    h.act(edit, accesskit::Action::Click);
    h.frame(vec![Event::Text(" Unsaved text.".into())]);
    assert!(h.studio.draft.text.contains("Unsaved text."));
    h.studio.load_draft(&second);
    let (discard, _) = find(&h.settled(), Role::Button, "Discard edits and open");
    h.act(discard, accesskit::Action::Click);
    let (edit, _) = find(&h.settled(), Role::Button, "Edit text");
    h.act(edit, accesskit::Action::Click);
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.studio.draft.text, "An unrelated document.");
}

#[test]
fn draft_tab_order_reaches_next_before_the_explain_sidebar() {
    let mut h = Headless::new([1360.0, 640.0], false);
    h.studio.draft.text = "The original text is ready to edit.".into();
    h.settled();
    for _ in 0..12 {
        h.key(Key::Tab, Modifiers::NONE);
        let tree = h.settled();
        let label = focus(&tree).label();
        assert_ne!(label, Some("Helper"));
        if label == Some("Draft text") {
            h.key(Key::Tab, Modifiers::NONE);
            assert!(matches_node(
                focus(&h.settled()),
                Role::Button,
                "Next: choose your helpers"
            ));
            return;
        }
    }
    panic!("Tab never reached the editor");
}

#[test]
fn narrow_file_error_keeps_its_recovery_in_bounds() {
    let local = tempfile::tempdir().unwrap();
    let path = local.path().join("invalid.txt");
    std::fs::write(&path, [0xff]).unwrap();
    let mut h = Headless::new([320.0, 230.0], false);
    h.studio.load_draft(&path);
    let tree = h.settled();
    let (_, alert) = find(&tree, Role::Alert, "Export it as UTF-8");
    within_width(alert, 320.0);
}

#[test]
fn glossary_activation_and_status_are_accessible_without_a_pointer() {
    let mut h = Headless::new([1480.0, 330.0], false);
    let tree = h.settled();
    let (term, _) = find(&tree, Role::Button, "Protected text");
    let tree = h.act(term, accesskit::Action::Click);
    assert!(find(&tree, Role::Dialog, "Protected text").1.is_modal());
    h.key(Key::Escape, Modifiers::NONE);
    h.studio.notify("Fixture failed", Severity::Error);
    let tree = h.settled();
    let (_, status) = find(&tree, Role::Alert, "Fixture failed");
    assert_eq!(status.live(), Some(accesskit::Live::Assertive));
    assert!(status.is_live_atomic());
    assert!(
        find(&tree, Role::Button, "Dismiss message")
            .1
            .bounds()
            .is_some()
    );
}

#[test]
fn tab_focus_reveals_controls_in_a_short_scroll_pane() {
    let mut h = Headless::new([1480.0, 330.0], false);
    let tree = h.settled();
    let (first_term, _) = find(&tree, Role::Button, "Helper");
    assert_eq!(
        h.act(first_term, accesskit::Action::Focus).focus,
        first_term
    );
    let mut reached_run_folder = false;
    for _ in 0..22 {
        h.key(Key::Tab, Modifiers::NONE);
        let tree = h.settled();
        let node = focus(&tree);
        if let Some(bounds) = node.bounds() {
            assert!(
                bounds.y0 >= 0.0 && bounds.y1 <= 330.5,
                "{:?} {:?}",
                node.label(),
                bounds
            );
        }
        if matches_node(node, Role::Button, "Run folder") {
            reached_run_folder = true;
            break;
        }
    }
    assert!(reached_run_folder);
}

#[test]
fn story_attempt_opens_from_result_and_returns_focus_at_both_layouts() {
    for width in [390.0, 1480.0] {
        let mut h = Headless::new([width, 600.0], false);
        h.use_fixture(true);
        h.studio.stage = 4;
        let mut tree = h.settled();
        if width < 1240.0 {
            let action = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.label() == Some("Live story")
                        && node.supports_action(accesskit::Action::Click)
                })
                .expect("compact story expander")
                .0;
            tree = h.act(action, accesskit::Action::Click);
        }
        let (row, _) = find(&tree, Role::Button, "View changes for attempt 1");
        h.act(row, accesskit::Action::Focus);
        let tree = h.act(row, accesskit::Action::Click);
        assert!(find(&tree, Role::Dialog, "Attempt 1").1.is_modal());
        assert!(matches_node(
            focus(&tree),
            Role::Button,
            "Close attempt details"
        ));
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.settled().focus, row);
        assert_eq!(h.studio.stage, 4);
    }
}

#[test]
fn reflow_keeps_draft_and_price_edit_focus_and_cancel_preserves_price() {
    let mut h = Headless::new([1480.0, 900.0], false);
    let (draft, _) = find(&h.settled(), Role::MultilineTextInput, "Draft text");
    h.act(draft, accesskit::Action::Focus);
    h.size[0] = 390.0;
    assert_eq!(h.settled().focus, draft);

    h.size[0] = 1480.0;
    h.studio.stage = 1;
    let (opener, _) = find(&h.settled(), Role::Button, "Change price for first-fixture");
    let tree = h.act(opener, accesskit::Action::Click);
    let (price, _) = find(
        &tree,
        Role::TextInput,
        "Read and write prices for first-fixture",
    );
    assert_eq!(tree.focus, price);
    h.frame(vec![Event::Text("invalid fixture price".into())]);
    h.size[0] = 390.0;
    let tree = h.settled();
    assert_eq!(tree.focus, price);
    assert!(
        focus(&tree)
            .value()
            .unwrap()
            .contains("invalid fixture price")
    );

    let (cancel, _) = find(&tree, Role::Button, "Cancel price edit");
    h.act(cancel, accesskit::Action::Focus);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.studio.price_edit.is_none());
    assert_eq!(h.settled().focus, opener);
    assert_eq!(h.studio.setup.team[0].price_in, Some(0.1));
}

#[test]
fn duplicate_helpers_keep_distinct_price_controls_and_invalid_input() {
    let mut h = Headless::new([860.0, 640.0], false);
    h.studio.stage = 1;
    h.studio.setup.team[1] = h.studio.setup.team[0].clone();
    let tree = h.settled();
    let (first, _) = find(
        &tree,
        Role::Button,
        "Change price for first-fixture@groq · helper 1",
    );
    let (second, _) = find(
        &tree,
        Role::Button,
        "Change price for first-fixture@groq · helper 2",
    );
    assert_ne!(first, second);

    let tree = h.act(second, accesskit::Action::Click);
    let (field, node) = find(
        &tree,
        Role::TextInput,
        "Read and write prices for first-fixture@groq · helper 2",
    );
    assert_eq!(tree.focus, field);
    assert_eq!(node.described_by().len(), 1);
    assert!(
        find(
            &tree,
            Role::Button,
            "Change price for first-fixture@groq · helper 1"
        )
        .1
        .is_disabled()
    );
    h.key(Key::A, Modifiers::COMMAND);
    h.frame(vec![Event::Text("invalid fixture price".into())]);
    let tree = h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(tree.focus, field);
    assert_eq!(focus(&tree).invalid(), Some(accesskit::Invalid::True));
    assert_eq!(focus(&tree).described_by().len(), 2);
    find(&tree, Role::Alert, "Enter two prices");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.settled().focus, second);
    assert_eq!(h.studio.setup.team[1].price_in, Some(0.1));
}

#[test]
fn thinking_level_popup_exposes_selection_and_restores_focus() {
    let mut h = Headless::new([860.0, 640.0], false);
    h.studio.stage = 1;
    h.studio.setup.team[0].reasoning_capabilities =
        Some(serde_json::from_value(json!({"efforts": ["low", "high"]})).unwrap());
    let tree = h.settled();
    let (chooser, node) = find(&tree, Role::ComboBox, "Thinking level for first-fixture");
    assert_eq!(node.is_expanded(), Some(false));
    assert_eq!(node.has_popup(), Some(accesskit::HasPopup::Listbox));
    h.act(chooser, accesskit::Action::Focus);
    let tree = h.key(Key::Enter, Modifiers::NONE);
    let (default, default_node) = find(&tree, Role::ListBoxOption, "Default");
    assert_eq!(default_node.is_selected(), Some(true));
    assert_eq!(
        find(&tree, Role::ListBoxOption, "High").1.is_selected(),
        Some(false)
    );
    let tree = h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(tree.focus, default);
    h.key(Key::Enter, Modifiers::NONE);
    let tree = h.settled();
    assert_eq!(tree.focus, chooser);
    assert_eq!(focus(&tree).is_expanded(), Some(false));
    let tree = h.key(Key::Enter, Modifiers::NONE);
    let (high, _) = find(&tree, Role::ListBoxOption, "High");
    h.act(high, accesskit::Action::Focus);
    h.key(Key::Escape, Modifiers::NONE);
    let tree = h.settled();
    assert_eq!(tree.focus, chooser);
    assert_eq!(focus(&tree).is_expanded(), Some(false));
}

#[test]
fn run_transition_preserves_open_tour_and_focus() {
    let mut h = Headless::new([390.0, 844.0], false);
    h.key(Key::F1, Modifiers::NONE);
    let tree = h.settled();
    let before = tree.focus;
    assert!(matches_node(focus(&tree), Role::Button, "Next"));

    h.use_fixture(true);
    let tree = h.settled();
    assert!(find(&tree, Role::Dialog, "Your journey").1.is_modal());
    assert_eq!(tree.focus, before);
    assert_eq!(h.studio.stage, 0);

    h.key(Key::Escape, Modifiers::NONE);
    let tree = h.settled();
    find(&tree, Role::Button, "Copy result");
    assert_eq!(h.studio.stage, 4);
}

#[test]
fn run_transition_respects_a_manual_stage_after_dismissing_tour() {
    let mut h = Headless::new([1360.0, 860.0], false);
    h.use_fixture(false);
    std::sync::Arc::make_mut(h.studio.snapshot.as_mut().unwrap()).phase = "verifying".into();
    h.settled();
    assert_eq!(h.studio.stage, 3);
    h.key(Key::Num3, Modifiers::COMMAND);
    assert_eq!(h.studio.stage, 2);

    h.key(Key::F1, Modifiers::NONE);
    h.use_fixture(true);
    h.key(Key::Escape, Modifiers::NONE);
    h.settled();
    assert_eq!(h.studio.stage, 2);
    h.key(Key::Num5, Modifiers::COMMAND);
    find(&h.settled(), Role::Button, "Copy result");
}

#[test]
fn run_folder_action_preserves_literal_path_characters() {
    let mut h = Headless::new([1360.0, 860.0], false);
    h.use_fixture(true);
    let folder = std::env::temp_dir().join("Run review #2 (100%)");
    h.studio.run.as_mut().unwrap().out_dir = Some(folder.clone());
    let mut output = h.ctx.run_ui(egui::RawInput::default(), |ui| {
        h.studio.act(ui.ctx(), super::studio::Action::OpenRunFolder);
    });
    output.textures_delta.clear();
    let url = output
        .platform_output
        .commands
        .iter()
        .find_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(&open.url),
            _ => None,
        })
        .expect("Open run folder emits a URL");
    assert_eq!(
        reqwest::Url::parse(url).unwrap().to_file_path().unwrap(),
        folder
    );
}

#[test]
fn completed_result_exposes_one_outcome_and_singular_metrics() {
    let mut h = Headless::new([390.0, 844.0], false);
    h.use_fixture(true);
    let tree = h.settled();
    find(&tree, Role::Heading, "Your result");
    let (_, outcome) = find(&tree, Role::Status, "Passed:");
    assert_eq!(outcome.live(), Some(accesskit::Live::Polite));
    assert_eq!(
        tree.nodes
            .iter()
            .filter(|(_, node)| {
                node.role() != Role::TextRun
                    && node
                        .label()
                        .or(node.value())
                        .is_some_and(|value| value.starts_with("Passed:"))
            })
            .count(),
        1
    );
    find(&tree, Role::Label, "1 attempt in");
    find(&tree, Role::Label, "improvement kept");
}

#[test]
fn closing_dialog_after_layout_change_has_a_named_focus_fallback() {
    let mut h = Headless::new([1480.0, 940.0], false);
    let (term, _) = find(&h.settled(), Role::Button, "Protected text");
    h.act(term, accesskit::Action::Focus);
    h.act(term, accesskit::Action::Click);
    h.size[0] = 390.0;
    h.settled();
    h.key(Key::Escape, Modifiers::NONE);
    let tree = h.settled();
    assert!(matches_node(focus(&tree), Role::Button, "Actions"));
}

#[test]
fn shortening_an_existing_pane_reveals_its_focus() {
    let mut h = Headless::new([1480.0, 940.0], false);
    let (last, _) = find(&h.settled(), Role::Button, "Run folder");
    h.act(last, accesskit::Action::Focus);
    h.size[1] = 330.0;
    let tree = h.settled();
    assert_eq!(tree.focus, last);
    let bounds = focus(&tree).bounds().unwrap();
    assert!(bounds.y0 >= 0.0 && bounds.y1 <= 330.0, "{bounds:?}");
}

#[test]
fn compact_journey_restores_focus_after_selecting_an_option() {
    let mut h = Headless::new([390.0, 600.0], false);
    let tree = h.settled();
    let journey = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.label()
                .is_some_and(|label| label.starts_with("Journey."))
        })
        .expect("journey menu")
        .0;
    h.act(journey, accesskit::Action::Focus);
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::Tab, Modifiers::NONE);
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.studio.stage, 1);
    assert_eq!(h.settled().focus, journey);
}

#[test]
fn wide_journey_exposes_the_current_step_as_a_selected_tab() {
    let mut h = Headless::new([1480.0, 940.0], false);
    let tree = h.settled();
    let (_, journey) = find(&tree, Role::TabList, "Journey");
    let (text, tab) = find(&tree, Role::Tab, "Your text");
    assert_eq!(tab.is_selected(), Some(true));
    assert!(journey.children().contains(&text));
    let (helpers, tab) = find(&tree, Role::Tab, "Your helpers");
    assert_eq!(tab.is_selected(), Some(false));
    let tree = h.act(helpers, accesskit::Action::Click);
    assert_eq!(
        find(&tree, Role::Tab, "Your text").1.is_selected(),
        Some(false)
    );
    assert_eq!(
        find(&tree, Role::Tab, "Your helpers").1.is_selected(),
        Some(true)
    );
}

#[test]
fn result_to_draft_action_puts_focus_in_the_editor() {
    let mut h = Headless::new([390.0, 540.0], false);
    h.use_fixture(true);
    let (edit, _) = find(&h.settled(), Role::Button, "Edit this and run again");
    h.act(edit, accesskit::Action::Focus);
    h.key(Key::Enter, Modifiers::NONE);
    let tree = h.settled();
    assert!(matches_node(
        focus(&tree),
        Role::MultilineTextInput,
        "Draft text"
    ));
    assert_eq!(
        focus(&tree).value(),
        Some("A sturdy fixture keeps collaboration simple.")
    );
}

#[test]
fn unrelated_enter_does_not_submit_price_during_focus_transfer() {
    let mut h = Headless::new([390.0, 600.0], false);
    h.studio.stage = 1;
    let tree = h.settled();
    let (opener, _) = find(&tree, Role::Button, "Change price for first-fixture");
    let (commands, _) = find(&tree, Role::Button, "Actions");
    h.act(opener, accesskit::Action::Click);
    h.frame(vec![Event::Text("invalid fixture price".into())]);
    h.frame(vec![
        Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Focus,
            target_tree: accesskit::TreeId::ROOT,
            target_node: commands,
            data: None,
        }),
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    let tree = h.settled();
    find(&tree, Role::Dialog, "Find an action");
    assert!(h.studio.price_edit.is_some());
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Alert)
    );
    assert_eq!(h.studio.setup.team[0].price_in, Some(0.1));
}

#[test]
fn page_and_accesskit_actions_scroll_read_only_result() {
    let mut h = Headless::new([390.0, 450.0], false);
    h.use_fixture(true);
    let (copy, _) = find(&h.settled(), Role::Button, "Copy result");
    let tree = h.act(copy, accesskit::Action::Focus);
    let before = find(&tree, Role::Heading, "Your result")
        .1
        .bounds()
        .unwrap()
        .y0;
    h.key(Key::PageDown, Modifiers::NONE);
    let tree = h.settled();
    let after = find(&tree, Role::Heading, "Your result")
        .1
        .bounds()
        .unwrap()
        .y0;
    assert!(after < before, "Page Down: {before} -> {after}");
    let (pane, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::ScrollView && node.supports_action(accesskit::Action::ScrollUp)
        })
        .expect("scrollable result pane");
    let tree = h.act(*pane, accesskit::Action::ScrollUp);
    let back = find(&tree, Role::Heading, "Your result")
        .1
        .bounds()
        .unwrap()
        .y0;
    assert!(back > after, "AccessKit ScrollUp: {after} -> {back}");
}

#[test]
fn zoom_limits_preserve_minimum_layout_with_enlargement() {
    assert_eq!(theme::zoom_limit(egui::vec2(640.0, 460.0)), 2.0);
    let desktop = egui::vec2(1480.0, 940.0);
    let large = theme::zoom_limit(desktop);
    assert!(large > 4.0 && large < 5.0);
    assert!((desktop / large).y >= 229.99);
    let mut h = Headless::new([320.0, 230.0], true);
    h.settled();
    for _ in 0..5 {
        h.key(Key::Enter, Modifiers::NONE);
    }
    h.settled();
    let tree = h.frame(vec![Event::Text("typed at 200%".into())]);
    assert_eq!(focus(&tree).value(), Some("typed at 200%"));
}
#[test]
fn short_workspace_leaves_room_for_the_current_step_and_keeps_docks_accessible() {
    let mut h = Headless::new([320.0, 230.0], false);
    let tree = h.settled();
    let (actions, node) = find(&tree, Role::Button, "Actions");
    let actions_bounds = node.bounds().unwrap();
    let journey = tree
        .nodes
        .iter()
        .find_map(|(_, node)| {
            node.label()
                .filter(|label| label.starts_with("Journey."))
                .map(|_| node)
        })
        .expect("journey menu");
    within_width(journey, h.size[0]);
    let journey_bounds = journey.bounds().unwrap();
    assert!(
        actions_bounds.x1 <= journey_bounds.x0,
        "{actions_bounds:?}, {journey_bounds:?}"
    );
    assert!(actions_bounds.y1.max(journey_bounds.y1) <= 40.0);
    let open = find(&tree, Role::Button, "Open a file").1.bounds().unwrap();
    let draft = find(&tree, Role::MultilineTextInput, "Draft text")
        .1
        .bounds()
        .unwrap();
    assert!(open.y1 <= draft.y0, "{open:?}, {draft:?}");
    assert!(draft.y0 + 30.0 < f64::from(h.size[1]), "{draft:?}");

    for (query, title) in [
        ("explain the current", "Explain"),
        ("live story", "Live story"),
    ] {
        h.act(actions, accesskit::Action::Focus);
        let tree = h.key(Key::Enter, Modifiers::NONE);
        assert!(matches_node(
            focus(&tree),
            Role::TextInput,
            "Search commands"
        ));
        h.frame(vec![Event::Text(query.into())]);
        h.key(Key::Enter, Modifiers::NONE);
        find(&h.settled(), Role::Dialog, title);
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.settled().focus, actions);
    }

    h.studio.stage = 1;
    h.studio.draft.text = "A short draft".into();
    let tree = h.settled();
    let start = find(&tree, Role::Button, "Start").1.bounds().unwrap();
    assert!(start.y1 < 195.0, "{start:?}");

    h.use_fixture(true);
    let tree = h.settled();
    let verdict = find(&tree, Role::Status, "Passed: every check")
        .1
        .bounds()
        .unwrap();
    let copy = find(&tree, Role::Button, "Copy result").1.bounds().unwrap();
    assert!(
        verdict.y1 < copy.y0 && copy.y1 < 175.0,
        "{verdict:?}, {copy:?}"
    );
}

#[test]
fn switching_system_appearance_preserves_the_active_editor() {
    let mut h = Headless::new([640.0, 460.0], false);
    let draft = find(&h.settled(), Role::MultilineTextInput, "Draft text").0;
    h.act(draft, accesskit::Action::Focus);
    h.frame(vec![Event::Text("Keep this draft.".into())]);
    for next in [egui::Theme::Dark, egui::Theme::Light] {
        h.system_theme = Some(next);
        let tree = h.settled();
        assert_eq!(h.ctx.theme(), next);
        assert_eq!(
            h.ctx.global_style().visuals.panel_fill,
            theme::palette(next).bg
        );
        assert_eq!(tree.focus, draft);
        assert_eq!(focus(&tree).value(), Some("Keep this draft."));
    }
}

#[test]
fn team_add_stays_above_the_cards_when_the_workspace_reflows() {
    let mut h = Headless::new([1360.0, 860.0], false);
    h.studio.stage = 1;
    h.studio.draft.text = "A short draft.".into();
    for index in 0..4 {
        let model = format!("groq:long-helper-name-for-a-narrow-card-{index}");
        h.studio
            .setup
            .team
            .push(Member::from_spec(&model).with_price(Some(0.1), Some(0.2), false));
    }
    let tree = h.settled();
    let (wide_id, _) = find(&tree, Role::Button, "Add helpers");
    for size in [[640.0, 460.0], [320.0, 230.0]] {
        h.size = size;
        let tree = h.settled();
        let (id, add) = find(&tree, Role::Button, "Add helpers");
        let (_, start) = find(&tree, Role::Button, "Start");
        within_width(add, size[0]);
        within_width(start, size[0]);
        assert_eq!(id, wide_id);
        let add_bounds = add.bounds().unwrap();
        let start_bounds = start.bounds().unwrap();
        assert!(
            add_bounds.y1 < start_bounds.y0,
            "{add_bounds:?} {start_bounds:?}"
        );
        assert!(start_bounds.y1 < f64::from(size[1]), "{start_bounds:?}");
    }
}
