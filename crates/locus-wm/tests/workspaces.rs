#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{NO_CONFIGURES, NONE, Scenario, broadcasts, config, configure, num};
use locus_core::{Action, LayoutKind, StateChange, WorkspaceRef};
use locus_rules::RuleSet;
use locus_wm::Effect;

fn go(n: u8) -> Action {
    Action::FocusWorkspace(WorkspaceRef::Number(num(n)))
}

fn send(target: WorkspaceRef, follow: bool) -> Action {
    Action::SendToWorkspace { target, follow }
}

#[test]
fn workspaces_exist_while_empty() {
    let s = Scenario::desktop();
    let snapshot = s.snapshot();
    assert_eq!(snapshot.workspaces.len(), 9);
    assert!(snapshot.workspaces.iter().all(|ws| ws.columns.is_empty()));
    assert_eq!(s.focused_workspace(), Some(s.ws(1)));
}

#[test]
fn switching_keeps_per_workspace_memory() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusPrev);
    s.act(go(2));
    let c = s.map("c");
    s.act(Action::SetLayout(LayoutKind::Grid));
    let before = s.snapshot().workspaces;

    s.act(go(1));
    assert_eq!(s.snapshot().focused_window, Some(a));
    s.act(go(2));
    assert_eq!(s.snapshot().focused_window, Some(c));
    s.act(go(1));

    let after = s.snapshot().workspaces;
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(
            (old.layout, old.scroll, old.focus, &old.columns),
            (new.layout, new.scroll, new.focus, &new.columns)
        );
    }
    assert_eq!(s.columns(1), [a, b]);
}

#[test]
fn switching_hides_old_windows_with_their_size() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let effects = s.act(go(2));
    assert_eq!(
        effects,
        [
            configure(a, 1920.0, 1080.0, false),
            Effect::SetKeyboardFocus(None),
            Effect::Broadcast(StateChange::WorkspaceFocused { workspace: s.ws(2) }),
            Effect::Broadcast(StateChange::FocusChanged { window: None }),
            Effect::Redraw(s.ws(1).output),
        ]
    );
    let effects = s.act(go(1));
    assert_eq!(effects[0], configure(a, 1920.0, 1080.0, true));
}

#[test]
fn next_and_prev_do_not_wrap() {
    let mut s = Scenario::new(&config(3), RuleSet::empty());
    s.output(1920.0, 1080.0);
    assert_eq!(s.act(Action::FocusWorkspace(WorkspaceRef::Prev)), NONE);
    s.act(Action::FocusWorkspace(WorkspaceRef::Next));
    s.act(Action::FocusWorkspace(WorkspaceRef::Next));
    assert_eq!(s.active(), 3);
    assert_eq!(s.act(Action::FocusWorkspace(WorkspaceRef::Next)), NONE);
    s.act(Action::FocusWorkspace(WorkspaceRef::Prev));
    assert_eq!(s.active(), 2);
}

#[test]
fn focusing_current_or_missing_workspace_is_a_no_op() {
    let mut s = Scenario::new(&config(3), RuleSet::empty());
    s.output(1920.0, 1080.0);
    assert_eq!(s.act(go(1)), NONE);
    assert_eq!(s.act(go(4)), NONE);
}

#[test]
fn send_without_follow_stays() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    let effects = s.act(send(WorkspaceRef::Number(num(3)), false));
    assert_eq!(s.columns(1), [a]);
    assert_eq!(s.columns(3), [b]);
    assert_eq!(s.focus_of(3), Some(b));
    assert_eq!(s.active(), 1);
    assert_eq!(s.snapshot().focused_window, Some(a));
    assert!(effects.contains(&configure(b, 1920.0, 1080.0, false)));
    assert!(effects.contains(&configure(a, 1920.0, 1080.0, true)));
}

#[test]
fn send_with_follow_switches() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(go(3));
    let c = s.map("c");
    s.act(go(1));
    s.act(Action::SetColumnWidth(common::prop(0.5)));
    let effects = s.act(send(WorkspaceRef::Number(num(3)), true));
    assert_eq!(s.columns(3), [c, a]);
    assert_eq!(s.width_of(a), common::prop(0.5));
    assert_eq!(s.active(), 3);
    assert_eq!(s.snapshot().focused_window, Some(a));
    assert_eq!(s.focus_of(1), None);
    assert!(broadcasts(&effects).contains(&&StateChange::WorkspaceFocused { workspace: s.ws(3) }));
}

#[test]
fn send_refocuses_source_like_close() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    let c = s.map("c");
    s.act(Action::FocusPrev);
    s.act(send(WorkspaceRef::Next, false));
    assert_eq!(s.columns(1), [a, c]);
    assert_eq!(s.focus_of(1), Some(c));
    assert_eq!(s.columns(2), [b]);
}

#[test]
fn send_to_self_missing_or_from_empty_is_a_no_op() {
    let mut s = Scenario::new(&config(3), RuleSet::empty());
    s.output(1920.0, 1080.0);
    assert_eq!(s.act(send(WorkspaceRef::Number(num(2)), false)), NONE);
    s.map("a");
    assert_eq!(s.act(send(WorkspaceRef::Number(num(1)), true)), NONE);
    assert_eq!(s.act(send(WorkspaceRef::Number(num(4)), true)), NONE);
    assert_eq!(s.act(send(WorkspaceRef::Prev, true)), NONE);
}

#[test]
fn layout_cycle_keeps_order_focus_and_scroll() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    let c = s.map("c");
    s.act(Action::FocusPrev);
    let scroll = s.snapshot().workspaces[0].scroll;
    assert_eq!(scroll.0, 1920.0);

    let mut layouts = Vec::new();
    for _ in 0..3 {
        let effects = s.act(Action::CycleLayout);
        for change in broadcasts(&effects) {
            if let StateChange::LayoutChanged { layout, .. } = change {
                layouts.push(*layout);
            }
        }
        assert_eq!(s.columns(1), [a, b, c]);
        assert_eq!(s.snapshot().focused_window, Some(b));
    }
    assert_eq!(
        layouts,
        [LayoutKind::Stack, LayoutKind::Grid, LayoutKind::Scroll]
    );
    assert_eq!(s.snapshot().workspaces[0].scroll, scroll);
}

#[test]
fn stack_shows_only_the_focused_window() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::SetLayout(LayoutKind::Stack));
    let effects = s.act(Action::FocusPrev);
    assert!(effects.contains(&configure(a, 1920.0, 1080.0, true)));
    assert!(effects.contains(&configure(b, 1920.0, 1080.0, false)));
    assert!(
        !broadcasts(&effects)
            .iter()
            .any(|c| matches!(c, StateChange::TrackChanged { .. })),
        "no track snapshot outside Scroll"
    );
}

#[test]
fn grid_focus_change_redraws_without_configures() {
    let mut s = Scenario::desktop();
    s.map("a");
    s.map("b");
    s.act(Action::SetLayout(LayoutKind::Grid));
    let effects = s.act(Action::FocusPrev);
    assert_eq!(common::configures(&effects), NO_CONFIGURES);
    assert!(effects.contains(&Effect::Redraw(s.ws(1).output)));
}

#[test]
fn set_layout_to_current_is_a_no_op() {
    let mut s = Scenario::desktop();
    s.map("a");
    assert_eq!(s.act(Action::SetLayout(LayoutKind::Scroll)), NONE);
}

#[test]
fn workspace_session() {
    let mut s = Scenario::new(&config(4), RuleSet::empty());
    s.output(1920.0, 1080.0);
    s.map("foot");
    s.map("firefox");
    s.act(Action::SendToWorkspace {
        target: WorkspaceRef::Number(num(2)),
        follow: true,
    });
    s.act(Action::CycleLayout);
    s.map("mpv");
    s.act(Action::FocusWorkspace(WorkspaceRef::Prev));
    s.act(Action::FocusWorkspace(WorkspaceRef::Next));
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}

#[test]
fn last_toggles_between_two_workspaces() {
    let mut s = Scenario::desktop();
    s.act(go(3));
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(s.focused_workspace(), Some(s.ws(1)));
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(s.focused_workspace(), Some(s.ws(3)));
}

#[test]
fn last_without_history_does_nothing() {
    let mut s = Scenario::desktop();
    s.map("a");
    let before = s.snapshot();
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(s.snapshot(), before);
}

#[test]
fn refocusing_the_active_workspace_keeps_last() {
    let mut s = Scenario::desktop();
    s.act(go(2));
    s.act(go(2));
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(s.focused_workspace(), Some(s.ws(1)));
}

#[test]
fn send_to_last_with_follow_and_back() {
    let mut s = Scenario::desktop();
    s.act(go(4));
    s.act(go(1));
    let a = s.map("a");
    s.act(send(WorkspaceRef::Last, true));
    assert_eq!(s.focused_workspace(), Some(s.ws(4)));
    assert_eq!(s.focused_window(), Some(a));
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(s.focused_workspace(), Some(s.ws(1)));
    assert_eq!(s.snapshot().workspaces[0].columns.len(), 0);
}
