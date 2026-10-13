#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{handoff, snapshot, window};
use locus_bar::model::SystemUpdate;
use locus_bar::providers::locus_ipc::{Connector, IpcProvider, Update};
use locus_bar::{BarError, parse_handoff};
use locus_core::Action;
use locus_ipc::KeyboardLayout;
use serde_json::{Value, json};

/// Hands out prepared streams; fails when none is left.
#[derive(Default)]
struct Fake(VecDeque<UnixStream>);

impl Connector for Fake {
    fn connect(&mut self) -> io::Result<UnixStream> {
        self.0
            .pop_front()
            .ok_or_else(|| io::Error::from(io::ErrorKind::ConnectionRefused))
    }
}

/// The compositor's end, read line by line.
struct Server {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Server {
    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// Requests received so far, without blocking.
    fn drain(&mut self) -> Vec<Value> {
        self.stream.set_nonblocking(true).unwrap();
        let mut out = Vec::new();
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => out.push(serde_json::from_str(&line).unwrap()),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => panic!("{err}"),
            }
        }
        self.stream.set_nonblocking(false).unwrap();
        out
    }

    fn send(&mut self, value: &Value) {
        let mut line = value.to_string();
        line.push('\n');
        self.stream.write_all(line.as_bytes()).unwrap();
    }

    fn reply(&mut self, id: &Value, body: Value) {
        let mut message = body;
        message["v"] = json!(1);
        message["id"] = id.clone();
        self.send(&message);
    }

    fn event(&mut self) {
        self.send(&json!({"v": 1, "id": null, "type": "event",
            "event": {"type": "focus_changed", "window": 2}}));
    }
}

fn pair() -> (UnixStream, Server) {
    let (client, server) = UnixStream::pair().unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let reader = BufReader::new(server.try_clone().unwrap());
    (
        client,
        Server {
            stream: server,
            reader,
        },
    )
}

/// Reads until `done` returns something, for data in flight on the pair.
fn read_until<T>(
    provider: &mut IpcProvider<Fake>,
    mut done: impl FnMut(Vec<Update>) -> Option<T>,
) -> T {
    for _ in 0..500 {
        if let Some(out) = done(provider.read()) {
            return out;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("nothing arrived");
}

fn connected() -> (IpcProvider<Fake>, Server) {
    let (client, server) = pair();
    let mut provider = IpcProvider::new(Fake(VecDeque::from([client])));
    assert!(provider.connect());
    (provider, server)
}

#[test]
fn subscribes_then_asks_for_the_state() {
    let (mut provider, mut server) = connected();
    let subscribe = server.recv();
    assert_eq!(subscribe["type"], "subscribe");
    assert_eq!(subscribe["topics"], json!(["all"]));
    assert_eq!(subscribe["v"], 1);
    let state = server.recv();
    assert_eq!(state["type"], "state");
    server.reply(
        &subscribe["id"],
        json!({"type": "subscribed", "topics": ["all"]}),
    );
    server.reply(&state["id"], json!({"type": "state", "state": snapshot()}));
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    assert_eq!(
        updates,
        [
            Update::System(SystemUpdate::Keyboard(None)),
            Update::Snapshot(snapshot())
        ]
    );
}

#[test]
fn the_keyboard_layout_comes_with_the_state_and_its_event() {
    let (mut provider, mut server) = connected();
    let _subscribe = server.recv();
    let state = server.recv();
    let _texts = server.recv();
    let us = json!({"index": 0, "short": "us", "name": "English (US)"});
    server.reply(
        &state["id"],
        json!({"type": "state", "state": snapshot(), "keyboard": us}),
    );
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    let layout = |index, short: &str, name: &str| {
        Update::System(SystemUpdate::Keyboard(Some(KeyboardLayout {
            index,
            short: short.to_owned(),
            name: name.to_owned(),
        })))
    };
    assert_eq!(updates[0], layout(0, "us", "English (US)"));
    server.send(&json!({
        "v": 1,
        "type": "event",
        "event": {
            "type": "keyboard_layout_changed",
            "layout": {"index": 1, "short": "ua", "name": "Ukrainian"},
        },
    }));
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    assert_eq!(updates, [layout(1, "ua", "Ukrainian")]);
    assert_eq!(server.drain(), [] as [Value; 0]);
}

#[test]
fn bar_texts_follow_the_state_and_change_without_a_state_request() {
    let (mut provider, mut server) = connected();
    let order: Vec<Value> = (0..3).map(|_| server.recv()["type"].clone()).collect();
    assert_eq!(order, ["subscribe", "state", "bar_texts"]);
    let texts = server.drain();
    assert_eq!(texts, [] as [Value; 0]);
    server.send(&json!({"v": 1, "id": 3, "type": "bar_texts", "texts": {"mode": "resize"}}));
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    assert_eq!(
        updates,
        [Update::System(SystemUpdate::Texts(BTreeMap::from([(
            "mode".to_owned(),
            "resize".to_owned()
        )])))]
    );
    server.send(&json!({"v": 1, "id": null, "type": "event",
        "event": {"type": "bar_text_changed", "name": "mode", "text": null}}));
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    assert_eq!(
        updates,
        [Update::System(SystemUpdate::Text {
            name: "mode".into(),
            text: None
        })]
    );
    assert_eq!(
        server.drain(),
        [] as [Value; 0],
        "a text change asks for no state"
    );
}

#[test]
fn a_burst_of_events_asks_for_one_state() {
    let (mut provider, mut server) = connected();
    server.recv();
    let first = server.recv();
    assert_eq!(server.recv()["type"], "bar_texts");
    for _ in 0..5 {
        server.event();
    }
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(provider.read(), []);
    assert_eq!(
        server.drain(),
        [] as [Value; 0],
        "the first state is in flight"
    );

    server.reply(&first["id"], json!({"type": "state", "state": snapshot()}));
    read_until(&mut provider, |u| (!u.is_empty()).then_some(()));
    let requests = server.drain();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["type"], "state");

    for _ in 0..5 {
        server.event();
    }
    server.reply(
        &requests[0]["id"],
        json!({"type": "state", "state": snapshot()}),
    );
    read_until(&mut provider, |u| (!u.is_empty()).then_some(()));
    let requests = server.drain();
    assert_eq!(requests.len(), 1, "{requests:?}");
}

#[test]
fn actions_go_out_in_order_one_reply_at_a_time() {
    let (mut provider, mut server) = connected();
    server.recv();
    server.recv();
    server.recv();
    provider.send_actions([Action::FocusNext, Action::FocusWindow(window(3))]);
    provider.send_actions([Action::CycleLayout]);
    let first = server.recv();
    assert_eq!(first["action"], json!({"type": "focus_next"}));
    assert_eq!(server.drain(), [] as [Value; 0]);
    server.reply(&first["id"], json!({"type": "ok"}));
    let second = read_until(&mut provider, |_| {
        let got = server.drain();
        (!got.is_empty()).then_some(got)
    });
    assert_eq!(second.len(), 1);
    assert_eq!(
        second[0]["action"],
        json!({"type": "focus_window", "args": 3})
    );
    server.reply(
        &second[0]["id"],
        json!({"type": "error", "code": "no_output", "message": "no output"}),
    );
    let third = read_until(&mut provider, |_| {
        let got = server.drain();
        (!got.is_empty()).then_some(got)
    });
    assert_eq!(third[0]["action"], json!({"type": "cycle_layout"}));
}

#[test]
fn a_closed_connection_clears_and_reconnects_with_backoff() {
    let (mut provider, server) = connected();
    drop(server);
    let updates = read_until(&mut provider, |u| (!u.is_empty()).then_some(u));
    assert_eq!(
        updates,
        [
            Update::System(SystemUpdate::Texts(BTreeMap::new())),
            Update::System(SystemUpdate::Keyboard(None)),
            Update::Disconnected
        ]
    );
    assert!(!provider.is_connected());
    let delays: Vec<u64> = (0..7)
        .map(|_| u64::try_from(provider.retry_delay().as_millis()).unwrap())
        .collect();
    assert_eq!(delays, [250, 500, 1000, 2000, 4000, 5000, 5000]);
    assert!(!provider.connect(), "the fake has no stream left");
}

#[test]
fn a_snapshot_resets_the_backoff() {
    let (client, mut server) = pair();
    let mut provider = IpcProvider::new(Fake(VecDeque::from([client])));
    provider.retry_delay();
    provider.retry_delay();
    assert!(provider.connect());
    server.recv();
    let state = server.recv();
    server.reply(&state["id"], json!({"type": "state", "state": snapshot()}));
    read_until(&mut provider, |u| (!u.is_empty()).then_some(()));
    assert_eq!(provider.retry_delay(), Duration::from_millis(250));
}

#[test]
fn handoff_parsing() {
    let handoff = handoff(common::bar());
    let json = serde_json::to_vec(&handoff).unwrap();
    assert_eq!(parse_handoff(&json).unwrap(), handoff);

    let err = parse_handoff(b"garbage").unwrap_err();
    assert_eq!(err.code(), "bar_config");
    assert_eq!(err.exit_code(), 1);

    let mut other = serde_json::to_value(&handoff).unwrap();
    other["protocol"] = json!(99);
    let err = parse_handoff(other.to_string().as_bytes()).unwrap_err();
    assert!(matches!(err, BarError::Incompatible { compositor: 99, .. }));
    assert_eq!(err.code(), "bar_incompatible");
    assert_eq!(err.exit_code(), 3);

    let mut older = serde_json::to_value(&handoff).unwrap();
    older["locus"] = json!("0.0.1");
    assert!(parse_handoff(older.to_string().as_bytes()).is_ok());
}
