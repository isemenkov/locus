#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{all_events, all_messages, all_requests, all_state_changes};
use locus_core::Action;
use locus_ipc::{
    Codec, Envelope, ErrorCode, Event, JsonLines, Message, Request, Topic, decode_request,
};
use serde::Serialize;

fn lines<T: Serialize>(id: Option<u64>, bodies: Vec<T>) -> String {
    let mut out = Vec::new();
    for body in bodies {
        JsonLines
            .encode(&Envelope::new(id, body), &mut out)
            .unwrap();
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn every_request_type_has_a_fixture() {
    let names: Vec<&str> = all_requests().iter().map(Request::type_name).collect();
    assert_eq!(names, Request::TYPES);
}

#[test]
fn every_message_type_has_a_fixture() {
    let names: Vec<&str> = all_messages().iter().map(Message::type_name).collect();
    assert_eq!(names, Message::TYPES);
}

#[test]
fn every_event_type_has_a_fixture() {
    let names: Vec<&str> = all_events().iter().map(Event::type_name).collect();
    assert_eq!(names, Event::TYPES);
}

#[test]
fn request_wire_format() {
    insta::assert_snapshot!(lines(Some(7), all_requests()));
}

#[test]
fn message_wire_format() {
    insta::assert_snapshot!(lines(Some(7), all_messages()));
}

#[test]
fn event_wire_format() {
    let events: Vec<Message> = all_events()
        .into_iter()
        .map(|event| Message::Event { event })
        .collect();
    insta::assert_snapshot!(lines(None, events));
}

#[test]
fn topic_wire_format() {
    insta::assert_json_snapshot!(Topic::ALL);
}

#[test]
fn error_code_wire_format() {
    insta::assert_json_snapshot!(ErrorCode::ALL);
}

#[test]
fn events_mirror_state_changes() {
    for change in all_state_changes() {
        let event = Event::from(change.clone());
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            serde_json::to_value(&change).unwrap()
        );
    }
}

#[test]
fn nested_tags_stay_in_their_own_object() {
    let line = lines(
        Some(1),
        vec![Request::Action {
            action: Action::FocusNext,
        }],
    );
    assert_eq!(
        line,
        "{\"v\":1,\"id\":1,\"type\":\"action\",\"action\":{\"type\":\"focus_next\"}}\n"
    );
    let line = lines(
        None,
        vec![Message::Event {
            event: Event::Urgent {
                window: common::window(3),
            },
        }],
    );
    assert_eq!(
        line,
        "{\"v\":1,\"id\":null,\"type\":\"event\",\"event\":{\"type\":\"urgent\",\"window\":3}}\n"
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let request = decode_request(
        br#"{"v":1,"id":3,"type":"subscribe","topics":["track"],"since":"later","x":{"y":1}}"#,
    )
    .unwrap();
    assert_eq!(
        request,
        Envelope::new(
            Some(3),
            Request::Subscribe {
                topics: vec![Topic::Track]
            }
        )
    );
    let message: Envelope<Message> = JsonLines
        .decode(br#"{"v":1,"id":null,"type":"ok","extra":true}"#)
        .unwrap();
    assert_eq!(message, Envelope::new(None, Message::Ok));
}

#[test]
fn id_is_optional() {
    let request = decode_request(br#"{"v":1,"type":"version"}"#).unwrap();
    assert_eq!(request, Envelope::new(None, Request::Version));
    let request = decode_request(br#"{"v":1,"id":null,"type":"state"}"#).unwrap();
    assert_eq!(request, Envelope::new(None, Request::State));
}

#[test]
fn rejected_requests_are_classified() {
    let cases: [(&[u8], Option<u64>, ErrorCode); 12] = [
        (b"not json", None, ErrorCode::InvalidJson),
        (b"[1,2]", None, ErrorCode::InvalidJson),
        (b"\"version\"", None, ErrorCode::InvalidJson),
        (
            b"{\"v\":1,\"type\":\"st\xffte\"}",
            None,
            ErrorCode::InvalidJson,
        ),
        (
            br#"{"v":2,"id":4,"type":"version"}"#,
            Some(4),
            ErrorCode::UnsupportedVersion,
        ),
        (
            br#"{"v":2,"id":4,"type":"frobnicate"}"#,
            Some(4),
            ErrorCode::UnsupportedVersion,
        ),
        (
            br#"{"id":5,"type":"version"}"#,
            Some(5),
            ErrorCode::InvalidRequest,
        ),
        (
            br#"{"v":"1","id":5,"type":"version"}"#,
            Some(5),
            ErrorCode::InvalidRequest,
        ),
        (
            br#"{"v":1,"id":6,"type":"frobnicate"}"#,
            Some(6),
            ErrorCode::UnknownRequest,
        ),
        (br#"{"v":1,"id":7}"#, Some(7), ErrorCode::InvalidRequest),
        (
            br#"{"v":1,"id":8,"type":"action","action":{"type":"warp"}}"#,
            Some(8),
            ErrorCode::InvalidRequest,
        ),
        (
            br#"{"v":1,"id":-1,"type":"version"}"#,
            None,
            ErrorCode::InvalidRequest,
        ),
    ];
    for (line, id, code) in cases {
        let rejected = decode_request(line).unwrap_err();
        let shown = String::from_utf8_lossy(line);
        assert_eq!(rejected.id, id, "{shown}");
        assert_eq!(rejected.error.code, code, "{shown}: {}", rejected.error);
    }
    let rejected = decode_request(br#"{"v":9,"type":"version"}"#).unwrap_err();
    assert!(rejected.error.message.contains('9'), "{}", rejected.error);
    assert!(rejected.error.message.contains('1'), "{}", rejected.error);
}

#[test]
fn ipc_error_displays_code_and_message() {
    let err = locus_ipc::IpcError::new(ErrorCode::NoOutput, "no output is connected");
    assert_eq!(err.to_string(), "no_output: no output is connected");
}

#[test]
fn a_state_without_xwayland_keyboard_toplevels_or_locked_parses() {
    let mut value = serde_json::to_value(Message::State {
        state: common::populated(),
        xwayland: None,
        keyboard: None,
        toplevels: Vec::new(),
        locked: false,
    })
    .unwrap();
    assert_eq!(value["xwayland"], serde_json::Value::Null);
    assert_eq!(value["keyboard"], serde_json::Value::Null);
    assert_eq!(value["toplevels"], serde_json::json!([]));
    assert_eq!(value["locked"], serde_json::json!(false));
    for field in ["xwayland", "keyboard", "toplevels", "locked"] {
        value.as_object_mut().unwrap().remove(field);
    }
    let message: Message = serde_json::from_value(value).unwrap();
    assert!(matches!(
        message,
        Message::State {
            xwayland: None,
            keyboard: None,
            ref toplevels,
            locked: false,
            ..
        } if toplevels.is_empty()
    ));
}

#[test]
fn frame_stats_without_the_time_parts_parse() {
    let line = br#"{"v":1,"id":1,"type":"frame_stats","outputs":[{"output":"DP-1","frames":1,
        "cpu_us":{"p50":1.0,"p95":1.0,"p99":1.0,"max":1.0},"damage":null,
        "elements":{"p50":1.0,"p95":1.0,"p99":1.0,"max":1.0}}]}"#;
    let message: Envelope<Message> = JsonLines.decode(line).unwrap();
    let Message::FrameStats { outputs } = message.body else {
        panic!("{message:?}");
    };
    assert_eq!(outputs[0].cpu_us.max, 1.0);
    assert_eq!(outputs[0].build_us, None);
    assert_eq!(outputs[0].render_us, None);
    assert_eq!(outputs[0].busy_us, None);
}

#[test]
fn a_log_filter_request_without_filter_reads() {
    let request = decode_request(br#"{"v":1,"id":3,"type":"log_filter"}"#).unwrap();
    assert_eq!(request.body, Request::LogFilter { filter: None });
}
