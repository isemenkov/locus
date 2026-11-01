#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Anchor, BTN_LEFT, Client, Harness, OUTPUT, Toplevel, config, key};
use locus_config::{InputConfig, Key, Modifiers};
use locus_core::{Action, StateChange, WindowId};

fn harness(follow: bool, width: f32) -> Harness {
    Harness::new(
        config()
            .default_width(width)
            .bind(Modifiers::SUPER, Key::h, Action::FocusPrev)
            .input(InputConfig {
                focus_follows_mouse: follow,
                ..InputConfig::default()
            })
            .build(),
    )
}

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

fn two(follow: bool) -> (Harness, Client) {
    let mut h = harness(follow, 0.5);
    let mut client = h.client();
    shown(&mut client, &mut h, "a");
    shown(&mut client, &mut h, "b");
    settle(&mut h, &mut client);
    (h, client)
}

fn move_to(h: &mut Harness, client: &mut Client, x: f64, y: f64) {
    h.comp.pointer_move(OUTPUT, x, y);
    client.roundtrip(&mut h.comp);
}

fn focused(h: &Harness) -> Option<WindowId> {
    h.snapshot().focused_window
}

fn focus_changes(h: &Harness, since: usize) -> usize {
    h.comp.broadcasts()[since..]
        .iter()
        .filter(|c| matches!(c, StateChange::FocusChanged { .. }))
        .count()
}

#[test]
fn moving_onto_another_window_focuses_it() {
    let (mut h, mut client) = two(true);
    move_to(&mut h, &mut client, 1500.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("b")));
    move_to(&mut h, &mut client, 100.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("a")));
    let since = h.comp.broadcasts().len();
    move_to(&mut h, &mut client, 200.0, 300.0);
    assert_eq!(focus_changes(&h, since), 0, "motion inside a window");
    move_to(&mut h, &mut client, 1000.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("b")));
}

#[test]
fn off_keeps_click_to_focus() {
    let (mut h, mut client) = two(false);
    move_to(&mut h, &mut client, 100.0, 100.0);
    move_to(&mut h, &mut client, 200.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("b")));
}

#[test]
fn a_held_button_keeps_the_focus() {
    let (mut h, mut client) = two(true);
    move_to(&mut h, &mut client, 1500.0, 100.0);
    h.comp.pointer_button(BTN_LEFT, true);
    move_to(&mut h, &mut client, 100.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("b")));
    h.comp.pointer_button(BTN_LEFT, false);
    client.roundtrip(&mut h.comp);
    assert_eq!(focused(&h), Some(h.id("b")));
    move_to(&mut h, &mut client, 110.0, 100.0);
    assert_eq!(
        focused(&h),
        Some(h.id("b")),
        "the cursor was already over a"
    );
}

#[test]
fn a_window_scrolled_under_a_still_cursor_is_not_focused() {
    let mut h = harness(true, 0.5);
    let mut client = h.client();
    for app in ["a", "b", "c"] {
        shown(&mut client, &mut h, app);
    }
    settle(&mut h, &mut client);
    move_to(&mut h, &mut client, 1500.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("c")));
    h.press(&[key::LEFTMETA, key::H]);
    settle(&mut h, &mut client);
    assert_eq!(focused(&h), Some(h.id("b")));
    h.press(&[key::LEFTMETA, key::H]);
    settle(&mut h, &mut client);
    assert_eq!(focused(&h), Some(h.id("a")));
    move_to(&mut h, &mut client, 1501.0, 100.0);
    assert_eq!(
        focused(&h),
        Some(h.id("a")),
        "b scrolled under the cursor, which then moved within b"
    );
    move_to(&mut h, &mut client, 100.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("a")));
}

#[test]
fn layer_surfaces_take_no_focus() {
    let (mut h, mut client) = two(true);
    let bar = client.bar(&mut h.comp, None, Anchor::Top, 28);
    let bar_index = client.surface_index(&bar.surface);
    settle(&mut h, &mut client);
    move_to(&mut h, &mut client, 1500.0, 100.0);
    let since = h.comp.broadcasts().len();
    move_to(&mut h, &mut client, 100.0, 10.0);
    assert_eq!(focus_changes(&h, since), 0);
    assert_eq!(focused(&h), Some(h.id("b")));
    assert!(client.data.focus.iter().all(|f| *f != Some(bar_index)));
    move_to(&mut h, &mut client, 100.0, 100.0);
    assert_eq!(focused(&h), Some(h.id("a")));
}
