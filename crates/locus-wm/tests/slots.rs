#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{Scenario, configures, num, prop, rule, rules};
use locus_core::{Action, LayoutKind, TrackDirection, WindowId};
use locus_rules::RuleEffects;
use locus_wm::{Effect, WmConfig};

fn slotted(apps: &[(&str, u8)], extra: &RuleEffects) -> Scenario {
    let mut s = Scenario::new(
        &WmConfig::default(),
        rules(
            apps.iter()
                .map(|&(app, slot)| rule(app, app, extra.clone().with_slot(slot)))
                .collect(),
        ),
    );
    s.output(1920.0, 1080.0);
    s
}

fn x_of(s: &Scenario, id: WindowId) -> f64 {
    s.state
        .arrangement(s.ws(1))
        .unwrap()
        .tiles
        .iter()
        .find(|t| t.window == id)
        .unwrap()
        .rect
        .min_x()
}

#[test]
fn slotted_windows_keep_their_order_whatever_order_they_map_in() {
    let mut s = slotted(&[("a", 1), ("b", 2), ("c", 3)], &RuleEffects::default());
    let c = s.map("c");
    let a = s.map("a");
    let b = s.map("b");
    assert_eq!(s.columns(1), [a, b, c]);
    assert_eq!(s.snapshot().focused_window, Some(b));
}

#[test]
fn equal_slots_keep_map_order() {
    let mut s = slotted(&[("a", 1), ("b", 1), ("z", 0)], &RuleEffects::default());
    let b = s.map("b");
    let a = s.map("a");
    let b2 = s.map("b");
    let z = s.map("z");
    assert_eq!(s.columns(1), [z, b, a, b2]);
}

#[test]
fn unslotted_windows_append_and_are_not_compared() {
    let mut s = slotted(
        &[("one", 1), ("two", 2), ("three", 3), ("zero", 0)],
        &RuleEffects::default(),
    );
    let one = s.map("one");
    let three = s.map("three");
    let plain = s.map("plain");
    assert_eq!(s.columns(1), [one, three, plain]);
    let zero = s.map("zero");
    let two = s.map("two");
    let last = s.map("plain");
    assert_eq!(s.columns(1), [zero, one, two, three, plain, last]);
}

#[test]
fn slots_order_a_workspace_out_of_view_without_moving_focus() {
    let mut s = slotted(
        &[("a", 1), ("b", 2)],
        &RuleEffects::default().with_workspace(num(2)),
    );
    let foot = s.map("foot");
    let b = s.map("b");
    let a = s.map("a");
    assert_eq!(s.columns(2), [a, b]);
    assert_eq!(s.focus_of(2), Some(b));
    assert_eq!(s.active(), 1);
    assert_eq!(s.snapshot().focused_window, Some(foot));
}

#[test]
fn a_moved_column_keeps_its_slot() {
    let mut s = slotted(
        &[("one", 1), ("two", 2), ("three", 3), ("again", 2)],
        &RuleEffects::default(),
    );
    let one = s.map("one");
    let two = s.map("two");
    s.act(Action::MoveColumn(TrackDirection::Left));
    assert_eq!(s.columns(1), [two, one]);
    let three = s.map("three");
    assert_eq!(s.columns(1), [two, one, three]);
    let again = s.map("again");
    assert_eq!(s.columns(1), [two, one, again, three]);
}

#[test]
fn a_column_inserted_before_the_focus_keeps_the_focus_in_place() {
    let mut s = slotted(
        &[("late", 5), ("early", 1)],
        &RuleEffects::default().with_width(prop(0.3)).focus(false),
    );
    for _ in 0..6 {
        s.map("late");
    }
    s.act(Action::FocusNext);
    let focus = s.snapshot().focused_window.unwrap();
    let before = x_of(&s, focus);
    assert!(before > 0.0);
    let early = s.map("early");
    assert_eq!(s.columns(1)[0], early);
    assert_eq!(s.snapshot().focused_window, Some(focus));
    assert!((x_of(&s, focus) - before).abs() < 1e-9);
}

#[test]
fn a_pending_slotted_window_is_predicted_where_it_maps() {
    let mut s = slotted(
        &[("a", 1), ("b", 2)],
        &RuleEffects::default().with_width(prop(0.4)),
    );
    s.map("b");
    let a = s.pend("a");
    let effects = s.map_pending(a);
    assert!(
        !configures(&effects)
            .iter()
            .any(|e| matches!(e, Effect::Configure { id, .. } if *id == a))
    );
    assert_eq!(s.columns(1)[0], a);
}

#[test]
fn a_column_inserted_before_the_focus_of_a_grid_keeps_the_scroll() {
    let mut s = slotted(
        &[("late", 5), ("early", 1)],
        &RuleEffects::default().with_width(prop(0.3)).focus(false),
    );
    for _ in 0..3 {
        s.map("late");
    }
    s.act(Action::SetLayout(LayoutKind::Grid));
    let scroll = s.snapshot().workspaces[0].scroll;
    let early = s.map("early");
    assert_eq!(s.columns(1)[0], early);
    assert_eq!(s.snapshot().workspaces[0].scroll, scroll);
}
