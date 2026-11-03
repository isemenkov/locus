#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{NONE, Scenario, configure, configures, fixed, num, prop, rule, rules, window};
use locus_core::{
    Action, ColumnWidth, LayoutKind, StateChange, TrackDirection, WidthDelta, WorkspaceRef,
};
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{Effect, WmConfig};

fn three() -> (Scenario, [locus_core::WindowId; 3]) {
    let mut s = Scenario::desktop();
    let ids = [s.map("a"), s.map("b"), s.map("c")];
    (s, ids)
}

#[test]
fn focus_moves_along_track_without_wrapping() {
    let (mut s, [a, b, c]) = three();
    assert_eq!(s.snapshot().focused_window, Some(c));
    assert_eq!(s.act(Action::FocusNext), NONE);

    let effects = s.act(Action::FocusPrev);
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(b))));
    assert!(
        effects.contains(&Effect::Broadcast(StateChange::FocusChanged {
            window: Some(b)
        }))
    );
    assert!(effects.contains(&configure(b, 1920.0, 1080.0, true)));
    assert!(effects.contains(&configure(c, 1920.0, 1080.0, false)));

    s.act(Action::FocusPrev);
    assert_eq!(s.snapshot().focused_window, Some(a));
    assert_eq!(s.act(Action::FocusPrev), NONE);
    assert_eq!(s.snapshot().workspaces[0].scroll.0, 0.0);
}

#[test]
fn focus_on_empty_track_is_a_no_op() {
    let mut s = Scenario::desktop();
    assert_eq!(s.act(Action::FocusNext), NONE);
    assert_eq!(s.act(Action::FocusPrev), NONE);
    assert_eq!(s.act(Action::MoveColumn(TrackDirection::Left)), NONE);
    assert_eq!(s.act(Action::Close), NONE);
}

#[test]
fn move_column_swaps_with_neighbour_and_keeps_focus() {
    let (mut s, [a, b, c]) = three();
    assert_eq!(s.act(Action::MoveColumn(TrackDirection::Right)), NONE);

    let effects = s.act(Action::MoveColumn(TrackDirection::Left));
    assert_eq!(s.columns(1), [a, c, b]);
    assert_eq!(s.snapshot().focused_window, Some(c));
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Broadcast(StateChange::TrackChanged { .. })))
    );

    s.act(Action::MoveColumn(TrackDirection::Left));
    assert_eq!(s.columns(1), [c, a, b]);
    assert_eq!(s.act(Action::MoveColumn(TrackDirection::Left)), NONE);
    assert_eq!(s.snapshot().focused_window, Some(c));
}

#[test]
fn move_column_reorders_in_every_layout() {
    for layout in [LayoutKind::Stack, LayoutKind::Grid] {
        let (mut s, [a, b, c]) = three();
        s.act(Action::SetLayout(layout));
        s.act(Action::MoveColumn(TrackDirection::Left));
        assert_eq!(s.columns(1), [a, c, b], "{layout:?}");
    }
}

#[test]
fn resize_in_the_widths_own_unit() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::ResizeColumn(WidthDelta::Proportion(-0.5)));
    assert_eq!(s.width_of(a), prop(0.5));
    assert_eq!(
        configures(s.effects()),
        [&configure(a, 960.0, 1080.0, true)]
    );

    s.act(Action::SetColumnWidth(fixed(800)));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(-100)));
    assert_eq!(s.width_of(a), fixed(700));
}

#[test]
fn resize_across_units_goes_through_pixels() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(40)));
    assert_eq!(s.width_of(a), fixed(1000));

    s.act(Action::SetColumnWidth(fixed(960)));
    s.act(Action::ResizeColumn(WidthDelta::Proportion(0.25)));
    assert_eq!(s.width_of(a), prop(0.75));
}

#[test]
fn resize_round_trip_through_pixels_is_stable_with_gaps() {
    let config = locus_wm::WmConfig {
        style: locus_layout::LayoutStyle::new(10.0, 20.0).unwrap(),
        ..locus_wm::WmConfig::default()
    };
    let mut s = Scenario::new(&config, locus_rules::RuleSet::empty());
    s.output(1920.0, 1080.0);
    let a = s.map("a");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(0)));
    let ColumnWidth::Fixed(px) = s.width_of(a) else {
        panic!("expected a fixed width");
    };
    s.act(Action::ResizeColumn(WidthDelta::Proportion(0.0)));
    let ColumnWidth::Proportion(p) = s.width_of(a) else {
        panic!("expected a proportion");
    };
    assert_eq!(px.get(), 935);
    assert!((p.get() - 0.5).abs() < 1e-3, "{p:?}");
}

#[test]
fn resize_clamps() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::ResizeColumn(WidthDelta::Proportion(-5.0)));
    assert_eq!(s.width_of(a), prop(0.1));
    s.act(Action::ResizeColumn(WidthDelta::Proportion(5.0)));
    assert_eq!(s.width_of(a), ColumnWidth::FULL);
    assert_eq!(
        s.act(Action::ResizeColumn(WidthDelta::Proportion(0.1))),
        NONE
    );
    assert_eq!(
        s.act(Action::ResizeColumn(WidthDelta::Proportion(f32::NAN))),
        NONE
    );

    s.act(Action::SetColumnWidth(fixed(500)));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(-10_000)));
    assert_eq!(s.width_of(a), fixed(64));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(i32::MAX)));
    assert_eq!(s.width_of(a), fixed(1920));
}

#[test]
fn resize_and_set_width_are_scroll_only() {
    for layout in [LayoutKind::Stack, LayoutKind::Grid] {
        let mut s = Scenario::desktop();
        let a = s.map("a");
        s.act(Action::SetLayout(layout));
        assert_eq!(
            s.act(Action::ResizeColumn(WidthDelta::Proportion(-0.5))),
            NONE
        );
        assert_eq!(s.act(Action::SetColumnWidth(prop(0.5))), NONE);
        assert_eq!(s.width_of(a), ColumnWidth::FULL);
    }
}

#[test]
fn close_only_requests() {
    let (mut s, [_, _, c]) = three();
    let before = s.snapshot();
    assert_eq!(s.act(Action::Close), [Effect::RequestClose(c)]);
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.fake.close_requests, [c]);
}

#[test]
fn unmapping_focused_middle_column_focuses_right_neighbour() {
    let (mut s, [a, b, c]) = three();
    s.act(Action::FocusPrev);
    s.unmap(b);
    assert_eq!(s.columns(1), [a, c]);
    assert_eq!(s.snapshot().focused_window, Some(c));
    assert_eq!(s.snapshot().workspaces[0].scroll.0, 1920.0);
}

#[test]
fn unmapping_focused_last_column_focuses_left_neighbour() {
    let (mut s, [a, b, c]) = three();
    let effects = s.unmap(c);
    assert_eq!(s.columns(1), [a, b]);
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(b))));
    assert!(effects.contains(&configure(b, 1920.0, 1080.0, true)));
}

#[test]
fn unmapping_unfocused_column_keeps_focus() {
    let (mut s, [a, b, c]) = three();
    let effects = s.unmap(a);
    assert_eq!(s.columns(1), [b, c]);
    assert_eq!(s.snapshot().focused_window, Some(c));
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::SetKeyboardFocus(_)))
    );
}

#[test]
fn unmapping_only_column_clears_focus() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let effects = s.unmap(a);
    assert!(effects.contains(&Effect::SetKeyboardFocus(None)));
    assert!(
        effects.contains(&Effect::Broadcast(StateChange::FocusChanged {
            window: None
        }))
    );
    assert_eq!(s.snapshot().focused_window, None);
}

/// Three columns with the middle one focused, then a fourth mapped at the end.
fn opened_from_middle() -> (Scenario, [locus_core::WindowId; 4]) {
    let (mut s, [first, origin, third]) = three();
    s.act(Action::FocusPrev);
    let opened = s.map("d");
    assert_eq!(s.columns(1), [first, origin, third, opened]);
    assert_eq!(s.focused_window(), Some(opened));
    (s, [first, origin, third, opened])
}

fn send_to_second() -> Action {
    Action::SendToWorkspace {
        target: WorkspaceRef::Number(num(2)),
        follow: false,
    }
}

#[test]
fn closing_a_just_opened_window_returns_focus_to_its_origin() {
    let (mut s, [first, origin, third, opened]) = opened_from_middle();
    let effects = s.unmap(opened);
    assert_eq!(s.columns(1), [first, origin, third]);
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(origin))));
    assert_eq!(s.snapshot().workspaces[0].scroll.0, 1920.0);
}

#[test]
fn focus_moved_after_opening_forgets_the_origin() {
    let (mut s, [_, _, third, opened]) = opened_from_middle();
    s.act(Action::FocusPrev);
    s.act(Action::FocusNext);
    assert_eq!(s.focused_window(), Some(opened));
    s.unmap(opened);
    assert_eq!(s.focused_window(), Some(third));
}

#[test]
fn closed_origin_falls_back_to_the_neighbour() {
    let (mut s, [first, origin, third, opened]) = opened_from_middle();
    s.unmap(origin);
    assert_eq!(s.focused_window(), Some(opened));
    s.unmap(opened);
    assert_eq!(s.columns(1), [first, third]);
    assert_eq!(s.focused_window(), Some(third));
}

#[test]
fn origin_sent_away_falls_back_to_the_neighbour() {
    let (mut s, [first, origin, third, opened]) = opened_from_middle();
    s.act(Action::FocusPrev);
    s.act(Action::FocusPrev);
    s.act(send_to_second());
    s.act(Action::FocusNext);
    assert_eq!(s.focused_window(), Some(opened));
    s.unmap(opened);
    assert_eq!(s.columns(1), [first, third]);
    assert_eq!(s.columns(2), [origin]);
    assert_eq!(s.focused_window(), Some(third));
}

#[test]
fn sending_a_just_opened_window_away_returns_focus_to_its_origin() {
    let (mut s, [first, origin, third, opened]) = opened_from_middle();
    s.act(send_to_second());
    assert_eq!(s.columns(1), [first, origin, third]);
    assert_eq!(s.columns(2), [opened]);
    assert_eq!(s.focused_window(), Some(origin));
}

#[test]
fn window_that_did_not_take_focus_leaves_it_on_close() {
    let config = WmConfig {
        focus_new: false,
        ..WmConfig::default()
    };
    let mut s = Scenario::new(&config, RuleSet::empty());
    s.output(1920.0, 1080.0);
    let first = s.map("a");
    let origin = s.map("b");
    let third = s.map("c");
    s.act(Action::FocusNext);
    let opened = s.map("d");
    assert_eq!(s.focused_window(), Some(origin));
    s.unmap(opened);
    assert_eq!(s.columns(1), [first, origin, third]);
    assert_eq!(s.focused_window(), Some(origin));
}

#[test]
fn window_opened_on_an_inactive_workspace_takes_no_focus_to_return() {
    let mut s = Scenario::new(
        &WmConfig::default(),
        rules(vec![rule(
            "mail",
            "mail",
            RuleEffects::default().with_workspace(num(2)).focus(true),
        )]),
    );
    s.output(1920.0, 1080.0);
    let x = s.map("x");
    let y = s.map("y");
    s.act(send_to_second());
    let m = s.map("mail");
    assert_eq!(s.columns(2), [y, m]);
    assert_eq!(s.focus_of(2), Some(y));
    s.unmap(m);
    assert_eq!(s.focus_of(2), Some(y));
    assert_eq!(s.focused_window(), Some(x));
}

#[test]
fn unknown_windows_are_ignored() {
    let (mut s, _) = three();
    let before = s.snapshot();
    assert_eq!(s.unmap(window(99)), NONE);
    assert_eq!(
        s.send(
            "props #99",
            locus_wm::Event::WindowPropsChanged {
                id: window(99),
                props: locus_core::WindowProps::toplevel("x"),
            },
        ),
        NONE
    );
    assert_eq!(
        s.send("urgent #99", locus_wm::Event::Urgent(window(99))),
        NONE
    );
    assert_eq!(s.snapshot(), before);
}

#[test]
fn half_columns_session() {
    let mut s = Scenario::desktop();
    let a = s.map("foot");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.map("firefox");
    s.map("mpv");
    s.act(Action::FocusPrev);
    s.act(Action::FocusPrev);
    s.act(Action::MoveColumn(TrackDirection::Right));
    s.act(Action::ResizeColumn(WidthDelta::Pixels(-200)));
    s.unmap(a);
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}
