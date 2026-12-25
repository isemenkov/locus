#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Anchor, Harness, OUTPUT, config, key, us};
use locus_compositor::OutputSpec;
use locus_config::{Config, Key, KeyboardConfig, Modifiers, Output};
use locus_core::{Action, Logical, Point, Rect, ScaleChange, Size};
use serde_json::{Value, json};

fn action(h: &mut Harness, output: Option<&str>, change: &Value) -> Value {
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {
            "type": "scale_output", "args": {"output": output, "change": change}
        }}),
    );
    h.idle();
    reply
}

fn scale(h: &mut Harness, output: Option<&str>, change: &Value) {
    let reply = action(h, output, change);
    assert_eq!(reply["type"], "ok", "{reply}");
}

fn area(h: &Harness, index: usize) -> Rect<Logical> {
    h.snapshot().outputs[index].area
}

fn size(h: &Harness, index: usize) -> (f64, f64) {
    area(h, index).size.to_tuple()
}

fn two_outputs(config: Config) -> Harness {
    Harness::with_outputs(
        config,
        vec![
            OutputSpec::new("A", 1920, 1080),
            OutputSpec::new("B", 1280, 720).at(1920, 0),
        ],
    )
}

#[test]
fn set_step_and_reset_on_the_focused_or_a_named_output() {
    let mut h = two_outputs(config().build());
    scale(&mut h, None, &json!({"set": 1.5}));
    assert_eq!(size(&h, 0), (1280.0, 720.0));
    assert_eq!(size(&h, 1), (1280.0, 720.0));
    scale(&mut h, None, &json!({"by": 0.5}));
    assert_eq!(size(&h, 0), (960.0, 540.0));
    scale(&mut h, Some("B"), &json!({"set": 2.0}));
    assert_eq!(size(&h, 1), (640.0, 360.0));
    scale(&mut h, Some("nope"), &json!({"set": 3.0}));
    scale(&mut h, None, &json!("reset"));
    assert_eq!(size(&h, 0), (1920.0, 1080.0));
    assert_eq!(size(&h, 1), (640.0, 360.0));
}

#[test]
fn raw_values_out_of_range_are_clamped() {
    let mut h = Harness::new(config().build());
    scale(&mut h, None, &json!({"set": -3.0}));
    assert_eq!(size(&h, 0), (7680.0, 4320.0));
    scale(&mut h, None, &json!({"by": 1e300}));
    assert_eq!(size(&h, 0), (240.0, 135.0));
}

#[test]
fn reset_returns_to_the_configured_scale() {
    let mut h = Harness::new(config().output(Output::new(OUTPUT).scale(2.0)).build());
    assert_eq!(size(&h, 0), (960.0, 540.0));
    scale(&mut h, None, &json!({"by": -0.5}));
    assert_eq!(size(&h, 0), (1280.0, 720.0));
    scale(&mut h, None, &json!("reset"));
    assert_eq!(size(&h, 0), (960.0, 540.0));
}

#[test]
fn one_configure_with_the_new_size_and_the_mode_stays() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.draw(&mut h.comp, &a.surface.clone(), 1920, 1080);
    h.idle();
    client.roundtrip(&mut h.comp);
    let before = client.window(&a).configures.len();
    scale(&mut h, None, &json!({"set": 1.5}));
    client.roundtrip(&mut h.comp);
    let sizes: Vec<_> = client.window(&a).configures[before..]
        .iter()
        .map(|c| c.size)
        .collect();
    assert_eq!(sizes, [(1280, 720)]);
    assert_eq!(client.data.modes.last(), Some(&(1920, 1080)));

    h.clock.advance(Duration::from_secs(1));
    h.idle();
    let renders = h.comp.renders();
    scale(&mut h, None, &json!({"set": 1.5}));
    client.roundtrip(&mut h.comp);
    assert_eq!(client.window(&a).configures.len(), before + 1);
    assert_eq!(h.comp.renders(), renders, "the same scale does nothing");
}

#[test]
fn layer_surfaces_are_resized() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    scale(&mut h, None, &json!({"set": 1.5}));
    client.roundtrip(&mut h.comp);
    assert_eq!(
        client.data.layers[bar.index].configures,
        [(1920, 28), (1280, 28)]
    );
    assert_eq!(
        area(&h, 0),
        Rect::new(Point::new(0.0, 28.0), Size::new(1280.0, 692.0))
    );
}

#[test]
fn a_display_plugged_in_again_keeps_the_scale() {
    let mut h = two_outputs(config().build());
    scale(&mut h, Some("B"), &json!({"set": 2.0}));
    h.comp.remove_output("B");
    h.comp
        .add_output(&OutputSpec::new("B", 1280, 720).at(1920, 0));
    assert_eq!(size(&h, 1), (640.0, 360.0));
    scale(&mut h, Some("B"), &json!("reset"));
    assert_eq!(size(&h, 1), (1280.0, 720.0));
}

#[test]
fn the_cursor_stays_on_its_pixel() {
    let mut h = two_outputs(config().build());
    h.comp.pointer_move("A", 960.0, 270.0);
    scale(&mut h, Some("A"), &json!({"set": 2.0}));
    assert_eq!(h.comp.cursor(), Some((480.0, 135.0)));
    scale(&mut h, Some("A"), &json!("reset"));
    assert_eq!(h.comp.cursor(), Some((960.0, 270.0)));

    h.comp.pointer_move("A", 1900.0, 1070.0);
    scale(&mut h, Some("A"), &json!({"set": 0.5}));
    assert_eq!(h.comp.cursor(), Some((3800.0, 2140.0)));

    scale(&mut h, Some("A"), &json!("reset"));
    h.comp.pointer_move("B", 100.0, 100.0);
    scale(&mut h, Some("A"), &json!({"set": 2.0}));
    assert_eq!(h.comp.cursor(), Some((2020.0, 100.0)), "on another display");
}

#[test]
fn a_display_that_is_off_stays_off() {
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "power_outputs", "args": false}}),
    );
    h.idle();
    let renders = h.comp.renders();
    scale(&mut h, None, &json!({"set": 2.0}));
    assert_eq!(h.comp.renders(), renders);
    assert_eq!(h.comp.output_power(OUTPUT), Some(false));
    assert_eq!(size(&h, 0), (960.0, 540.0));
}

#[test]
fn a_held_binding_steps_once() {
    let mut h = Harness::new(
        config()
            .keyboard(KeyboardConfig {
                repeat_delay_ms: 10,
                repeat_rate: 100,
                ..us()
            })
            .bind(
                Modifiers::SUPER,
                Key::minus,
                Action::ScaleOutput {
                    output: None,
                    change: ScaleChange::By(1.0),
                },
            )
            .build(),
    );
    h.comp.key(key::LEFTMETA, true);
    h.comp.key(key::MINUS, true);
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(80) {
        h.comp.dispatch(Duration::from_millis(5)).unwrap();
    }
    h.comp.key(key::MINUS, false);
    h.comp.key(key::LEFTMETA, false);
    assert_eq!(size(&h, 0), (960.0, 540.0));
}
