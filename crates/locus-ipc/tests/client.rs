#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use locus_ipc::{
    Client, ClientError, Codec, Envelope, ErrorCode, Event, IpcError, JsonLines, Message, Request,
    Topic,
};

/// A server thread: accepts one connection, then for each scripted step
/// reads one request line and answers with the step's lines (`{id}` is
/// replaced by the request's id). Returns the requests it read.
fn serve(dir: &Path, script: Vec<Vec<String>>) -> (PathBuf, JoinHandle<Vec<Envelope<Request>>>) {
    let path = dir.join("locus.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        // A client that never sends its next request fails the test
        // instead of blocking it.
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut seen = Vec::new();
        for replies in script {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request: Envelope<Request> = JsonLines.decode(line.trim_end().as_bytes()).unwrap();
            let id = request.id.unwrap().to_string();
            seen.push(request);
            for reply in replies {
                writer
                    .write_all(reply.replace("{id}", &id).as_bytes())
                    .unwrap();
                writer.write_all(b"\n").unwrap();
            }
        }
        seen
    });
    (path, handle)
}

fn line(id: Option<u64>, message: Message) -> String {
    let mut out = Vec::new();
    JsonLines
        .encode(&Envelope::new(id, message), &mut out)
        .unwrap();
    String::from_utf8(out).unwrap().trim_end().to_owned()
}

fn event_line(event: Event) -> String {
    line(None, Message::Event { event })
}

#[test]
fn reply_is_matched_by_id() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![
            vec![
                r#"{"v":1,"id":999,"type":"ok"}"#.to_owned(),
                r#"{"v":1,"id":{id},"type":"version","protocol":1,"compositor":"0.1.0"}"#
                    .to_owned(),
            ],
            vec![r#"{"v":1,"id":{id},"type":"ok"}"#.to_owned()],
        ],
    );
    let mut client = Client::connect(&path).unwrap();
    let reply = client.request(&Request::Version).unwrap();
    assert_eq!(
        reply,
        Message::Version {
            protocol: 1,
            compositor: "0.1.0".into()
        }
    );
    client
        .request(&Request::Action {
            action: locus_core::Action::FocusNext,
        })
        .unwrap();
    let seen = server.join().unwrap();
    let ids: Vec<_> = seen.iter().map(|r| r.id).collect();
    assert_eq!(ids, [Some(1), Some(2)]);
    assert!(seen.iter().all(|r| r.v == locus_ipc::PROTOCOL_VERSION));
}

#[test]
fn interleaved_events_are_queued_for_the_stream() {
    let dir = tempfile::tempdir().unwrap();
    let focus = Event::FocusChanged {
        window: Some(common::window(1)),
    };
    let urgent = Event::Urgent {
        window: common::window(2),
    };
    let (path, server) = serve(
        dir.path(),
        vec![
            vec![r#"{"v":1,"id":{id},"type":"subscribed","topics":["all"]}"#.to_owned()],
            vec![
                event_line(focus.clone()),
                r#"{"v":1,"id":{id},"type":"ok"}"#.to_owned(),
                event_line(urgent.clone()),
            ],
        ],
    );
    let mut client = Client::connect(&path).unwrap();
    client.subscribe(vec![Topic::All]).unwrap();
    client
        .request(&Request::Action {
            action: locus_core::Action::FocusNext,
        })
        .unwrap();
    server.join().unwrap();
    let events: Vec<Event> = client.events().map(Result::unwrap).collect();
    assert_eq!(events, [focus, urgent]);
}

#[test]
fn remote_error_keeps_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let error = IpcError::new(ErrorCode::NoOutput, "no output is connected");
    let (path, server) = serve(
        dir.path(),
        vec![vec![line(Some(1), Message::Error(error.clone()))]],
    );
    let mut client = Client::connect(&path).unwrap();
    let err = client
        .request(&Request::Action {
            action: locus_core::Action::FocusNext,
        })
        .unwrap_err();
    server.join().unwrap();
    assert_eq!(err.code(), "no_output");
    assert!(matches!(err, ClientError::Remote(e) if e == error));
}

#[test]
fn error_reply_for_another_id_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let error = IpcError::new(ErrorCode::NoOutput, "no output is connected");
    let (path, server) = serve(
        dir.path(),
        vec![vec![
            line(Some(999), Message::Error(error)),
            r#"{"v":1,"id":{id},"type":"ok"}"#.to_owned(),
        ]],
    );
    let mut client = Client::connect(&path).unwrap();
    let reply = client
        .request(&Request::Action {
            action: locus_core::Action::FocusNext,
        })
        .unwrap();
    server.join().unwrap();
    assert_eq!(reply, Message::Ok);
}

#[test]
fn close_before_reply_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![]]);
    let mut client = Client::connect(&path).unwrap();
    let err = client.request(&Request::State).unwrap_err();
    server.join().unwrap();
    assert!(matches!(err, ClientError::Closed), "{err:?}");
    assert_eq!(err.code(), "closed");
}

#[test]
fn garbage_reply_is_decode() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec!["{oops".to_owned()]]);
    let mut client = Client::connect(&path).unwrap();
    let err = client.request(&Request::State).unwrap_err();
    server.join().unwrap();
    assert_eq!(err.code(), "decode");
}

#[test]
fn event_stream_ends_when_the_server_closes() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut client = Client::from_stream(ours);
    let mut writer = theirs;
    let event = Event::Urgent {
        window: common::window(5),
    };
    writeln!(writer, "{}", event_line(event.clone())).unwrap();
    drop(writer);
    let events: Vec<_> = client.events().map(Result::unwrap).collect();
    assert_eq!(events, [event]);
}

#[test]
fn missing_socket_is_connect() {
    let dir = tempfile::tempdir().unwrap();
    let err = Client::connect(&dir.path().join("none.sock")).unwrap_err();
    assert_eq!(err.code(), "connect");
}

#[test]
fn explicit_socket_wins_over_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![r#"{"v":1,"id":{id},"type":"ok"}"#.to_owned()]],
    );
    let mut client = Client::from_env(Some(&path)).unwrap();
    assert_eq!(client.request(&Request::State).unwrap(), Message::Ok);
    server.join().unwrap();
}

#[test]
fn event_within_returns_queued_and_new_events_then_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let locked = |locked| Event::LockChanged { locked };
    let (path, server) = serve(
        dir.path(),
        vec![
            vec![
                event_line(locked(true)),
                line(None, Message::Ok).replace("null", "{id}"),
                line(Some(99), Message::Ok),
                event_line(locked(false)),
            ],
            vec![],
        ],
    );
    let mut client = Client::connect(&path).unwrap();
    client.request(&Request::State).unwrap();
    let limit = Duration::from_secs(3);
    assert_eq!(client.event_within(limit).unwrap(), Some(locked(true)));
    assert_eq!(client.event_within(limit).unwrap(), Some(locked(false)));
    let started = std::time::Instant::now();
    let short = Duration::from_millis(50);
    assert_eq!(client.event_within(short).unwrap(), None);
    assert!(started.elapsed() >= short);

    let mut stream = client;
    let closed = stream.request(&Request::State).unwrap_err();
    assert!(matches!(closed, ClientError::Closed), "{closed}");
    let closed = stream.event_within(limit).unwrap_err();
    assert!(matches!(closed, ClientError::Closed), "{closed}");
    server.join().unwrap();
}
