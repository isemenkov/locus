//! The real `locus-lock` binary, started by a headless compositor in this
//! process, with a stand-in for the password check: a shell script that
//! accepts `ok`.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, Layer, OutputSpec, ShellLevel,
    SocketSpec,
};
use locus_config::{Config, Key, KeyboardConfig, Modifiers};
use locus_core::{Action, Command};

const LEFT: &str = "HDMI-A-1";
const RIGHT: &str = "DP-1";

const KEY_1: u32 = 2;
const KEY_O: u32 = 24;
const KEY_ENTER: u32 = 28;
const KEY_K: u32 = 37;
const KEY_N: u32 = 49;
const KEY_SUPER: u32 = 125;

/// Speaks the check's side: `Ready`, then a prompt for each `Start` and a
/// verdict for each answer. It logs what it was asked.
const CHECK: &str = r#"#!/bin/sh
say() { printf "$1\\$(printf %03o "$2")\\0\\0\\0$3"; }
number() { od -An -tu1 -N1 | tr -d ' '; }
say r 0 ''
while kind=$(dd bs=1 count=1 2>/dev/null) && [ -n "$kind" ]; do
    length=$(dd bs=1 count=1 2>/dev/null | number)
    dd bs=1 count=3 >/dev/null 2>&1
    case $kind in
        S) echo start >> "$LOG"; say p 10 'Password: ' ;;
        A)
            answer=$(dd bs=1 count="$length" 2>/dev/null)
            echo "answer $answer" >> "$LOG"
            if [ "$answer" = ok ]; then say a 0 ''; else say d 0 ''; fi ;;
    esac
done
"#;

struct Session {
    comp: Compositor,
    dir: tempfile::TempDir,
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// With `check` as the password check, or `locus-lock`'s own.
fn start(check: Option<&str>) -> Session {
    start_on(OutputSpec::new(LEFT, 1280, 720), check)
}

fn start_on(left: OutputSpec, check: Option<&str>) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ipc_dir = dir.path().join("locus");
    std::fs::create_dir(&ipc_dir).unwrap();
    std::fs::set_permissions(&ipc_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let checker = check.map_or_else(String::new, |check| {
        let path = dir.path().join("check");
        script(&path, check);
        path.display().to_string()
    });
    let lock = Command::new([
        "env".to_owned(),
        format!("LOCUS_LOCK_CHECK={checker}"),
        format!("LOG={}", dir.path().join("log").display()),
        "LOCUS_LOG=warn".to_owned(),
        env!("CARGO_BIN_EXE_locus-lock").to_owned(),
    ])
    .unwrap();
    let config = Config::builder()
        .keyboard(KeyboardConfig {
            layout: "us".into(),
            ..KeyboardConfig::default()
        })
        .bind(Modifiers::SUPER, Key::_1, Action::Lock)
        .build()
        .validate()
        .unwrap();
    let comp = Compositor::new(
        config,
        BackendChoice::Headless(HeadlessSpec {
            outputs: vec![left, OutputSpec::new(RIGHT, 800, 600).at(1280, 0)],
            socket: SocketSpec::Path(dir.path().join("wayland-test")),
            ipc: IpcSpec::Path(ipc_dir.join("ipc.sock")),
            lock: ClientSpec::Command(lock),
            ..HeadlessSpec::default()
        }),
    )
    .unwrap();
    Session { comp, dir }
}

impl Session {
    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    fn type_keys(&mut self, keys: &[u32]) {
        for &key in keys {
            self.comp.key(key, true);
            self.comp.key(key, false);
            self.comp.dispatch(Duration::from_millis(5)).unwrap();
        }
    }

    fn ask_for_lock(&mut self) {
        self.comp.key(KEY_SUPER, true);
        self.type_keys(&[KEY_1]);
        self.comp.key(KEY_SUPER, false);
    }

    /// Until both outputs show a lock surface.
    fn wait_for_screens(&mut self) {
        self.wait_for("the lock screens", |s| {
            [LEFT, RIGHT].iter().all(|output| {
                s.comp.frame(output).is_some_and(|layers| {
                    matches!(
                        layers,
                        [Layer::Shell {
                            level: ShellLevel::Lock,
                            ..
                        }]
                    )
                })
            })
        });
    }

    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn wait_for_log(&mut self, expected: &[&str]) {
        self.wait_for(&format!("{expected:?}"), |s| {
            s.log().len() >= expected.len()
        });
        assert_eq!(self.log(), expected);
    }
}

#[test]
fn the_right_password_unlocks_also_after_the_locker_was_killed() {
    let mut s = start(Some(CHECK));
    s.ask_for_lock();
    s.wait_for_screens();
    assert!(s.comp.is_locked());
    s.wait_for_log(&["start"]);
    s.type_keys(&[KEY_ENTER, KEY_N, KEY_O, KEY_ENTER]);
    s.wait_for_log(&["start", "answer no", "start"]);
    assert!(s.comp.is_locked());

    let pid = s.comp.lock_pid().unwrap().to_string();
    let killed = std::process::Command::new("kill")
        .args(["-9", &pid])
        .status()
        .unwrap();
    assert!(killed.success());
    s.wait_for("a new lock screen", |s| s.comp.lock_spawns() == 2);
    assert!(s.comp.is_locked());
    s.wait_for_log(&["start", "answer no", "start", "start"]);
    s.wait_for_screens();
    s.type_keys(&[KEY_O, KEY_K, KEY_ENTER]);
    s.wait_for("the unlock", |s| !s.comp.is_locked());
    s.wait_for("the lock screen to exit", |s| s.comp.lock_pid().is_none());
    assert_eq!(s.log().last().map(String::as_str), Some("answer ok"));

    s.ask_for_lock();
    s.wait_for("the next lock", |s| s.comp.is_locked());
    assert_eq!(s.comp.lock_spawns(), 3);
}

/// 1919x1079 pixels: the shm pool rounds that buffer up to 64 bytes.
#[test]
fn it_shows_and_unlocks_when_the_image_is_smaller_than_its_buffer() {
    let left = OutputSpec::new(LEFT, 1371, 771).scale(1.4);
    let mut s = start_on(left, Some(CHECK));
    s.ask_for_lock();
    s.wait_for_screens();
    assert_eq!(s.comp.lock_spawns(), 1);
    s.wait_for_log(&["start"]);
    s.type_keys(&[KEY_O, KEY_K, KEY_ENTER]);
    s.wait_for("the unlock", |s| !s.comp.is_locked());
}

#[test]
fn without_a_working_check_the_session_is_not_locked() {
    let mut s = start(Some("#!/bin/sh\nexit 1\n"));
    s.ask_for_lock();
    assert_eq!(s.comp.lock_spawns(), 1);
    s.wait_for("the lock screen to give up", |s| {
        assert!(!s.comp.is_locked());
        s.comp.lock_pid().is_none()
    });
    assert_eq!(s.comp.lock_spawns(), 1);
}

#[test]
fn its_own_check_starts_and_refuses_a_wrong_password() {
    let mut s = start(None);
    s.ask_for_lock();
    s.wait_for_screens();
    s.type_keys(&[KEY_N, KEY_O, KEY_ENTER]);
    let until = Instant::now() + Duration::from_secs(1);
    s.wait_for("a second", |_| Instant::now() >= until);
    assert!(s.comp.is_locked());
    assert_eq!(s.comp.lock_spawns(), 1);
    assert!(s.comp.lock_pid().is_some());
}
