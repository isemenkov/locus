#![cfg(feature = "xwayland")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Harness, OUTPUT, config, key};
use locus_compositor::{HeadlessSpec, OutputSpec, SocketSpec, XwaylandSpec};
use locus_config::{Config, Key, Modifiers, cmd};
use locus_core::{Action, Command};
use serde_json::json;

const FAKE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/common/fake-satellite.sh"
);

/// One start of the fake satellite.
#[derive(Debug)]
struct Run {
    display: String,
    argv: Vec<String>,
    targets: Vec<String>,
    accepted: bool,
}

struct X {
    h: Harness,
    dir: tempfile::TempDir,
}

impl X {
    fn new(mode: &str) -> Self {
        Self::with_config(mode, config().build())
    }

    fn with_config(mode: &str, config: Config) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let satellite = Command::new([FAKE, dir.path().to_str().unwrap(), mode]).unwrap();
        let h = Harness::try_new(
            config,
            HeadlessSpec {
                outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
                xwayland: XwaylandSpec::Command(satellite),
                x11_dir: Some(dir.path().to_owned()),
                ..HeadlessSpec::default()
            },
        )
        .unwrap();
        Self { h, dir }
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().join(".X11-unix/X0")
    }

    fn connect(&self) -> UnixStream {
        UnixStream::connect(self.socket()).unwrap()
    }

    fn runs(&self) -> Vec<Run> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let fields: Vec<&str> = line.split('|').collect();
                Run {
                    display: fields[0].to_owned(),
                    argv: fields[1].split(' ').map(str::to_owned).collect(),
                    targets: fields[2].split_whitespace().map(str::to_owned).collect(),
                    accepted: fields[3] == "1",
                }
            })
            .collect()
    }

    fn wait_runs(&mut self, n: usize) -> Vec<Run> {
        let log = self.dir.path().join("log");
        self.h.wait_for("the fake satellite", |_| {
            std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= n)
        });
        self.runs()
    }

    /// Ticks until satellite was reaped.
    fn wait_reaped(&mut self) {
        self.h.wait_for("satellite to be reaped", |h| {
            h.comp.tick();
            h.comp.satellite_pid().is_none()
        });
    }
}

/// The inode of a socket the fd target `socket:[N]` names, if it is
/// listening, from `/proc/net/unix`.
fn listening(target: &str) -> bool {
    let inode = target
        .strip_prefix("socket:[")
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or_else(|| panic!("{target} is not a socket"));
    let table = std::fs::read_to_string("/proc/net/unix").unwrap();
    table.lines().skip(1).any(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        cols.get(6) == Some(&inode) && cols[3] == "00010000"
    })
}

fn kill(pid: u32) {
    let status = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn satellite_starts_on_the_first_x_client() {
    let mut x = X::new("stay");
    assert_eq!(x.h.comp.x_display(), Some(OsStr::new(":0")));
    assert!(x.socket().exists());
    assert!(x.dir.path().join(".X0-lock").exists());
    x.h.idle();
    x.h.comp.tick();
    assert_eq!(x.h.comp.satellite_spawns(), 0, "no client yet");

    let _client = x.connect();
    let runs = x.wait_runs(1);
    assert_eq!(x.h.comp.satellite_spawns(), 1);
    let run = &runs[0];
    assert_eq!(run.display, "DISPLAY=unset");
    assert_eq!(run.argv[..2], [":0", "-listenfd"]);
    assert_eq!(
        run.argv.len(),
        3,
        "one listener without the abstract socket"
    );
    assert_eq!(run.targets.len(), 1);
    assert!(listening(&run.targets[0]), "{run:?}");
    assert!(run.accepted, "the fake accepted the waiting client");

    let _second = x.connect();
    x.h.idle();
    x.h.comp.tick();
    assert_eq!(x.h.comp.satellite_spawns(), 1, "not watched while running");
    kill(x.h.comp.satellite_pid().unwrap());
}

#[test]
fn children_get_the_x_display() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("env");
    let script = format!("echo \"${{DISPLAY:-unset}}\" > '{}'", marker.display());
    let mut x = X::with_config(
        "stay",
        config()
            .bind(
                Modifiers::SUPER,
                Key::Return,
                Action::Spawn(cmd(["sh", "-c", script.as_str()])),
            )
            .build(),
    );
    x.h.press(&[key::LEFTMETA, key::RETURN]);
    x.h.wait_for("the spawned command", |_| {
        std::fs::read_to_string(&marker).is_ok_and(|s| s.ends_with('\n'))
    });
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), ":0\n");
    assert_eq!(
        x.h.comp.satellite_spawns(),
        0,
        "spawning starts no satellite"
    );
}

#[test]
fn an_exited_satellite_is_started_by_the_next_client() {
    let mut x = X::new("exit");
    let _client = x.connect();
    x.wait_runs(1);
    x.h.clock.advance(Duration::from_secs(10));
    x.wait_reaped();
    x.h.idle();
    assert_eq!(x.h.comp.satellite_spawns(), 1, "the client was accepted");

    let _client = x.connect();
    let runs = x.wait_runs(2);
    assert_eq!(x.h.comp.satellite_spawns(), 2);
    assert!(runs[1].accepted);
    assert_eq!(x.h.comp.x_display(), Some(OsStr::new(":0")));
}

#[test]
fn a_crash_looping_satellite_is_given_up() {
    let mut x = X::new("fail");
    let _client = x.connect();
    x.h.wait_for("three failed starts", |h| {
        h.comp.tick();
        h.comp.satellite_spawns() >= 3 && h.comp.satellite_pid().is_none()
    });
    x.h.clock.advance(Duration::from_secs(60));
    for _ in 0..3 {
        x.h.comp.tick();
        x.h.idle();
    }
    assert_eq!(x.h.comp.satellite_spawns(), 3);
    assert_eq!(x.runs().len(), 3);
    assert!(
        UnixStream::connect(x.socket()).is_err(),
        "X clients fail fast"
    );
    assert_eq!(x.h.comp.x_display(), Some(OsStr::new(":0")));
    assert!(x.dir.path().join(".X0-lock").exists());
}

#[test]
fn a_satellite_without_listenfd_means_no_display() {
    let x = X::new("old");
    assert_eq!(x.h.comp.x_display(), None);
    assert!(!x.socket().exists());
    assert!(!x.dir.path().join(".X0-lock").exists());
}

#[test]
fn xwayland_off_in_the_config_means_no_display() {
    let x = X::with_config("stay", config().xwayland(false).build());
    assert_eq!(x.h.comp.x_display(), None);
    assert!(!x.socket().exists());
}

#[test]
fn a_missing_satellite_means_no_display() {
    let dir = tempfile::tempdir().unwrap();
    let h = Harness::try_new(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            xwayland: XwaylandSpec::Command(Command::new(["/nonexistent/satellite"]).unwrap()),
            x11_dir: Some(dir.path().to_owned()),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert_eq!(h.comp.x_display(), None);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn the_display_is_released_on_exit() {
    let x = X::new("stay");
    let (socket, lock) = (x.socket(), x.dir.path().join(".X0-lock"));
    assert!(socket.exists() && lock.exists());
    drop(x.h);
    assert!(!socket.exists() && !lock.exists());
}

#[test]
fn two_sessions_get_two_displays() {
    let x = X::new("stay");
    let dir: &Path = x.dir.path();
    let other = Harness::try_new(
        config().build(),
        HeadlessSpec {
            xwayland: XwaylandSpec::Command(
                Command::new([FAKE, dir.to_str().unwrap(), "stay"]).unwrap(),
            ),
            x11_dir: Some(dir.to_owned()),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert_eq!(other.comp.x_display(), Some(OsStr::new(":1")));
}

#[test]
fn debug_state_reports_the_x_display() {
    let mut x = X::new("stay");
    let mut ipc = x.h.ipc();
    let reply = ipc.request(&mut x.h.comp, json!({"type": "state"}));
    assert_eq!(
        reply["xwayland"],
        json!({"display": ":0", "running": false, "client_windows": 0})
    );

    let _client = x.connect();
    x.wait_runs(1);
    x.h.comp.pretend_satellite_pid(std::process::id());
    let mut client = x.h.client();
    let _window = client.toplevel(&mut x.h.comp, "XTerm");
    let reply = ipc.request(&mut x.h.comp, json!({"type": "state"}));
    assert_eq!(
        reply["xwayland"],
        json!({"display": ":0", "running": true, "client_windows": 1})
    );
    kill(x.h.comp.satellite_pid().unwrap());
}

#[test]
fn debug_state_without_x_is_null() {
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert!(reply["xwayland"].is_null(), "{reply}");
    assert!(reply.as_object().unwrap().contains_key("xwayland"));
}

/// A real `xwayland-satellite`, Xwayland and `xterm`, all in the dev
/// container; a native run needs them installed.
#[test]
fn xterm_maps_as_a_tile() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("wayland-x");
    let mut h = Harness::try_new(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            socket: SocketSpec::Path(socket),
            xwayland: XwaylandSpec::Auto,
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert!(
        h.comp.x_display().is_some(),
        "no X display; satellite missing?"
    );
    let mut ipc = h.ipc();
    let spawn = Action::Spawn(cmd(["xterm"]));
    ipc.request(&mut h.comp, json!({"type": "action", "action": spawn}));
    h.wait_for("an XTerm window that drew", |h| {
        h.comp.tick();
        assert!(
            h.comp.satellite_spawns() == 0 || h.comp.satellite_pid().is_some(),
            "xwayland-satellite exited; its stderr above names what it missed"
        );
        h.comp
            .window("XTerm")
            .is_some_and(|id| h.snapshot().focused_window == Some(id))
    });
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(reply["xwayland"]["running"], true);
    assert_eq!(reply["xwayland"]["client_windows"], 1);
    let id = h.id("XTerm");
    let snapshot = h.snapshot();
    assert_eq!(snapshot.focused_window, Some(id));
    if let Some(pid) = h.comp.satellite_pid() {
        kill(pid);
    }
}
