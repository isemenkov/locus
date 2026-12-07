#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

//! The real `locus-secrets` binary against a headless compositor in this
//! process and a private session `dbus-daemon`: an unlock asked over D-Bus
//! shows the card, and keys typed into the compositor answer it.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::FAST;
use futures_lite::StreamExt;
use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, Layer, OutputSpec, ShellLevel,
    SocketSpec,
};
use locus_config::{Config, KeyboardConfig, SecretsHandoff};
use locus_secrets::store::Store;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy};

const MAIN: &str = "HDMI-A-1";
const SIDE: &str = "DP-1";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";

const KEY_O: u32 = 24;
const KEY_K: u32 = 37;
const KEY_N: u32 = 49;
const KEY_ENTER: u32 = 28;
const KEY_ESC: u32 = 1;

struct Daemon {
    child: Child,
    address: String,
}

impl Daemon {
    fn start(dir: &Path) -> Self {
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#,
                dir.join("bus").display()
            ),
        )
        .unwrap();
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|err| panic!("these tests need `dbus-daemon` (install dbus): {err}"));
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            child,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Session {
    comp: Compositor,
    client: Child,
    dir: tempfile::TempDir,
    _daemon: Daemon,
    address: String,
}

impl Session {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let daemon = Daemon::start(dir.path());
        let data = dir.path().join("data");
        let mut store = Store::open(&data.join("locus/keyrings"), FAST).unwrap();
        store.create("login", "Login", b"ok", 1).unwrap();
        store.set_alias("default", Some("login")).unwrap();
        drop(store);
        let wayland = dir.path().join("wayland-test");
        let ipc_dir = dir.path().join("locus");
        std::fs::create_dir(&ipc_dir).unwrap();
        std::fs::set_permissions(
            &ipc_dir,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let ipc = ipc_dir.join("ipc.sock");
        let valid = Config::builder()
            .workspaces(4)
            .keyboard(KeyboardConfig {
                layout: "us".into(),
                ..KeyboardConfig::default()
            })
            .build()
            .validate()
            .unwrap();
        let handoff = SecretsHandoff::new(&valid, locus_ipc::PROTOCOL_VERSION);
        let comp = Compositor::new(
            valid,
            BackendChoice::Headless(HeadlessSpec {
                outputs: vec![
                    OutputSpec::new(MAIN, 1280, 720),
                    OutputSpec::new(SIDE, 640, 480).at(1280, 0).scale(1.5),
                ],
                socket: SocketSpec::Path(wayland.clone()),
                ipc: IpcSpec::Path(ipc.clone()),
                bar: ClientSpec::Disabled,
                wallpaper: ClientSpec::Disabled,
                polkit: ClientSpec::Disabled,
                secrets: ClientSpec::Disabled,
                ..HeadlessSpec::default()
            }),
        )
        .unwrap();
        let mut client = Command::new(env!("CARGO_BIN_EXE_locus-secrets"))
            .env("WAYLAND_DISPLAY", &wayland)
            .env("LOCUS_SOCKET", &ipc)
            .env("DBUS_SESSION_BUS_ADDRESS", &daemon.address)
            .env("XDG_DATA_HOME", &data)
            .env("LOCUS_LOG", "debug")
            .env_remove("WAYLAND_SOCKET")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(dir.path().join("secrets.log")).unwrap())
            .spawn()
            .unwrap();
        let mut stdin = client.stdin.take().unwrap();
        stdin
            .write_all(&serde_json::to_vec(&handoff).unwrap())
            .unwrap();
        drop(stdin);
        let mut ready = String::new();
        BufReader::new(client.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(ready, "ready\n");
        Self {
            comp,
            client,
            address: daemon.address.clone(),
            dir,
            _daemon: daemon,
        }
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            if let Ok(Some(status)) = self.client.try_wait() {
                panic!("locus-secrets exited with {status} while waiting for {what}");
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; locus-secrets logged:\n{}",
                std::fs::read_to_string(self.dir.path().join("secrets.log")).unwrap_or_default()
            );
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    fn logged(&self, line: &str) -> bool {
        std::fs::read_to_string(self.dir.path().join("secrets.log"))
            .is_ok_and(|log| log.contains(line))
    }

    fn settle(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    fn overlays(&self, output: &str) -> usize {
        self.comp
            .frame(output)
            .unwrap_or_default()
            .iter()
            .filter(|layer| {
                matches!(
                    layer,
                    Layer::Shell {
                        level: ShellLevel::Overlay,
                        ..
                    }
                )
            })
            .count()
    }

    fn type_keys(&mut self, keys: &[u32]) {
        for &key in keys {
            self.comp.key(key, true);
            self.comp.key(key, false);
            self.comp.dispatch(Duration::from_millis(5)).unwrap();
        }
    }

    /// Asks to unlock the login keyring on a thread; `Completed`'s
    /// `dismissed` arrives on the receiver.
    fn unlock(&self) -> mpsc::Receiver<bool> {
        let (tx, rx) = mpsc::channel();
        let address = self.address.clone();
        std::thread::spawn(move || {
            zbus::block_on(async {
                let conn: Connection = zbus::connection::Builder::address(address.as_str())
                    .build()
                    .await
                    .unwrap();
                let service = Proxy::new(
                    &conn,
                    "org.freedesktop.secrets",
                    "/org/freedesktop/secrets",
                    "org.freedesktop.Secret.Service",
                )
                .await
                .unwrap();
                let login = OwnedObjectPath::try_from(LOGIN).unwrap();
                let (_, path): (Vec<OwnedObjectPath>, OwnedObjectPath) =
                    service.call("Unlock", &(vec![login],)).await.unwrap();
                let prompt = Proxy::new(
                    &conn,
                    "org.freedesktop.secrets",
                    path,
                    "org.freedesktop.Secret.Prompt",
                )
                .await
                .unwrap();
                let mut completed = prompt.receive_signal("Completed").await.unwrap();
                let () = prompt.call("Prompt", &("",)).await.unwrap();
                let message = completed.next().await.unwrap();
                let (dismissed, _): (bool, OwnedVariant) = message.body().deserialize().unwrap();
                let _ = tx.send(dismissed);
            });
        });
        rx
    }

    fn locked(&self) -> bool {
        let address = self.address.clone();
        zbus::block_on(async {
            let conn = zbus::connection::Builder::address(address.as_str())
                .build()
                .await
                .unwrap();
            let collection = Proxy::new(
                &conn,
                "org.freedesktop.secrets",
                LOGIN,
                "org.freedesktop.Secret.Collection",
            )
            .await
            .unwrap();
            collection.get_property::<bool>("Locked").await.unwrap()
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.client.kill();
        let _ = self.client.wait();
    }
}

#[test]
fn a_wrong_then_right_password_unlocks_the_keyring() {
    let mut s = Session::start();
    assert!(s.locked());
    let done = s.unlock();
    s.wait_for("the card", |s| s.overlays(MAIN) >= 1);
    s.type_keys(&[KEY_N, KEY_O, KEY_ENTER]);
    s.wait_for("the wrong password's verdict", |s| {
        s.logged("wrong password; asking again")
    });
    s.settle(Duration::from_millis(100));
    assert!(done.try_recv().is_err(), "a wrong password keeps asking");
    assert!(s.locked());
    assert!(s.overlays(MAIN) >= 1);
    s.type_keys(&[KEY_O, KEY_K, KEY_ENTER]);
    let mut dismissed = None;
    s.wait_for("Completed", |_| {
        dismissed = done.try_recv().ok();
        dismissed.is_some()
    });
    assert_eq!(dismissed, Some(false));
    assert!(!s.locked());
    s.wait_for("the card to close", |s| s.overlays(MAIN) == 0);
}

#[test]
fn escape_dismisses_the_card() {
    let mut s = Session::start();
    let done = s.unlock();
    s.wait_for("the card", |s| s.overlays(MAIN) >= 1);
    s.type_keys(&[KEY_ESC]);
    let mut dismissed = None;
    s.wait_for("Completed", |_| {
        dismissed = done.try_recv().ok();
        dismissed.is_some()
    });
    assert_eq!(dismissed, Some(true));
    assert!(s.locked());
    s.wait_for("the card to close", |s| s.overlays(MAIN) == 0);
}
