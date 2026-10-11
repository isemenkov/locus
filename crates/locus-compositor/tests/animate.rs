#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Harness, OUTPUT, config, key};
use locus_compositor::Layer;
use locus_config::{ConfigBuilder, Key, Modifiers};
use locus_core::{
    Action, Logical, Point, Rect, Size, TrackDirection, WidthDelta, WindowId, WorkspaceNumber,
    WorkspaceRef,
};
use locus_wm::anim::{AnimationConfig, Easing};

const HALF: Duration = Duration::from_millis(75);

fn linear() -> AnimationConfig {
    AnimationConfig {
        curve: Easing::Linear,
        ..AnimationConfig::default()
    }
}

fn bound(animation: AnimationConfig) -> ConfigBuilder {
    config()
        .animation(animation)
        .bind(Modifiers::SUPER, Key::h, Action::FocusPrev)
        .bind(
            Modifiers::SUPER,
            Key::e,
            Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
        )
        .bind(
            Modifiers::SUPER,
            Key::minus,
            Action::ResizeColumn(WidthDelta::Pixels(-300)),
        )
        .bind(
            Modifiers::SUPER,
            Key::l,
            Action::MoveColumn(TrackDirection::Left),
        )
}

fn settled(h: &Harness) -> Vec<(WindowId, Rect<Logical>)> {
    h.comp
        .wm()
        .scene(h.comp.output_id(OUTPUT).unwrap())
        .unwrap()
        .items
        .iter()
        .map(|item| (item.window, item.content))
        .collect()
}

/// After `act`, the output is drawn between the old and new rects at half
/// time and exactly at the scene's rects at the end.
fn assert_slides(h: &mut Harness, act: impl FnOnce(&mut Harness)) {
    let before = drawn(h);
    act(h);
    h.idle();
    let after = settled(h);
    assert_ne!(before, after, "the action moves something");
    h.clock.advance(HALF);
    h.idle();
    let mid = drawn(h);
    assert_ne!(mid, before, "moving at half time");
    assert_ne!(mid, after, "moving at half time");
    h.clock.advance(HALF);
    h.idle();
    assert_eq!(drawn(h), after);
}

fn full(at: f64) -> Rect<Logical> {
    Rect::new(Point::new(at, 0.0), Size::new(1920.0, 1080.0))
}

struct Three {
    client: common::Client,
    toplevels: Vec<common::Toplevel>,
    ids: [WindowId; 3],
}

/// Three full-width windows, `c` focused, everything settled.
fn three(h: &mut Harness) -> Three {
    let mut client = h.client();
    let toplevels = ["a", "b", "c"]
        .iter()
        .map(|app| client.toplevel(&mut h.comp, app))
        .collect();
    settle(h);
    Three {
        client,
        toplevels,
        ids: [h.id("a"), h.id("b"), h.id("c")],
    }
}

fn settle(h: &mut Harness) {
    h.clock.advance(Duration::from_secs(1));
    h.idle();
}

fn drawn(h: &Harness) -> Vec<(WindowId, Rect<Logical>)> {
    common::drawn(&h.frame(OUTPUT))
}

#[test]
fn a_focus_pan_is_drawn_halfway_and_settles_exactly() {
    let mut h = Harness::new(bound(linear()).build());
    let desk = three(&mut h);
    let [_, b, c] = desk.ids;
    assert_eq!(drawn(&h), [(c, full(0.0))]);

    h.press(&[key::LEFTMETA, key::H]);
    h.clock.advance(HALF);
    h.idle();
    assert_eq!(
        drawn(&h),
        [(c, full(960.0)), (b, full(-960.0))],
        "c slides out as a ghost at its old place"
    );

    h.clock.advance(HALF);
    h.idle();
    assert_eq!(drawn(&h), [(b, full(0.0))]);
}

#[test]
fn an_output_stops_rendering_once_nothing_moves() {
    let mut h = Harness::new(bound(linear()).build());
    let _desk = three(&mut h);
    h.press(&[key::LEFTMETA, key::H]);
    let before = h.comp.renders();
    h.idle();
    assert!(
        h.comp.renders() >= before + 4,
        "a frame every turn while moving"
    );
    settle(&mut h);
    let settled = h.comp.renders();
    h.idle();
    h.comp.dispatch(Duration::from_millis(1)).unwrap();
    assert_eq!(h.comp.renders(), settled, "idle once settled");
}

#[test]
fn a_repeated_key_retargets_without_a_jump() {
    let mut h = Harness::new(bound(linear()).build());
    let desk = three(&mut h);
    let [a, b, _] = desk.ids;
    h.press(&[key::LEFTMETA, key::H]);
    h.clock.advance(Duration::from_millis(50));
    h.idle();
    let before = drawn(&h);
    let b_before = before.iter().find(|(w, _)| *w == b).unwrap().1;

    h.press(&[key::LEFTMETA, key::H]);
    h.idle();
    let after = drawn(&h);
    let b_after = after.iter().find(|(w, _)| *w == b).unwrap().1;
    assert_eq!(b_after, b_before, "b turns around where it was");

    settle(&mut h);
    assert_eq!(drawn(&h), [(a, full(0.0))]);
}

#[test]
fn disabled_animations_land_on_the_first_frame() {
    let mut h = Harness::new(
        bound(AnimationConfig {
            enabled: false,
            ..AnimationConfig::default()
        })
        .build(),
    );
    let desk = three(&mut h);
    let [_, b, _] = desk.ids;
    h.press(&[key::LEFTMETA, key::H]);
    h.idle();
    assert_eq!(drawn(&h), [(b, full(0.0))]);
}

#[test]
fn a_workspace_switch_drops_the_old_workspace_mid_slide() {
    let mut h = Harness::new(bound(linear()).build());
    let _desk = three(&mut h);
    h.press(&[key::LEFTMETA, key::H]);
    h.clock.advance(Duration::from_millis(10));
    h.idle();
    assert_eq!(drawn(&h).len(), 2);
    h.press(&[key::LEFTMETA, key::E]);
    h.idle();
    assert_eq!(h.frame(OUTPUT), [], "workspace 2 is empty");
}

#[test]
fn a_window_closing_mid_slide_disappears() {
    let mut h = Harness::new(bound(linear()).build());
    let Three {
        mut client,
        toplevels,
        ids: [_, b, _],
    } = three(&mut h);
    h.press(&[key::LEFTMETA, key::H]);
    h.clock.advance(Duration::from_millis(10));
    h.idle();
    client.destroy(&mut h.comp, &toplevels[2]);
    h.idle();
    assert!(drawn(&h).iter().all(|(w, _)| *w == b));
    assert!(
        h.frame(OUTPUT)
            .iter()
            .all(|layer| !matches!(layer, Layer::Border { .. }) || layer.window() == Some(b))
    );
}

#[test]
fn resize_slides() {
    let mut h = Harness::new(bound(linear()).default_width(0.5).build());
    let _desk = three(&mut h);
    assert_slides(&mut h, |h| h.press(&[key::LEFTMETA, key::MINUS]));
}

#[test]
fn reorder_slides() {
    let mut h = Harness::new(bound(linear()).default_width(0.5).build());
    let _desk = three(&mut h);
    assert_slides(&mut h, |h| h.press(&[key::LEFTMETA, key::L]));
}

#[test]
fn closing_a_neighbour_slides_the_rest() {
    let mut h = Harness::new(bound(linear()).default_width(0.5).build());
    let Three {
        mut client,
        toplevels,
        ..
    } = three(&mut h);
    assert_slides(&mut h, |h| client.destroy(&mut h.comp, &toplevels[1]));
}
