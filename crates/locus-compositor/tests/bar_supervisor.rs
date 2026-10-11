#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Harness, OUTPUT, config};
use locus_compositor::{BarSpec, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec};
use locus_config::{BarConfig, BarHandoff, Config};
use locus_core::Command;

/// An executable `sh` script in `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn command(path: &Path) -> BarSpec {
    BarSpec::Command(Command::new([path.to_str().unwrap()]).unwrap())
}

fn harness(config: Config, bar: BarSpec) -> Harness {
    Harness::try_new(
        config,
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            bar,
            ..HeadlessSpec::default()
        },
    )
    .unwrap()
}

fn kill(pid: u32) {
    let status = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .unwrap();
    assert!(status.success());
}

/// Ticks (reaping the bar) until a restart is scheduled; returns its delay.
fn next_restart(h: &mut Harness) -> Duration {
    let mut delay = None;
    h.wait_for("the bar to exit", |h| {
        h.comp.tick();
        delay = h.comp.bar_restart_in();
        delay.is_some()
    });
    delay.unwrap()
}

#[test]
fn the_bar_gets_its_handoff_and_this_session() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("handoff.json");
    let env = dir.path().join("env");
    let bar = script(
        dir.path(),
        "bar",
        &format!(
            "cat > '{}.part' && mv '{0}.part' '{0}'\n\
             printf '%s\\n%s\\n' \"$WAYLAND_DISPLAY\" \"$LOCUS_SOCKET\" > '{1}.part' && mv '{1}.part' '{1}'\n\
             exec sleep 30",
            out.display(),
            env.display()
        ),
    );
    let ipc_dir = dir.path().join("locus");
    std::fs::create_dir(&ipc_dir).unwrap();
    std::fs::set_permissions(&ipc_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let wayland = dir.path().join("wayland-bar");
    let ipc = ipc_dir.join("bar.sock");
    let mut h = Harness::try_new(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            socket: SocketSpec::Path(wayland.clone()),
            ipc: IpcSpec::Path(ipc.clone()),
            bar: command(&bar),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    h.wait_for("the hand-off", |_| out.exists() && env.exists());
    let written: BarHandoff = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let expected = BarHandoff::new(
        &config().build().validate().unwrap(),
        locus_ipc::PROTOCOL_VERSION,
    );
    assert_eq!(written, expected);
    let env = std::fs::read_to_string(&env).unwrap();
    assert_eq!(
        env.lines().collect::<Vec<_>>(),
        [wayland.to_str().unwrap(), ipc.to_str().unwrap()]
    );
    assert_eq!(h.comp.bar_spawns(), 1);
    kill(h.comp.bar_pid().unwrap());
}

#[test]
fn a_failing_bar_is_restarted_with_backoff() {
    let dir = tempfile::tempdir().unwrap();
    let bar = script(dir.path(), "bar", "cat > /dev/null; exit 1");
    let mut h = harness(config().build(), command(&bar));
    assert_eq!(h.comp.bar_spawns(), 1);
    for (spawns, seconds) in [(2, 1), (3, 2), (4, 4)] {
        let delay = next_restart(&mut h);
        assert_eq!(delay, Duration::from_secs(seconds));
        h.clock
            .advance(delay.checked_sub(Duration::from_millis(1)).unwrap());
        h.comp.tick();
        assert_eq!(h.comp.bar_spawns(), spawns - 1, "too early");
        h.clock.advance(Duration::from_millis(1));
        h.comp.tick();
        assert_eq!(h.comp.bar_spawns(), spawns);
    }
}

#[test]
fn a_minute_of_uptime_resets_the_delay() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("live");
    let bar = script(
        dir.path(),
        "bar",
        &format!(
            "cat > /dev/null\n[ -e '{}' ] && exec sleep 30\nexit 1",
            live.display()
        ),
    );
    let mut h = harness(config().build(), command(&bar));
    let delay = next_restart(&mut h);
    h.clock.advance(delay);
    h.comp.tick();
    assert_eq!(next_restart(&mut h), Duration::from_secs(2));
    std::fs::write(&live, "").unwrap();
    h.clock.advance(Duration::from_secs(2));
    h.comp.tick();
    let pid = h.comp.bar_pid().unwrap();
    h.clock.advance(Duration::from_secs(60));
    h.comp.tick();
    assert_eq!(h.comp.bar_pid(), Some(pid), "still running");
    kill(pid);
    assert_eq!(next_restart(&mut h), Duration::from_secs(1));
}

#[test]
fn exit_code_3_is_not_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let bar = script(dir.path(), "bar", "cat > /dev/null; exit 3");
    let mut h = harness(config().build(), command(&bar));
    h.wait_for("the bar to be reaped", |h| {
        h.comp.tick();
        h.comp.bar_pid().is_none()
    });
    assert_eq!(h.comp.bar_restart_in(), None);
    h.clock.advance(Duration::from_secs(120));
    h.comp.tick();
    assert_eq!(h.comp.bar_spawns(), 1);
}

#[test]
fn a_disabled_bar_spawns_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let bar = script(
        dir.path(),
        "bar",
        &format!("touch '{}'; exec sleep 30", marker.display()),
    );
    let disabled = config()
        .bar(BarConfig {
            enabled: false,
            ..BarConfig::default()
        })
        .build();
    let mut h = harness(disabled, command(&bar));
    assert_eq!(h.comp.bar_spawns(), 0);
    let mut h2 = harness(config().build(), BarSpec::Disabled);
    assert_eq!(h2.comp.bar_spawns(), 0);
    for h in [&mut h, &mut h2] {
        h.clock.advance(Duration::from_secs(5));
        h.comp.tick();
        assert_eq!(h.comp.bar_pid(), None);
    }
    assert!(!marker.exists());
}

#[test]
fn a_missing_command_is_not_retried() {
    let mut h = harness(
        config().build(),
        BarSpec::Command(Command::new(["/nonexistent/locus-bar"]).unwrap()),
    );
    assert_eq!(h.comp.bar_spawns(), 0);
    h.clock.advance(Duration::from_secs(60));
    h.comp.tick();
    assert_eq!(h.comp.bar_spawns(), 0);
    assert_eq!(h.comp.bar_restart_in(), None);
}
