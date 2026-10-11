#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{Harness, OUTPUT, config, key};
use locus_compositor::{HeadlessSpec, OutputSpec, SocketSpec};
use locus_config::{Key, Modifiers, cmd};
use locus_core::{Action, TrackDirection};

const SUPER: Modifiers = Modifiers::SUPER;
const SHIFT: Modifiers = Modifiers::SHIFT;

#[test]
fn spawn_runs_the_command_without_the_parent_display() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("env");
    let script = format!(
        "echo \"${{WAYLAND_DISPLAY:-unset}}\" > '{}'",
        marker.display()
    );
    let mut h = Harness::new(
        config()
            .bind(
                SUPER,
                Key::Return,
                Action::Spawn(cmd(["sh", "-c", script.as_str()])),
            )
            .build(),
    );
    h.press(&[key::LEFTMETA, key::RETURN]);
    h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "unset\n");
}

#[test]
fn spawned_children_see_the_listening_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("wayland-test");
    let marker = dir.path().join("env");
    let script = format!("echo \"$WAYLAND_DISPLAY\" > '{}'", marker.display());
    let mut h = Harness::try_new(
        config()
            .bind(
                SUPER,
                Key::Return,
                Action::Spawn(cmd(["sh", "-c", script.as_str()])),
            )
            .build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            socket: SocketSpec::Path(socket.clone()),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert_eq!(h.comp.socket_name(), Some(socket.as_os_str()));
    let stream = UnixStream::connect(&socket).unwrap();
    drop(stream);
    h.press(&[key::LEFTMETA, key::RETURN]);
    h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap().trim_end(),
        socket.to_str().unwrap()
    );
}

#[test]
fn close_asks_the_client() {
    let mut h = Harness::new(config().bind(SUPER, Key::q, Action::Close).build());
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    h.press(&[key::LEFTMETA, key::Q]);
    client.roundtrip(&mut h.comp);
    assert!(client.window(&a).closed);
    assert_eq!(
        h.snapshot().workspaces[0].columns.len(),
        1,
        "close is a request"
    );
}

#[test]
fn quit_stops_the_loop() {
    let mut h = Harness::new(config().bind(SUPER | SHIFT, Key::e, Action::Quit).build());
    assert!(h.comp.is_running());
    h.press(&[key::LEFTMETA, key::LEFTSHIFT, key::E]);
    assert!(!h.comp.is_running());
}

#[test]
fn moves_animate_then_settle_on_the_scene() {
    let mut h = Harness::new(
        config()
            .default_width(0.5)
            .bind(SUPER, Key::l, Action::MoveColumn(TrackDirection::Left))
            .build(),
    );
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    let renders = h.comp.renders();
    h.press(&[key::LEFTMETA, key::L]);
    h.idle();
    assert!(h.comp.renders() > renders, "Redraw renders the output");
    let scene = h
        .comp
        .wm()
        .scene(h.comp.output_id(OUTPUT).unwrap())
        .unwrap();
    let settled: Vec<_> = scene.items.iter().map(|t| (t.window, t.content)).collect();
    assert_ne!(common::drawn(&h.frame(OUTPUT)), settled, "still moving");
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    let drawn = common::drawn(&h.frame(OUTPUT));
    assert_eq!(drawn, settled);
    assert_eq!(drawn[0].0, h.id("b"));
}

#[test]
fn socket_failure_has_its_code() {
    let err = Harness::try_new(
        config().build(),
        HeadlessSpec {
            socket: SocketSpec::Path("/nonexistent-locus-dir/wayland-0".into()),
            ..HeadlessSpec::default()
        },
    )
    .err()
    .expect("socket in a missing directory");
    assert_eq!(err.code(), "socket");
}

#[test]
fn dispatch_without_clients_is_idle() {
    let mut h = Harness::new(config().build());
    h.comp.dispatch(Duration::from_millis(1)).unwrap();
    assert!(h.comp.is_running());
}
