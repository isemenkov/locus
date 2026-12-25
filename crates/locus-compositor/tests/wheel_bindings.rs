#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Client, Harness, OUTPUT, PointerEvent, Toplevel, config, key};
use locus_config::{Modifiers, Wheel};
use locus_core::Action;

fn harness() -> Harness {
    Harness::new(
        config()
            .default_width(0.25)
            .bind_wheel(Modifiers::SUPER, Wheel::Up, Action::FocusPrev)
            .bind_wheel(Modifiers::SUPER, Wheel::Down, Action::FocusNext)
            .build(),
    )
}

fn shown(client: &mut Client, h: &mut Harness, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    window
}

fn setup(h: &mut Harness) -> Client {
    let mut client = h.client();
    for app in ["a", "b", "c"] {
        shown(&mut client, h, app);
    }
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    client.roundtrip(&mut h.comp);
    h.comp.pointer_move(OUTPUT, 100.0, 100.0);
    client.roundtrip(&mut h.comp);
    client.data.pointer_events.clear();
    client
}

fn wheel(
    h: &mut Harness,
    client: &mut Client,
    horizontal: i32,
    vertical: i32,
) -> Vec<PointerEvent> {
    client.data.pointer_events.clear();
    h.comp.pointer_wheel(horizontal, vertical);
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.pointer_events)
}

fn focused(h: &Harness) -> Option<locus_core::WindowId> {
    h.snapshot().focused_window
}

#[test]
fn a_detent_with_super_runs_the_binding_and_is_not_sent() {
    let mut h = harness();
    let mut client = setup(&mut h);
    assert_eq!(focused(&h), Some(h.id("c")));
    h.comp.key(key::LEFTMETA, true);
    assert_eq!(wheel(&mut h, &mut client, 0, -120), []);
    assert_eq!(focused(&h), Some(h.id("b")));
    assert_eq!(wheel(&mut h, &mut client, 0, -240), []);
    assert_eq!(focused(&h), Some(h.id("a")), "two detents, two actions");
    assert_eq!(wheel(&mut h, &mut client, 0, 120), []);
    assert_eq!(focused(&h), Some(h.id("b")));
    h.comp.key(key::LEFTMETA, false);
}

#[test]
fn fractions_of_a_detent_add_up_to_one_action() {
    let mut h = harness();
    let mut client = setup(&mut h);
    h.comp.key(key::LEFTMETA, true);
    assert_eq!(wheel(&mut h, &mut client, 0, -60), []);
    assert_eq!(focused(&h), Some(h.id("c")));
    assert_eq!(wheel(&mut h, &mut client, 0, -60), []);
    assert_eq!(focused(&h), Some(h.id("b")));

    wheel(&mut h, &mut client, 0, -60);
    wheel(&mut h, &mut client, 0, 60);
    assert_eq!(
        focused(&h),
        Some(h.id("b")),
        "a change of direction starts over"
    );
    wheel(&mut h, &mut client, 0, 60);
    assert_eq!(focused(&h), Some(h.id("c")));
    h.comp.key(key::LEFTMETA, false);
}

#[test]
fn without_the_modifiers_the_client_gets_the_scroll() {
    let mut h = harness();
    let mut client = setup(&mut h);
    assert_eq!(
        wheel(&mut h, &mut client, 0, -120),
        [PointerEvent::Axis { value: -15.0 }]
    );
    assert_eq!(focused(&h), Some(h.id("c")));

    h.comp.key(key::LEFTMETA, true);
    h.comp.key(key::LEFTSHIFT, true);
    assert_eq!(
        wheel(&mut h, &mut client, 0, -120),
        [PointerEvent::Axis { value: -15.0 }],
        "SUPER+SHIFT is not SUPER"
    );
    h.comp.key(key::LEFTSHIFT, false);
    assert_eq!(
        wheel(&mut h, &mut client, 120, 0),
        [PointerEvent::Axis { value: 15.0 }],
        "an unbound direction still scrolls"
    );
    h.comp.key(key::LEFTMETA, false);
    assert_eq!(focused(&h), Some(h.id("c")));
}

#[test]
fn touchpad_scroll_is_never_a_binding() {
    let mut h = harness();
    let mut client = setup(&mut h);
    h.comp.key(key::LEFTMETA, true);
    h.comp.pointer_finger(None, Some(-30.0));
    h.comp.pointer_finger(None, Some(0.0));
    client.roundtrip(&mut h.comp);
    h.comp.key(key::LEFTMETA, false);
    assert_eq!(
        client.data.pointer_events,
        [
            PointerEvent::Axis { value: -30.0 },
            PointerEvent::AxisStop { horizontal: false },
        ]
    );
    assert_eq!(focused(&h), Some(h.id("c")));
}
