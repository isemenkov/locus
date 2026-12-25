#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Harness, OUTPUT, config, key};
use locus_compositor::{ClientSpec, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec};
use locus_config::{
    BarConfig, BarHandoff, Config, ConfigBuilder, GreeterHandoff, Key, LockHandoff, Modifiers,
    Polkit, PolkitHandoff, Secrets, SecretsHandoff, SecretsMode, WallpaperHandoff,
};
use locus_core::{Action, Command};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1, ext_session_lock_v1::ExtSessionLockV1,
};

/// The supervised clients; every case runs for each.
#[derive(Clone, Copy, Debug)]
enum Client {
    Bar,
    Wallpaper,
    Polkit,
    Secrets,
}

const CLIENTS: [Client; 4] = [
    Client::Bar,
    Client::Wallpaper,
    Client::Polkit,
    Client::Secrets,
];

impl Client {
    /// A config that wants this client.
    fn config(self) -> ConfigBuilder {
        match self {
            Self::Bar | Self::Polkit | Self::Secrets => config(),
            Self::Wallpaper => config().wallpaper("/w.jpg"),
        }
    }

    /// A config that does not want this client.
    fn unwanted(self) -> Config {
        match self {
            Self::Bar => config()
                .bar(BarConfig {
                    enabled: false,
                    ..BarConfig::default()
                })
                .build(),
            Self::Wallpaper => config().build(),
            Self::Polkit => config().polkit(Polkit::new().enabled(false)).build(),
            Self::Secrets => config()
                .secrets(Secrets::new().mode(SecretsMode::Off))
                .build(),
        }
    }

    fn spec(self, spec: ClientSpec) -> HeadlessSpec {
        let mut headless = HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            ..HeadlessSpec::default()
        };
        match self {
            Self::Bar => headless.bar = spec,
            Self::Wallpaper => headless.wallpaper = spec,
            Self::Polkit => headless.polkit = spec,
            Self::Secrets => headless.secrets = spec,
        }
        headless
    }

    fn pid(self, h: &Harness) -> Option<u32> {
        match self {
            Self::Bar => h.comp.bar_pid(),
            Self::Wallpaper => h.comp.wallpaper_pid(),
            Self::Polkit => h.comp.polkit_pid(),
            Self::Secrets => h.comp.secrets_pid(),
        }
    }

    fn spawns(self, h: &Harness) -> u32 {
        match self {
            Self::Bar => h.comp.bar_spawns(),
            Self::Wallpaper => h.comp.wallpaper_spawns(),
            Self::Polkit => h.comp.polkit_spawns(),
            Self::Secrets => h.comp.secrets_spawns(),
        }
    }

    fn restart_in(self, h: &Harness) -> Option<Duration> {
        match self {
            Self::Bar => h.comp.bar_restart_in(),
            Self::Wallpaper => h.comp.wallpaper_restart_in(),
            Self::Polkit => h.comp.polkit_restart_in(),
            Self::Secrets => h.comp.secrets_restart_in(),
        }
    }
}

/// An executable `sh` script in `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn command(path: &Path) -> ClientSpec {
    ClientSpec::Command(Command::new([path.to_str().unwrap()]).unwrap())
}

fn harness(client: Client, config: Config, spec: ClientSpec) -> Harness {
    Harness::try_new(config, client.spec(spec)).unwrap()
}

fn kill(pid: u32) {
    let status = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .unwrap();
    assert!(status.success());
}

/// Ticks (reaping the client) until a restart is scheduled; returns its
/// delay.
fn next_restart(h: &mut Harness, client: Client) -> Duration {
    let mut delay = None;
    h.wait_for("the client to exit", |h| {
        h.comp.tick();
        delay = client.restart_in(h);
        delay.is_some()
    });
    delay.unwrap()
}

#[test]
fn each_client_gets_its_handoff_and_this_session() {
    for client in CLIENTS {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("handoff.json");
        let env = dir.path().join("env");
        let exe = script(
            dir.path(),
            "client",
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
        let wayland = dir.path().join("wayland-client");
        let ipc = ipc_dir.join("client.sock");
        let mut h = Harness::try_new(
            client.config().build(),
            HeadlessSpec {
                socket: SocketSpec::Path(wayland.clone()),
                ipc: IpcSpec::Path(ipc.clone()),
                ..client.spec(command(&exe))
            },
        )
        .unwrap();
        h.wait_for("the hand-off", |_| out.exists() && env.exists());
        let written = std::fs::read(&out).unwrap();
        let valid = client.config().build().validate().unwrap();
        let protocol = locus_ipc::PROTOCOL_VERSION;
        match client {
            Client::Bar => assert_eq!(
                serde_json::from_slice::<BarHandoff>(&written).unwrap(),
                BarHandoff::new(&valid, protocol)
            ),
            Client::Wallpaper => assert_eq!(
                serde_json::from_slice::<WallpaperHandoff>(&written).unwrap(),
                WallpaperHandoff::new(&valid, protocol)
            ),
            Client::Polkit => assert_eq!(
                serde_json::from_slice::<PolkitHandoff>(&written).unwrap(),
                PolkitHandoff::new(&valid, protocol)
            ),
            Client::Secrets => assert_eq!(
                serde_json::from_slice::<SecretsHandoff>(&written).unwrap(),
                SecretsHandoff::new(&valid, protocol)
            ),
        }
        let env = std::fs::read_to_string(&env).unwrap();
        assert_eq!(
            env.lines().collect::<Vec<_>>(),
            [wayland.to_str().unwrap(), ipc.to_str().unwrap()],
            "{client:?}"
        );
        assert_eq!(client.spawns(&h), 1, "{client:?}");
        kill(client.pid(&h).unwrap());
    }
}

#[test]
fn a_failing_client_is_restarted_with_backoff() {
    for client in CLIENTS {
        let dir = tempfile::tempdir().unwrap();
        let exe = script(dir.path(), "client", "cat > /dev/null; exit 1");
        let mut h = harness(client, client.config().build(), command(&exe));
        assert_eq!(client.spawns(&h), 1);
        for (spawns, seconds) in [(2, 1), (3, 2), (4, 4)] {
            let delay = next_restart(&mut h, client);
            assert_eq!(delay, Duration::from_secs(seconds), "{client:?}");
            h.clock
                .advance(delay.checked_sub(Duration::from_millis(1)).unwrap());
            h.comp.tick();
            assert_eq!(client.spawns(&h), spawns - 1, "{client:?} too early");
            h.clock.advance(Duration::from_millis(1));
            h.comp.tick();
            assert_eq!(client.spawns(&h), spawns, "{client:?}");
        }
    }
}

#[test]
fn a_minute_of_uptime_resets_the_delay() {
    for client in CLIENTS {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let exe = script(
            dir.path(),
            "client",
            &format!(
                "cat > /dev/null\n[ -e '{}' ] && exec sleep 30\nexit 1",
                live.display()
            ),
        );
        let mut h = harness(client, client.config().build(), command(&exe));
        let delay = next_restart(&mut h, client);
        h.clock.advance(delay);
        h.comp.tick();
        assert_eq!(next_restart(&mut h, client), Duration::from_secs(2));
        std::fs::write(&live, "").unwrap();
        h.clock.advance(Duration::from_secs(2));
        h.comp.tick();
        let pid = client.pid(&h).unwrap();
        h.clock.advance(Duration::from_secs(60));
        h.comp.tick();
        assert_eq!(client.pid(&h), Some(pid), "{client:?} still running");
        kill(pid);
        assert_eq!(next_restart(&mut h, client), Duration::from_secs(1));
    }
}

#[test]
fn exit_code_3_is_not_restarted() {
    for client in CLIENTS {
        let dir = tempfile::tempdir().unwrap();
        let exe = script(dir.path(), "client", "cat > /dev/null; exit 3");
        let mut h = harness(client, client.config().build(), command(&exe));
        h.wait_for("the client to be reaped", |h| {
            h.comp.tick();
            client.pid(h).is_none()
        });
        assert_eq!(client.restart_in(&h), None, "{client:?}");
        h.clock.advance(Duration::from_secs(120));
        h.comp.tick();
        assert_eq!(client.spawns(&h), 1, "{client:?}");
    }
}

#[test]
fn an_unwanted_or_disabled_client_spawns_nothing() {
    for client in CLIENTS {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("ran");
        let exe = script(
            dir.path(),
            "client",
            &format!("touch '{}'; exec sleep 30", marker.display()),
        );
        let mut h = harness(client, client.unwanted(), command(&exe));
        assert_eq!(client.spawns(&h), 0);
        let mut h2 = harness(client, client.config().build(), ClientSpec::Disabled);
        assert_eq!(client.spawns(&h2), 0);
        for h in [&mut h, &mut h2] {
            h.clock.advance(Duration::from_secs(5));
            h.comp.tick();
            assert_eq!(client.pid(h), None, "{client:?}");
        }
        assert!(!marker.exists(), "{client:?}");
    }
}

#[test]
fn a_missing_command_is_not_retried() {
    for client in CLIENTS {
        let mut h = harness(
            client,
            client.config().build(),
            ClientSpec::Command(Command::new(["/nonexistent/locus-client"]).unwrap()),
        );
        assert_eq!(client.spawns(&h), 0);
        h.clock.advance(Duration::from_secs(60));
        h.comp.tick();
        assert_eq!(client.spawns(&h), 0, "{client:?}");
        assert_eq!(client.restart_in(&h), None, "{client:?}");
    }
}

#[test]
fn both_clients_run_side_by_side() {
    let dir = tempfile::tempdir().unwrap();
    let exe = script(dir.path(), "client", "cat > /dev/null; exec sleep 30");
    let mut h = Harness::try_new(
        Client::Wallpaper.config().build(),
        HeadlessSpec {
            bar: command(&exe),
            ..Client::Wallpaper.spec(command(&exe))
        },
    )
    .unwrap();
    let (bar, wallpaper) = (h.comp.bar_pid().unwrap(), h.comp.wallpaper_pid().unwrap());
    assert_ne!(bar, wallpaper);
    kill(wallpaper);
    assert_eq!(
        next_restart(&mut h, Client::Wallpaper),
        Duration::from_secs(1)
    );
    assert_eq!(h.comp.bar_pid(), Some(bar), "the bar is untouched");
    kill(bar);
}

/// A config whose autostart appends a line to `log`.
fn autostarting(log: &Path) -> Config {
    config()
        .autostart(
            Command::new(["sh", "-c", &format!("echo started >> '{}'", log.display())]).unwrap(),
        )
        .build()
}

fn starts(log: &Path) -> usize {
    std::fs::read_to_string(log).map_or(0, |s| s.lines().count())
}

fn wait_started(h: &mut Harness, log: &Path) {
    h.wait_for("autostart", |_| starts(log) == 1);
}

#[test]
fn autostart_waits_for_the_secret_service_to_report_ready() {
    let dir = tempfile::tempdir().unwrap();
    let go = dir.path().join("go");
    let log = dir.path().join("started");
    let exe = script(
        dir.path(),
        "secrets",
        &format!(
            "cat > /dev/null
while [ ! -e '{}' ]; do sleep 0.01; done
echo ready
exec sleep 30",
            go.display()
        ),
    );
    let mut h = harness(Client::Secrets, autostarting(&log), command(&exe));
    h.comp.autostart();
    assert!(h.comp.autostart_waiting());
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, serde_json::json!({"type": "state"}));
    assert_eq!(reply["type"], "state", "IPC is served during the wait");
    h.idle();
    let _ = h.frame(OUTPUT);
    assert_eq!(starts(&log), 0);
    std::fs::write(&go, "").unwrap();
    h.wait_for("ready", |h| !h.comp.autostart_waiting());
    wait_started(&mut h, &log);
    kill(h.comp.secrets_pid().unwrap());
}

#[test]
fn a_silent_secret_service_holds_autostart_for_one_second() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("started");
    let exe = script(dir.path(), "secrets", "cat > /dev/null; exec sleep 30");
    let mut h = harness(Client::Secrets, autostarting(&log), command(&exe));
    h.comp.autostart();
    h.clock.advance(Duration::from_millis(999));
    h.comp.tick();
    assert!(h.comp.autostart_waiting());
    h.clock.advance(Duration::from_millis(1));
    h.comp.tick();
    assert!(!h.comp.autostart_waiting());
    wait_started(&mut h, &log);
    kill(h.comp.secrets_pid().unwrap());
}

#[test]
fn a_secret_service_that_exits_releases_autostart_at_once() {
    for body in ["cat > /dev/null; exit 3", "cat > /dev/null; exit 1"] {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("started");
        let exe = script(dir.path(), "secrets", body);
        let mut h = harness(Client::Secrets, autostarting(&log), command(&exe));
        h.comp.autostart();
        h.wait_for("the close", |h| !h.comp.autostart_waiting());
        wait_started(&mut h, &log);
    }
}

#[test]
fn without_a_secret_service_autostart_runs_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let exe = script(
        dir.path(),
        "secrets",
        "cat > /dev/null; echo ready; exec sleep 30",
    );
    let log = dir.path().join("started");
    let missing = ClientSpec::Command(Command::new(["/nonexistent/locus-secrets"]).unwrap());
    let off = config()
        .secrets(Secrets::new().mode(SecretsMode::Off))
        .autostart(
            Command::new(["sh", "-c", &format!("echo started >> '{}'", log.display())]).unwrap(),
        )
        .build();
    for (config, spec) in [
        (autostarting(&log), missing),
        (off, command(&exe)),
        (autostarting(&log), ClientSpec::Disabled),
    ] {
        std::fs::remove_file(&log).ok();
        let mut h = harness(Client::Secrets, config, spec);
        h.comp.autostart();
        assert!(!h.comp.autostart_waiting());
        wait_started(&mut h, &log);
        assert_eq!(h.comp.secrets_pid(), None);
    }
}

#[test]
fn a_restarted_secret_service_does_not_run_autostart_again() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("started");
    let exe = script(
        dir.path(),
        "secrets",
        "cat > /dev/null; echo ready; exec sleep 30",
    );
    let mut h = harness(Client::Secrets, autostarting(&log), command(&exe));
    h.comp.autostart();
    h.wait_for("ready", |h| !h.comp.autostart_waiting());
    wait_started(&mut h, &log);
    kill(h.comp.secrets_pid().unwrap());
    let delay = next_restart(&mut h, Client::Secrets);
    h.clock.advance(delay);
    h.comp.tick();
    assert_eq!(h.comp.secrets_spawns(), 2);
    assert!(!h.comp.autostart_waiting());
    h.clock.advance(Duration::from_secs(2));
    h.comp.tick();
    h.idle();
    assert_eq!(starts(&log), 1);
    kill(h.comp.secrets_pid().unwrap());
}

/// A harness in greeter mode running a `sh` script as the greeter.
fn greeter(dir: &Path, body: &str) -> Harness {
    try_greeter(command(&script(dir, "greeter", body))).unwrap()
}

fn try_greeter(spec: ClientSpec) -> Result<Harness, locus_compositor::CompositorError> {
    Harness::try_greeter(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            greeter: spec,
            ..HeadlessSpec::default()
        },
    )
}

/// Ticks until the running greeter is reaped.
fn greeter_exits(h: &mut Harness) {
    h.wait_for("the greeter to exit", |h| {
        h.comp.tick();
        h.comp.greeter_pid().is_none()
    });
}

#[test]
fn the_greeter_gets_its_handoff_and_runs_only_for_the_login_screen() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("handoff.json");
    let body = format!(
        "cat > '{0}.part' && mv '{0}.part' '{0}'; exec sleep 30",
        out.display()
    );
    let mut h = greeter(dir.path(), &body);
    h.wait_for("the hand-off", |_| out.exists());
    let valid = config().build().validate().unwrap().for_greeter();
    assert_eq!(
        serde_json::from_slice::<GreeterHandoff>(&std::fs::read(&out).unwrap()).unwrap(),
        GreeterHandoff::new(&valid, locus_ipc::PROTOCOL_VERSION)
    );
    assert_eq!(h.comp.greeter_spawns(), 1);
    kill(h.comp.greeter_pid().unwrap());

    let session = Harness::try_new(
        config().build(),
        HeadlessSpec {
            greeter: command(&dir.path().join("greeter")),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    assert_eq!(session.comp.greeter_spawns(), 0);
}

#[test]
fn a_greeter_that_is_done_ends_the_compositor() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = greeter(dir.path(), "cat > /dev/null; exit 0");
    greeter_exits(&mut h);
    assert!(!h.comp.is_running());
    h.comp.run().unwrap();
}

#[test]
fn a_greeter_that_gives_up_fails_the_compositor() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = greeter(dir.path(), "cat > /dev/null; exit 3");
    greeter_exits(&mut h);
    assert!(!h.comp.is_running());
    assert_eq!(h.comp.run().unwrap_err().code(), "greeter");
}

#[test]
fn a_greeter_that_cannot_start_fails_the_compositor_at_once() {
    let missing = ClientSpec::Command(Command::new(["/nonexistent/locus-greeter"]).unwrap());
    for spec in [missing, ClientSpec::Disabled] {
        let err = try_greeter(spec).err().unwrap();
        assert_eq!(err.code(), "greeter", "{err}");
    }
}

#[test]
fn three_quick_exits_fail_the_compositor() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = greeter(dir.path(), "cat > /dev/null; exit 1");
    for spawns in 1..=3 {
        assert!(h.comp.is_running());
        assert_eq!(h.comp.greeter_spawns(), spawns);
        greeter_exits(&mut h);
        h.clock.advance(Duration::from_secs(4));
        h.comp.tick();
    }
    assert!(!h.comp.is_running());
    assert_eq!(h.comp.greeter_spawns(), 3);
    assert_eq!(h.comp.run().unwrap_err().code(), "greeter");
}

#[test]
fn a_late_crash_restarts_the_greeter_and_starts_the_count_over() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = greeter(dir.path(), "cat > /dev/null; exec sleep 30");
    for (ran, spawns) in [(1, 2), (1, 3), (10, 4), (1, 5), (1, 6)] {
        h.clock.advance(Duration::from_secs(ran));
        kill(h.comp.greeter_pid().unwrap());
        greeter_exits(&mut h);
        assert!(h.comp.is_running(), "after spawn {}", spawns - 1);
        h.clock.advance(Duration::from_secs(30));
        h.comp.tick();
        assert_eq!(h.comp.greeter_spawns(), spawns);
    }
    kill(h.comp.greeter_pid().unwrap());
    greeter_exits(&mut h);
    assert!(!h.comp.is_running());
}

const LOCKER: &str = "cat > /dev/null; exec sleep 30";

/// A harness whose lock screen is `spec`, bound to Super+1.
fn lockable(spec: ClientSpec) -> Harness {
    Harness::try_new(
        config()
            .bind(Modifiers::SUPER, Key::_1, Action::Lock)
            .build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            lock: spec,
            ..HeadlessSpec::default()
        },
    )
    .unwrap()
}

fn press_lock(h: &mut Harness) {
    h.press(&[key::LEFTMETA, key::N1]);
}

/// Ticks until the running lock screen is reaped.
fn locker_exits(h: &mut Harness) {
    h.wait_for("the lock screen to exit", |h| {
        h.comp.tick();
        h.comp.lock_pid().is_none()
    });
}

/// Locks the session from a client of its own, as `locus-lock` does.
fn hold_lock(h: &mut Harness) -> (common::Client, ExtSessionLockV1) {
    let mut client = h.client();
    let manager: ExtSessionLockManagerV1 = client.bind(1, ());
    let lock = manager.lock(client.qh(), ());
    client.roundtrip(&mut h.comp);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert!(h.comp.is_locked());
    (client, lock)
}

fn after(h: &mut Harness, seconds: u64) {
    h.idle();
    h.clock.advance(Duration::from_secs(seconds));
    h.comp.tick();
}

#[test]
fn the_lock_screen_runs_only_when_asked_and_once_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("handoff.json");
    let body = format!(
        "cat > '{0}.part' && mv '{0}.part' '{0}'; exec sleep 30",
        out.display()
    );
    let mut h = lockable(command(&script(dir.path(), "lock", &body)));
    after(&mut h, 5);
    assert_eq!(h.comp.lock_spawns(), 0);

    press_lock(&mut h);
    h.wait_for("the hand-off", |_| out.exists());
    let valid = config().build().validate().unwrap();
    assert_eq!(
        serde_json::from_slice::<LockHandoff>(&std::fs::read(&out).unwrap()).unwrap(),
        LockHandoff::new(&valid, locus_ipc::PROTOCOL_VERSION)
    );
    press_lock(&mut h);
    assert_eq!(h.comp.lock_spawns(), 1, "it runs already");
    assert!(!h.comp.is_locked(), "it locks the session itself");
    kill(h.comp.lock_pid().unwrap());
}

#[test]
fn a_lock_screen_that_exits_before_locking_is_not_restarted() {
    for body in ["exit 0", "exit 1", "exit 3"] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = lockable(command(&script(dir.path(), "lock", body)));
        press_lock(&mut h);
        locker_exits(&mut h);
        after(&mut h, 60);
        assert_eq!(h.comp.lock_spawns(), 1, "{body}");
        press_lock(&mut h);
        assert_eq!(h.comp.lock_spawns(), 2, "{body}: asked for again");
        locker_exits(&mut h);
    }
}

#[test]
fn a_lock_screen_that_dies_while_locked_is_restarted_until_unlocked() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("lock");
    script(dir.path(), "lock", LOCKER);
    let mut h = lockable(command(&exe));
    press_lock(&mut h);
    drop(hold_lock(&mut h));
    kill(h.comp.lock_pid().unwrap());
    script(dir.path(), "lock", "cat > /dev/null; exit 3");
    for (spawns, seconds) in [(2, 1), (3, 2), (4, 4)] {
        locker_exits(&mut h);
        assert_eq!(h.comp.lock_restart_in(), Some(Duration::from_secs(seconds)));
        after(&mut h, seconds);
        assert_eq!(h.comp.lock_spawns(), spawns);
    }
    locker_exits(&mut h);
    std::fs::remove_file(&exe).unwrap();
    after(&mut h, 8);
    assert_eq!(h.comp.lock_spawns(), 4);
    assert_eq!(
        h.comp.lock_restart_in(),
        Some(Duration::from_secs(16)),
        "a binary that is gone for a moment is tried again"
    );
    script(dir.path(), "lock", LOCKER);
    after(&mut h, 16);
    assert_eq!(h.comp.lock_spawns(), 5);

    let (mut client, lock) = hold_lock(&mut h);
    lock.unlock_and_destroy();
    client.roundtrip(&mut h.comp);
    assert!(!h.comp.is_locked());
    kill(h.comp.lock_pid().unwrap());
    locker_exits(&mut h);
    after(&mut h, 60);
    assert_eq!(h.comp.lock_spawns(), 5, "unlocked: it is done");
}

#[test]
fn an_unlock_noticed_after_the_exit_cancels_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = lockable(command(&script(dir.path(), "lock", LOCKER)));
    press_lock(&mut h);
    let (mut client, lock) = hold_lock(&mut h);
    kill(h.comp.lock_pid().unwrap());
    locker_exits(&mut h);
    assert!(h.comp.lock_restart_in().is_some());
    lock.unlock_and_destroy();
    client.roundtrip(&mut h.comp);
    after(&mut h, 5);
    assert_eq!(h.comp.lock_restart_in(), None);
    assert_eq!(h.comp.lock_spawns(), 1);
}

#[test]
fn another_locker_that_holds_the_lock_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = lockable(command(&script(dir.path(), "lock", LOCKER)));
    press_lock(&mut h);
    let _other = hold_lock(&mut h);
    kill(h.comp.lock_pid().unwrap());
    locker_exits(&mut h);
    after(&mut h, 5);
    assert_eq!(h.comp.lock_spawns(), 1);
    press_lock(&mut h);
    assert_eq!(h.comp.lock_spawns(), 1, "locked already");
}

#[test]
fn a_missing_lock_screen_is_reported() {
    let missing = ClientSpec::Command(Command::new(["/nonexistent/locus-lock"]).unwrap());
    for spec in [missing, ClientSpec::Disabled] {
        let mut h = lockable(spec);
        let mut ipc = h.ipc();
        let reply = ipc.request(
            &mut h.comp,
            serde_json::json!({"type": "action", "action": {"type": "lock"}}),
        );
        assert_eq!(reply["code"], "internal", "{reply}");
        after(&mut h, 60);
        assert_eq!(h.comp.lock_spawns(), 0);
        assert_eq!(h.comp.lock_restart_in(), None);
        assert!(h.comp.is_running());
    }
}

#[test]
fn the_login_screen_has_no_lock_screen() {
    let dir = tempfile::tempdir().unwrap();
    let greeter = script(dir.path(), "greeter", LOCKER);
    let mut h = Harness::try_greeter(
        config()
            .bind(Modifiers::SUPER, Key::_1, Action::Lock)
            .build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            greeter: command(&greeter),
            lock: command(&greeter),
            ..HeadlessSpec::default()
        },
    )
    .unwrap();
    press_lock(&mut h);
    let mut ipc = h.ipc();
    ipc.request(
        &mut h.comp,
        serde_json::json!({"type": "action", "action": {"type": "lock"}}),
    );
    assert_eq!(h.comp.lock_spawns(), 0);
    kill(h.comp.greeter_pid().unwrap());
}

wayland_client::delegate_noop!(common::ClientData: ignore ExtSessionLockManagerV1);
wayland_client::delegate_noop!(common::ClientData: ignore ExtSessionLockV1);
