#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::num::NonZeroU8;
use std::time::Duration;

use common::{Scenario, fixed, num, pad_def, pad_name, prop, rule, rules, size, window};
use locus_core::{
    Action, ColumnWidth, Command, Direction, LayoutKind, OutputName, OutputRef, ScaleChange,
    ScratchpadName, TrackDirection, WidthDelta, WindowId, WindowProps, WindowRole, WorkspaceRef,
};
use locus_layout::LayoutStyle;
use locus_rules::{RuleEffects, RuleSet};
use locus_wm::{Event, WmConfig};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::FileFailurePersistence;

const APPS: [&str; 10] = [
    "foot", "mail", "pip", "media", "far", "term", "music", "float", "tile", "web",
];
const PADS: [&str; 3] = ["term", "music", "nope"];
const TITLES: [Option<&str>; 3] = [None, Some("one"), Some("two")];

fn rule_set() -> RuleSet {
    rules(vec![
        rule(
            "mail",
            "mail",
            RuleEffects::default().with_workspace(num(2)).with_slot(2),
        ),
        rule(
            "pip",
            "pip",
            RuleEffects::default()
                .with_width(prop(0.3))
                .focus(false)
                .with_slot(1),
        ),
        rule(
            "media",
            "media",
            RuleEffects::default()
                .with_workspace(num(4))
                .with_layout(LayoutKind::Grid),
        ),
        rule("far", "far", RuleEffects::default().with_workspace(num(12))),
        rule(
            "term",
            "term",
            RuleEffects::default().with_scratchpad(pad_name("term")),
        ),
        rule(
            "music",
            "music",
            RuleEffects::default().with_scratchpad(pad_name("music")),
        ),
        rule("float", "float", RuleEffects::default().as_dialog(true)),
        rule(
            "tile",
            "tile",
            RuleEffects::default().as_dialog(false).with_slot(0),
        ),
        rule(
            "web",
            "web",
            RuleEffects::default()
                .with_output(OutputName::new("test-2").unwrap())
                .with_workspace(num(2)),
        ),
    ])
}

#[derive(Clone, Debug)]
enum Op {
    Map(usize),
    Pend(usize),
    MapPending(Index),
    MapDialog(usize, Option<Index>, bool, bool),
    Size(Index, f64, f64),
    Advance(u64),
    Unmap(Index),
    UnmapDead(u64),
    Props(Index, usize, usize),
    Urgent(Index),
    Act(Action),
    AddOutput(f64, f64, f64, f64),
    ChangeOutput(Index, f64, f64),
    RemoveOutput(Index),
    Tick,
}

fn layout() -> impl Strategy<Value = LayoutKind> {
    prop::sample::select(&LayoutKind::ALL[..])
}

fn width() -> impl Strategy<Value = ColumnWidth> {
    prop_oneof![
        Just(ColumnWidth::FULL),
        (0.05_f32..=1.0).prop_map(prop),
        (1_u32..=4000).prop_map(fixed),
    ]
}

fn workspace_ref() -> impl Strategy<Value = WorkspaceRef> {
    prop_oneof![
        (1_u8..=12).prop_map(|n| WorkspaceRef::Number(num(n))),
        Just(WorkspaceRef::Next),
        Just(WorkspaceRef::Prev),
    ]
}

fn direction() -> impl Strategy<Value = TrackDirection> {
    prop_oneof![Just(TrackDirection::Left), Just(TrackDirection::Right)]
}

fn output_ref() -> impl Strategy<Value = OutputRef> {
    prop_oneof![
        Just(OutputRef::Next),
        Just(OutputRef::Prev),
        prop::sample::select(&["test", "test-2", "test-3", "nope"][..])
            .prop_map(|name| OutputRef::Name(OutputName::new(name).unwrap())),
        prop::sample::select(
            &[
                Direction::Left,
                Direction::Right,
                Direction::Up,
                Direction::Down
            ][..]
        )
        .prop_map(OutputRef::Dir),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => Just(Action::FocusNext),
        3 => Just(Action::FocusPrev),
        3 => (1_u64..12).prop_map(|n| Action::FocusWindow(window(n))),
        2 => direction().prop_map(Action::MoveColumn),
        2 => prop_oneof![
            (-1.0_f32..1.0).prop_map(WidthDelta::Proportion),
            (-2000_i32..2000).prop_map(WidthDelta::Pixels),
        ]
        .prop_map(Action::ResizeColumn),
        1 => width().prop_map(Action::SetColumnWidth),
        1 => layout().prop_map(Action::SetLayout),
        1 => Just(Action::CycleLayout),
        3 => workspace_ref().prop_map(Action::FocusWorkspace),
        2 => (workspace_ref(), any::<bool>())
            .prop_map(|(target, follow)| Action::SendToWorkspace { target, follow }),
        2 => output_ref().prop_map(Action::FocusOutput),
        2 => (output_ref(), any::<bool>())
            .prop_map(|(target, follow)| Action::SendToOutput { target, follow }),
        3 => prop::sample::select(&PADS[..])
            .prop_map(|name| Action::ToggleScratchpad(ScratchpadName::new(name).unwrap())),
        1 => Just(Action::Close),
        1 => Just(Action::Spawn(Command::new(["foot"]).unwrap())),
        1 => any::<bool>().prop_map(Action::PowerOutputs),
        1 => prop::sample::select(&[None, Some("test-2"), Some("nope")][..]).prop_map(|name| {
            Action::ScaleOutput {
                output: name.map(|name| OutputName::new(name).unwrap()),
                change: ScaleChange::By(0.25),
            }
        }),
        1 => Just(Action::Lock),
        1 => Just(Action::Quit),
    ]
}

fn dimension() -> impl Strategy<Value = f64> {
    prop_oneof![Just(1920.0), Just(1280.0), Just(1.0), 1.0_f64..4000.0]
}

fn origin() -> impl Strategy<Value = f64> {
    prop_oneof![Just(0.0), Just(1920.0), Just(-1080.0), -4000.0_f64..4000.0]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0..APPS.len()).prop_map(Op::Map),
        3 => (0..APPS.len()).prop_map(Op::Pend),
        3 => any::<Index>().prop_map(Op::MapPending),
        2 => (0..APPS.len(), prop::option::of(any::<Index>()), any::<bool>(), any::<bool>())
            .prop_map(|(app, parent, role, fixed)| Op::MapDialog(app, parent, role, fixed)),
        2 => (any::<Index>(), dimension(), dimension()).prop_map(|(i, w, h)| Op::Size(i, w, h)),
        1 => (0_u64..15_000).prop_map(Op::Advance),
        3 => any::<Index>().prop_map(Op::Unmap),
        1 => (1_u64..5).prop_map(Op::UnmapDead),
        1 => (any::<Index>(), 0..APPS.len(), 0..TITLES.len())
            .prop_map(|(i, app, title)| Op::Props(i, app, title)),
        1 => any::<Index>().prop_map(Op::Urgent),
        12 => action().prop_map(Op::Act),
        1 => (origin(), origin(), dimension(), dimension())
            .prop_map(|(x, y, w, h)| Op::AddOutput(x, y, w, h)),
        1 => (any::<Index>(), dimension(), dimension())
            .prop_map(|(i, w, h)| Op::ChangeOutput(i, w, h)),
        1 => any::<Index>().prop_map(Op::RemoveOutput),
        1 => Just(Op::Tick),
    ]
}

fn wm_config() -> impl Strategy<Value = WmConfig> {
    (
        1_u8..=5,
        layout(),
        width(),
        any::<bool>(),
        prop_oneof![Just(0.0), Just(8.0), 0.0_f64..64.0],
        prop_oneof![Just(0.0), Just(16.0), 0.0_f64..64.0],
        1_u64..12_000,
        prop_oneof![Just(0.0), Just(2.0), 0.0_f64..40.0],
    )
        .prop_map(
            |(
                workspaces,
                default_layout,
                default_width,
                focus_new,
                inner,
                outer,
                timeout,
                border,
            )| {
                WmConfig {
                    workspaces: NonZeroU8::new(workspaces).unwrap(),
                    default_layout,
                    default_width,
                    focus_new,
                    style: LayoutStyle::new(inner, outer).unwrap(),
                    scratchpads: vec![pad_def("term", None), pad_def("music", Some("test-2"))],
                    scratchpad_timeout: Duration::from_millis(timeout),
                    border_width: border,
                    ..WmConfig::default()
                }
            },
        )
}

fn pick(live: &[WindowId], index: Index) -> Option<WindowId> {
    (!live.is_empty()).then(|| live[index.index(live.len())])
}

fn run(s: &mut Scenario, live: &mut Vec<WindowId>, op: Op) {
    match op {
        Op::Map(app) => live.push(s.map(APPS[app])),
        Op::Pend(app) => {
            s.pend(APPS[app]);
        }
        Op::MapPending(i) => {
            if let Some(id) = pick(&s.pending(), i) {
                s.map_pending(id);
                live.push(id);
            }
        }
        Op::MapDialog(app, parent, role, fixed) => {
            let mut props = WindowProps::toplevel(APPS[app]);
            if role {
                props.role = WindowRole::Dialog;
            }
            props.parent = parent.map(|i| pick(live, i).unwrap_or(window(1_000_000)));
            if fixed {
                props = props.with_fixed_size(size(400.0, 300.0));
            }
            live.push(s.map_props(props));
        }
        Op::Size(i, w, h) => {
            let id = pick(live, i).unwrap_or(window(1_000_000));
            s.resize(id, w, h);
        }
        Op::Advance(ms) => {
            s.advance(Duration::from_millis(ms));
            s.tick();
        }
        Op::Unmap(i) => {
            let known: Vec<WindowId> = live.iter().copied().chain(s.pending()).collect();
            if let Some(id) = pick(&known, i) {
                live.retain(|&w| w != id);
                s.unmap(id);
            }
        }
        Op::UnmapDead(n) => {
            s.unmap(window(1_000_000 + n));
        }
        Op::Props(i, app, title) => {
            let known: Vec<WindowId> = live.iter().copied().chain(s.pending()).collect();
            if let Some(id) = pick(&known, i) {
                let mut props = WindowProps::toplevel(APPS[app]);
                props.title = TITLES[title].map(str::to_owned);
                s.change_props(id, props);
            }
        }
        Op::Urgent(i) => {
            let id = pick(live, i).unwrap_or(window(1_000_000));
            s.send("urgent", Event::Urgent(id));
        }
        Op::Act(action) => {
            s.act(action);
        }
        Op::AddOutput(left, top, w, h) => {
            s.output_at(left, top, w, h);
        }
        Op::ChangeOutput(i, w, h) => {
            let outputs = s.outputs();
            if !outputs.is_empty() {
                s.change_output(outputs[i.index(outputs.len())], w, h);
            }
        }
        Op::RemoveOutput(i) => {
            let outputs = s.outputs();
            if !outputs.is_empty() {
                s.remove_output(outputs[i.index(outputs.len())]);
            }
        }
        Op::Tick => {
            s.tick();
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "proptest-regressions/invariants.txt",
        ))),
        ..ProptestConfig::default()
    })]

    /// Every step is checked by [`Scenario::send`]: invariants hold, effects
    /// are in order and reproduce the model in a fake compositor, and stored
    /// scroll is settled. A `Tick` right after must then have nothing to do.
    #[test]
    fn random_event_sequences_keep_the_model_consistent(
        config in wm_config(),
        ops in prop::collection::vec(op(), 1..200),
    ) {
        let mut s = Scenario::new(&config, rule_set());
        let mut live = Vec::new();
        for op in ops {
            run(&mut s, &mut live, op);
            prop_assert!(s.tick().is_empty(), "reconcile is not idempotent");
        }
        let snapshot = s.snapshot();
        let mapped = snapshot.workspaces.iter().map(|ws| ws.columns.len()).sum::<usize>()
            + snapshot.overlays.len()
            + snapshot.scratchpads.iter().filter(|p| p.window.is_some()).count();
        prop_assert_eq!(mapped, live.len());
    }
}
