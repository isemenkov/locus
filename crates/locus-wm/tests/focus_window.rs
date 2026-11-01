#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{NONE, Scenario, broadcasts, num, output_id, pad_def, pad_name, rule, rules, window};
use locus_core::{
    Action, OutputRef, ScratchpadStatus, ScrollOffset, StateChange, WorkspaceId, WorkspaceRef,
};
use locus_rules::RuleEffects;
use locus_wm::WmConfig;

fn focus(s: &mut Scenario, id: locus_core::WindowId) -> Vec<locus_wm::Effect> {
    s.act(Action::FocusWindow(id))
}

#[test]
fn tile_on_an_inactive_workspace_of_another_output() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    let a = s.map("a");
    s.act(Action::FocusOutput(OutputRef::Next));
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(2))));
    let b = s.map("b");
    let c = s.map("c");
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(1))));
    s.act(Action::FocusOutput(OutputRef::Prev));
    assert_eq!(s.focused_window(), Some(a));

    let effects = focus(&mut s, b);
    assert_eq!(s.focused_output(), Some(output_id(2)));
    assert_eq!(
        s.focused_workspace(),
        Some(WorkspaceId {
            output: output_id(2),
            number: num(2),
        })
    );
    assert_eq!(s.focused_window(), Some(b));
    let changes = broadcasts(&effects);
    let count = |pred: fn(&StateChange) -> bool| changes.iter().filter(|c| pred(c)).count();
    assert_eq!(
        count(|c| matches!(c, StateChange::WorkspaceFocused { .. })),
        1
    );
    assert_eq!(count(|c| matches!(c, StateChange::FocusChanged { .. })), 1);
    assert!(changes.contains(&&StateChange::FocusChanged { window: Some(b) }));
    assert_eq!(s.columns_on(output_id(2), 2), [b, c]);
}

#[test]
fn track_scrolls_the_minimum_like_focus_prev() {
    let mut by_window = Scenario::desktop();
    let mut by_key = Scenario::desktop();
    for s in [&mut by_window, &mut by_key] {
        for app in ["a", "b", "c"] {
            s.map(app);
        }
    }
    focus(&mut by_window, window(1));
    by_key.act(Action::FocusPrev);
    by_key.act(Action::FocusPrev);
    let scroll = |s: &Scenario| s.snapshot().workspaces[0].scroll;
    assert_eq!(scroll(&by_window), scroll(&by_key));
    assert_eq!(scroll(&by_window), ScrollOffset(0.0));
    assert_eq!(by_window.focused_window(), Some(window(1)));
}

#[test]
fn dialog_through_its_owner_chain() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let d1 = s.map_dialog("save", Some(a));
    let d2 = s.map_dialog("confirm", Some(a));
    let d3 = s.map_dialog("overwrite", Some(d1));
    s.resize(d1, 400.0, 300.0);
    s.resize(d2, 400.0, 300.0);
    s.resize(d3, 200.0, 100.0);
    let b = s.map("b");
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(2))));
    assert_eq!(s.focused_window(), None);

    focus(&mut s, d1);
    assert_eq!(s.active(), 1);
    assert_eq!(s.focus_of(1), Some(a));
    assert_eq!(
        s.focused_window(),
        Some(d3),
        "the raised dialog's own dialog keeps the keyboard"
    );

    focus(&mut s, d2);
    assert_eq!(s.focused_window(), Some(d2));
    focus(&mut s, b);
    assert_eq!(s.focused_window(), Some(b));
    focus(&mut s, d3);
    assert_eq!(s.focused_window(), Some(d3));
}

#[test]
fn hidden_scratchpad_window_opens() {
    let config = WmConfig {
        scratchpads: vec![pad_def("term", None)],
        ..WmConfig::default()
    };
    let mut s = Scenario::new(
        &config,
        rules(vec![rule(
            "term",
            "term",
            RuleEffects::default().with_scratchpad(pad_name("term")),
        )]),
    );
    s.output(1920.0, 1080.0);
    let a = s.map("a");
    s.toggle("term");
    let term = s.map("term");
    s.toggle("term");
    assert_eq!(s.focused_window(), Some(a));

    let effects = focus(&mut s, term);
    assert_eq!(s.focused_window(), Some(term));
    assert!(
        broadcasts(&effects).contains(&&StateChange::ScratchpadChanged {
            name: pad_name("term"),
            status: ScratchpadStatus::Open,
        })
    );

    focus(&mut s, a);
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(s.snapshot().scratchpads[0].status, ScratchpadStatus::Closed);
}

#[test]
fn focused_or_unknown_window_does_nothing() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    assert_eq!(focus(&mut s, a), NONE);
    assert_eq!(focus(&mut s, window(99)), NONE);
}

#[test]
fn snapshot_track_matches_the_last_track_change() {
    let mut s = Scenario::desktop();
    s.map("a");
    s.map("b");
    let effects = s.act(Action::FocusPrev);
    let track = broadcasts(&effects)
        .into_iter()
        .find_map(|change| match change {
            StateChange::TrackChanged { track, .. } => Some(track.clone()),
            _ => None,
        })
        .unwrap();
    let snapshot = s.snapshot();
    assert_eq!(snapshot.workspaces[0].track.as_ref(), Some(&track));
    assert!(snapshot.workspaces[1..].iter().all(|w| w.track.is_none()));
}

#[test]
fn focusing_a_window_elsewhere_records_last() {
    let mut s = Scenario::desktop();
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(2))));
    let b = s.map("b");
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(1))));
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(3))));
    focus(&mut s, b);
    assert_eq!(s.focused_window(), Some(b));
    s.act(Action::FocusWorkspace(WorkspaceRef::Last));
    assert_eq!(
        s.focused_workspace(),
        Some(WorkspaceId {
            output: output_id(1),
            number: num(3),
        })
    );
}
