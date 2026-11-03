#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{bar, engine, model, name, number, pad, window, wm};
use locus_bar::OutputView;
use locus_bar::engine::{Button, ScrollAccumulator};
use locus_bar::model::PadView;
use locus_core::{Action, LayoutKind, OutputRef, ScratchpadStatus, WorkspaceRef};

const WIDTH: f32 = 1920.0;

#[test]
fn each_output_sees_its_own_workspaces() {
    let model = model();
    let edp = OutputView::new(&model, &name("eDP-1"));
    let numbers: Vec<u8> = edp
        .workspaces
        .iter()
        .map(|w| w.number.get().get())
        .collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5]);
    assert!(edp.focused);
    assert!(edp.workspaces[0].active);
    assert!(edp.workspaces[2].urgent);
    assert!(edp.workspaces[3].empty);
    assert_eq!(edp.workspaces[1].label.as_deref(), Some("web"));
    assert_eq!(edp.workspaces[2].icon.as_deref(), Some("@"));
    assert_eq!(edp.layout, Some(LayoutKind::Scroll));
    assert_eq!(edp.track.as_ref().unwrap().columns.len(), 3);

    let dp = OutputView::new(&model, &name("DP-1"));
    let numbers: Vec<u8> = dp.workspaces.iter().map(|w| w.number.get().get()).collect();
    assert_eq!(numbers, [1, 2]);
    assert!(!dp.focused);
    assert!(dp.workspaces[1].active);
}

#[test]
fn title_follows_focus_on_the_focused_output_and_memory_elsewhere() {
    let model = model();
    assert_eq!(
        OutputView::new(&model, &name("eDP-1")).title.as_deref(),
        Some("two")
    );
    assert_eq!(
        OutputView::new(&model, &name("DP-1")).title.as_deref(),
        Some("editor")
    );
}

#[test]
fn pinned_scratchpads_show_only_where_open() {
    let model = model();
    let pads = |output: &str| OutputView::new(&model, &name(output)).scratchpads;
    assert_eq!(
        pads("eDP-1"),
        [PadView {
            name: pad("term"),
            status: ScratchpadStatus::Closed,
            icon: None,
            label: None,
        }]
    );
    assert_eq!(
        pads("DP-1"),
        [
            PadView {
                name: pad("term"),
                status: ScratchpadStatus::Closed,
                icon: None,
                label: None,
            },
            PadView {
                name: pad("music"),
                status: ScratchpadStatus::Open,
                icon: None,
                label: None,
            },
        ]
    );
}

#[test]
fn pads_carry_their_icon_and_label() {
    let mut model = model();
    model.handoff.scratchpads[0].icon = Some("i".into());
    model.handoff.scratchpads[1].label = Some("m".into());
    let pads = OutputView::new(&model, &name("DP-1")).scratchpads;
    assert_eq!(pads[0].icon.as_deref(), Some("i"));
    assert_eq!(pads[0].label, None);
    assert_eq!(pads[1].icon, None);
    assert_eq!(pads[1].label.as_deref(), Some("m"));
}

#[test]
fn no_snapshot_or_unknown_output_is_an_empty_bar() {
    let mut model = model();
    assert_eq!(
        OutputView::new(&model, &name("HDMI-A-1")),
        OutputView::default()
    );
    model.snapshot = None;
    assert_eq!(
        OutputView::new(&model, &name("eDP-1")),
        OutputView::default()
    );
}

/// Every x of the bar with the actions a click there gives, collapsed to
/// runs of equal results.
fn clicks(view: &OutputView) -> Vec<Vec<Action>> {
    let mut engine = engine(bar());
    let mut runs: Vec<Vec<Action>> = Vec::new();
    for x in 0..1920u16 {
        let actions = wm(engine.click(view, WIDTH, f32::from(x) + 0.5, Button::Left, 1.0));
        if actions.is_empty() || runs.last() == Some(&actions) {
            continue;
        }
        runs.push(actions);
    }
    runs
}

#[test]
fn clicks_map_to_actions_left_to_right() {
    let model = model();
    let view = OutputView::new(&model, &name("eDP-1"));
    let ws = |n| vec![Action::FocusWorkspace(WorkspaceRef::Number(number(n)))];
    assert_eq!(
        clicks(&view),
        [
            vec![Action::FocusWindow(window(1))],
            vec![Action::FocusWindow(window(2))],
            vec![Action::FocusWindow(window(3))],
            ws(2),
            ws(3),
            ws(4),
            ws(5),
            vec![Action::ToggleScratchpad(pad("term"))],
            vec![Action::CycleLayout],
        ]
    );
}

#[test]
fn a_click_on_an_unfocused_output_focuses_it_first() {
    let model = model();
    let view = OutputView::new(&model, &name("DP-1"));
    let focus = Action::FocusOutput(OutputRef::Name(name("DP-1")));
    let runs = clicks(&view);
    assert_eq!(
        runs[0],
        [
            focus.clone(),
            Action::FocusWorkspace(WorkspaceRef::Number(number(1)))
        ]
    );
    assert_eq!(runs[1], [focus.clone(), Action::FocusWindow(window(6))]);
    assert!(runs.iter().all(|actions| actions[0] == focus));
}

#[test]
fn the_wheel_walks_workspaces_or_the_track() {
    let model = model();
    let view = OutputView::new(&model, &name("eDP-1"));
    let mut engine = engine(bar());
    let x_of = |engine: &mut locus_bar::engine::Engine, target: &Action| {
        (0..1920u16)
            .map(|x| f32::from(x) + 0.5)
            .find(|&x| wm(engine.click(&view, WIDTH, x, Button::Left, 1.0)) == [target.clone()])
            .unwrap()
    };
    let minimap = x_of(&mut engine, &Action::FocusWindow(window(2)));
    let ws4 = x_of(
        &mut engine,
        &Action::FocusWorkspace(WorkspaceRef::Number(number(4))),
    );
    assert_eq!(
        wm(engine.scroll(&view, WIDTH, minimap, 1, 1.0)),
        [Action::FocusNext]
    );
    assert_eq!(
        wm(engine.scroll(&view, WIDTH, minimap, -2, 1.0)),
        [Action::FocusPrev, Action::FocusPrev]
    );
    assert_eq!(
        wm(engine.scroll(&view, WIDTH, ws4, 1, 1.0)),
        [Action::FocusWorkspace(WorkspaceRef::Next)]
    );
    assert_eq!(
        wm(engine.scroll(&view, WIDTH, ws4, -1, 1.0)),
        [Action::FocusWorkspace(WorkspaceRef::Prev)]
    );
    assert_eq!(wm(engine.scroll(&view, WIDTH, ws4, 0, 1.0)), []);
    assert_eq!(wm(engine.scroll(&view, WIDTH, 1900.0, 1, 1.0)), []);
}

#[test]
fn smooth_scrolling_adds_up_to_steps() {
    let mut acc = ScrollAccumulator::default();
    assert_eq!(acc.feed(None, 10.0), 0);
    assert_eq!(acc.feed(None, 10.0), 1);
    assert_eq!(acc.feed(None, 25.0), 2);
    assert_eq!(acc.feed(None, -14.0), 0);
    assert_eq!(acc.feed(None, -1.0), -1);
    assert_eq!(acc.feed(Some(3), 99.0), 3);
    assert_eq!(acc.feed(None, 14.0), 0);
    assert_eq!(acc.feed(None, f64::NAN), 0);
}
