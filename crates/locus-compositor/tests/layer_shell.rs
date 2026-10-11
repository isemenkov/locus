#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Anchor, Harness, OUTPUT, ShellLayer, config, drawn, key};
use locus_compositor::{Layer, OutputSpec};
use locus_config::{Key, Modifiers, Scratchpad, cmd};
use locus_core::{LayoutKind, Logical, Point, Rect, Size};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

fn settle(h: &mut Harness) {
    h.clock.advance(Duration::from_secs(1));
    h.idle();
}

fn shell_rects(layers: &[Layer]) -> Vec<Rect<Logical>> {
    layers
        .iter()
        .filter_map(|layer| match *layer {
            Layer::Shell { rect, .. } => Some(rect),
            _ => None,
        })
        .collect()
}

#[test]
fn global_is_advertised() {
    let mut h = Harness::new(config().build());
    let client = h.client();
    assert!(
        client
            .data
            .globals
            .iter()
            .any(|g| g == "zwlr_layer_shell_v1")
    );
}

#[test]
fn top_bar_shrinks_the_usable_area_and_tiles_move_below_it() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.draw(&mut h.comp, &a.surface.clone(), 1920, 1080);
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    assert_eq!(client.data.layers[bar.index].configures, [(1920, 28)]);
    assert_eq!(
        h.comp.usable_area(OUTPUT),
        Some(rect(0.0, 28.0, 1920.0, 1052.0))
    );
    assert_eq!(
        h.snapshot().outputs[0].area,
        rect(0.0, 28.0, 1920.0, 1052.0)
    );
    client.roundtrip(&mut h.comp);
    assert_eq!(client.last_configure(&a).size, (1920, 1052));
    settle(&mut h);
    let frame = h.frame(OUTPUT);
    assert_eq!(shell_rects(&frame), [rect(0.0, 0.0, 1920.0, 28.0)]);
    assert_eq!(
        drawn(&frame),
        [(h.id("a"), rect(0.0, 28.0, 1920.0, 1052.0))]
    );
}

#[test]
fn bottom_bar_shrinks_from_below() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    client.bar(&mut h.comp, None, Anchor::Bottom, 30);
    assert_eq!(
        h.comp.usable_area(OUTPUT),
        Some(rect(0.0, 0.0, 1920.0, 1050.0))
    );
    settle(&mut h);
    assert_eq!(
        shell_rects(&h.frame(OUTPUT)),
        [rect(0.0, 1050.0, 1920.0, 30.0)]
    );
}

#[test]
fn unmapping_restores_the_full_area() {
    let full = rect(0.0, 0.0, 1920.0, 1080.0);
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    client.unmap(&mut h.comp, &bar.surface.clone());
    assert_eq!(h.comp.usable_area(OUTPUT), Some(full));
    settle(&mut h);
    assert_eq!(shell_rects(&h.frame(OUTPUT)), []);

    bar.surface.commit();
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.layers[bar.index].configures.len(), 2);
    let surface = bar.surface.clone();
    client.draw(&mut h.comp, &surface, 1920, 28);
    assert_eq!(
        h.comp.usable_area(OUTPUT),
        Some(rect(0.0, 28.0, 1920.0, 1052.0))
    );

    bar.role.destroy();
    bar.surface.destroy();
    client.roundtrip(&mut h.comp);
    assert_eq!(h.comp.usable_area(OUTPUT), Some(full));
    assert_eq!(h.snapshot().outputs[0].area, full);
}

fn two_outputs() -> Harness {
    Harness::with_outputs(
        config().build(),
        vec![
            OutputSpec::new(OUTPUT, 1920, 1080),
            OutputSpec::new("DP-1", 2560, 1440).at(1920, 0),
        ],
    )
}

#[test]
fn each_output_gets_its_own_bar() {
    let mut h = two_outputs();
    let mut client = h.client();
    client.bar(&mut h.comp, Some(OUTPUT), Anchor::Top, 28);
    let second = client.bar(&mut h.comp, Some("DP-1"), Anchor::Top, 32);
    assert_eq!(client.data.layers[second.index].configures, [(2560, 32)]);
    assert_eq!(
        h.comp.usable_area(OUTPUT),
        Some(rect(0.0, 28.0, 1920.0, 1052.0))
    );
    assert_eq!(
        h.comp.usable_area("DP-1"),
        Some(rect(1920.0, 32.0, 2560.0, 1408.0))
    );
    settle(&mut h);
    assert_eq!(
        shell_rects(&h.frame("DP-1")),
        [rect(1920.0, 0.0, 2560.0, 32.0)]
    );
}

#[test]
fn removing_the_output_closes_its_bar() {
    let mut h = two_outputs();
    let mut client = h.client();
    let bar = client.bar(&mut h.comp, Some("DP-1"), Anchor::Top, 28);
    h.comp.remove_output("DP-1");
    client.roundtrip(&mut h.comp);
    assert!(client.data.layers[bar.index].closed);
    bar.role.destroy();
    bar.surface.destroy();
    client.roundtrip(&mut h.comp);
    assert_eq!(
        h.comp.usable_area(OUTPUT),
        Some(rect(0.0, 0.0, 1920.0, 1080.0))
    );
}

#[test]
fn the_bar_stacks_above_tiles_and_an_open_scratchpad() {
    let mut h = Harness::new(
        config()
            .scratchpad(
                Scratchpad::new("term", cmd(["true"]))
                    .app_id("scratch-term")
                    .key(Modifiers::SUPER, Key::grave),
            )
            .build(),
    );
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.draw(&mut h.comp, &a.surface.clone(), 1920, 1080);
    let bottom = client.layer_surface(&mut h.comp, None, ShellLayer::Background, |role| {
        role.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    });
    let surface = bottom.surface.clone();
    client.draw(&mut h.comp, &surface, 1920, 1080);
    client.bar(&mut h.comp, None, Anchor::Top, 28);
    h.press(&[key::LEFTMETA, key::GRAVE]);
    let pad = client.toplevel(&mut h.comp, "scratch-term");
    assert_eq!(client.last_configure(&pad).size, (1920, 1052));
    client.draw(&mut h.comp, &pad.surface.clone(), 1920, 1052);
    settle(&mut h);
    let frame = h.frame(OUTPUT);
    let pad_id = h.id("scratch-term");
    let positions = |pred: &dyn Fn(&Layer) -> bool| -> Vec<usize> {
        frame
            .iter()
            .enumerate()
            .filter(|(_, layer)| pred(layer))
            .map(|(i, _)| i)
            .collect()
    };
    let shells = positions(&|l| matches!(l, Layer::Shell { .. }));
    let windows = positions(&|l| l.window().is_some());
    assert_eq!(shells.len(), 2);
    assert!(shells[0] < windows[0], "background below the scene");
    assert!(shells[1] > *windows.last().unwrap(), "bar above the scene");
    assert_eq!(frame[*windows.last().unwrap()].window(), Some(pad_id));
}

#[test]
fn tiles_never_overlap_the_bar_in_any_layout() {
    for layout in [LayoutKind::Scroll, LayoutKind::Stack, LayoutKind::Grid] {
        let mut h = Harness::new(config().layout(layout).build());
        let mut client = h.client();
        client.bar(&mut h.comp, None, Anchor::Top, 28);
        for app in ["a", "b", "c", "d"] {
            let window = client.toplevel(&mut h.comp, app);
            let (w, hh) = client.last_configure(&window).size;
            client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
        }
        settle(&mut h);
        let frame = h.frame(OUTPUT);
        let tiles = drawn(&frame);
        assert!(!tiles.is_empty(), "{layout:?}");
        for (window, rect) in tiles {
            assert!(rect.min_y() >= 28.0, "{layout:?}: {window} at {rect:?}");
        }
    }
}
