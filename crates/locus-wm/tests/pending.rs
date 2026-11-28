#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{
    NONE, Scenario, configure, configures, num, output_id, pad_def, pad_name, rule, rules, size,
};
use locus_core::{
    Action, LayoutKind, OutputName, ScratchpadStatus, StateChange, WindowProps, WindowRole,
};
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{Effect, WmConfig};

fn grid(rules: RuleSet) -> Scenario {
    let config = WmConfig {
        default_layout: LayoutKind::Grid,
        ..WmConfig::default()
    };
    let mut s = Scenario::new(&config, rules);
    s.output(1920.0, 1080.0);
    s
}

#[test]
fn a_pending_window_is_only_configured_to_its_future_size() {
    let mut s = grid(RuleSet::empty());
    let a = s.map("a");
    let before = s.snapshot();
    let b = s.pend("b");
    assert_eq!(s.effects(), [configure(b, 960.0, 1080.0, true)]);
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.state.pending_output(b), Some(output_id(1)));
    assert_eq!(s.state.pending_output(a), None);

    let effects = s.map_pending(b);
    assert_eq!(configures(&effects), [&configure(a, 960.0, 1080.0, true)]);
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(b))));
    assert!(effects.contains(&Effect::Redraw(output_id(1))));
    assert_eq!(s.columns(1), [a, b]);
    assert_eq!(s.state.pending_output(b), None);
}

#[test]
fn a_pending_window_follows_layout_changes() {
    let mut s = grid(RuleSet::empty());
    let p = s.pend("p");
    assert_eq!(
        configures(s.effects()),
        [&configure(p, 1920.0, 1080.0, true)]
    );
    let q = s.map("q");
    assert_eq!(
        configures(s.effects()),
        [
            &configure(q, 1920.0, 1080.0, true),
            &configure(p, 960.0, 1080.0, true)
        ]
    );
    let effects = s.map_pending(p);
    assert_eq!(configures(&effects), [&configure(q, 960.0, 1080.0, true)]);
}

#[test]
fn props_changes_re_predict_a_pending_window() {
    let mut s = grid(rules(vec![rule(
        "mail",
        "mail",
        RuleEffects::default().with_workspace(num(2)),
    )]));
    s.map("a");
    let x = s.pend("x");
    assert_eq!(
        configures(s.effects()),
        [&configure(x, 960.0, 1080.0, true)]
    );
    let effects = s.change_props(x, WindowProps::toplevel("mail"));
    assert_eq!(effects, [configure(x, 1920.0, 1080.0, true)]);
    let effects = s.map_pending(x);
    assert_eq!(configures(&effects), [&configure(x, 1920.0, 1080.0, false)]);
    assert_eq!(s.columns(2), [x]);
}

#[test]
fn a_window_bound_for_a_hidden_workspace_lands_on_its_output() {
    let mut s = grid(rules(vec![rule(
        "mail",
        "mail",
        RuleEffects::default().with_workspace(num(2)),
    )]));
    let x = s.pend("mail");
    assert_eq!(
        configures(s.effects()),
        [&configure(x, 1920.0, 1080.0, true)]
    );
    assert_eq!(s.state.pending_output(x), Some(output_id(1)));
}

#[test]
fn a_pending_window_on_a_hidden_workspace_is_configured_visible() {
    let mut s = grid(rules(vec![rule(
        "mail",
        "mail",
        RuleEffects::default().with_workspace(num(5)),
    )]));
    s.map("a");
    let x = s.pend("mail");
    assert_eq!(
        configures(s.effects()),
        [&configure(x, 1920.0, 1080.0, true)]
    );
    let effects = s.map_pending(x);
    assert_eq!(configures(&effects), [&configure(x, 1920.0, 1080.0, false)]);
    assert_eq!(s.columns(5), [x]);
}

#[test]
fn a_pending_window_on_the_active_workspace_gets_no_second_configure() {
    let mut s = grid(RuleSet::empty());
    let x = s.pend("x");
    assert_eq!(
        configures(s.effects()),
        [&configure(x, 1920.0, 1080.0, true)]
    );
    let effects = s.map_pending(x);
    assert!(configures(&effects).is_empty(), "{effects:?}");
}

#[test]
fn a_pending_window_for_a_hidden_pad_is_configured_visible() {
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
    let t = s.pend("term");
    let [Effect::Configure { visible, .. }] = s.effects() else {
        panic!("{:?}", s.effects());
    };
    assert!(*visible);
    let effects = s.map_pending(t);
    assert!(
        configures(&effects)
            .iter()
            .any(|e| matches!(e, Effect::Configure { id, visible: false, .. } if *id == t)),
        "{effects:?}"
    );
}

#[test]
#[should_panic(expected = "pending twice")]
fn pending_a_mapped_window_is_a_bug() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.state.handle(
        locus_wm::Event::WindowPending {
            id: a,
            props: WindowProps::toplevel("a"),
        },
        &locus_core::ManualClock::new(),
    );
}

#[test]
fn a_rule_output_is_the_pending_output() {
    let mut s = grid(rules(vec![rule(
        "web",
        "web",
        RuleEffects::default().with_output(OutputName::new("side").unwrap()),
    )]));
    s.named_output("side", common::rect(1920.0, 0.0, 1280.0, 1024.0));
    let web = s.pend("web");
    assert_eq!(s.state.pending_output(web), Some(output_id(2)));
    assert_eq!(
        configures(s.effects()),
        [&configure(web, 1280.0, 1024.0, true)]
    );
}

#[test]
fn a_pending_dialog_is_configured_zero() {
    let mut s = Scenario::desktop();
    s.map("a");
    let mut props = WindowProps::toplevel("save");
    props.role = WindowRole::Dialog;
    let d = s.pend_props(props);
    assert_eq!(configures(s.effects()), [&configure(d, 0.0, 0.0, true)]);
    let effects = s.map_pending(d);
    assert!(configures(&effects).is_empty(), "{effects:?}");
    assert!(effects.contains(&Effect::SetKeyboardFocus(Some(d))));
}

#[test]
fn a_pending_pad_window_shows_at_the_pad_size_and_keeps_the_pad() {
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
    s.toggle("term");
    let t = s.pend("term");
    assert_eq!(
        configures(s.effects()),
        [&configure(t, 1920.0, 1080.0, true)]
    );

    s.advance(Duration::from_secs(11));
    assert_eq!(s.tick(), NONE);
    assert_eq!(
        s.snapshot().scratchpads[0].status,
        ScratchpadStatus::Pending
    );

    let effects = s.map_pending(t);
    assert!(configures(&effects).is_empty(), "{effects:?}");
    assert!(
        effects.contains(&Effect::Broadcast(StateChange::ScratchpadChanged {
            name: pad_name("term"),
            status: ScratchpadStatus::Open,
        }))
    );
}

#[test]
fn a_pad_whose_pending_window_is_gone_expires() {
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
    s.toggle("term");
    let t = s.pend("term");
    assert_eq!(s.unmap(t), NONE);
    s.advance(Duration::from_secs(11));
    s.tick();
    assert_eq!(s.snapshot().scratchpads[0].status, ScratchpadStatus::Closed);
}

#[test]
fn a_pending_window_ignores_focus_urgency_and_unmap_leaves_no_trace() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.pend("b");
    let before = s.snapshot();
    assert_eq!(s.act(Action::FocusWindow(b)), NONE);
    assert_eq!(s.urgent(b), NONE);
    assert_eq!(s.resize(b, 400.0, 300.0), NONE);
    assert_eq!(s.unmap(b), NONE);
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.snapshot().focused_window, Some(a));
    assert_eq!(s.tick(), NONE);
}

#[test]
fn pending_without_an_output_is_configured_when_one_arrives() {
    let mut s = Scenario::new(&WmConfig::default(), RuleSet::empty());
    let a = s.pend("a");
    assert_eq!(s.effects(), NONE);
    let effects = s.output(1920.0, 1080.0);
    assert_eq!(configures(&effects), [&configure(a, 1920.0, 1080.0, true)]);
    assert_eq!(s.state.pending_output(a), Some(output_id(1)));
    assert_eq!(s.fake.windows.get(&a), Some(&(size(1920.0, 1080.0), true)));
}
