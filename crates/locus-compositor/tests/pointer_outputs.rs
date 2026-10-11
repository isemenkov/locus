#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{BTN_LEFT, Client, Harness, PointerEvent, Toplevel, config};
use locus_compositor::OutputSpec;
use locus_config::{Output, RuleBuilder};
use locus_core::{Point, Rect, Size};

/// `left` 1920×1080 at the origin and `right` 1280×720 beside it, top
/// aligned, so below `y = 720` the right edge of `left` touches nothing.
fn two_outputs() -> Harness {
    Harness::with_outputs(
        config()
            .rule(RuleBuilder::app_id("b").output("right").example_match("b"))
            .build(),
        vec![
            OutputSpec::new("left", 1920, 1080),
            OutputSpec::new("right", 1280, 720).at(1920, 0),
        ],
    )
}

fn shown(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w, hh);
    window
}

fn motion(h: &mut Harness, client: &mut Client, dx: f64, dy: f64) -> Vec<PointerEvent> {
    client.data.pointer_events.clear();
    h.comp.pointer_motion(dx, dy);
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.pointer_events)
}

#[test]
fn first_motion_starts_at_the_focused_output_centre() {
    let mut h = two_outputs();
    assert_eq!(h.comp.cursor(), None);
    h.comp.pointer_motion(10.0, -20.0);
    assert_eq!(h.comp.cursor(), Some((970.0, 520.0)));
}

#[test]
fn motion_crosses_where_outputs_touch() {
    let mut h = two_outputs();
    let mut client = h.client();
    let a = shown(&mut h, &mut client, "a");
    let b = shown(&mut h, &mut client, "b");
    let (a, b) = (a.surface_index(&client), b.surface_index(&client));
    h.comp.pointer_motion(900.0, -200.0);
    assert_eq!(h.comp.cursor(), Some((1860.0, 340.0)));
    let events = motion(&mut h, &mut client, 100.0, 10.0);
    assert_eq!(h.comp.cursor(), Some((1960.0, 350.0)));
    assert!(
        events.contains(&PointerEvent::Leave { surface: Some(a) }),
        "{events:?}"
    );
    assert!(
        events.contains(&PointerEvent::Enter {
            surface: Some(b),
            x: 40.0,
            y: 350.0
        }),
        "{events:?}"
    );
}

#[test]
fn motion_into_a_gap_slides_along_the_edge() {
    let mut h = two_outputs();
    h.comp.pointer_motion(940.0, 300.0);
    assert_eq!(h.comp.cursor(), Some((1900.0, 840.0)));
    h.comp.pointer_motion(50.0, 20.0);
    let (x, y) = h.comp.cursor().unwrap();
    assert!((1919.0..1920.0).contains(&x), "{x}");
    assert!((y - 860.0).abs() < f64::EPSILON, "{y}");
}

#[test]
fn motion_stops_at_the_outer_edge() {
    let mut h = two_outputs();
    h.comp.pointer_motion(-5000.0, -5000.0);
    assert_eq!(h.comp.cursor(), Some((0.0, 0.0)));
    h.comp.pointer_motion(9000.0, 0.0);
    let (x, _) = h.comp.cursor().unwrap();
    assert!(
        (1919.0..1920.0).contains(&x),
        "one jump stays on its output: {x}"
    );
    for _ in 0..40 {
        h.comp.pointer_motion(100.0, 0.0);
    }
    let (x, y) = h.comp.cursor().unwrap();
    assert!((3199.0..3200.0).contains(&x), "{x}");
    assert!(y.abs() < f64::EPSILON);
}

#[test]
fn a_click_after_crossing_focuses_the_other_output() {
    let mut h = two_outputs();
    let mut client = h.client();
    shown(&mut h, &mut client, "a");
    shown(&mut h, &mut client, "b");
    let left = h.comp.output_id("left").unwrap();
    let right = h.comp.output_id("right").unwrap();
    assert_eq!(h.snapshot().focused_output, Some(left));
    h.comp.pointer_motion(1100.0, 0.0);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    client.roundtrip(&mut h.comp);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.focused_output, Some(right));
    assert_eq!(snapshot.focused_window, Some(h.id("b")));
}

#[test]
fn unplugging_the_output_under_the_cursor_moves_it_to_the_primary() {
    let mut h = two_outputs();
    h.comp.pointer_motion(1500.0, 0.0);
    assert_eq!(h.comp.cursor(), Some((2460.0, 540.0)));
    h.comp.remove_output("right");
    h.idle();
    assert_eq!(h.comp.cursor(), Some((960.0, 540.0)));
}

#[test]
fn configured_scale_and_position_apply_to_headless_outputs() {
    let h = Harness::with_outputs(
        config()
            .output(Output::new("left").scale(2.0).position(100, 50))
            .build(),
        vec![OutputSpec::new("left", 1920, 1080)],
    );
    assert_eq!(
        h.comp.usable_area("left"),
        Some(Rect::new(Point::new(100.0, 50.0), Size::new(960.0, 540.0)))
    );
}
