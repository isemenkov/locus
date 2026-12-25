#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{NONE, Scenario, config, configure, num, prop, rule, rules, window};
use locus_core::{Action, Command, LayoutKind, StateChange, WindowProps};
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{Effect, Event, WmConfig};

fn with_rules(rules: RuleSet) -> Scenario {
    let mut s = Scenario::new(&WmConfig::default(), rules);
    s.output(1920.0, 1080.0);
    s
}

#[test]
fn new_windows_append_at_end_and_take_focus() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusPrev);
    let c = s.map("c");
    assert_eq!(s.columns(1), [a, b, c]);
    assert_eq!(s.snapshot().focused_window, Some(c));
}

#[test]
fn rule_workspace_does_not_switch_and_only_fills_empty_focus() {
    let mut s = with_rules(rules(vec![rule(
        "mail",
        "mail",
        RuleEffects::default().with_workspace(num(3)),
    )]));
    let foot = s.map("foot");
    let m1 = s.map("mail");
    assert_eq!(s.columns(3), [m1]);
    assert_eq!(s.focus_of(3), Some(m1));
    assert_eq!(s.active(), 1);
    assert_eq!(s.snapshot().focused_window, Some(foot));
    assert_eq!(
        common::configures(s.effects()),
        [&configure(m1, 1920.0, 1080.0, false)]
    );
    assert!(!s.effects().iter().any(|e| matches!(
        e,
        Effect::SetKeyboardFocus(_)
            | Effect::Redraw(_)
            | Effect::Broadcast(
                StateChange::WorkspaceFocused { .. } | StateChange::FocusChanged { .. }
            )
    )));

    let m2 = s.map("mail");
    assert_eq!(s.columns(3), [m1, m2]);
    assert_eq!(s.focus_of(3), Some(m1));
}

#[test]
fn rule_focus_false_keeps_focus_unless_track_is_empty() {
    let mut s = with_rules(rules(vec![rule(
        "quiet",
        "quiet",
        RuleEffects::default().focus(false),
    )]));
    let q1 = s.map("quiet");
    assert_eq!(s.snapshot().focused_window, Some(q1));
    let foot = s.map("foot");
    let q2 = s.map("quiet");
    assert_eq!(s.snapshot().focused_window, Some(foot));
    assert_eq!(s.columns(1), [q1, foot, q2]);
}

#[test]
fn config_focus_new_false() {
    let config = WmConfig {
        focus_new: false,
        ..WmConfig::default()
    };
    let mut s = Scenario::new(
        &config,
        rules(vec![rule(
            "loud",
            "loud",
            RuleEffects::default().focus(true),
        )]),
    );
    s.output(1920.0, 1080.0);
    let a = s.map("a");
    s.map("b");
    assert_eq!(s.snapshot().focused_window, Some(a));
    let loud = s.map("loud");
    assert_eq!(s.snapshot().focused_window, Some(loud));
}

#[test]
fn rule_and_default_width() {
    let config = WmConfig {
        default_width: prop(0.5),
        ..WmConfig::default()
    };
    let mut s = Scenario::new(
        &config,
        rules(vec![rule(
            "pip",
            "pip",
            RuleEffects::default().with_width(prop(0.25)),
        )]),
    );
    s.output(1920.0, 1080.0);
    let a = s.map("a");
    let pip = s.map("pip");
    assert_eq!(s.width_of(a), prop(0.5));
    assert_eq!(s.width_of(pip), prop(0.25));
}

#[test]
fn rule_layout_sets_target_workspace_layout() {
    let mut s = with_rules(rules(vec![
        rule(
            "gimp",
            "gimp",
            RuleEffects::default().with_layout(LayoutKind::Grid),
        ),
        rule(
            "media",
            "media",
            RuleEffects::default()
                .with_workspace(num(5))
                .with_layout(LayoutKind::Stack),
        ),
    ]));
    s.map("gimp");
    assert!(
        s.effects()
            .contains(&Effect::Broadcast(StateChange::LayoutChanged {
                workspace: s.ws(1),
                layout: LayoutKind::Grid,
            }))
    );
    s.map("media");
    assert!(
        s.effects()
            .contains(&Effect::Broadcast(StateChange::LayoutChanged {
                workspace: s.ws(5),
                layout: LayoutKind::Stack,
            }))
    );
    assert_eq!(s.active(), 1);
    let gimp2 = s.map("gimp");
    assert!(
        !s.effects()
            .iter()
            .any(|e| matches!(e, Effect::Broadcast(StateChange::LayoutChanged { .. }))),
        "layout already grid"
    );
    assert_eq!(s.snapshot().focused_window, Some(gimp2));
}

#[test]
fn out_of_range_rule_workspace_falls_back_to_active() {
    let mut s = Scenario::new(
        &config(3),
        rules(vec![rule(
            "far",
            "far",
            RuleEffects::default().with_workspace(num(12)),
        )]),
    );
    s.output(1920.0, 1080.0);
    s.act(Action::FocusWorkspace(locus_core::WorkspaceRef::Number(
        num(2),
    )));
    let far = s.map("far");
    assert_eq!(s.columns(2), [far]);
}

#[test]
fn props_change_broadcasts_title_and_never_moves() {
    let mut s = with_rules(rules(vec![rule(
        "mail",
        "mail",
        RuleEffects::default().with_workspace(num(3)),
    )]));
    let foot = s.map("foot");
    let effects = s.send(
        "props",
        Event::WindowPropsChanged {
            id: foot,
            props: WindowProps::toplevel("mail").with_title("inbox"),
        },
    );
    assert_eq!(
        effects,
        [Effect::Broadcast(StateChange::TitleChanged {
            window: foot,
            title: Some("inbox".to_owned()),
        })]
    );
    assert_eq!(s.columns(1), [foot]);
    assert_eq!(
        s.snapshot().workspaces[0].columns[0].app_id.as_deref(),
        Some("mail")
    );
    assert_eq!(
        s.send(
            "props again",
            Event::WindowPropsChanged {
                id: foot,
                props: WindowProps::toplevel("other").with_title("inbox"),
            },
        ),
        NONE
    );
}

#[test]
fn urgency_is_state_until_focused() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    assert_eq!(s.urgent(a), NONE, "the keyboard focus is never urgent");
    let b = s.map("b");
    assert_eq!(
        s.urgent(a),
        [Effect::Broadcast(StateChange::Urgent { window: a })]
    );
    assert!(s.snapshot().workspaces[0].urgent);
    assert_eq!(
        s.urgent(a),
        [Effect::Broadcast(StateChange::Urgent { window: a })],
        "repeats still broadcast"
    );
    s.act(Action::FocusPrev);
    assert!(!s.snapshot().workspaces[0].urgent);
    s.urgent(b);
    s.unmap(b);
    assert!(!s.snapshot().workspaces[0].urgent, "unmap clears urgency");
    assert_eq!(s.urgent(window(42)), NONE);
}

#[test]
fn power_outputs_is_an_effect_and_changes_nothing() {
    let mut s = Scenario::new(&WmConfig::default(), RuleSet::empty());
    let before = s.state.snapshot();
    assert_eq!(
        s.act(Action::PowerOutputs(false)),
        [Effect::OutputPower { on: false }]
    );
    assert_eq!(s.fake.power, Some(false));
    assert_eq!(
        s.act(Action::PowerOutputs(true)),
        [Effect::OutputPower { on: true }]
    );
    assert_eq!(s.state.snapshot(), before);
}

#[test]
fn lock_is_an_effect_and_changes_nothing() {
    let mut s = Scenario::new(&WmConfig::default(), RuleSet::empty());
    let before = s.state.snapshot();
    assert_eq!(s.act(Action::Lock), [Effect::Lock]);
    assert_eq!(s.fake.locks, 1);
    assert_eq!(s.state.snapshot(), before);
}

#[test]
fn spawn_quit_and_tick() {
    let mut s = Scenario::new(&WmConfig::default(), RuleSet::empty());
    let foot = Command::new(["foot"]).unwrap();
    assert_eq!(s.act(Action::Spawn(foot.clone())), [Effect::Spawn(foot)]);
    assert_eq!(s.act(Action::Quit), [Effect::Exit]);
    assert!(s.fake.exited);
    assert_eq!(s.tick(), NONE);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "mapped twice")]
fn duplicate_map_trips_debug_assert() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.send(
        "map again",
        Event::WindowMapped {
            id: a,
            props: WindowProps::toplevel("a"),
        },
    );
}

#[test]
#[cfg(not(debug_assertions))]
fn duplicate_map_is_ignored() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let effects = s.send(
        "map again",
        Event::WindowMapped {
            id: a,
            props: WindowProps::toplevel("b"),
        },
    );
    assert_eq!(effects, NONE);
}

#[test]
fn placement_session() {
    let mut s = Scenario::new(
        &config(4),
        rules(vec![
            rule(
                "mail",
                "mail",
                RuleEffects::default().with_workspace(num(2)).focus(false),
            ),
            rule(
                "pip",
                "pip",
                RuleEffects::default().with_width(prop(0.3)).focus(false),
            ),
            rule(
                "gimp",
                "gimp",
                RuleEffects::default().with_layout(LayoutKind::Stack),
            ),
        ]),
    );
    s.output(1920.0, 1080.0);
    s.map("foot");
    s.map("mail");
    s.map("pip");
    s.map("gimp");
    s.map("mail");
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}
