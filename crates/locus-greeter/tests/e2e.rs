//! The real `locus-greeter` binary, started by a headless compositor in
//! greeter mode in this process, against a fake greetd.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, CompositorError, HeadlessSpec, IpcSpec, Layer,
    OutputSpec, ShellLevel, SocketSpec,
};
use locus_config::{Config, KeyboardConfig};
use locus_core::Command;
use serde_json::{Value, json};

const OUTPUT: &str = "HDMI-A-1";

const KEY_TAB: u32 = 15;
const KEY_O: u32 = 24;
const KEY_ENTER: u32 = 28;
const KEY_K: u32 = 37;
const KEY_N: u32 = 49;
const KEY_F2: u32 = 60;

fn read_request(stream: &mut UnixStream) -> Option<Value> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut body = vec![0; usize::try_from(u32::from_ne_bytes(length)).unwrap()];
    stream.read_exact(&mut body).ok()?;
    Some(serde_json::from_slice(&body).unwrap())
}

/// Accepts greeters on `socket`; the password is `ok`. Every request
/// arrives on the receiver.
fn fake_greetd(socket: &Path) -> mpsc::Receiver<Value> {
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            while let Some(request) = read_request(&mut stream) {
                let reply = match request["type"].as_str().unwrap() {
                    "create_session" => json!({
                        "type": "auth_message",
                        "auth_message_type": "secret",
                        "auth_message": "Password: ",
                    }),
                    "post_auth_message_response" if request["response"] != "ok" => json!({
                        "type": "error",
                        "error_type": "auth_error",
                        "description": "pam_authenticate: AUTH_ERR",
                    }),
                    _ => json!({"type": "success"}),
                }
                .to_string();
                let _ = tx.send(request);
                let mut frame = u32::try_from(reply.len()).unwrap().to_ne_bytes().to_vec();
                frame.extend_from_slice(reply.as_bytes());
                if stream.write_all(&frame).is_err() {
                    break;
                }
            }
        }
    });
    rx
}

struct Screen {
    comp: Compositor,
    _dir: tempfile::TempDir,
}

/// A compositor in greeter mode whose greeter sees `passwd` as the
/// machine's users.
fn start(dir: tempfile::TempDir, passwd: &str) -> Result<Screen, CompositorError> {
    start_on(OutputSpec::new(OUTPUT, 1280, 720), dir, passwd)
}

fn start_on(
    output: OutputSpec,
    dir: tempfile::TempDir,
    passwd: &str,
) -> Result<Screen, CompositorError> {
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let getent = bin.join("getent");
    std::fs::write(&getent, format!("#!/bin/sh\ncat <<'END'\n{passwd}\nEND\n")).unwrap();
    std::fs::set_permissions(&getent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ipc_dir = dir.path().join("locus");
    std::fs::create_dir(&ipc_dir).unwrap();
    std::fs::set_permissions(&ipc_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    let greeter = Command::new([
        "env".to_owned(),
        format!(
            "PATH={}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        ),
        format!("GREETD_SOCK={}", dir.path().join("greetd.sock").display()),
        "LOCUS_LOG=warn".to_owned(),
        env!("CARGO_BIN_EXE_locus-greeter").to_owned(),
    ])
    .unwrap();
    let config = Config::builder()
        .keyboard(KeyboardConfig {
            layout: "us".into(),
            ..KeyboardConfig::default()
        })
        .build()
        .validate()
        .unwrap()
        .for_greeter();
    let comp = Compositor::new(
        config,
        BackendChoice::Headless(HeadlessSpec {
            outputs: vec![output],
            socket: SocketSpec::Path(dir.path().join("wayland-test")),
            ipc: IpcSpec::Path(ipc_dir.join("ipc.sock")),
            greeter: ClientSpec::Command(greeter),
            ..HeadlessSpec::default()
        }),
    )?;
    Ok(Screen { comp, _dir: dir })
}

impl Screen {
    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    /// The next request, which must have this type.
    fn request(&mut self, requests: &mpsc::Receiver<Value>, kind: &str) -> Value {
        let mut found = None;
        self.wait_for(kind, |_| {
            found = requests.try_recv().ok();
            found.is_some()
        });
        let found = found.unwrap();
        assert_eq!(found["type"], kind, "{found}");
        found
    }

    fn type_keys(&mut self, keys: &[u32]) {
        for &key in keys {
            self.comp.key(key, true);
            self.comp.key(key, false);
            self.comp.dispatch(Duration::from_millis(5)).unwrap();
        }
    }

    /// The pixels of `output` around the middle, where the text is.
    fn around(&self, output: &str) -> Vec<[u8; 4]> {
        let (width, bytes) = self.comp.cover_pixels(output).unwrap();
        let pixels = bytes.as_chunks::<4>().0;
        let height = pixels.len() / width;
        let middle = |i: usize| {
            (i % width).abs_diff(width / 2) < 340 && (i / width).abs_diff(height / 2) < height / 3
        };
        let around = pixels.iter().enumerate().filter(|&(i, _)| !middle(i));
        around.map(|(_, pixel)| *pixel).collect()
    }

    fn is_plain(&self, output: &str) -> bool {
        let around = self.around(output);
        around.iter().all(|pixel| *pixel == around[0])
    }

    fn dispatch_for(&mut self, time: Duration) {
        let until = Instant::now() + time;
        self.wait_for("some time", |_| Instant::now() >= until);
    }

    fn wait_for_card(&mut self) {
        self.wait_for("the card", |s| {
            s.comp.frame(OUTPUT).is_some_and(|layers| {
                layers.iter().any(|layer| {
                    matches!(
                        layer,
                        Layer::Shell {
                            level: ShellLevel::Overlay,
                            ..
                        }
                    )
                })
            })
        });
    }
}

const TWO_USERS: &str = "\
root:x:0:0:root:/root:/bin/sh
ann:x:1000:1000::/home/ann:/bin/sh
bob:x:1001:1001::/home/bob:/bin/sh";

#[test]
fn a_wrong_then_right_password_starts_the_session_and_ends_the_compositor() {
    let dir = tempfile::tempdir().unwrap();
    let requests = fake_greetd(&dir.path().join("greetd.sock"));
    let mut s = start(dir, TWO_USERS).unwrap();
    s.request(&requests, "cancel_session");
    assert_eq!(
        s.request(&requests, "create_session")["username"],
        "ann",
        "the lowest uid is shown first"
    );
    s.wait_for_card();

    s.type_keys(&[KEY_TAB]);
    s.request(&requests, "cancel_session");
    assert_eq!(s.request(&requests, "create_session")["username"], "bob");

    s.type_keys(&[KEY_N, KEY_O, KEY_ENTER]);
    let answer = s.request(&requests, "post_auth_message_response");
    assert_eq!(answer["response"], "no");
    s.request(&requests, "cancel_session");
    assert_eq!(s.request(&requests, "create_session")["username"], "bob");

    s.type_keys(&[KEY_O, KEY_K, KEY_ENTER]);
    let answer = s.request(&requests, "post_auth_message_response");
    assert_eq!(answer["response"], "ok");
    let session = s.request(&requests, "start_session");
    assert_eq!(session["cmd"], json!(["locus-session"]));
    assert_eq!(
        session["env"],
        json!([
            "XDG_SESSION_TYPE=wayland",
            "XDG_SESSION_DESKTOP=locus",
            "XDG_CURRENT_DESKTOP=locus",
        ])
    );
    s.wait_for("the compositor to quit", |s| !s.comp.is_running());
    s.comp.run().unwrap();
}

/// 1919x1079 pixels: the shm pool rounds that buffer up to 64 bytes.
#[test]
fn the_card_shows_when_the_image_is_smaller_than_its_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let _requests = fake_greetd(&dir.path().join("greetd.sock"));
    let output = OutputSpec::new(OUTPUT, 1371, 771).scale(1.4);
    let mut s = start_on(output, dir, TWO_USERS).unwrap();
    s.wait_for_card();
}

#[test]
fn without_users_the_compositor_fails() {
    let dir = tempfile::tempdir().unwrap();
    let _requests = fake_greetd(&dir.path().join("greetd.sock"));
    let mut s = start(dir, "root:x:0:0:root:/root:/bin/sh").unwrap();
    s.wait_for("the compositor to give up", |s| !s.comp.is_running());
    let err = s.comp.run().unwrap_err();
    assert_eq!(err.code(), "greeter", "{err}");
}

#[test]
fn the_maze_stops_with_the_display_and_with_f2() {
    let dir = tempfile::tempdir().unwrap();
    let requests = fake_greetd(&dir.path().join("greetd.sock"));
    let mut s = start(dir, TWO_USERS).unwrap();
    s.wait_for_card();
    s.wait_for("the maze", |s| !s.is_plain(OUTPUT));

    s.comp.power_outputs(false);
    s.dispatch_for(Duration::from_millis(300));
    let off = s.around(OUTPUT);
    s.dispatch_for(Duration::from_secs(1));
    assert!(
        s.around(OUTPUT) == off,
        "nothing moves on a display that is off"
    );
    s.comp.power_outputs(true);
    s.wait_for("the maze to go on", |s| s.around(OUTPUT) != off);

    s.type_keys(&[KEY_O, KEY_F2]);
    s.wait_for("the plain screen", |s| s.is_plain(OUTPUT));
    s.type_keys(&[KEY_F2]);
    s.wait_for("the maze again", |s| !s.is_plain(OUTPUT));

    s.request(&requests, "cancel_session");
    s.request(&requests, "create_session");
    s.type_keys(&[KEY_K, KEY_ENTER]);
    let answer = s.request(&requests, "post_auth_message_response");
    assert_eq!(answer["response"], "ok", "F2 typed nothing");
    s.request(&requests, "start_session");
}
