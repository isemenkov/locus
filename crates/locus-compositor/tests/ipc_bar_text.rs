#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Harness, config};
use serde_json::{Value, json};

fn set(name: &str, text: Option<&str>) -> Value {
    json!({"type": "set_bar_text", "name": name, "text": text})
}

fn texts(h: &mut Harness, ipc: &mut common::Ipc) -> Value {
    let reply = ipc.request(&mut h.comp, json!({"type": "bar_texts"}));
    assert_eq!(reply["type"], "bar_texts");
    reply["texts"].clone()
}

#[test]
fn set_then_read_then_clear() {
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    assert_eq!(texts(&mut h, &mut ipc), json!({}));
    let reply = ipc.request(&mut h.comp, set("mode", Some("resize")));
    assert_eq!(reply["type"], "ok");
    ipc.request(&mut h.comp, set("vpn", Some("on")));
    assert_eq!(
        texts(&mut h, &mut ipc),
        json!({"mode": "resize", "vpn": "on"})
    );
    let reply = ipc.request(&mut h.comp, set("mode", None));
    assert_eq!(reply["type"], "ok");
    assert_eq!(texts(&mut h, &mut ipc), json!({"vpn": "on"}));
    let reply = ipc.request(&mut h.comp, set("never-set", None));
    assert_eq!(reply["type"], "ok");
}

#[test]
fn limits_are_invalid_requests_naming_the_rule() {
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    let cases = [
        (set("Mode", Some("x")), "a-z, 0-9"),
        (set("", Some("x")), "a-z, 0-9"),
        (set(&"a".repeat(65), None), "a-z, 0-9"),
        (set("mode", Some(&"x".repeat(1025))), "limit is 1024"),
    ];
    for (request, rule) in cases {
        let reply = ipc.request(&mut h.comp, request);
        assert_eq!(reply["type"], "error", "{reply}");
        assert_eq!(reply["code"], "invalid_request", "{reply}");
        assert!(reply["message"].as_str().unwrap().contains(rule), "{reply}");
    }
    for i in 0..64 {
        let reply = ipc.request(&mut h.comp, set(&format!("t{i}"), Some("x")));
        assert_eq!(reply["type"], "ok");
    }
    let reply = ipc.request(&mut h.comp, set("one-more", Some("x")));
    assert_eq!(reply["code"], "invalid_request");
    assert!(
        reply["message"].as_str().unwrap().contains("at most 64"),
        "{reply}"
    );
    let reply = ipc.request(&mut h.comp, set("t0", Some("replaced")));
    assert_eq!(reply["type"], "ok", "replacing a set text is not a new one");
    let reply = ipc.request(&mut h.comp, json!({"type": "set_bar_text", "name": "t0"}));
    assert_eq!(reply["type"], "ok", "a missing text clears");
    assert!(texts(&mut h, &mut ipc).get("t0").is_none());
}

#[test]
fn subscribers_hear_changes_only() {
    let mut h = Harness::new(config().build());
    let mut listener = h.ipc();
    let mut other = h.ipc();
    listener.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["bar_text"]}),
    );
    other.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["focus"]}),
    );
    let mut setter = h.ipc();
    setter.request(&mut h.comp, set("mode", Some("resize")));
    setter.request(&mut h.comp, set("mode", Some("resize")));
    setter.request(&mut h.comp, set("mode", None));
    setter.request(&mut h.comp, set("mode", None));
    assert_eq!(
        listener.events(&mut h.comp),
        [
            json!({"type": "bar_text_changed", "name": "mode", "text": "resize"}),
            json!({"type": "bar_text_changed", "name": "mode", "text": null}),
        ]
    );
    assert_eq!(other.events(&mut h.comp), Vec::<Value>::new());
}

#[test]
fn texts_outlive_the_connection_that_set_them() {
    let mut h = Harness::new(config().build());
    let mut first = h.ipc();
    first.request(&mut h.comp, set("mode", Some("resize")));
    drop(first);
    h.idle();
    let mut second = h.ipc();
    assert_eq!(texts(&mut h, &mut second), json!({"mode": "resize"}));
}
