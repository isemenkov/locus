#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use locus_polkit::helper::{Helper, HelperLine, HelperPaths, compress, parse, read_lines};
use locus_polkit::secret::Secret;
use proptest::prelude::*;

#[test]
fn every_line_kind_parses() {
    let cases = [
        (
            &b"PAM_PROMPT_ECHO_OFF Password: \n"[..],
            HelperLine::PromptEchoOff("Password: ".into()),
        ),
        (
            b"PAM_PROMPT_ECHO_ON Login:",
            HelperLine::PromptEchoOn("Login:".into()),
        ),
        (
            b"PAM_ERROR_MSG Account locked\n",
            HelperLine::ErrorMsg("Account locked".into()),
        ),
        (
            b"PAM_TEXT_INFO Touch the key\n",
            HelperLine::TextInfo("Touch the key".into()),
        ),
        (b"SUCCESS\n", HelperLine::Success),
        (b"FAILURE", HelperLine::Failure),
        (b"what\n", HelperLine::Unknown("what".into())),
        (b"", HelperLine::Unknown(String::new())),
        (
            b"PAM_PROMPT_ECHO_OFF",
            HelperLine::Unknown("PAM_PROMPT_ECHO_OFF".into()),
        ),
    ];
    for (line, want) in cases {
        assert_eq!(parse(line), want, "{:?}", String::from_utf8_lossy(line));
    }
}

#[test]
fn escapes_are_undone_like_g_strcompress() {
    assert_eq!(compress(br#"a\tb\nc\\d\"e"#), b"a\tb\nc\\d\"e");
    assert_eq!(compress(br"\320\237\321\200"), "Пр".as_bytes());
    assert_eq!(compress(br"\1x\12y\101"), b"\x01x\ny\x41");
    assert_eq!(compress(br"\b\f\r\v\q"), b"\x08\x0c\r\x0bq");
    assert_eq!(compress(br"end\"), b"end");
    assert_eq!(
        parse(br"PAM_PROMPT_ECHO_OFF \320\237\320\260\321\200\320\276\320\273\321\214: "),
        HelperLine::PromptEchoOff("Пароль: ".into())
    );
}

proptest! {
    #[test]
    fn arbitrary_input_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = parse(&bytes);
        let mut lines = 0;
        read_lines(&bytes[..], |_| { lines += 1; true });
        prop_assert!(lines <= bytes.split(|&b| b == b'\n').count());
    }
}

#[test]
fn helper_paths_from_the_environment() {
    assert_eq!(HelperPaths::from_env(|_| None), HelperPaths::default());
    let paths = HelperPaths::from_env(|name| match name {
        "LOCUS_POLKIT_HELPER_SOCKET" => Some("/tmp/sock".into()),
        "LOCUS_POLKIT_HELPER" => Some(String::new().into()),
        _ => None,
    });
    assert_eq!(paths.socket.to_str(), Some("/tmp/sock"));
    assert_eq!(paths.helper, HelperPaths::default().helper);
}

/// A fake socket-activated helper: reads the user and cookie, prompts,
/// and answers `SUCCESS` for `right`, else `FAILURE`.
fn fake_helper(stream: UnixStream, right: &'static str) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut got = Vec::new();
        for _ in 0..2 {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            got.push(line.trim_end().to_owned());
        }
        writer
            .write_all(b"PAM_TEXT_INFO hello\\040world\nPAM_PROMPT_ECHO_OFF Password: \n")
            .unwrap();
        let mut answer = String::new();
        reader.read_line(&mut answer).unwrap();
        let answer = answer.trim_end().to_owned();
        let result: &[u8] = if answer == right {
            b"SUCCESS\n"
        } else {
            b"FAILURE\n"
        };
        writer.write_all(result).unwrap();
        got.push(answer);
        got
    })
}

fn session(right: &'static str, typed: &str) -> (Vec<HelperLine>, Vec<String>) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let fake = fake_helper(theirs, right);
    let (mut helper, reader) = Helper::over_stream(ours, Some("ann"), "cookie-1").unwrap();
    let mut lines = Vec::new();
    let mut secret = Some({
        let mut s = Secret::new();
        assert!(s.push_str(typed));
        s
    });
    read_lines(reader, |line| {
        if matches!(line, HelperLine::PromptEchoOff(_)) {
            helper.respond(secret.take().unwrap()).unwrap();
        }
        let done = matches!(line, HelperLine::Success | HelperLine::Failure);
        lines.push(line);
        !done
    });
    drop(helper);
    (lines, fake.join().unwrap())
}

#[test]
fn a_helper_session_over_a_socket() {
    let (lines, got) = session("hunter2", "hunter2");
    assert_eq!(
        lines,
        [
            HelperLine::TextInfo("hello world".into()),
            HelperLine::PromptEchoOff("Password: ".into()),
            HelperLine::Success,
        ]
    );
    assert_eq!(got, ["ann", "cookie-1", "hunter2"]);

    let (lines, got) = session("hunter2", "wrong");
    assert_eq!(lines.last(), Some(&HelperLine::Failure));
    assert_eq!(got[2], "wrong");
}

#[test]
fn dropping_a_helper_ends_its_reader() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (helper, reader) = Helper::over_stream(ours, None, "c").unwrap();
    let reading = std::thread::spawn(move || {
        let mut n = 0;
        read_lines(reader, |_| {
            n += 1;
            true
        });
        n
    });
    drop(helper);
    assert_eq!(reading.join().unwrap(), 0);
    drop(theirs);
}

#[test]
fn a_spawned_helper_gets_the_user_as_argument_and_the_cookie_on_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("got");
    let script = dir.path().join("helper");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nread cookie\nprintf '%s %s\\n' \"$1\" \"$cookie\" > '{}'\necho 'PAM_PROMPT_ECHO_OFF Password: '\nread pw\n[ \"$pw\" = ok ] && echo SUCCESS || echo FAILURE\n",
            out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let paths = HelperPaths {
        socket: dir.path().join("missing.socket"),
        helper: script,
    };
    let (mut helper, reader) = Helper::open(&paths, "bob", "c00kie").unwrap();
    let mut lines = Vec::new();
    read_lines(reader, |line| {
        if matches!(line, HelperLine::PromptEchoOff(_)) {
            let mut s = Secret::new();
            s.push_str("ok");
            helper.respond(s).unwrap();
        }
        lines.push(line);
        true
    });
    assert_eq!(lines.last(), Some(&HelperLine::Success));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "bob c00kie\n");
}
