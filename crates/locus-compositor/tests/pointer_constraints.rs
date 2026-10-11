#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, OUTPUT, PointerEvent, Toplevel, config};
use wayland_client::protocol::wl_pointer::WlPointer;
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1::{self, ZwpConfinedPointerV1},
    zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
    zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
    zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
};

fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    client.roundtrip(&mut h.comp);
    window
}

/// A focused full-output game window with the pointer at (500, 400) on
/// it and relative motion bound.
fn game(h: &mut Harness) -> (Client, Toplevel, WlPointer) {
    let mut client = h.client();
    let game = window(h, &mut client, "game");
    h.comp.pointer_move(OUTPUT, 500.0, 400.0);
    h.idle();
    client.roundtrip(&mut h.comp);
    let pointer = client.pointer().clone();
    let manager: ZwpRelativePointerManagerV1 = client.bind(1, ());
    manager.get_relative_pointer(&pointer, client.qh(), ());
    client.roundtrip(&mut h.comp);
    (client, game, pointer)
}

fn has(client: &Client, entry: &str) -> bool {
    client.data.log.iter().any(|e| e == entry)
}

fn relative(client: &Client) -> Vec<&str> {
    client
        .data
        .log
        .iter()
        .filter(|e| e.starts_with("relative"))
        .map(String::as_str)
        .collect()
}

fn motions(client: &Client) -> usize {
    client
        .data
        .pointer_events
        .iter()
        .filter(|e| matches!(e, PointerEvent::Motion { .. }))
        .count()
}

#[test]
fn locked_pointer_gets_relative_motion_only_and_the_cursor_stays() {
    let mut h = Harness::new(config().build());
    let (mut client, game, pointer) = game(&mut h);
    let constraints: ZwpPointerConstraintsV1 = client.bind(1, ());
    let _lock = constraints.lock_pointer(
        &game.surface,
        &pointer,
        None,
        Lifetime::Persistent,
        client.qh(),
        (),
    );
    client.roundtrip(&mut h.comp);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert!(has(&client, "locked"), "{:?}", client.data.log);
    let before = motions(&client);
    h.comp.pointer_motion_unaccel((12.0, -6.0), (4.0, -2.0));
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(h.comp.cursor(), Some((500.0, 400.0)), "the cursor stays");
    assert_eq!(motions(&client), before, "no absolute motion");
    assert_eq!(relative(&client), ["relative 12,-6 raw 4,-2"]);
}

#[test]
fn cursor_hint_is_where_the_cursor_is_left_on_unlock() {
    let mut h = Harness::new(config().build());
    let (mut client, game, pointer) = game(&mut h);
    let constraints: ZwpPointerConstraintsV1 = client.bind(1, ());
    let lock = constraints.lock_pointer(
        &game.surface,
        &pointer,
        None,
        Lifetime::Persistent,
        client.qh(),
        (),
    );
    client.roundtrip(&mut h.comp);
    h.idle();
    lock.set_cursor_position_hint(100.0, 50.0);
    game.surface.commit();
    client.roundtrip(&mut h.comp);
    lock.destroy();
    client.roundtrip(&mut h.comp);
    assert_eq!(h.comp.cursor(), Some((100.0, 50.0)));
    h.comp.pointer_motion(10.0, 10.0);
    assert_eq!(h.comp.cursor(), Some((110.0, 60.0)), "free again");
}

#[test]
fn losing_the_keyboard_deactivates_the_lock() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let (mut client, game, pointer) = game(&mut h);
    let constraints: ZwpPointerConstraintsV1 = client.bind(1, ());
    let _lock = constraints.lock_pointer(
        &game.surface,
        &pointer,
        None,
        Lifetime::Persistent,
        client.qh(),
        (),
    );
    client.roundtrip(&mut h.comp);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert!(has(&client, "locked"));
    let mut other = h.client();
    window(&mut h, &mut other, "other");
    client.roundtrip(&mut h.comp);
    assert!(has(&client, "unlocked"), "{:?}", client.data.log);
    let before = h.comp.cursor().unwrap();
    h.comp.pointer_motion(5.0, 0.0);
    assert_ne!(
        h.comp.cursor().unwrap(),
        before,
        "motion moves the cursor again"
    );
}

#[test]
fn confined_pointer_stays_in_its_region() {
    let mut h = Harness::new(config().build());
    let (mut client, game, pointer) = game(&mut h);
    h.comp.pointer_move(OUTPUT, 450.0, 350.0);
    h.idle();
    let compositor = client.compositor().clone();
    let region = compositor.create_region(client.qh(), ());
    region.add(400, 300, 100, 100);
    let constraints: ZwpPointerConstraintsV1 = client.bind(1, ());
    let _confine = constraints.confine_pointer(
        &game.surface,
        &pointer,
        Some(&region),
        Lifetime::Persistent,
        client.qh(),
        (),
    );
    game.surface.commit();
    client.roundtrip(&mut h.comp);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert!(has(&client, "confined"), "{:?}", client.data.log);
    for _ in 0..10 {
        h.comp.pointer_motion(40.0, 30.0);
    }
    let (x, y) = h.comp.cursor().unwrap();
    assert!(
        (400.0..500.0).contains(&x) && (300.0..400.0).contains(&y),
        "{x},{y}"
    );
    assert!(x > 499.0 && y > 399.0, "slid to the corner: {x},{y}");
}

impl Dispatch<ZwpRelativePointerV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        {
            state
                .log
                .push(format!("relative {dx},{dy} raw {dx_unaccel},{dy_unaccel}"));
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_locked_pointer_v1::Event::Locked => state.log.push("locked".into()),
            zwp_locked_pointer_v1::Event::Unlocked => state.log.push("unlocked".into()),
            _ => {}
        }
    }
}

impl Dispatch<ZwpConfinedPointerV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpConfinedPointerV1,
        event: zwp_confined_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_confined_pointer_v1::Event::Confined => state.log.push("confined".into()),
            zwp_confined_pointer_v1::Event::Unconfined => state.log.push("unconfined".into()),
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(ClientData: ignore ZwpPointerConstraintsV1);
wayland_client::delegate_noop!(ClientData: ignore ZwpRelativePointerManagerV1);
wayland_client::delegate_noop!(ClientData: ignore WlRegion);
