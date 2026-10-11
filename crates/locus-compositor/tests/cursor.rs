#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, CursorShape, Harness, OUTPUT, Toplevel, config};
use locus_compositor::CursorShown;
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
