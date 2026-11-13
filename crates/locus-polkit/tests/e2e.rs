//! The real `locus-polkit` binary against a headless compositor in this
//! process, a private `dbus-daemon` standing in for the system bus with a
//! fake polkit authority and logind, and a fake helper socket.

#![allow(
    clippy::used_underscore_binding,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "test fixtures; fake D-Bus methods take what the interface macro passes"
)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, Layer, OutputSpec, ShellLevel,
    SocketSpec,
};
use locus_config::{Config, KeyboardConfig, PolkitHandoff};
use zbus::message::Header;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

const MAIN: &str = "HDMI-A-1";
const SIDE: &str = "DP-1";
const AGENT_PATH: &str = "/org/locus/PolkitAgent";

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
        let socket = dir.join("bus");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#,
                socket.display()
            ),
        )
        .unwrap();
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .arg("--nofork")
            .stdout(Stdio::null())
            .spawn()
            .unwrap_or_else(|err| panic!("these tests need `dbus-daemon` (install dbus): {err}"));
        let deadline = Instant::now() + Duration::from_secs(10);
        while UnixStream::connect(&socket).is_err() {
            assert!(child.try_wait().unwrap().is_none(), "dbus-daemon exited");
            assert!(
                Instant::now() < deadline,
                "timed out: dbus-daemon listening"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            address: format!("unix:path={}", socket.display()),
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the fake authority saw: the agent's bus name, its session and
/// object path.
#[derive(Debug)]
struct Registration {
    sender: String,
    session: String,
    path: String,
}

struct FakeAuthority {
    registered: mpsc::Sender<Registration>,
    taken: bool,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl FakeAuthority {
    fn register_authentication_agent(
        &self,
        subject: (String, HashMap<String, OwnedVariant>),
        _locale: String,
        object_path: String,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        if self.taken {
            return Err(zbus::fdo::Error::Failed(
                "An authentication agent already exists for the given subject".into(),
            ));
        }
        let (kind, mut details) = subject;
        assert_eq!(kind, "unix-session");
        let session = String::try_from(details.remove("session-id").unwrap()).unwrap();
        let _ = self.registered.send(Registration {
            sender: header.sender().unwrap().to_string(),
            session,
            path: object_path,
        });
        Ok(())
    }

    fn unregister_authentication_agent(
        &self,
        _subject: (String, HashMap<String, OwnedVariant>),
        _object_path: String,
    ) {
    }
}

struct FakeManager;

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeManager {
    #[zbus(name = "GetSessionByPID")]
    fn get_session_by_pid(&self, _pid: u32) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/org/freedesktop/login1/session/c7").unwrap()
    }
}

struct FakeSession;

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property)]
    fn id(&self) -> String {
        "c7".to_owned()
    }
}

/// The fake polkit and logind on one connection.
fn services(address: &str, taken: bool) -> (Connection, mpsc::Receiver<Registration>) {
    let (registered, registrations) = mpsc::channel();
    let conn = zbus::block_on(
        zbus::connection::Builder::address(address)
            .name("org.freedesktop.PolicyKit1")
            .name("org.freedesktop.login1")
            .serve_at(
                "/org/freedesktop/PolicyKit1/Authority",
                FakeAuthority { registered, taken },
            )
            .serve_at("/org/freedesktop/login1", FakeManager)
            .serve_at("/org/freedesktop/login1/session/c7", FakeSession)
            .build(),
    )
    .unwrap();
    (conn, registrations)
}

/// What a fake helper session reports.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// A session read its user and cookie.
    Started(String),
    Answered {
        user: String,
        cookie: String,
        answer: String,
    },
}

/// Accepts helper sessions on `socket`: each prompts once and succeeds
/// when the answer is `ok`.
fn fake_helper(socket: &Path) -> mpsc::Receiver<Seen> {
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                return;
            };
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;
                let line = |reader: &mut BufReader<UnixStream>| {
                    let mut s = String::new();
                    reader.read_line(&mut s).ok()?;
                    (!s.is_empty()).then(|| s.trim_end().to_owned())
                };
                let (Some(user), Some(cookie)) = (line(&mut reader), line(&mut reader)) else {
                    return;
                };
                let _ = tx.send(Seen::Started(cookie.clone()));
                if writer
                    .write_all(b"PAM_PROMPT_ECHO_OFF Password: \n")
                    .is_err()
                {
                    return;
                }
                let Some(answer) = line(&mut reader) else {
                    return;
                };
                let result: &[u8] = if answer == "ok" {
                    b"SUCCESS\n"
                } else {
                    b"FAILURE\n"
                };
                let _ = writer.write_all(result);
                let _ = tx.send(Seen::Answered {
                    user,
                    cookie,
                    answer,
                });
            });
        }
    });
    rx
}

struct Session {
    comp: Compositor,
    client: Child,
    dir: tempfile::TempDir,
    _daemon: Daemon,
    address: String,
}

impl Session {
    fn start(taken: bool) -> (Self, Connection, mpsc::Receiver<Registration>) {
        let dir = tempfile::tempdir().unwrap();
        let daemon = Daemon::start(dir.path());
        let address = daemon.address.clone();
        let (bus, registrations) = services(&address, taken);
        let wayland = dir.path().join("wayland-test");
        let ipc_dir = dir.path().join("locus");
        std::fs::create_dir(&ipc_dir).unwrap();
        std::fs::set_permissions(
            &ipc_dir,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let ipc = ipc_dir.join("ipc.sock");
        let config = Config::builder()
            .workspaces(4)
            .keyboard(KeyboardConfig {
                layout: "us".into(),
                ..KeyboardConfig::default()
            })
            .build();
        let valid = config.validate().unwrap();
        let handoff = PolkitHandoff::new(&valid, locus_ipc::PROTOCOL_VERSION);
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
                ..HeadlessSpec::default()
            }),
        )
        .unwrap();
        let client = spawn(&wayland, &ipc, &address, dir.path(), &handoff);
        (
            Self {
                comp,
                client,
                dir,
                _daemon: daemon,
                address,
            },
            bus,
            registrations,
        )
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            if let Ok(Some(status)) = self.client.try_wait() {
                panic!("locus-polkit exited with {status} while waiting for {what}");
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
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
            .unwrap()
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
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.client.kill();
        let _ = self.client.wait();
    }
}

fn spawn(wayland: &Path, ipc: &Path, bus: &str, dir: &Path, handoff: &PolkitHandoff) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_locus-polkit"))
        .env("WAYLAND_DISPLAY", wayland)
        .env("LOCUS_SOCKET", ipc)
        .env("DBUS_SYSTEM_BUS_ADDRESS", bus)
        .env("LOCUS_POLKIT_HELPER_SOCKET", helper_socket(dir))
        .env("LOCUS_POLKIT_HELPER", "/nonexistent/helper")
        .env("LOCUS_LOG", "warn")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("XDG_SESSION_ID")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(&serde_json::to_vec(handoff).unwrap())
        .unwrap();
    drop(stdin);
    child
}

fn helper_socket(dir: &Path) -> PathBuf {
    dir.join("agent-helper.socket")
}

/// Calls `BeginAuthentication` on a thread; its result arrives on the
/// receiver.
fn begin(bus: &Connection, agent: &str, cookie: &str) -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    let bus = bus.clone();
    let agent = agent.to_owned();
    let cookie = cookie.to_owned();
    std::thread::spawn(move || {
        let uid = rustix::process::getuid().as_raw();
        let mut user = HashMap::new();
        user.insert("uid", Variant::from(uid));
        let identities = vec![("unix-user", user)];
        let details: HashMap<&str, &str> = HashMap::from([("polkit.subject-pid", "1")]);
        let result = zbus::block_on(bus.call_method(
            Some(agent.as_str()),
            AGENT_PATH,
            Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
            "BeginAuthentication",
            &(
                "org.example.test",
                "Authentication is required to test.",
                "",
                details,
                cookie.as_str(),
                identities,
            ),
        ));
        let _ = tx.send(result.map(drop).map_err(|err| err.to_string()));
    });
    rx
}

fn registration(registrations: &mpsc::Receiver<Registration>, s: &mut Session) -> Registration {
    let mut found = None;
    s.wait_for("the agent's registration", |_| {
        found = registrations.try_recv().ok();
        found.is_some()
    });
    found.unwrap()
}

#[test]
fn a_wrong_then_right_password_authorizes() {
    let (mut s, bus, registrations) = Session::start(false);
    let helper = fake_helper(&helper_socket(s.dir.path()));
    let agent = registration(&registrations, &mut s);
    assert_eq!(agent.session, "c7");
    assert_eq!(agent.path, AGENT_PATH);

    let result = begin(&bus, &agent.sender, "cookie-1");
    s.wait_for("the overlay on both outputs", |s| {
        s.overlays(MAIN) == 1 && s.overlays(SIDE) == 1
    });
    let mut seen = Vec::new();
    s.wait_for("the first helper session", |_| {
        seen.extend(helper.try_iter());
        seen.contains(&Seen::Started("cookie-1".into()))
    });
    s.type_keys(&[KEY_N, KEY_O, KEY_ENTER]);
    seen.clear();
    s.wait_for("the first answer and the next session", |_| {
        seen.extend(helper.try_iter());
        seen.len() == 2
    });
    let Seen::Answered {
        user,
        cookie,
        answer,
    } = &seen[0]
    else {
        panic!("{seen:?}");
    };
    assert_eq!(cookie, "cookie-1");
    assert_eq!(answer, "no");
    assert_ne!(user, "");
    assert_eq!(seen[1], Seen::Started("cookie-1".into()));
    assert!(result.try_recv().is_err(), "a wrong password keeps asking");

    s.type_keys(&[KEY_O, KEY_K, KEY_ENTER]);
    let mut answered = None;
    s.wait_for("BeginAuthentication to return", |_| {
        answered = result.try_recv().ok();
        answered.is_some()
    });
    assert_eq!(answered.unwrap(), Ok(()));
    assert!(
        helper
            .try_iter()
            .any(|s| matches!(s, Seen::Answered { answer, .. } if answer == "ok"))
    );
    s.wait_for("the overlay to close", |s| {
        s.overlays(MAIN) == 0 && s.overlays(SIDE) == 0
    });
}

#[test]
fn escape_and_cancel_authentication_end_requests() {
    let (mut s, bus, registrations) = Session::start(false);
    let _helper = fake_helper(&helper_socket(s.dir.path()));
    let agent = registration(&registrations, &mut s);

    let first = begin(&bus, &agent.sender, "c1");
    s.wait_for("the overlay", |s| s.overlays(MAIN) == 1);
    let second = begin(&bus, &agent.sender, "c2");
    s.settle(Duration::from_millis(300));
    s.type_keys(&[KEY_ESC]);
    let mut answered = None;
    s.wait_for("the first request to be cancelled", |_| {
        answered = first.try_recv().ok();
        answered.is_some()
    });
    let err = answered.unwrap().unwrap_err();
    assert!(
        err.contains("org.freedesktop.PolicyKit1.Error.Cancelled"),
        "{err}"
    );

    assert_eq!(s.overlays(MAIN), 1, "the second request is shown");
    zbus::block_on(bus.call_method(
        Some(agent.sender.as_str()),
        AGENT_PATH,
        Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
        "CancelAuthentication",
        &("c2",),
    ))
    .unwrap();
    let mut answered = None;
    s.wait_for("the second request to be cancelled", |_| {
        answered = second.try_recv().ok();
        answered.is_some()
    });
    assert!(answered.unwrap().is_err());
    s.wait_for("the overlay to close", |s| s.overlays(MAIN) == 0);
}

#[test]
fn only_polkit_may_call_the_agent() {
    let (mut s, _bus, registrations) = Session::start(false);
    let agent = registration(&registrations, &mut s);
    let stranger =
        zbus::block_on(zbus::connection::Builder::address(s.address.as_str()).build()).unwrap();
    let result = begin(&stranger, &agent.sender, "c1");
    let mut answered = None;
    s.wait_for("the refusal", |_| {
        answered = result.try_recv().ok();
        answered.is_some()
    });
    let err = answered.unwrap().unwrap_err();
    assert!(err.contains("NotAuthorized"), "{err}");
    assert_eq!(s.overlays(MAIN), 0);
}

#[test]
fn another_registered_agent_ends_it_with_exit_code_3() {
    let (mut s, _bus, _registrations) = Session::start(true);
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = s.client.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "locus-polkit kept running");
        s.comp.dispatch(Duration::from_millis(10)).unwrap();
    };
    assert_eq!(status.code(), Some(3));
}
