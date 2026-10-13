#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{Harness, config, key, us};
use locus_compositor::{BackendChoice, Compositor, HeadlessSpec, OutputSpec};
use locus_config::{Key, KeyboardConfig, Modifiers};
use locus_core::{Action, ColumnWidth, WidthDelta, WorkspaceNumber, WorkspaceRef};

const SUPER: Modifiers = Modifiers::SUPER;
const SHIFT: Modifiers = Modifiers::SHIFT;

fn bound() -> Harness {
    Harness::new(
        config()
            .default_width(0.5)
            .bind(SUPER, Key::l, Action::FocusNext)
            .bind(SUPER, Key::h, Action::FocusPrev)
            .bind(
                SUPER | SHIFT,
                Key::_1,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
    )
}

#[test]
fn binding_runs_its_action() {
    let mut h = bound();
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    h.press(&[key::LEFTMETA, key::H]);
    client.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().focused_window, Some(h.id("a")));
    assert_eq!(client.data.focus.last(), Some(&Some(a.index)));
}

#[test]
fn shifted_digit_matches_its_unshifted_keysym() {
    let mut h = bound();
    h.press(&[key::LEFTMETA, key::LEFTSHIFT, key::N1]);
    let snapshot = h.snapshot();
    assert_eq!(snapshot.outputs[0].active_workspace.get().get(), 2);
}

#[test]
fn unbound_keys_reach_the_focused_client() {
    let mut h = bound();
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    h.press(&[key::A]);
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.keys, [(key::A, true), (key::A, false)]);
}

#[test]
fn intercepted_keys_are_never_delivered() {
    let mut h = bound();
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    h.press(&[key::LEFTMETA, key::H]);
    client.roundtrip(&mut h.comp);
    assert!(
        client.data.keys.iter().all(|&(k, _)| k != key::H),
        "{:?}",
        client.data.keys
    );
}

#[test]
fn held_binding_repeats() {
    let mut h = Harness::new(
        config()
            .default_width(0.5)
            .keyboard(KeyboardConfig {
                repeat_delay_ms: 20,
                repeat_rate: 100,
                ..us()
            })
            .bind(
                SUPER,
                Key::minus,
                Action::ResizeColumn(WidthDelta::Proportion(-0.05)),
            )
            .build(),
    );
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    h.comp.key(key::LEFTMETA, true);
    h.comp.key(key::MINUS, true);
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(120) {
        h.comp.dispatch(Duration::from_millis(5)).unwrap();
    }
    h.comp.key(key::MINUS, false);
    h.comp.key(key::LEFTMETA, false);
    let width = h.snapshot().workspaces[0].columns[0].width;
    let ColumnWidth::Proportion(p) = width else {
        panic!("{width:?}");
    };
    assert!(p.get() < 0.4, "one press plus repeats, got {p:?}");

    let after = h.snapshot();
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(60) {
        h.comp.dispatch(Duration::from_millis(5)).unwrap();
    }
    assert_eq!(h.snapshot(), after, "release stops the repeat");
}

#[test]
fn unknown_layout_fails_naming_it() {
    let valid = config()
        .keyboard(KeyboardConfig {
            layout: "no-such-layout".into(),
            ..KeyboardConfig::default()
        })
        .build()
        .validate()
        .unwrap();
    let err = Compositor::new(
        valid,
        BackendChoice::Headless(HeadlessSpec {
            outputs: vec![OutputSpec::new("X", 800, 600)],
            ..HeadlessSpec::default()
        }),
    )
    .unwrap_err();
    assert_eq!(err.code(), "keymap");
    assert!(err.to_string().contains("no-such-layout"), "{err}");
}

const MOD2: u32 = 1 << 4;

fn numlock_at_start(numlock: bool) -> Harness {
    Harness::new(
        config()
            .keyboard(KeyboardConfig { numlock, ..us() })
            .build(),
    )
}

#[test]
fn numlock_setting_locks_num_lock_before_any_key() {
    let mut h = numlock_at_start(true);
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.locked_mods.map(|m| m & MOD2), Some(MOD2));
}

#[test]
fn num_lock_is_off_by_default() {
    let mut h = numlock_at_start(false);
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.locked_mods.map(|m| m & MOD2), Some(0));
}

#[test]
fn num_lock_key_toggles_the_lock() {
    let mut h = numlock_at_start(false);
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    h.press(&[key::NUMLOCK]);
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.locked_mods.map(|m| m & MOD2), Some(MOD2));
    h.press(&[key::NUMLOCK]);
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.locked_mods.map(|m| m & MOD2), Some(0));
}
