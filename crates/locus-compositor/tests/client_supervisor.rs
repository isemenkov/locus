#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Harness, OUTPUT, config};
use locus_compositor::{ClientSpec, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec};
use locus_config::{
    BarConfig, BarHandoff, Config, ConfigBuilder, Polkit, PolkitHandoff, WallpaperHandoff,
};
use locus_core::Command;

/// The supervised clients; every case runs for each.
#[derive(Clone, Copy, Debug)]
enum Client {
    Bar,
    Wallpaper,
    Polkit,
}

const CLIENTS: [Client; 3] = [Client::Bar, Client::Wallpaper, Client::Polkit];

impl Client {
    /// A config that wants this client.
    fn config(self) -> ConfigBuilder {
        match self {
            Self::Bar | Self::Polkit => config(),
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
        }
        headless
    }

    fn pid(self, h: &Harness) -> Option<u32> {
        match self {
            Self::Bar => h.comp.bar_pid(),
            Self::Wallpaper => h.comp.wallpaper_pid(),
            Self::Polkit => h.comp.polkit_pid(),
        }
    }

    fn spawns(self, h: &Harness) -> u32 {
        match self {
            Self::Bar => h.comp.bar_spawns(),
            Self::Wallpaper => h.comp.wallpaper_spawns(),
            Self::Polkit => h.comp.polkit_spawns(),
        }
    }

    fn restart_in(self, h: &Harness) -> Option<Duration> {
        match self {
            Self::Bar => h.comp.bar_restart_in(),
            Self::Wallpaper => h.comp.wallpaper_restart_in(),
            Self::Polkit => h.comp.polkit_restart_in(),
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
