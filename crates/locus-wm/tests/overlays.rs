#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{
    NONE, Scenario, configure, configures, num, output_id, pad_def, rect, rule, rules, size, window,
};
use locus_core::{Action, OutputRef, OwnerSnapshot, WindowId, WindowProps, WorkspaceRef};
use locus_rules::RuleEffects;
use locus_wm::{Effect, SceneKind, WmConfig};

fn owner(s: &Scenario, dialog: WindowId) -> OwnerSnapshot {
    s.snapshot()
        .overlays
        .iter()
        .find(|o| o.window == dialog)
        .unwrap()
        .owner
        .clone()
}

fn placed(s: &Scenario, id: WindowId) -> Option<locus_core::Rect<locus_core::Logical>> {
    s.state
        .scene(output_id(1))
        .unwrap()
        .item(id)
        .filter(|item| item.kind == SceneKind::Dialog)
        .map(|item| item.content)
}

fn is_overlay(s: &Scenario, id: WindowId) -> bool {
    s.snapshot().overlays.iter().any(|o| o.window == id)
}

#[test]
fn detection_triggers() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let by_role = s.map_dialog("role", None);
    let by_parent = s.map_props(WindowProps::toplevel("parent").with_parent(a));
    let by_size = s.map_props(WindowProps::toplevel("fixed").with_fixed_size(size(300.0, 200.0)));
    let mut ranged = WindowProps::toplevel("ranged");
    ranged.min_size = Some(size(300.0, 200.0));
    ranged.max_size = Some(size(600.0, 400.0));
    let not_fixed = s.map_props(ranged);
    for id in [by_role, by_parent, by_size] {
        assert!(is_overlay(&s, id), "{id}");
    }
    assert!(!is_overlay(&s, not_fixed));
    assert_eq!(s.columns(1), [a, not_fixed]);
}

#[test]
fn rule_as_dialog_overrides_detection_both_ways() {
    let mut s = Scenario::new(
        &WmConfig::default(),
        rules(vec![
            rule("tile", "gimp", RuleEffects::default().as_dialog(false)),
            rule("float", "picker", RuleEffects::default().as_dialog(true)),
        ]),
    );
    s.output(1920.0, 1080.0);
    let tiled = s.map_dialog("gimp", None);
    let floated = s.map("picker");
    assert_eq!(s.columns(1), [tiled]);
    assert!(is_overlay(&s, floated));
}

#[test]
fn dialog_is_configured_zero_until_it_reports_a_size() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    assert_eq!(configures(s.effects()), [&configure(d, 0.0, 0.0, true)]);
    assert!(s.effects().contains(&Effect::SetKeyboardFocus(Some(d))));
    assert_eq!(placed(&s, d), Some(rect(960.0, 540.0, 0.0, 0.0)));

    let effects = s.resize(d, 400.0, 300.0);
    assert_eq!(configures(&effects), [&configure(d, 400.0, 300.0, true)]);
    assert!(effects.contains(&Effect::Redraw(output_id(1))));
    assert_eq!(placed(&s, d), Some(rect(760.0, 390.0, 400.0, 300.0)));
    assert_eq!(s.resize(d, 400.0, 300.0), NONE);

    s.resize(d, 3000.0, 300.0);
    assert_eq!(
        configures(s.effects()),
        [&configure(d, 1920.0, 300.0, true)]
    );
    assert_eq!(placed(&s, d), Some(rect(0.0, 390.0, 1920.0, 300.0)));
}

#[test]
fn fixed_size_places_before_any_report_and_tiles_ignore_reports() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d = s.map_props(WindowProps::toplevel("fixed").with_fixed_size(size(400.0, 200.0)));
    assert_eq!(placed(&s, d), Some(rect(760.0, 440.0, 400.0, 200.0)));
    assert_eq!(s.resize(a, 10.0, 10.0), NONE);
    assert_eq!(s.resize(window(99), 10.0, 10.0), NONE);
}

#[test]
fn dialog_centres_on_its_parent() {
    let mut s = Scenario::desktop();
    s.map("a");
    s.act(Action::SetColumnWidth(common::prop(0.5)));
    let b = s.map("b");
    s.act(Action::SetColumnWidth(common::prop(0.5)));
    let d = s.map_dialog("save", Some(b));
    s.resize(d, 400.0, 300.0);
    assert_eq!(placed(&s, d), Some(rect(1240.0, 390.0, 400.0, 300.0)));
}

#[test]
fn dialog_over_a_hidden_owner_is_hidden_and_refocused_on_return() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusPrev);
    let d = s.map_dialog("save", Some(a));
    s.resize(d, 400.0, 300.0);
    assert_eq!(s.focused_window(), Some(d));

    let effects = s.act(Action::FocusNext);
    assert!(effects.contains(&configure(d, 400.0, 300.0, false)));
    assert_eq!(s.focused_window(), Some(b));
    assert_eq!(placed(&s, d), None);

    let effects = s.act(Action::FocusPrev);
    assert!(effects.contains(&configure(d, 400.0, 300.0, true)));
    assert_eq!(
        s.focused_window(),
        Some(d),
        "coming back refocuses the dialog"
    );
}

#[test]
fn focus_stays_shown_but_unfocused_when_owner_visible() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::SetColumnWidth(common::prop(0.5)));
    let b = s.map("b");
    s.act(Action::SetColumnWidth(common::prop(0.5)));
    s.act(Action::FocusPrev);
    let d = s.map_dialog("save", Some(a));
    s.act(Action::FocusNext);
    assert_eq!(s.focused_window(), Some(b));
    assert!(placed(&s, d).is_some(), "owner still on screen");
}

#[test]
fn switching_workspace_hides_and_restores_dialogs() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    s.act(Action::FocusWorkspace(WorkspaceRef::Next));
    assert_eq!(s.fake.windows[&d], (size(0.0, 0.0), false));
    assert_eq!(s.focused_window(), None);
    s.act(Action::FocusWorkspace(WorkspaceRef::Prev));
    assert_eq!(s.fake.windows[&d], (size(0.0, 0.0), true));
    assert_eq!(s.focused_window(), Some(d));
}

#[test]
fn nested_dialogs_focus_the_newest() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d1 = s.map_dialog("one", Some(a));
    let d2 = s.map_dialog("two", Some(d1));
    assert_eq!(owner(&s, d2), OwnerSnapshot::Window(d1));
    assert_eq!(s.focused_window(), Some(d2));
    s.unmap(d2);
    assert_eq!(s.focused_window(), Some(d1));
    s.unmap(d1);
    assert_eq!(s.focused_window(), Some(a));
}

#[test]
fn owner_unmap_passes_dialogs_down_the_chain() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusPrev);
    let d1 = s.map_dialog("one", Some(a));
    let d2 = s.map_dialog("two", Some(d1));

    s.unmap(d1);
    assert_eq!(owner(&s, d2), OwnerSnapshot::Window(a));
    assert_eq!(s.focused_window(), Some(d2));

    s.unmap(a);
    assert_eq!(
        owner(&s, d2),
        OwnerSnapshot::Workspace {
            output: Some(output_id(1)),
            number: num(1)
        }
    );
    assert_eq!(
        s.focused_window(),
        Some(d2),
        "a workspace dialog keeps the keyboard"
    );
    s.act(Action::Close);
    assert_eq!(s.fake.close_requests, [d2]);
    s.unmap(d2);
    assert_eq!(s.focused_window(), Some(b));
}

#[test]
fn parentless_dialogs_belong_to_the_focus_or_the_workspace() {
    let mut s = Scenario::desktop();
    let orphan = s.map_dialog("polkit", None);
    assert_eq!(
        owner(&s, orphan),
        OwnerSnapshot::Workspace {
            output: Some(output_id(1)),
            number: num(1)
        }
    );
    assert_eq!(s.focused_window(), Some(orphan));
    let a = s.map("a");
    assert_eq!(s.focused_window(), Some(orphan));
    s.unmap(orphan);
    assert_eq!(s.focused_window(), Some(a));

    let portal = s.map_dialog("portal", None);
    assert_eq!(owner(&s, portal), OwnerSnapshot::Window(a));
    let unknown = s.map_props(WindowProps::toplevel("x").with_parent(window(99)));
    assert_eq!(owner(&s, unknown), OwnerSnapshot::Window(portal));
}

#[test]
fn send_to_workspace_carries_dialogs() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    s.act(Action::SendToWorkspace {
        target: WorkspaceRef::Number(num(2)),
        follow: false,
    });
    assert!(!s.fake.windows[&d].1);
    assert_eq!(s.focused_window(), None);
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(2))));
    assert_eq!(s.focused_window(), Some(d));
}

#[test]
fn send_to_output_carries_dialogs() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1280.0, 720.0);
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    s.resize(d, 400.0, 300.0);
    s.act(Action::SendToOutput {
        target: OutputRef::Next,
        follow: true,
    });
    let scene = s.state.scene(output_id(2)).unwrap();
    let item = scene.item(d).unwrap();
    assert_eq!(item.kind, SceneKind::Dialog);
    assert_eq!(item.content, rect(2360.0, 210.0, 400.0, 300.0));
    assert_eq!(s.focused_window(), Some(d));
}

#[test]
fn a_dialog_fits_its_owners_output_not_the_focused_one() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1280.0, 720.0);
    let a = s.map("a");
    let d = s.map_dialog("save", Some(a));
    s.act(Action::SendToOutput {
        target: OutputRef::Next,
        follow: false,
    });
    assert_eq!(s.focused_output(), Some(output_id(1)));
    let effects = s.resize(d, 3000.0, 3000.0);
    assert_eq!(configures(&effects), [&configure(d, 1280.0, 720.0, true)]);
}

#[test]
fn workspace_dialogs_follow_migration() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.act(Action::FocusOutput(OutputRef::Next));
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(3))));
    let d = s.map_dialog("polkit", None);
    s.remove_output(output_id(2));
    assert_eq!(
        owner(&s, d),
        OwnerSnapshot::Workspace {
            output: Some(output_id(1)),
            number: num(3)
        }
    );
    assert!(!s.fake.windows[&d].1);
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(3))));
    assert_eq!(s.focused_window(), Some(d));
}

#[test]
fn scratchpad_dialogs_go_to_the_pad_when_its_window_closes() {
    let config = WmConfig {
        scratchpads: vec![pad_def("term", None)],
        ..WmConfig::default()
    };
    let mut s = Scenario::new(
        &config,
        rules(vec![rule(
            "term",
            "term",
            RuleEffects::default().with_scratchpad(common::pad_name("term")),
        )]),
    );
    s.output(1920.0, 1080.0);
    s.toggle("term");
    let pad = s.map("term");
    let d = s.map_dialog("save", Some(pad));
    assert_eq!(s.focused_window(), Some(d));
    s.unmap(pad);
    assert_eq!(
        owner(&s, d),
        OwnerSnapshot::Scratchpad(common::pad_name("term"))
    );
    assert!(!s.fake.windows[&d].1);
    assert_eq!(s.focused_window(), None);

    s.toggle("term");
    let again = s.map("term");
    assert_eq!(
        s.focused_window(),
        Some(d),
        "the pad's dialog is on top again"
    );
    let scene = s.state.scene(output_id(1)).unwrap();
    let order: Vec<_> = scene
        .items
        .iter()
        .filter(|item| item.kind != SceneKind::Tile)
        .map(|item| item.window)
        .collect();
    assert_eq!(order, [again, d]);
}

#[test]
fn overlay_session() {
    let mut s = Scenario::desktop();
    let firefox = s.map("firefox");
    let save = s.map_dialog("firefox", Some(firefox));
    s.resize(save, 600.0, 400.0);
    s.map("foot");
    s.act(Action::FocusPrev);
    let confirm = s.map_dialog("firefox", Some(save));
    s.resize(confirm, 300.0, 120.0);
    s.unmap(save);
    s.map_dialog("polkit", None);
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}
