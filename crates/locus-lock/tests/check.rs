#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::cell::Cell;
use std::io::Cursor;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use locus_lock::check::{
    Check, FromCheck, MAX_PAYLOAD, Reply, Request, read_reply, read_request, serve, write_reply,
    write_request,
};
use locus_lock::pam::Outcome;
use locus_prompt::secret::{CAPACITY, Secret};
use proptest::prelude::*;

fn secret(text: &str) -> Secret {
    let mut secret = Secret::new();
    assert!(secret.push_str(text));
    secret
}

fn answer(text: &str) -> Request {
    Request::Answer(secret(text))
}

fn requests(requests: &[Request]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for request in requests {
        write_request(&mut bytes, request).unwrap();
    }
    bytes
}

fn replies(bytes: &[u8]) -> Vec<Reply> {
    let mut input = Cursor::new(bytes);
    std::iter::from_fn(|| read_reply(&mut input).unwrap()).collect()
}

#[test]
fn messages_round_trip() {
    let long = "x".repeat(CAPACITY);
    for text in ["", "p\u{e4}ss \"\\ word", long.as_str()] {
        let bytes = requests(&[Request::Start, answer(text)]);
        let mut input = Cursor::new(&bytes);
        assert!(matches!(
            read_request(&mut input).unwrap(),
            Some(Request::Start)
        ));
        let Some(Request::Answer(read)) = read_request(&mut input).unwrap() else {
            panic!("no answer");
        };
        assert_eq!(read.expose(), text.as_bytes());
        assert!(read_request(&mut input).unwrap().is_none());
    }
    let all = [
        Reply::Ready,
        Reply::Prompt("Password: ".into()),
        Reply::Info("\u{456}nfo".into()),
        Reply::Error(String::new()),
        Reply::Accepted,
        Reply::Denied,
        Reply::Failed("why".into()),
    ];
    let mut bytes = Vec::new();
    for reply in &all {
        write_reply(&mut bytes, reply).unwrap();
    }
    assert_eq!(replies(&bytes), all);
}

#[test]
fn a_text_that_is_too_long_is_cut_between_characters() {
    let mut bytes = Vec::new();
    write_reply(&mut bytes, &Reply::Info("\u{20ac}".repeat(MAX_PAYLOAD))).unwrap();
    let Reply::Info(text) = &replies(&bytes)[0] else {
        panic!("no info");
    };
    assert_eq!(text.len(), MAX_PAYLOAD / 3 * 3);
    assert!(text.chars().all(|c| c == '\u{20ac}'));
}

#[test]
fn a_bad_frame_is_an_error() {
    for bytes in [
        &b"S\0\0"[..],
        b"A\x04\0\0\0abc",
        b"A\xff\xff\xff\xff",
        b"A\x01\0\0\0\xff",
        b"?\0\0\0\0",
    ] {
        assert!(read_request(bytes).is_err(), "{bytes:?}");
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let mut input = Cursor::new(&bytes);
        while let Ok(Some(_)) = read_request(&mut input) {}
        let mut input = Cursor::new(&bytes);
        while let Ok(Some(_)) = read_reply(&mut input) {}
        let _ = serve(&bytes[..], Vec::new(), || (), |converse| {
            converse.ask("?");
            Outcome::Denied
        });
    }
}

#[test]
fn each_start_is_one_attempt_with_its_conversation() {
    let input = requests(&[
        answer("stray"),
        Request::Start,
        answer("no"),
        Request::Start,
        Request::Start,
        answer("ok"),
    ]);
    let mut output = Vec::new();
    serve(
        &input[..],
        &mut output,
        || panic!("nobody left during an attempt"),
        |converse| {
            converse.info("hello");
            let answer = converse.ask("Password: ").unwrap();
            if answer.expose() == b"ok" {
                Outcome::Accepted
            } else {
                converse.error("wrong");
                Outcome::Denied
            }
        },
    )
    .unwrap();
    let hello = || Reply::Info("hello".into());
    let prompt = || Reply::Prompt("Password: ".into());
    assert_eq!(
        replies(&output),
        [
            Reply::Ready,
            hello(),
            prompt(),
            Reply::Error("wrong".into()),
            Reply::Denied,
            hello(),
            prompt(),
            Reply::Accepted,
        ]
    );
}

#[test]
fn a_lock_screen_that_leaves_during_an_attempt_is_noticed_before_pam_goes_on() {
    let gone = Cell::new(0);
    serve(
        &requests(&[Request::Start])[..],
        Vec::new(),
        || gone.set(gone.get() + 1),
        |converse| {
            assert!(converse.ask("Password: ").is_none());
            assert_eq!(gone.get(), 1);
            Outcome::Denied
        },
    )
    .unwrap();
}

#[test]
fn a_check_process_reports_its_replies_and_its_end() {
    let (events, received) = mpsc::channel();
    let mut check = Check::spawn(
        Command::new("sh").args([
            "-c",
            r"printf 'r\0\0\0\0'; head -c 5 >/dev/null; printf 'a\0\0\0\0'",
        ]),
        move |event| events.send(event).is_ok(),
    )
    .unwrap();
    let next = || received.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(next(), FromCheck::Reply(Reply::Ready));
    check.send(&Request::Start);
    assert_eq!(next(), FromCheck::Reply(Reply::Accepted));
    assert_eq!(next(), FromCheck::Closed);
    check.send(&Request::Start);
}

#[test]
fn dropping_a_check_kills_it_and_nonsense_closes_it() {
    let (events, received) = mpsc::channel();
    let spawn = |body: &str| {
        let events = events.clone();
        Check::spawn(Command::new("sh").args(["-c", body]), move |event| {
            events.send(event).is_ok()
        })
        .unwrap()
    };
    let next = || received.recv_timeout(Duration::from_secs(10)).unwrap();
    let stuck = spawn("exec sleep 60");
    drop(stuck);
    assert_eq!(next(), FromCheck::Closed);
    let _babbling = spawn("echo hello from a module; exec sleep 60");
    assert_eq!(next(), FromCheck::Closed);
}
