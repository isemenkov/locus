#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Anchor, BTN_LEFT, Client, Harness, OUTPUT, PointerEvent, Toplevel, config, key};
use locus_config::{Key, Modifiers, Scratchpad, cmd};
use locus_core::{Action, StateChange};

fn settle(h: &mut Harness, client: &mut Client) {
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    client.roundtrip(&mut h.comp);
}

fn shown(client: &mut Client, h: &mut Harness, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    window
}

fn move_to(h: &mut Harness, client: &mut Client, x: f64, y: f64) -> Vec<PointerEvent> {
    client.data.pointer_events.clear();
    h.comp.pointer_move(OUTPUT, x, y);
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.pointer_events)
}

fn click(h: &mut Harness, client: &mut Client, pressed: bool) -> Vec<PointerEvent> {
    client.data.pointer_events.clear();
    h.comp.pointer_button(BTN_LEFT, pressed);
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.pointer_events)
}

fn enter(surface: usize, x: f64, y: f64) -> PointerEvent {
    PointerEvent::Enter {
        surface: Some(surface),
        x,
        y,
    }
}

fn leave(surface: usize) -> PointerEvent {
    PointerEvent::Leave {
        surface: Some(surface),
    }
}

fn press(pressed: bool) -> PointerEvent {
    PointerEvent::Button {
        button: BTN_LEFT,
        pressed,
    }
}

#[test]
fn motion_enters_the_topmost_surface_with_local_coordinates() {
    let mut h = Harness::new(
        config()
            .default_width(0.5)
            .scratchpad(
                Scratchpad::new("term", cmd(["true"]))
                    .app_id("scratch-term")
                    .key(Modifiers::SUPER, Key::grave),
            )
            .build(),
    );
    let mut client = h.client();
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    let bar_index = client.surface_index(&bar.surface);
    let a = shown(&mut client, &mut h, "a");
    let a_index = a.surface_index(&client);
    let dialog = client.toplevel_with(&mut h.comp, "dialog", |t| t.set_parent(Some(&a.role)));
    client.draw(&mut h.comp, &dialog.surface.clone(), 400, 300);
    let dialog_index = dialog.surface_index(&client);
    settle(&mut h, &mut client);

    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 10.0),
        [enter(bar_index, 100.0, 10.0)]
    );
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 100.0),
        [leave(bar_index), enter(a_index, 100.0, 72.0)]
    );
    assert_eq!(
        move_to(&mut h, &mut client, 480.0, 554.0),
        [leave(a_index), enter(dialog_index, 200.0, 150.0)]
    );
    assert_eq!(
        move_to(&mut h, &mut client, 481.0, 554.0),
        [PointerEvent::Motion { x: 201.0, y: 150.0 }]
    );

    client.data.pointer_events.clear();
    h.press(&[key::LEFTMETA, key::GRAVE]);
    let pad = shown(&mut client, &mut h, "scratch-term");
    let pad_index = pad.surface_index(&client);
    settle(&mut h, &mut client);
    assert_eq!(
        client.data.pointer_events,
        [leave(dialog_index), enter(pad_index, 481.0, 526.0)],
        "a window mapping under a still cursor takes the pointer"
    );
    assert_eq!(
        move_to(&mut h, &mut client, 482.0, 5.0),
        [leave(pad_index), enter(bar_index, 482.0, 5.0)]
    );
}

#[test]
fn the_gap_between_tiles_has_no_focus() {
    let mut h = Harness::new(config().default_width(0.5).gaps(20.0, 0.0).build());
    let mut client = h.client();
    let a = shown(&mut client, &mut h, "a");
    shown(&mut client, &mut h, "b");
    settle(&mut h, &mut client);
    let a_index = a.surface_index(&client);
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 100.0),
        [enter(a_index, 100.0, 100.0)]
    );
    assert_eq!(move_to(&mut h, &mut client, 955.0, 100.0), [leave(a_index)]);
    assert_eq!(move_to(&mut h, &mut client, 956.0, 100.0), []);
}

#[test]
fn a_press_focuses_an_unfocused_tile_like_a_binding() {
    let mut h = Harness::new(
        config()
            .default_width(0.5)
            .bind(Modifiers::SUPER, Key::h, Action::FocusPrev)
            .build(),
    );
    let mut client = h.client();
    let a = shown(&mut client, &mut h, "a");
    shown(&mut client, &mut h, "b");
    settle(&mut h, &mut client);
    let a_index = a.surface_index(&client);
    assert_eq!(h.snapshot().focused_window, Some(h.id("b")));
    let before = h.comp.broadcasts().len();

    move_to(&mut h, &mut client, 100.0, 100.0);
    client.data.focus.clear();
    assert_eq!(click(&mut h, &mut client, true), [press(true)]);
    assert_eq!(h.snapshot().focused_window, Some(h.id("a")));
    assert_eq!(client.data.focus.last(), Some(&Some(a_index)));
    assert_eq!(click(&mut h, &mut client, false), [press(false)]);
    let by_click = h.comp.broadcasts()[before..].to_vec();
    assert!(by_click.contains(&StateChange::FocusChanged {
        window: Some(h.id("a"))
    }));

    let mut keyed = Harness::new(
        config()
            .default_width(0.5)
            .bind(Modifiers::SUPER, Key::h, Action::FocusPrev)
            .build(),
    );
    let mut other = keyed.client();
    shown(&mut other, &mut keyed, "a");
    shown(&mut other, &mut keyed, "b");
    settle(&mut keyed, &mut other);
    let before = keyed.comp.broadcasts().len();
    keyed.press(&[key::LEFTMETA, key::H]);
    assert_eq!(keyed.comp.broadcasts()[before..], by_click[..]);
}

#[test]
fn a_press_on_the_bar_keeps_keyboard_focus() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    shown(&mut client, &mut h, "a");
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    let bar_index = client.surface_index(&bar.surface);
    settle(&mut h, &mut client);
    let focus = client.data.focus.clone();
    move_to(&mut h, &mut client, 10.0, 10.0);
    assert_eq!(click(&mut h, &mut client, true), [press(true)]);
    assert_eq!(click(&mut h, &mut client, false), [press(false)]);
    assert_eq!(client.data.focus, focus);
    assert_eq!(h.snapshot().focused_window, Some(h.id("a")));
    assert!(client.data.focus.iter().all(|f| *f != Some(bar_index)));
}

#[test]
fn the_pressed_surface_keeps_the_pointer_until_release() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = shown(&mut client, &mut h, "a");
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    settle(&mut h, &mut client);
    let a_index = a.surface_index(&client);
    let bar_index = client.surface_index(&bar.surface);
    move_to(&mut h, &mut client, 100.0, 100.0);
    click(&mut h, &mut client, true);
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 10.0),
        [PointerEvent::Motion { x: 100.0, y: -18.0 }]
    );
    assert_eq!(
        click(&mut h, &mut client, false),
        [press(false), leave(a_index), enter(bar_index, 100.0, 10.0)]
    );
}

#[test]
fn axis_reaches_the_surface_under_the_cursor() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    shown(&mut client, &mut h, "a");
    settle(&mut h, &mut client);
    move_to(&mut h, &mut client, 100.0, 100.0);
    h.comp.pointer_axis(15.0);
    client.roundtrip(&mut h.comp);
    assert_eq!(
        client.data.pointer_events,
        [PointerEvent::Axis { value: 15.0 }],
        "a wheel never sends a stop"
    );
}

#[test]
fn lifted_fingers_stop_each_scrolled_axis() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    shown(&mut client, &mut h, "a");
    settle(&mut h, &mut client);
    move_to(&mut h, &mut client, 100.0, 100.0);
    let mut finger = |dx, dy| {
        client.data.pointer_events.clear();
        h.comp.pointer_finger(dx, dy);
        client.roundtrip(&mut h.comp);
        std::mem::take(&mut client.data.pointer_events)
    };
    let stop = |horizontal| PointerEvent::AxisStop { horizontal };

    assert_eq!(
        finger(None, Some(12.0)),
        [PointerEvent::Axis { value: 12.0 }]
    );
    assert_eq!(finger(None, Some(0.0)), [stop(false)]);

    assert_eq!(
        finger(Some(5.0), Some(7.0)),
        [
            PointerEvent::Axis { value: 5.0 },
            PointerEvent::Axis { value: 7.0 },
        ]
    );
    assert_eq!(
        finger(Some(0.0), Some(7.0)),
        [stop(true), PointerEvent::Axis { value: 7.0 }],
        "one axis stops while the other moves"
    );
    assert_eq!(finger(Some(0.0), Some(0.0)), [stop(true), stop(false)]);
}

#[test]
fn a_tile_half_off_screen_is_hit_only_where_visible() {
    let mut h = Harness::new(config().default_width(0.75).build());
    let mut client = h.client();
    let a = shown(&mut client, &mut h, "a");
    let b = shown(&mut client, &mut h, "b");
    settle(&mut h, &mut client);
    let (a_index, b_index) = (a.surface_index(&client), b.surface_index(&client));
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 100.0),
        [enter(a_index, 1060.0, 100.0)]
    );
    assert_eq!(
        move_to(&mut h, &mut client, 600.0, 100.0),
        [leave(a_index), enter(b_index, 120.0, 100.0)]
    );
}

#[test]
fn unmapping_the_surface_under_the_cursor_sends_leave() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = shown(&mut client, &mut h, "a");
    settle(&mut h, &mut client);
    let a_index = a.surface_index(&client);
    move_to(&mut h, &mut client, 100.0, 100.0);
    client.data.pointer_events.clear();
    client.unmap(&mut h.comp, &a.surface.clone());
    settle(&mut h, &mut client);
    assert_eq!(client.data.pointer_events, [leave(a_index)]);
}

#[test]
fn a_fullscreen_window_takes_the_pointer_over_the_bar() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    let bar_index = client.surface_index(&bar.surface);
    let a = shown(&mut client, &mut h, "a");
    let a_index = a.surface_index(&client);
    settle(&mut h, &mut client);
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 10.0),
        [enter(bar_index, 100.0, 10.0)]
    );

    client.data.pointer_events.clear();
    a.role.set_fullscreen(None);
    client.roundtrip(&mut h.comp);
    client.draw(&mut h.comp, &a.surface.clone(), 1920, 1080);
    settle(&mut h, &mut client);
    assert_eq!(
        std::mem::take(&mut client.data.pointer_events),
        [leave(bar_index), enter(a_index, 100.0, 10.0)]
    );
    assert_eq!(
        move_to(&mut h, &mut client, 100.0, 12.0),
        [PointerEvent::Motion { x: 100.0, y: 12.0 }]
    );
}
