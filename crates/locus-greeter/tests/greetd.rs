#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::{Cursor, ErrorKind as IoErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::Duration;

use locus_greeter::greetd::{
    ErrorKind, FromGreetd, Greetd, Kind, MAX_REPLY, Message, MessageKind, Reply, Request, capacity,
    encode, read_reply,
};
use locus_prompt::secret::{CAPACITY, Secret};
use proptest::prelude::*;
use serde_json::{Value, json};

fn secret(text: &str) -> Secret {
    let mut secret = Secret::new();
    assert!(secret.push_str(text));
    secret
}

fn json_of(request: &Request) -> Value {
    let frame = encode(request).unwrap();
    let length = u32::from_ne_bytes(frame[..4].try_into().unwrap());
    assert_eq!(usize::try_from(length).unwrap(), frame.len() - 4);
    serde_json::from_slice(&frame[4..]).unwrap()
}

fn frame(body: &[u8]) -> Vec<u8> {
    let mut frame = u32::try_from(body.len()).unwrap().to_ne_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

/// Hands out one byte per read.
struct Trickle<R>(R);

impl<R: Read> Read for Trickle<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let end = buf.len().min(1);
        self.0.read(&mut buf[..end])
    }
}

#[test]
fn requests_are_written_as_greetd_ipc_says() {
    let cases = [
        (
            Request::CreateSession {
                username: "ann".into(),
            },
            json!({"type": "create_session", "username": "ann"}),
        ),
        (
            Request::Respond(Some(secret("p\"\\\u{443}"))),
            json!({"type": "post_auth_message_response", "response": "p\"\\\u{443}"}),
        ),
        (
            Request::Respond(None),
            json!({"type": "post_auth_message_response"}),
        ),
        (
            Request::StartSession {
                cmd: vec!["locus-session".into()],
                env: vec!["A=b".into()],
            },
            json!({"type": "start_session", "cmd": ["locus-session"], "env": ["A=b"]}),
        ),
        (Request::CancelSession, json!({"type": "cancel_session"})),
    ];
    for (request, expected) in cases {
        assert_eq!(json_of(&request), expected);
    }
}

#[test]
fn replies_are_read_as_greetd_ipc_says() {
    let message = |kind: &str| json!({"type": "auth_message", "auth_message_type": kind, "auth_message": "Password: "});
    let error = |kind: &str| json!({"type": "error", "error_type": kind, "description": "no"});
    let read = |kind| Reply::AuthMessage {
        auth_message_type: kind,
        auth_message: "Password: ".into(),
    };
    let failed = |error_type| Reply::Error {
        error_type,
        description: "no".into(),
    };
    for (body, expected) in [
        (json!({"type": "success"}), Reply::Success),
        (message("visible"), read(MessageKind::Visible)),
        (message("secret"), read(MessageKind::Secret)),
        (message("info"), read(MessageKind::Info)),
        (message("error"), read(MessageKind::Error)),
        (error("auth_error"), failed(ErrorKind::AuthError)),
        (error("error"), failed(ErrorKind::Error)),
    ] {
        let frame = frame(body.to_string().as_bytes());
        assert_eq!(read_reply(&frame[..]).unwrap(), expected);
    }
}

#[test]
fn split_and_joined_frames_read_the_same() {
    let mut stream = frame(br#"{"type":"success"}"#);
    stream.extend(frame(
        br#"{"type":"error","error_type":"error","description":"x"}"#,
    ));
    let mut joined = Cursor::new(stream.clone());
    let mut split = Trickle(Cursor::new(stream));
    for _ in 0..2 {
        assert_eq!(
            read_reply(&mut joined).unwrap(),
            read_reply(&mut split).unwrap()
        );
    }
    let end = read_reply(&mut joined).unwrap_err();
    assert_eq!(end.kind(), IoErrorKind::UnexpectedEof);
}

#[test]
fn an_oversized_length_is_refused_before_reading() {
    let length = u32::try_from(MAX_REPLY + 1).unwrap().to_ne_bytes();
    let err = read_reply(&length[..]).unwrap_err();
    assert_eq!(err.kind(), IoErrorKind::InvalidData);
}

#[test]
fn a_full_password_that_needs_escaping_never_grows_the_buffer() {
    for text in ["\u{1}", "\"", "a", "\u{443}"] {
        let request = Request::Respond(Some(secret(&text.repeat(CAPACITY / text.len()))));
        let frame = encode(&request).unwrap();
        assert_eq!(frame.capacity(), capacity(&request), "{text:?}");
        assert!(frame.len() <= capacity(&request), "{text:?}");
    }
}

#[test]
fn the_thread_answers_in_order_and_reports_the_close() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let (tx, rx) = mpsc::channel();
    let greetd = Greetd::start(ours, move |event| tx.send(event).is_ok()).unwrap();
    for (attempt, request) in [
        (1, Request::CancelSession),
        (
            2,
            Request::CreateSession {
                username: "ann".into(),
            },
        ),
    ] {
        greetd.send(Message { attempt, request });
    }
    let next = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
    for (attempt, to) in [(1, Kind::Cancel), (2, Kind::Create)] {
        theirs.write_all(&frame(br#"{"type":"success"}"#)).unwrap();
        assert_eq!(
            next(),
            FromGreetd::Reply {
                attempt,
                to,
                reply: Reply::Success
            }
        );
    }
    drop(theirs);
    greetd.send(Message {
        attempt: 3,
        request: Request::CancelSession,
    });
    assert_eq!(next(), FromGreetd::Closed);
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = read_reply(&bytes[..]);
        let _ = read_reply(&frame(&bytes)[..]);
    }

    #[test]
    fn any_password_arrives_whole(text in ".{0,200}") {
        let value = json_of(&Request::Respond(Some(secret(&text))));
        prop_assert_eq!(value["response"].as_str(), Some(text.as_str()));
    }
}
