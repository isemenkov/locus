#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, config, key};
use locus_config::KeyboardConfig;
use serde_json::{Value, json};

const LEFTALT: u32 = 56;

fn layouts(layout: &str, options: &str) -> Harness {
    Harness::new(
        config()
            .keyboard(KeyboardConfig {
                layout: layout.into(),
                options: options.into(),
                ..KeyboardConfig::default()
            })
            .build(),
    )
}

fn action(kind: &str) -> Value {
    json!({"type": "action", "action": {"type": kind}})
}

fn us() -> Value {
    json!({"index": 0, "short": "us", "name": "English (US)"})
}

fn ua() -> Value {
    json!({"index": 1, "short": "ua", "name": "Ukrainian"})
}

fn changed(layout: &Value) -> Value {
    json!({"type": "keyboard_layout_changed", "layout": layout})
}

#[test]
fn state_carries_the_active_layout() {
    let mut h = layouts("us,ua", "");
    let mut ipc = h.ipc();
    let state = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(state["keyboard"], us());
}

#[test]
fn actions_switch_and_publish_each_change() {
    let mut h = layouts("us,ua", "");
    let mut listener = h.ipc();
    listener.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["keyboard"]}),
    );
    let mut control = h.ipc();
    for kind in [
        "next_keyboard_layout",
        "next_keyboard_layout",
        "prev_keyboard_layout",
    ] {
        let reply = control.request(&mut h.comp, action(kind));
        assert_eq!(reply["type"], "ok", "{reply}");
    }
    assert_eq!(
        listener.events(&mut h.comp),
        [changed(&ua()), changed(&us()), changed(&ua())]
    );
    let state = control.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(state["keyboard"], ua());
}

#[test]
fn xkb_group_switch_options_publish_too() {
    let mut h = layouts("us,ua", "grp:alt_shift_toggle");
    let mut listener = h.ipc();
    listener.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["keyboard"]}),
    );
    h.press(&[LEFTALT, key::LEFTSHIFT]);
    assert_eq!(listener.events(&mut h.comp), [changed(&ua())]);
}

#[test]
fn one_layout_never_changes() {
    let mut h = layouts("us", "");
    let mut listener = h.ipc();
    listener.request(&mut h.comp, json!({"type": "subscribe", "topics": ["all"]}));
    let reply = listener.request(&mut h.comp, action("next_keyboard_layout"));
    assert_eq!(reply["type"], "ok");
    h.press(&[key::A]);
    assert_eq!(listener.events(&mut h.comp), Vec::<Value>::new());
}

#[test]
fn short_names_past_the_list_are_xkb_names() {
    let mut h = layouts("", "");
    let mut ipc = h.ipc();
    let state = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(state["keyboard"]["index"], 0);
    assert_eq!(state["keyboard"]["short"], state["keyboard"]["name"]);
}
