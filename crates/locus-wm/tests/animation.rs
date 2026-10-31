#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{
    NO_ANIMATIONS, Scenario, animations, output_id, pad_def, pad_name, prop, rect, redraws, rule,
    rules,
};
use locus_anim::AnimationConfig;
use locus_core::{Action, OutputRef, TrackDirection, WindowId, WorkspaceRef};
use locus_layout::place_scratchpad;
use locus_rules::RuleEffects;
use locus_wm::{AnimationRequest, WmConfig};

fn request(window: WindowId, from: [f64; 4], to: [f64; 4]) -> AnimationRequest {
    AnimationRequest {
        window,
        from: rect(from[0], from[1], from[2], from[3]),
        to: rect(to[0], to[1], to[2], to[3]),
    }
}

fn moved(effects: &[locus_wm::Effect]) -> Vec<WindowId> {
    animations(effects).iter().map(|r| r.window).collect()
}

#[test]
fn a_focus_pan_slides_every_tile_including_the_one_coming_in() {
    let mut s = Scenario::desktop();
    let [a, b, c] = [s.map("a"), s.map("b"), s.map("c")];
    let effects = s.act(Action::FocusPrev);
    assert_eq!(
        animations(&effects),
        [
            request(
                a,
                [-3840.0, 0.0, 1920.0, 1080.0],
                [-1920.0, 0.0, 1920.0, 1080.0]
            ),
            request(
                b,
                [-1920.0, 0.0, 1920.0, 1080.0],
                [0.0, 0.0, 1920.0, 1080.0]
            ),
            request(c, [0.0, 0.0, 1920.0, 1080.0], [1920.0, 0.0, 1920.0, 1080.0]),
        ]
    );
    assert_eq!(redraws(&effects), [output_id(1)]);
}

#[test]
fn resize_and_move_column_animate() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.act(Action::FocusPrev);
    let effects = s.act(Action::SetColumnWidth(prop(0.5)));
    assert_eq!(
        animations(&effects),
        [
            request(a, [0.0, 0.0, 1920.0, 1080.0], [0.0, 0.0, 960.0, 1080.0]),
            request(b, [1920.0, 0.0, 960.0, 1080.0], [960.0, 0.0, 960.0, 1080.0])
        ]
    );
    let effects = s.act(Action::MoveColumn(TrackDirection::Right));
    assert_eq!(
        animations(&effects),
        [
            request(b, [960.0, 0.0, 960.0, 1080.0], [0.0, 0.0, 960.0, 1080.0]),
            request(a, [0.0, 0.0, 960.0, 1080.0], [960.0, 0.0, 960.0, 1080.0])
        ]
    );
}

#[test]
fn closing_a_column_slides_its_neighbours() {
    let mut s = Scenario::desktop();
    let a = s.map("a");
    s.act(Action::SetColumnWidth(prop(0.25)));
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.25)));
    let c = s.map("c");
    s.act(Action::SetColumnWidth(prop(0.25)));
    let effects = s.unmap(b);
    assert_eq!(
        animations(&effects),
        [request(
            c,
            [960.0, 0.0, 480.0, 1080.0],
            [480.0, 0.0, 480.0, 1080.0]
        )]
    );
    assert!(!moved(&effects).contains(&a));
}

#[test]
fn no_requests_for_new_windows_workspace_switches_or_output_moves() {
    let mut s = Scenario::desktop();
    s.output_at(1920.0, 0.0, 1920.0, 1080.0);
    s.map("a");
    assert_eq!(animations(s.effects()), NO_ANIMATIONS);
    for action in [
        Action::FocusWorkspace(WorkspaceRef::Next),
        Action::FocusWorkspace(WorkspaceRef::Prev),
        Action::SendToWorkspace {
            target: WorkspaceRef::Next,
            follow: true,
        },
        Action::SendToOutput {
            target: OutputRef::Next,
            follow: true,
        },
    ] {
        let effects = s.act(action);
        assert_eq!(animations(&effects), NO_ANIMATIONS, "{effects:?}");
    }
    assert_eq!(
        animations(&s.change_output(output_id(1), 1280.0, 720.0)),
        NO_ANIMATIONS
    );
}

#[test]
fn scratchpads_slide_in_and_out() {
    let config = WmConfig {
        scratchpads: vec![pad_def("term", None)],
        animation: AnimationConfig {
            enabled: false,
            ..AnimationConfig::default()
        },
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
    s.output_at(0.0, 30.0, 1920.0, 1050.0);
    assert!(!s.state.animation_config().enabled);
    s.toggle("term");
    let term = s.map("term");
    let area = rect(0.0, 30.0, 1920.0, 1050.0);
    let shown = AnimationRequest {
        window: term,
        from: place_scratchpad(area, 0.0),
        to: place_scratchpad(area, 1.0),
    };
    assert_eq!(
        animations(s.effects()),
        [shown],
        "emitted even when disabled"
    );
    assert_eq!(shown.from, rect(0.0, -1020.0, 1920.0, 1050.0));

    let effects = s.toggle("term");
    assert_eq!(
        animations(&effects),
        [AnimationRequest {
            window: term,
            from: shown.to,
            to: shown.from
        }]
    );
    assert_eq!(redraws(&effects), [output_id(1)]);
    assert_eq!(animations(&s.toggle("term")), [shown]);
}

fn term_pad() -> Scenario {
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
    s.output_at(1920.0, 0.0, 1280.0, 720.0);
    s
}

#[test]
fn a_pad_moved_to_another_output_slides_in_there() {
    let mut s = term_pad();
    s.toggle("term");
    let term = s.map("term");
    s.act(Action::FocusOutput(OutputRef::Next));
    let effects = s.toggle("term");
    let area = rect(1920.0, 0.0, 1280.0, 720.0);
    assert_eq!(
        animations(&effects),
        [AnimationRequest {
            window: term,
            from: place_scratchpad(area, 0.0),
            to: place_scratchpad(area, 1.0),
        }]
    );
}

#[test]
fn a_pad_whose_output_is_gone_does_not_slide_out() {
    let mut s = term_pad();
    s.act(Action::FocusOutput(OutputRef::Next));
    s.toggle("term");
    let term = s.map("term");
    let effects = s.remove_output(output_id(2));
    assert!(
        animations(&effects).iter().all(|r| r.window != term),
        "{effects:?}"
    );
}

#[test]
fn animation_session() {
    let mut s = Scenario::desktop();
    s.map("a");
    s.act(Action::SetColumnWidth(prop(0.5)));
    let b = s.map("b");
    s.act(Action::SetColumnWidth(prop(0.5)));
    s.map("c");
    s.act(Action::FocusPrev);
    s.act(Action::FocusPrev);
    s.unmap(b);
    insta::assert_snapshot!(s.log());
}
