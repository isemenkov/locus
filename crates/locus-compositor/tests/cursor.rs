#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{BTN_LEFT, Client, CursorShape, Harness, OUTPUT, PointerEvent, Toplevel, config};
use locus_compositor::CursorShown;
use locus_config::{CursorConfig, InputConfig};
use wayland_client::Proxy;

/// A full-output window, drawn, with the pointer at `400,300` on it.
fn pointed_window(h: &mut Harness, client: &mut Client) -> Toplevel {
    let window = client.toplevel(&mut h.comp, "app");
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w, hh);
    h.comp.pointer_move(OUTPUT, 400.0, 300.0);
    client.roundtrip(&mut h.comp);
    h.idle();
    window
}

fn shown(h: &Harness) -> Option<CursorShown> {
    h.comp.cursor_shown(OUTPUT).cloned()
}

fn named(name: &str, at: (f64, f64)) -> CursorShown {
    CursorShown::Named {
        name: name.into(),
        at,
    }
}

#[test]
fn the_default_cursor_is_drawn_at_the_pointer() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    h.idle();
    assert_eq!(shown(&h), None, "no cursor before the first motion");
    pointed_window(&mut h, &mut client);
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
}

#[test]
fn a_client_cursor_surface_is_drawn_at_its_hotspot() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    let cursor = client.surface();
    client.draw(&mut h.comp, &cursor, 16, 16);
    client.set_cursor(&mut h.comp, Some(&cursor), (4, 6), None);
    h.idle();
    assert_eq!(
        shown(&h),
        Some(CursorShown::Surface {
            id: cursor.id().protocol_id(),
            at: (396.0, 294.0),
        })
    );
}

#[test]
fn a_client_cursors_hotspot_is_in_physical_pixels() {
    let output = locus_compositor::OutputSpec::new(OUTPUT, 1920, 1080).scale(2.0);
    let mut h = Harness::with_outputs(config().build(), vec![output]);
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    let cursor = client.surface();
    client.draw(&mut h.comp, &cursor, 16, 16);
    client.set_cursor(&mut h.comp, Some(&cursor), (4, 6), None);
    h.idle();
    assert_eq!(
        shown(&h),
        Some(CursorShown::Surface {
            id: cursor.id().protocol_id(),
            at: (398.0, 297.0),
        })
    );
}

#[test]
fn a_null_cursor_hides_it() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    client.set_cursor(&mut h.comp, None, (0, 0), None);
    h.idle();
    assert_eq!(shown(&h), None);
}

#[test]
fn a_cursor_shape_names_the_theme_cursor() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    client.set_shape(&mut h.comp, CursorShape::Text);
    h.idle();
    assert_eq!(shown(&h), Some(named("text", (400.0, 300.0))));
}

#[test]
fn a_stale_serial_is_ignored() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    let stale = client.data.enter_serial.unwrap().wrapping_sub(1);
    client.set_cursor(&mut h.comp, None, (0, 0), Some(stale));
    h.idle();
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
}

#[test]
fn leaving_every_client_surface_resets_to_default() {
    let mut h = Harness::new(config().gaps(0.0, 100.0).build());
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    client.set_shape(&mut h.comp, CursorShape::Pointer);
    h.idle();
    assert_eq!(shown(&h), Some(named("pointer", (400.0, 300.0))));
    h.comp.pointer_move(OUTPUT, 20.0, 20.0);
    h.idle();
    assert_eq!(shown(&h), Some(named("default", (20.0, 20.0))));
}

#[test]
fn moving_the_cursor_redraws_only_its_output() {
    let mut h = Harness::with_outputs(
        config().build(),
        vec![
            locus_compositor::OutputSpec::new(OUTPUT, 1920, 1080),
            locus_compositor::OutputSpec::new("DP-1", 1920, 1080).at(1920, 0),
        ],
    );
    h.comp.pointer_move(OUTPUT, 10.0, 10.0);
    h.idle();
    let before = h.comp.renders();
    h.comp.pointer_move(OUTPUT, 20.0, 20.0);
    h.idle();
    assert_eq!(h.comp.renders(), before + 1);
    assert_eq!(h.comp.cursor_shown("DP-1"), None);
    h.comp.pointer_move("DP-1", 5.0, 5.0);
    h.idle();
    assert_eq!(
        h.comp.renders(),
        before + 3,
        "left one output, entered another"
    );
    assert_eq!(h.comp.cursor_shown(OUTPUT), None);
    assert_eq!(
        h.comp.cursor_shown("DP-1").cloned(),
        Some(named("default", (1925.0, 5.0)))
    );
}

fn hiding_after(ms: u32) -> Harness {
    Harness::new(
        config()
            .input(InputConfig {
                cursor: CursorConfig { hide_after_ms: ms },
                ..InputConfig::default()
            })
            .build(),
    )
}

fn wait(h: &mut Harness, client: &mut Client, ms: u64) {
    client.data.pointer_events.clear();
    h.clock.advance(Duration::from_millis(ms));
    h.comp.tick();
    h.idle();
    client.roundtrip(&mut h.comp);
}

#[test]
fn an_idle_cursor_hides_and_leaves_the_surface() {
    let mut h = hiding_after(1000);
    let mut client = h.client();
    let window = pointed_window(&mut h, &mut client);
    let index = window.surface_index(&client);
    wait(&mut h, &mut client, 999);
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
    assert_eq!(client.data.pointer_events, []);
    wait(&mut h, &mut client, 1);
    assert_eq!(shown(&h), None);
    assert_eq!(
        client.data.pointer_events,
        [PointerEvent::Leave {
            surface: Some(index)
        }]
    );
    assert_eq!(h.comp.cursor(), Some((400.0, 300.0)), "position kept");
}

#[test]
fn motion_shows_a_hidden_cursor_and_reenters() {
    let mut h = hiding_after(1000);
    let mut client = h.client();
    let window = pointed_window(&mut h, &mut client);
    let index = window.surface_index(&client);
    wait(&mut h, &mut client, 1000);
    assert_eq!(shown(&h), None);
    client.data.pointer_events.clear();
    h.comp.pointer_move(OUTPUT, 500.0, 350.0);
    client.roundtrip(&mut h.comp);
    h.idle();
    assert_eq!(shown(&h), Some(named("default", (500.0, 350.0))));
    assert!(
        client
            .data
            .pointer_events
            .iter()
            .any(|e| matches!(e, PointerEvent::Enter { surface: Some(s), .. } if *s == index)),
        "{:?}",
        client.data.pointer_events
    );
}

#[test]
fn a_button_on_a_hidden_cursor_reenters_then_presses() {
    let mut h = hiding_after(1000);
    let mut client = h.client();
    let window = pointed_window(&mut h, &mut client);
    let index = window.surface_index(&client);
    wait(&mut h, &mut client, 1000);
    client.data.pointer_events.clear();
    h.comp.pointer_button(BTN_LEFT, true);
    client.roundtrip(&mut h.comp);
    h.idle();
    let events = &client.data.pointer_events;
    let entered = events
        .iter()
        .position(|e| matches!(e, PointerEvent::Enter { surface: Some(s), .. } if *s == index));
    let pressed = events.iter().position(|e| {
        *e == PointerEvent::Button {
            button: BTN_LEFT,
            pressed: true,
        }
    });
    assert!(
        entered.is_some() && entered < pressed,
        "enter before press: {events:?}"
    );
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
}

#[test]
fn a_zero_timeout_never_hides() {
    let mut h = hiding_after(0);
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    wait(&mut h, &mut client, 3_600_000);
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
}

#[test]
fn a_held_button_keeps_the_cursor_until_released() {
    let mut h = hiding_after(1000);
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    h.comp.pointer_button(BTN_LEFT, true);
    client.roundtrip(&mut h.comp);
    wait(&mut h, &mut client, 5000);
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
    h.comp.pointer_button(BTN_LEFT, false);
    client.roundtrip(&mut h.comp);
    wait(&mut h, &mut client, 999);
    assert_eq!(shown(&h), Some(named("default", (400.0, 300.0))));
    wait(&mut h, &mut client, 1);
    assert_eq!(shown(&h), None);
}

#[test]
fn keyboard_input_leaves_a_hidden_cursor_hidden() {
    let mut h = hiding_after(1000);
    let mut client = h.client();
    pointed_window(&mut h, &mut client);
    wait(&mut h, &mut client, 1000);
    assert_eq!(shown(&h), None);
    h.press(&[30]);
    h.idle();
    assert_eq!(shown(&h), None);
}
