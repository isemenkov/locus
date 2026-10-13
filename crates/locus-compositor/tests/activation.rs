#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{BTN_LEFT, Client, ClientData, Harness, OUTPUT, Toplevel, config, drawn, key};
use locus_config::{Key, Modifiers, cmd};
use locus_core::{Action, StateChange};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};

fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    window
}

fn click_on(h: &mut Harness, app: &str) {
    let id = h.id(app);
    let (_, rect) = drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == id)
        .unwrap();
    h.comp
        .pointer_move(OUTPUT, rect.center().x, rect.center().y);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
}

/// A token from `client`, with `serial` when given.
fn token(h: &mut Harness, client: &mut Client, serial: Option<u32>) -> String {
    let activation: XdgActivationV1 = client.bind(1, ());
    let token = activation.get_activation_token(client.qh(), ());
    if let Some(serial) = serial {
        token.set_serial(serial, client.seat());
    }
    token.commit();
    client.roundtrip(&mut h.comp);
    client.data.log.pop().unwrap()
}

fn activate(h: &mut Harness, client: &mut Client, token: String, window: &Toplevel) {
    let activation: XdgActivationV1 = client.bind(1, ());
    activation.activate(token, &window.surface);
    client.roundtrip(&mut h.comp);
    h.idle();
}

fn urgent(h: &Harness, app: &str) -> bool {
    let id = h.id(app);
    h.comp
        .broadcasts()
        .iter()
        .any(|change| matches!(change, StateChange::Urgent { window } if *window == id))
}

#[test]
fn token_from_the_latest_click_focuses_the_target() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut terminal = h.client();
    let mut browser = h.client();
    window(&mut h, &mut terminal, "foot");
    let target = window(&mut h, &mut browser, "firefox");
    click_on(&mut h, "foot");
    terminal.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().focused_window, Some(h.id("foot")));
    let serial = terminal.data.button_serial.unwrap();
    let token = token(&mut h, &mut terminal, Some(serial));
    activate(&mut h, &mut browser, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("firefox")));
}

#[test]
fn token_without_a_serial_only_marks_urgent() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut terminal = h.client();
    let mut chat = h.client();
    window(&mut h, &mut terminal, "foot");
    let target = window(&mut h, &mut chat, "chat");
    click_on(&mut h, "foot");
    let token = token(&mut h, &mut chat, None);
    activate(&mut h, &mut chat, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("foot")));
    assert!(urgent(&h, "chat"));
}

#[test]
fn token_from_another_client_than_the_focused_one_is_not_fresh() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut terminal = h.client();
    let mut chat = h.client();
    window(&mut h, &mut terminal, "foot");
    let target = window(&mut h, &mut chat, "chat");
    click_on(&mut h, "foot");
    terminal.roundtrip(&mut h.comp);
    let stolen = terminal.data.button_serial.unwrap();
    let token = token(&mut h, &mut chat, Some(stolen));
    activate(&mut h, &mut chat, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("foot")));
    assert!(urgent(&h, "chat"));
}

#[test]
fn unknown_tokens_are_ignored() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut chat = h.client();
    let target = window(&mut h, &mut chat, "chat");
    let mut terminal = h.client();
    window(&mut h, &mut terminal, "foot");
    activate(&mut h, &mut chat, "made-up".into(), &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("foot")));
    assert!(!urgent(&h, "chat"));
}

/// A harness whose Super+Return spawns a child writing its activation
/// token and desktop name to a file in `dir`; returns the token.
fn spawned_token(dir: &std::path::Path) -> (Harness, String) {
    let marker = dir.join("env");
    let script = format!(
        "printf '%s %s %s %s\\n' \"$XDG_ACTIVATION_TOKEN\" \"$DESKTOP_STARTUP_ID\" \"$XDG_CURRENT_DESKTOP\" \"$XDG_SESSION_TYPE\" > '{}'",
        marker.display()
    );
    let mut h = Harness::new(
        config()
            .default_width(0.5)
            .bind(
                Modifiers::SUPER,
                Key::Return,
                Action::Spawn(cmd(["sh", "-c", script.as_str()])),
            )
            .build(),
    );
    h.press(&[key::LEFTMETA, key::RETURN]);
    h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    let line = std::fs::read_to_string(&marker).unwrap();
    let fields: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(fields.len(), 4, "{line}");
    assert!(!fields[0].is_empty(), "a token was exported");
    assert_eq!(fields[0], fields[1], "DESKTOP_STARTUP_ID is the token");
    assert_eq!(&fields[2..], ["locus", "wayland"]);
    let token = fields[0].to_owned();
    (h, token)
}

#[test]
fn spawned_child_gets_a_token_that_focuses_its_window() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, token) = spawned_token(dir.path());
    let mut app = h.client();
    let target = window(&mut h, &mut app, "app");
    let mut other = h.client();
    window(&mut h, &mut other, "other");
    assert_eq!(h.snapshot().focused_window, Some(h.id("other")));
    activate(&mut h, &mut app, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("app")));
}

#[test]
fn an_activation_before_the_first_buffer_runs_when_the_window_draws() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, token) = spawned_token(dir.path());
    let mut other = h.client();
    window(&mut h, &mut other, "other");
    let mut app = h.client();
    let target = app.pending_toplevel(&mut h.comp, "app");
    activate(&mut h, &mut app, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("other")));

    let (w, hh) = app.last_configure(&target).size;
    app.draw(&mut h.comp, &target.surface.clone(), w, hh);
    h.idle();
    assert_eq!(h.snapshot().focused_window, Some(h.id("app")));
}

#[test]
fn a_stale_activation_before_the_first_buffer_marks_urgent_when_it_draws() {
    let mut h = Harness::new(config().default_width(0.5).focus_new(false).build());
    let mut terminal = h.client();
    window(&mut h, &mut terminal, "foot");
    let mut chat = h.client();
    let target = chat.pending_toplevel(&mut h.comp, "chat");
    let token = token(&mut h, &mut chat, None);
    activate(&mut h, &mut chat, token, &target);
    assert!(!urgent(&h, "chat"), "not before it draws");

    let (w, hh) = chat.last_configure(&target).size;
    chat.draw(&mut h.comp, &target.surface.clone(), w, hh);
    h.idle();
    assert_eq!(h.snapshot().focused_window, Some(h.id("foot")));
    assert!(urgent(&h, "chat"));
}

#[test]
fn expired_spawn_token_only_marks_urgent() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, token) = spawned_token(dir.path());
    let mut app = h.client();
    let target = window(&mut h, &mut app, "app");
    let mut other = h.client();
    window(&mut h, &mut other, "other");
    h.clock.advance(Duration::from_secs(11));
    activate(&mut h, &mut app, token, &target);
    assert_eq!(h.snapshot().focused_window, Some(h.id("other")));
    assert!(urgent(&h, "app"));
}

impl Dispatch<XdgActivationV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: <XdgActivationV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            state.log.push(token);
        }
    }
}
