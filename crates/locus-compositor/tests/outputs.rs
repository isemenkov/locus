#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, config, key};
use locus_compositor::OutputSpec;
use locus_config::{Key, Modifiers};
use locus_core::{Action, OutputRef, Point, Rect, Size};

fn two_outputs() -> Harness {
    Harness::with_outputs(
        config()
            .bind(
                Modifiers::SUPER,
                Key::period,
                Action::FocusOutput(OutputRef::Next),
            )
            .build(),
        vec![
            OutputSpec::new("DP-1", 1920, 1080),
            OutputSpec::new("DP-2", 1280, 720).at(1920, 0),
        ],
    )
}

#[test]
fn outputs_reach_wm_in_connection_order() {
    let h = two_outputs();
    let snapshot = h.snapshot();
    let names: Vec<&str> = snapshot.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["DP-1", "DP-2"]);
    assert_eq!(
        snapshot.outputs[1].area,
        Rect::new(Point::new(1920.0, 0.0), Size::new(1280.0, 720.0))
    );
}

#[test]
fn each_output_draws_its_own_scene() {
    let mut h = two_outputs();
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    h.press(&[key::LEFTMETA, key::DOT]);
    let b = client.toplevel(&mut h.comp, "b");
    assert_eq!(client.last_configure(&a).size, (1920, 1080));
    assert_eq!(client.last_configure(&b).size, (1280, 720));
    let windows = |h: &Harness, output: &str| -> Vec<_> {
        h.frame(output)
            .iter()
            .filter_map(locus_compositor::Layer::window)
            .collect()
    };
    assert_eq!(windows(&h, "DP-1"), [h.id("a")]);
    assert_eq!(windows(&h, "DP-2"), [h.id("b")]);
    let b_rect = common::drawn(&h.frame("DP-2"))[0].1;
    assert_eq!(b_rect.origin, Point::new(1920.0, 0.0));
}

#[test]
fn removing_an_output_moves_its_windows_to_the_primary() {
    let mut h = two_outputs();
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    h.press(&[key::LEFTMETA, key::DOT]);
    let b = client.toplevel(&mut h.comp, "b");
    h.comp.remove_output("DP-2");
    client.roundtrip(&mut h.comp);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.outputs.len(), 1);
    let columns: Vec<_> = snapshot.workspaces[0]
        .columns
        .iter()
        .map(|c| c.window)
        .collect();
    assert_eq!(columns, [h.id("a"), h.id("b")]);
    assert!(h.comp.frame("DP-2").is_none());
    assert_eq!(client.last_configure(&b).size, (1920, 1080));
}

#[test]
fn resizing_an_output_reconfigures_its_tiles() {
    let mut h = two_outputs();
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    h.comp
        .change_output("DP-1", &OutputSpec::new("DP-1", 2560, 1440));
    client.roundtrip(&mut h.comp);
    assert_eq!(client.last_configure(&a).size, (2560, 1440));
    assert_eq!(h.snapshot().outputs[0].area.size, Size::new(2560.0, 1440.0));
}

#[test]
fn hot_plugged_output_renders_an_empty_frame() {
    let mut h = two_outputs();
    h.comp
        .add_output(&OutputSpec::new("DP-3", 800, 600).at(3200, 0));
    h.idle();
    assert_eq!(h.frame("DP-3"), []);
}
