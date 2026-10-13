#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Harness, OUTPUT, config, key};
use locus_compositor::Layer;
use locus_config::{Key, Modifiers, Scratchpad, cmd};
use locus_core::ScratchpadStatus;

fn with_pad(marker: &Path) -> Harness {
    let script = format!("echo spawned > '{}'", marker.display());
    Harness::new(
        config()
            .scratchpad(
                Scratchpad::new("term", cmd(["sh", "-c", script.as_str()]))
                    .app_id("scratch-term")
                    .key(Modifiers::SUPER, Key::grave),
            )
            .build(),
    )
}

fn marker() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spawned");
    (dir, path)
}

#[test]
fn toggling_an_unspawned_pad_spawns_its_command() {
    let (_dir, marker) = marker();
    let mut h = with_pad(&marker);
    h.press(&[key::LEFTMETA, key::GRAVE]);
    assert_eq!(
        h.snapshot().scratchpads[0].status,
        ScratchpadStatus::Pending
    );
    h.wait_for("the pad command", |_| marker.exists());
}

#[test]
fn a_window_with_the_pad_app_id_is_claimed_and_drawn_on_top() {
    let (_dir, marker) = marker();
    let mut h = with_pad(&marker);
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    h.press(&[key::LEFTMETA, key::GRAVE]);
    let pad = client.pending_toplevel(&mut h.comp, "scratch-term");
    let id = h.id("scratch-term");
    assert_eq!(client.last_configure(&pad).size, (1920, 1080));
    assert_eq!(
        h.snapshot().scratchpads[0].status,
        ScratchpadStatus::Pending
    );
    h.idle();
    assert!(
        h.frame(OUTPUT)
            .iter()
            .all(|layer| layer.window() != Some(id)),
        "nothing drawn before its first buffer"
    );
    client.draw(&mut h.comp, &pad.surface.clone(), 1920, 1080);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.scratchpads[0].status, ScratchpadStatus::Open);
    assert_eq!(snapshot.scratchpads[0].window, Some(id));
    assert_eq!(snapshot.focused_window, Some(id));
    assert_eq!(client.last_configure(&pad).size, (1920, 1080));
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    let frame = h.frame(OUTPUT);
    assert!(
        matches!(frame.last().unwrap(), Layer::Surface { window, .. } if *window == id),
        "{frame:#?}"
    );

    h.press(&[key::LEFTMETA, key::GRAVE]);
    client.roundtrip(&mut h.comp);
    assert_eq!(
        h.frame(OUTPUT).last().unwrap().window(),
        Some(id),
        "slides out on top"
    );
    h.clock.advance(Duration::from_secs(1));
    h.idle();
    assert!(
        h.frame(OUTPUT)
            .iter()
            .all(|layer| layer.window() != Some(id))
    );
    assert!(
        client
            .last_configure(&pad)
            .states
            .contains(&common::ToplevelState::Suspended),
        "hidden pads are suspended"
    );
}

#[test]
fn a_pending_pad_expires_on_tick() {
    let (_dir, marker) = marker();
    let mut h = with_pad(&marker);
    h.press(&[key::LEFTMETA, key::GRAVE]);
    h.comp.tick();
    assert_eq!(
        h.snapshot().scratchpads[0].status,
        ScratchpadStatus::Pending
    );
    h.clock.advance(Duration::from_secs(11));
    h.comp.tick();
    assert_eq!(h.snapshot().scratchpads[0].status, ScratchpadStatus::Closed);
}
