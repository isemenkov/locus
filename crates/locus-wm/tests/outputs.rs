#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{
    NO_CONFIGURES, NONE, Scenario, area, configure, configures, num, output_id, prop, rect,
    redraws, rule, rules,
};
use locus_core::{
    Action, Direction, Logical, OutputInfo, OutputName, OutputRef, Rect, ScaleChange, StateChange,
    WorkspaceId, WorkspaceRef,
};
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{Effect, WmConfig};

fn parked() -> Scenario {
    Scenario::new(&WmConfig::default(), RuleSet::empty())
}

fn info(id: u32, name: &str, focused: bool, area: Rect<Logical>) -> OutputInfo {
    OutputInfo {
        id: output_id(id),
        name: OutputName::new(name).unwrap(),
        focused,
        area,
    }
}

fn name(name: &str) -> OutputRef {
    OutputRef::Name(OutputName::new(name).unwrap())
}

fn send(target: OutputRef, follow: bool) -> Action {
    Action::SendToOutput { target, follow }
}

/// `test` at the origin and `test-2` to its right, both 1920×1080.
fn dual() -> Scenario {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s
}

#[test]
fn windows_mapped_before_any_output_appear_on_adoption() {
    let mut s = parked();
    let a = s.map("a");
    assert_eq!(configures(s.effects()), NO_CONFIGURES);
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.5)));
    assert!(s.focused_workspace().is_none());

    let effects = s.output(1920.0, 1080.0);
    assert_eq!(
        effects,
        [
            configure(a, 1920.0, 1080.0, true),
            configure(b, 960.0, 1080.0, true),
            Effect::Broadcast(StateChange::OutputsChanged {
                outputs: vec![info(1, "test", true, area(1920.0, 1080.0))],
            }),
            Effect::Broadcast(StateChange::WorkspaceFocused { workspace: s.ws(1) }),
            Effect::Redraw(output_id(1)),
        ]
    );
}

#[test]
fn output_change_reconfigures_visible_windows() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::SetColumnWidth(prop(0.5)));
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.5)));
    let effects = s.change_output(output_id(1), 1280.0, 720.0);
    assert_eq!(
        configures(&effects),
        [
            &configure(a, 640.0, 720.0, true),
            &configure(b, 640.0, 720.0, true),
        ]
    );
    assert!(effects.contains(&Effect::Redraw(output_id(1))));
}

#[test]
fn removing_the_only_output_parks_and_readding_restores() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::FocusWorkspace(WorkspaceRef::Next));
    let c = s.map("c");
    let before = s.snapshot().workspaces;

    let effects = s.remove_output(output_id(1));
    assert_eq!(
        effects,
        [Effect::Broadcast(StateChange::OutputsChanged {
            outputs: vec![]
        })]
    );
    let parked = s.snapshot();
    assert!(parked.focused_output.is_none());
    assert_eq!(parked.focused_window, Some(c));
    assert!(s.act(Action::Close).contains(&Effect::RequestClose(c)));

    let effects = s.output(1920.0, 1080.0);
    assert_eq!(
        configures(&effects),
        NO_CONFIGURES,
        "same size, nothing to configure"
    );
    assert!(effects.contains(&Effect::Redraw(output_id(2))));
    let after = s.snapshot().workspaces;
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(
            (old.number, old.layout, old.scroll, old.focus, &old.columns),
            (new.number, new.layout, new.scroll, new.focus, &new.columns)
        );
    }
    assert_eq!(s.columns(1), [a, b]);
    assert_eq!(s.active(), 2);
}

#[test]
fn second_output_gets_its_own_pool_and_no_focus() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let effects = s.output_at(1920.0, 0.0, 1280.0, 1024.0);
    assert_eq!(
        effects,
        [
            Effect::Broadcast(StateChange::OutputsChanged {
                outputs: vec![
                    info(1, "test", true, area(1920.0, 1080.0)),
                    info(2, "test-2", false, rect(1920.0, 0.0, 1280.0, 1024.0)),
                ],
            }),
            Effect::Redraw(output_id(2)),
        ]
    );
    let other = WorkspaceId {
        output: output_id(2),
        number: num(1),
    };
    assert_eq!(s.state.arrangement(other).unwrap().tiles.len(), 0);
    assert_eq!(s.snapshot().workspaces.len(), 18);
    assert_eq!(s.focused_window(), Some(a));

    let effects = s.change_output(output_id(2), 800.0, 600.0);
    assert_eq!(configures(&effects), NO_CONFIGURES);
    assert_eq!(redraws(&effects), [output_id(2)]);
}

#[test]
fn focus_output_by_name_and_next_prev_without_wrap() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.output_at(4480.0, 0.0, 1920.0, 1080.0);
    s.output_at(1920.0, 0.0, 2560.0, 1440.0);
    s.act(Action::FocusOutput(name("test-3")));
    let b = s.map("b");
    assert_eq!(s.focused_output(), Some(output_id(3)));

    let effects = s.act(Action::FocusOutput(name("test")));
    assert_eq!(s.focused_window(), Some(a));
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(a))));
    assert_eq!(redraws(&effects), [output_id(1), output_id(3)]);
    assert_eq!(s.act(Action::FocusOutput(OutputRef::Prev)), NONE);

    s.act(Action::FocusOutput(OutputRef::Next));
    assert_eq!(s.focused_output(), Some(output_id(3)), "sorted by x");
    assert_eq!(s.focused_window(), Some(b));
    s.act(Action::FocusOutput(OutputRef::Next));
    assert_eq!(s.focused_output(), Some(output_id(2)));
    assert_eq!(s.focused_window(), None);
    assert_eq!(s.act(Action::FocusOutput(OutputRef::Next)), NONE);
    s.act(Action::FocusOutput(OutputRef::Prev));
    assert_eq!(s.focused_output(), Some(output_id(3)));

    assert_eq!(s.act(Action::FocusOutput(name("nope"))), NONE);
    assert_eq!(s.act(Action::FocusOutput(name("test-3"))), NONE);
}

#[test]
fn scale_output_names_the_focused_or_the_given_output() {
    let scale = |output: Option<&str>| Action::ScaleOutput {
        output: output.map(|name| OutputName::new(name).unwrap()),
        change: ScaleChange::By(0.25),
    };
    let effect = |n| Effect::ScaleOutput {
        id: output_id(n),
        change: ScaleChange::By(0.25),
    };
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    let before = s.snapshot();
    assert_eq!(s.act(scale(None)), [effect(1)]);
    assert_eq!(s.act(scale(Some("test-2"))), [effect(2)]);
    assert_eq!(s.act(scale(Some("nope"))), NONE);
    assert_eq!(s.snapshot(), before, "the model waits for OutputChanged");

    s.act(Action::FocusOutput(OutputRef::Next));
    assert_eq!(s.act(scale(None)), [effect(2)]);

    s.remove_output(output_id(2));
    s.remove_output(output_id(1));
    assert_eq!(s.act(scale(None)), NONE);
    assert_eq!(s.act(scale(Some("test"))), NONE);
}

#[test]
fn focus_output_by_direction() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.output_at(0.0, 1080.0, 1920.0, 1080.0);
    s.output_at(1920.0, 1080.0, 1920.0, 1080.0);
    let dir = |d| Action::FocusOutput(OutputRef::Dir(d));

    assert_eq!(s.act(dir(Direction::Up)), NONE);
    assert_eq!(s.act(dir(Direction::Left)), NONE);
    s.act(dir(Direction::Right));
    assert_eq!(s.focused_output(), Some(output_id(2)));
    s.act(dir(Direction::Down));
    assert_eq!(
        s.focused_output(),
        Some(output_id(4)),
        "straight below beats diagonal"
    );
    s.act(dir(Direction::Left));
    assert_eq!(s.focused_output(), Some(output_id(3)));
    s.act(dir(Direction::Up));
    assert_eq!(s.focused_output(), Some(output_id(1)));
    s.act(dir(Direction::Down));
    assert_eq!(s.focused_output(), Some(output_id(3)));
}

#[test]
fn direction_ties_break_by_id() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, -540.0, 1920.0, 1080.0);
    s.output_at(1920.0, 540.0, 1920.0, 1080.0);
    s.act(Action::FocusOutput(OutputRef::Dir(Direction::Right)));
    assert_eq!(s.focused_output(), Some(output_id(2)));
}

#[test]
fn send_to_output_without_follow() {
    let mut s = dual();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.5)));

    let effects = s.act(send(OutputRef::Next, false));
    assert_eq!(s.columns_on(output_id(1), 1), [a]);
    assert_eq!(s.columns_on(output_id(2), 1), [b]);
    assert_eq!(s.focused_output(), Some(output_id(1)));
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(configures(&effects), NO_CONFIGURES);
    assert_eq!(s.fake.windows[&b], (common::size(960.0, 1080.0), true));
    assert_eq!(s.width_of(b), prop(0.5));
    assert_eq!(redraws(&effects), [output_id(1), output_id(2)]);
}

#[test]
fn send_to_output_with_follow() {
    let mut s = dual();
    let a = s.map("a");
    s.act(Action::FocusOutput(OutputRef::Next));
    let c = s.map("c");
    s.act(Action::FocusOutput(OutputRef::Prev));
    let b = s.map("b");

    s.act(send(name("test-2"), true));
    assert_eq!(s.columns_on(output_id(2), 1), [c, b]);
    assert_eq!(s.focused_output(), Some(output_id(2)));
    assert_eq!(s.focused_window(), Some(b));
    assert_eq!(s.columns_on(output_id(1), 1), [a]);

    assert_eq!(s.act(send(OutputRef::Next, true)), NONE, "no output there");
    assert_eq!(s.act(send(name("test-2"), true)), NONE, "same output");
    s.act(Action::FocusOutput(OutputRef::Prev));
    s.unmap(a);
    assert_eq!(s.act(send(OutputRef::Next, true)), NONE, "empty track");
}

#[test]
fn rule_output_places_without_moving_focus() {
    let mut s = Scenario::new(
        &WmConfig::default(),
        rules(vec![
            rule(
                "web",
                "web",
                RuleEffects::default()
                    .with_output(OutputName::new("test-2").unwrap())
                    .with_workspace(num(3)),
            ),
            rule(
                "far",
                "far",
                RuleEffects::default().with_output(OutputName::new("HDMI-9").unwrap()),
            ),
        ]),
    );
    s.output(1920.0, 1080.0);
    s.output_at(1920.0, 0.0, 2560.0, 1440.0);
    let a = s.map("a");
    let web = s.map("web");
    assert_eq!(s.columns_on(output_id(2), 3), [web]);
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(
        configures(s.effects()),
        [&configure(web, 2560.0, 1440.0, false)]
    );
    assert_eq!(redraws(s.effects()), common::NO_REDRAWS);

    let far = s.map("far");
    assert_eq!(s.columns_on(output_id(1), 1), [a, far]);
    assert_eq!(s.focused_window(), Some(far));
}

#[test]
fn removing_a_secondary_output_migrates_into_same_index_workspaces() {
    let mut s = dual();
    let a = s.map("a");
    s.act(Action::FocusOutput(OutputRef::Next));
    let c = s.map("c");
    s.act(Action::SetColumnWidth(prop(0.5)));
    let d = s.map("d");
    s.act(Action::FocusPrev);
    s.act(Action::FocusWorkspace(WorkspaceRef::Number(num(3))));
    let late = s.map("e");
    s.act(Action::SetColumnWidth(prop(0.25)));

    s.remove_output(output_id(2));
    assert_eq!(s.columns(1), [a, c, d]);
    assert_eq!(s.focus_of(1), Some(a), "target focus kept");
    assert_eq!(s.columns(3), [late]);
    assert_eq!(s.focus_of(3), Some(late), "empty target takes source focus");
    assert_eq!(s.width_of(c), prop(0.5));
    assert_eq!(s.width_of(late), prop(0.25));
    assert_eq!(s.focused_output(), Some(output_id(1)));
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(s.active(), 1, "primary keeps its active workspace");
}

#[test]
fn removing_the_primary_makes_the_next_oldest_primary() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.output_at(3840.0, 0.0, 1920.0, 1080.0);
    s.act(Action::FocusOutput(name("test-3")));
    let b = s.map("b");

    s.remove_output(output_id(1));
    let snapshot = s.snapshot();
    assert_eq!(snapshot.outputs[0].id, output_id(2));
    assert_eq!(s.columns_on(output_id(2), 1), [a]);
    assert_eq!(
        s.focused_output(),
        Some(output_id(3)),
        "focus not on removed"
    );
    assert_eq!(s.focused_window(), Some(b));
}

#[test]
fn removing_the_focused_secondary_focuses_primary() {
    let mut s = dual();
    let a = s.map("a");
    s.act(Action::FocusOutput(OutputRef::Next));
    let b = s.map("b");
    let effects = s.remove_output(output_id(2));
    assert_eq!(s.focused_output(), Some(output_id(1)));
    assert_eq!(s.focused_window(), Some(a));
    assert_eq!(s.columns(1), [a, b]);
    assert!(effects.contains(&configure(b, 1920.0, 1080.0, false)));
    assert!(
        effects.contains(&Effect::Broadcast(StateChange::WorkspaceFocused {
            workspace: s.ws(1)
        }))
    );
}

#[test]
fn output_change_on_an_unfocused_output_touches_only_its_windows() {
    let mut s = dual();
    s.map("a");
    s.act(Action::FocusOutput(OutputRef::Next));
    let b = s.map("b");
    s.act(Action::FocusOutput(OutputRef::Prev));
    let effects = s.change_output(output_id(2), 1280.0, 720.0);
    assert_eq!(configures(&effects), [&configure(b, 1280.0, 720.0, true)]);
    assert_eq!(redraws(&effects), [output_id(2)]);
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::SetKeyboardFocus(_)))
    );
    let animated: Vec<_> = common::animations(&effects)
        .iter()
        .map(|r| r.window)
        .collect();
    assert_eq!(animated, [b], "only the changed output's windows move");
}

#[test]
fn removing_unknown_output_is_a_no_op() {
    let mut s = Scenario::desktop();
    assert_eq!(
        s.send(
            "remove unknown",
            locus_wm::Event::OutputRemoved(output_id(9))
        ),
        NONE
    );
    assert_eq!(s.change_output(output_id(9), 10.0, 10.0), NONE);
}

#[test]
fn hotplug_session() {
    let mut s = parked();
    s.map("foot");
    s.output(1920.0, 1080.0);
    s.map("firefox");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.output_at(1920.0, 0.0, 2560.0, 1440.0);
    s.act(Action::FocusOutput(OutputRef::Next));
    s.map("mpv");
    s.act(send(OutputRef::Prev, false));
    s.map("mail");
    s.remove_output(output_id(1));
    s.change_output(output_id(2), 1280.0, 720.0);
    s.remove_output(output_id(2));
    s.map("htop");
    s.output(1920.0, 1080.0);
    insta::assert_snapshot!(format!("{}\n{}", s.log(), s.render()));
}
