#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::{Client, Harness, OUTPUT, Toplevel, config, key};
use locus_compositor::{HeadlessSpec, IpcSpec, OutputSpec};
use locus_config::{Key, Modifiers, Scratchpad, cmd};
use locus_core::{Action, StateSnapshot, TrackDirection};
use locus_ipc::Event;
use serde_json::{Value, json};

fn action(action: &Action) -> Value {
    json!({"type": "action", "action": action})
}

fn subscribe(topics: &[&str]) -> Value {
    json!({"type": "subscribe", "topics": topics})
}

/// Two full-width tiles `a` and `b`; `b` has the focus.
fn two_windows(h: &mut Harness) -> (Client, Toplevel, Toplevel) {
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let b = client.toplevel(&mut h.comp, "b");
    (client, a, b)
}

fn plain() -> Harness {
    Harness::new(config().build())
}

#[test]
fn version_reports_the_protocol() {
    let mut h = plain();
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "version"}));
    assert_eq!(reply["type"], "version");
    assert_eq!(reply["v"], 1);
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["protocol"], locus_ipc::PROTOCOL_VERSION);
    assert_eq!(reply["compositor"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn state_is_the_wm_snapshot() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(reply["type"], "state");
    let state: StateSnapshot = serde_json::from_value(reply["state"].clone()).unwrap();
    assert_eq!(state, h.snapshot());
}

#[test]
fn workspaces_and_windows_answer_from_the_snapshot() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let (a, b) = (h.id("a"), h.id("b"));
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "workspaces"}));
    assert_eq!(
        reply["workspaces"],
        serde_json::to_value(locus_ipc::workspaces(&h.snapshot())).unwrap()
    );
    let reply = ipc.request(&mut h.comp, json!({"type": "windows"}));
    let windows = reply["windows"].as_array().unwrap();
    let listed: Vec<(Value, Value, Value, Value)> = windows
        .iter()
        .map(|w| {
            (
                w["id"].clone(),
                w["app_id"].clone(),
                w["kind"].clone(),
                w["focused"].clone(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (json!(a), json!("a"), json!("tile"), json!(false)),
            (json!(b), json!("b"), json!("tile"), json!(true)),
        ]
    );
}

#[test]
fn an_action_runs_like_a_binding_and_replies_after_its_effects() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut ipc = h.ipc();
    ipc.request(&mut h.comp, subscribe(&["focus"]));
    ipc.send(&mut h.comp, action(&Action::FocusPrev));
    let event = ipc.recv(&mut h.comp);
    assert_eq!(event["type"], "event");
    assert_eq!(
        event["event"],
        json!({"type": "focus_changed", "window": h.id("a")})
    );
    let reply = ipc.recv(&mut h.comp);
    assert_eq!(reply["type"], "ok");
    assert_eq!(reply["id"], 2);
    assert_eq!(h.snapshot().focused_window, Some(h.id("a")));
}

#[test]
fn quit_replies_then_stops() {
    let mut h = plain();
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, action(&Action::Quit));
    assert_eq!(reply["type"], "ok");
    assert!(!h.comp.is_running());
}

#[test]
fn subscribers_receive_only_their_topics() {
    let mut h = Harness::new(
        config()
            .bind(
                Modifiers::SUPER,
                Key::h,
                Action::MoveColumn(TrackDirection::Left),
            )
            .build(),
    );
    let _windows = two_windows(&mut h);
    let mut track = h.ipc();
    let mut focus = h.ipc();
    track.request(&mut h.comp, subscribe(&["track"]));
    focus.request(&mut h.comp, subscribe(&["focus"]));
    h.press(&[key::LEFTMETA, key::H]);
    let events = track.events(&mut h.comp);
    assert_ne!(events, Vec::<Value>::new());
    assert!(
        events.iter().all(|e| e["type"] == "track_changed"),
        "{events:?}"
    );
    assert_eq!(focus.events(&mut h.comp), Vec::<Value>::new());
}

fn pad_config() -> locus_config::Config {
    config()
        .scratchpad(Scratchpad::new("term", cmd(["true"])).app_id("scratch-term"))
        .build()
}

#[test]
fn all_receives_every_broadcast_in_effect_order() {
    let mut h = Harness::new(pad_config());
    let mut all = h.ipc();
    let reply = all.request(&mut h.comp, subscribe(&["all"]));
    assert_eq!(reply["topics"], json!(["all"]));
    let before = h.comp.broadcasts().len();

    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    client.toplevel(&mut h.comp, "b");
    a.role.set_title("hello".into());
    a.surface.commit();
    client.roundtrip(&mut h.comp);
    let mut control = h.ipc();
    for step in [
        Action::FocusPrev,
        Action::CycleLayout,
        Action::FocusWorkspace(locus_core::WorkspaceRef::Next),
        Action::FocusWorkspace(locus_core::WorkspaceRef::Prev),
        Action::ToggleScratchpad(locus_core::ScratchpadName::new("term").unwrap()),
    ] {
        let reply = control.request(&mut h.comp, action(&step));
        assert_eq!(reply["type"], "ok", "{step:?}");
    }
    client.toplevel(&mut h.comp, "scratch-term");
    h.comp
        .add_output(&OutputSpec::new("DP-2", 1280, 720).at(1920, 0));

    let expected: Vec<Value> = h.comp.broadcasts()[before..]
        .iter()
        .map(|change| serde_json::to_value(Event::from(change.clone())).unwrap())
        .collect();
    assert_eq!(all.events(&mut h.comp), expected);
    let kinds: BTreeSet<&str> = expected
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    let reachable: BTreeSet<&str> = Event::TYPES
        .into_iter()
        .filter(|t| {
            ![
                "urgent",
                "bar_text_changed",
                "keyboard_layout_changed",
                "lock_changed",
            ]
            .contains(t)
        })
        .collect();
    assert_eq!(
        kinds, reachable,
        "urgency has no compositor source yet; bar texts, keyboard layouts and session locks are no state change"
    );
}

#[test]
fn subscribe_then_state_orders_the_stream() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut bar = h.ipc();
    let mut script = h.ipc();
    bar.send(&mut h.comp, subscribe(&["focus"]));
    script.request(&mut h.comp, action(&Action::FocusPrev));
    bar.send(&mut h.comp, json!({"type": "state"}));
    script.request(&mut h.comp, action(&Action::FocusNext));
    let kinds: Vec<(Value, Value)> = bar
        .drain(&mut h.comp)
        .into_iter()
        .map(|m| (m["type"].clone(), m["event"]["window"].clone()))
        .collect();
    let (a, b) = (json!(h.id("a")), json!(h.id("b")));
    assert_eq!(
        kinds,
        [
            (json!("subscribed"), Value::Null),
            (json!("event"), a),
            (json!("state"), Value::Null),
            (json!("event"), b),
        ]
    );
}

#[test]
fn state_reply_reflects_earlier_events() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut ipc = h.ipc();
    ipc.request(&mut h.comp, subscribe(&["focus"]));
    ipc.send(&mut h.comp, action(&Action::FocusPrev));
    ipc.send(&mut h.comp, json!({"type": "state"}));
    let messages = ipc.drain(&mut h.comp);
    let last_focus =
        messages.iter().rfind(|m| m["type"] == "event").unwrap()["event"]["window"].clone();
    let state = messages.iter().find(|m| m["type"] == "state").unwrap();
    assert_eq!(state["state"]["focused_window"], last_focus);
}

#[test]
fn unsubscribe_stops_events() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut ipc = h.ipc();
    ipc.request(&mut h.comp, subscribe(&["focus", "track"]));
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "unsubscribe", "topics": ["track"]}),
    );
    assert_eq!(reply["type"], "subscribed");
    assert_eq!(reply["topics"], json!(["focus"]));
    ipc.send(&mut h.comp, action(&Action::FocusPrev));
    let kinds: Vec<Value> = ipc
        .events(&mut h.comp)
        .into_iter()
        .map(|e| e["type"].clone())
        .collect();
    assert_eq!(kinds, [json!("focus_changed")]);
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "unsubscribe", "topics": ["all"]}),
    );
    assert_eq!(reply["topics"], json!([]));
    ipc.send(&mut h.comp, action(&Action::FocusNext));
    assert_eq!(ipc.events(&mut h.comp), Vec::<Value>::new());
}

#[test]
fn subscribing_is_additive_and_idempotent() {
    let mut h = plain();
    let mut ipc = h.ipc();
    ipc.request(&mut h.comp, subscribe(&["track"]));
    let reply = ipc.request(&mut h.comp, subscribe(&["focus", "track"]));
    assert_eq!(reply["topics"], json!(["focus", "track"]));
}

#[test]
fn two_subscribers_both_receive() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut first = h.ipc();
    let mut second = h.ipc();
    first.request(&mut h.comp, subscribe(&["focus"]));
    second.request(&mut h.comp, subscribe(&["all"]));
    let mut script = h.ipc();
    script.request(&mut h.comp, action(&Action::FocusPrev));
    let focus = json!({"type": "focus_changed", "window": h.id("a")});
    assert_eq!(first.events(&mut h.comp), std::slice::from_ref(&focus));
    assert!(second.events(&mut h.comp).contains(&focus));
}

#[test]
fn malformed_lines_keep_the_connection() {
    let mut h = plain();
    let mut ipc = h.ipc();
    let cases: [(&[u8], Value, &str); 6] = [
        (b"{nope", Value::Null, "invalid_json"),
        (b"\xff\xfe", Value::Null, "invalid_json"),
        (
            br#"{"v":1,"id":4,"type":"subscribe","topics":"all"}"#,
            json!(4),
            "invalid_request",
        ),
        (
            br#"{"v":1,"id":5,"type":"subscribe","topics":["everything"]}"#,
            json!(5),
            "invalid_request",
        ),
        (
            br#"{"v":1,"id":6,"type":"frobnicate"}"#,
            json!(6),
            "unknown_request",
        ),
        (
            br#"{"v":2,"id":7,"type":"version"}"#,
            json!(7),
            "unsupported_version",
        ),
    ];
    for (line, id, code) in cases {
        ipc.send_raw(&mut h.comp, line);
        let reply = ipc.recv(&mut h.comp);
        assert_eq!(reply["type"], "error", "{reply}");
        assert_eq!(reply["code"], code, "{reply}");
        assert_eq!(reply["id"], id, "{reply}");
    }
    ipc.send_raw(&mut h.comp, b"   ");
    let reply = ipc.request(&mut h.comp, json!({"type": "version"}));
    assert_eq!(reply["type"], "version");
    assert_eq!(h.comp.ipc_clients(), 1);
}

#[test]
fn an_oversized_line_is_refused_and_closes_the_connection() {
    let mut h = plain();
    let mut ipc = h.ipc();
    let line = vec![b'x'; locus_ipc::MAX_LINE + 1];
    ipc.send_raw(&mut h.comp, &line);
    let reply = ipc.recv(&mut h.comp);
    assert_eq!(reply["code"], "request_too_large");
    assert!(ipc.closed(&mut h.comp));
    assert_eq!(h.comp.ipc_clients(), 0);
    assert!(h.comp.is_running());
}

#[test]
fn actions_without_an_output_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("spawned");
    let mut h = Harness::with_outputs(config().build(), Vec::new());
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, action(&Action::FocusNext));
    assert_eq!(reply["code"], "no_output");
    let script = format!("touch '{}'", marker.display());
    let spawn = Action::Spawn(cmd(["sh", "-c", script.as_str()]));
    let reply = ipc.request(&mut h.comp, action(&spawn));
    assert_eq!(reply["type"], "ok");
    h.wait_for("the spawned command", |_| marker.exists());
}

#[test]
fn a_subscriber_that_never_reads_is_dropped_at_the_cap() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut stuck = h.ipc();
    stuck.send(&mut h.comp, subscribe(&["all"]));
    let mut script = h.ipc();
    let state = script.request(&mut h.comp, json!({"type": "state"}));
    let reply_len = state.to_string().len();
    let requests = (5 << 20) / reply_len + 1;
    let line = json!({"v": 1, "type": "state"}).to_string();
    for _ in 0..requests {
        if !stuck.offer(&mut h.comp, line.as_bytes()) {
            break;
        }
    }
    h.idle();
    assert_eq!(h.comp.ipc_clients(), 1, "the stuck client is gone");
    assert!(h.comp.is_running());
    let reply = script.request(&mut h.comp, action(&Action::FocusPrev));
    assert_eq!(reply["type"], "ok");
}

#[test]
fn an_idle_session_writes_nothing_to_subscribers() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut ipc = h.ipc();
    ipc.request(&mut h.comp, subscribe(&["all"]));
    for _ in 0..3 {
        h.clock.advance(Duration::from_secs(1));
        h.comp.tick();
        h.idle();
    }
    assert_eq!(ipc.drain(&mut h.comp), Vec::<Value>::new());
}

#[test]
fn a_client_that_disconnects_is_removed() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let ipc = h.ipc();
    drop(ipc);
    h.idle();
    assert_eq!(h.comp.ipc_clients(), 0);

    let mut subscriber = h.ipc();
    subscriber.request(&mut h.comp, subscribe(&["all"]));
    drop(subscriber);
    let mut script = h.ipc();
    script.request(&mut h.comp, action(&Action::FocusPrev));
    h.idle();
    assert_eq!(h.comp.ipc_clients(), 1);
}

#[test]
fn a_client_that_disconnects_mid_write_is_removed() {
    let mut h = plain();
    let _windows = two_windows(&mut h);
    let mut stuck = h.ipc();
    let line = json!({"v": 1, "type": "state"}).to_string();
    for _ in 0..500 {
        stuck.send_raw(&mut h.comp, line.as_bytes());
    }
    h.idle();
    assert_eq!(h.comp.ipc_clients(), 1);
    drop(stuck);
    h.idle();
    assert_eq!(h.comp.ipc_clients(), 0);
}

#[test]
fn spawned_children_see_locus_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("locus").join("test.sock");
    let marker = dir.path().join("env");
    let mut h = Harness::try_new(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            ipc: IpcSpec::Path(socket.clone()),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert_eq!(h.comp.ipc_socket(), Some(socket.as_path()));
    let script = format!("echo \"$LOCUS_SOCKET\" > '{}'", marker.display());
    let mut ipc = h.ipc();
    let spawn = Action::Spawn(cmd(["sh", "-c", script.as_str()]));
    ipc.request(&mut h.comp, action(&spawn));
    h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap().trim_end(),
        socket.to_str().unwrap()
    );
}

#[test]
fn children_without_an_ipc_socket_get_no_locus_socket() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("env");
    let mut h = plain();
    let script = format!("echo \"${{LOCUS_SOCKET:-unset}}\" > '{}'", marker.display());
    let mut ipc = h.ipc();
    let spawn = Action::Spawn(cmd(["sh", "-c", script.as_str()]));
    ipc.request(&mut h.comp, action(&spawn));
    h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "unset\n");
}
