#![cfg(feature = "dbus")]
#![allow(
    clippy::used_underscore_binding,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_self,
    clippy::option_option,
    clippy::needless_pass_by_value,
    reason = "test fixtures; fake D-Bus methods take what the interface macro passes"
)]

use std::collections::HashMap;
use std::future::Future;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use calloop::EventLoop;
use calloop::channel::{Event, channel};
use locus_bar::engine::{MprisAction, MprisCommand, TrayAction, TrayCommand};
use locus_bar::model::{
    BluetoothState, MprisState, NetworkKind, NetworkState, OpenMenu, PlaybackStatus, SystemUpdate,
    Toggle, TrayItem, TrayStatus,
};
use locus_bar::providers::dbus::bluetooth::{Objects, state};
use locus_bar::providers::dbus::icons::{argb_to_rgba, find, from_pixmaps, pick};
use locus_bar::providers::dbus::mpris::Players;
use locus_bar::providers::dbus::{
    DbusAddresses, DbusCommand, DbusConfig, DbusThread, STOP_LIMIT, TrayConfig,
};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, interface};
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

/// The longest any step of these tests waits.
const STEP: Duration = Duration::from_secs(10);

/// Runs `future`, failing the test with `what` when it takes over [`STEP`].
fn bounded<F: Future>(what: &str, future: F) -> F::Output {
    zbus::block_on(async {
        let runtime = zruntime::SharedRuntime::current().unwrap();
        runtime
            .timeout(STEP, future)
            .await
            .unwrap_or_else(|_| panic!("timed out: {what}"))
    })
}

/// A private bus in a tempdir, killed on drop.
struct Daemon {
    child: Child,
    address: String,
    _dir: tempfile::TempDir,
}

impl Daemon {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let socket = dir.path().join("bus");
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
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|err| panic!("these tests need `dbus-daemon` (install dbus): {err}"));
        let deadline = Instant::now() + STEP;
        while UnixStream::connect(&socket).is_err() {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("dbus-daemon exited with {status}");
            }
            assert!(
                Instant::now() < deadline,
                "timed out: dbus-daemon listening"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            address: format!("unix:path={}", socket.display()),
            _dir: dir,
        }
    }

    fn builder(&self) -> zbus::connection::Builder<'static> {
        zbus::connection::Builder::address(self.address.as_str()).method_timeout(STEP)
    }

    fn connect(&self) -> Connection {
        bounded("connecting to the bus", self.builder().build()).unwrap()
    }

    fn owner(conn: &Connection, name: &str) -> Option<String> {
        bounded(&format!("the owner of {name}"), async {
            let dbus = zbus::fdo::DBusProxy::new(conn).await.unwrap();
            dbus.get_name_owner(name.try_into().unwrap())
                .await
                .ok()
                .map(|o| o.to_string())
        })
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The bar's D-Bus thread and what it sent.
struct Bar {
    thread: DbusThread,
    event_loop: EventLoop<'static, Vec<SystemUpdate>>,
    seen: Vec<SystemUpdate>,
}

impl Bar {
    fn start(daemon: &Daemon, config: DbusConfig) -> Self {
        let (sender, receiver) = channel();
        let event_loop: EventLoop<'static, Vec<SystemUpdate>> = EventLoop::try_new().unwrap();
        event_loop
            .handle()
            .insert_source(receiver, |event, (), updates| {
                if let Event::Msg(update) = event {
                    updates.push(update);
                }
            })
            .unwrap();
        let addresses = DbusAddresses {
            session: Some(daemon.address.clone()),
            system: Some(daemon.address.clone()),
        };
        Self {
            thread: DbusThread::spawn(addresses, config, sender).unwrap(),
            event_loop,
            seen: Vec::new(),
        }
    }

    /// The first update from now on that `pick` accepts.
    fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&SystemUpdate) -> Option<T>) -> T {
        let deadline = Instant::now() + STEP;
        loop {
            let mut fresh = Vec::new();
            self.event_loop
                .dispatch(Some(Duration::from_millis(20)), &mut fresh)
                .unwrap();
            for update in fresh {
                let found = pick(&update);
                self.seen.push(update);
                if let Some(found) = found {
                    return found;
                }
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}; saw {:#?}",
                self.seen
            );
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        let stopped = self.thread.stop(STEP);
        if !std::thread::panicking() {
            assert!(stopped, "the D-Bus thread did not stop within {STEP:?}");
        }
    }
}

fn path(p: &str) -> OwnedObjectPath {
    ObjectPath::try_from(p).unwrap().into()
}

struct FakeNm {
    primary: OwnedObjectPath,
}

#[interface(name = "org.freedesktop.NetworkManager")]
impl FakeNm {
    #[zbus(property)]
    fn primary_connection(&self) -> OwnedObjectPath {
        self.primary.clone()
    }
}

struct FakeActive {
    kind: String,
    id: String,
}

#[interface(name = "org.freedesktop.NetworkManager.Connection.Active")]
impl FakeActive {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        self.kind.clone()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        self.id.clone()
    }

    #[zbus(property)]
    fn devices(&self) -> Vec<OwnedObjectPath> {
        vec![path("/org/freedesktop/NetworkManager/Devices/1")]
    }
}

struct FakeWireless;

#[interface(name = "org.freedesktop.NetworkManager.Device.Wireless")]
impl FakeWireless {
    #[zbus(property)]
    fn active_access_point(&self) -> OwnedObjectPath {
        path("/org/freedesktop/NetworkManager/AccessPoint/1")
    }
}

struct FakeAp {
    strength: u8,
}

#[interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
impl FakeAp {
    #[zbus(property)]
    fn ssid(&self) -> Vec<u8> {
        b"home".to_vec()
    }

    #[zbus(property)]
    fn strength(&self) -> u8 {
        self.strength
    }
}

const ACTIVE: &str = "/org/freedesktop/NetworkManager/ActiveConnection/1";

fn fake_nm(daemon: &Daemon) -> Connection {
    bounded("serving NetworkManager", async {
        daemon
            .builder()
            .name("org.freedesktop.NetworkManager")
            .serve_at(
                "/org/freedesktop/NetworkManager",
                FakeNm {
                    primary: path(ACTIVE),
                },
            )
            .serve_at(
                ACTIVE,
                FakeActive {
                    kind: "802-11-wireless".into(),
                    id: "home".into(),
                },
            )
            .serve_at("/org/freedesktop/NetworkManager/Devices/1", FakeWireless)
            .serve_at(
                "/org/freedesktop/NetworkManager/AccessPoint/1",
                FakeAp { strength: 70 },
            )
            .build()
            .await
    })
    .unwrap()
}

fn network(update: &SystemUpdate) -> Option<Option<NetworkState>> {
    match update {
        SystemUpdate::Network(state) => Some(state.clone()),
        _ => None,
    }
}

#[test]
fn network_follows_network_manager() {
    let daemon = Daemon::start();
    let nm = fake_nm(&daemon);
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            network: true,
            ..DbusConfig::default()
        },
    );
    let wifi = NetworkState {
        kind: NetworkKind::Wifi,
        name: "home".into(),
        ssid: Some("home".into()),
        strength: Some(70),
    };
    assert_eq!(
        bar.wait("wifi", |u| network(u).filter(Option::is_some)),
        Some(wifi)
    );

    bounded("switching NetworkManager to ethernet", async {
        let iface = nm
            .object_server()
            .interface::<_, FakeActive>(ACTIVE)
            .await
            .unwrap();
        let mut active = iface.get_mut().await;
        active.kind = "802-3-ethernet".into();
        active.id = "Wired connection 1".into();
        active.id_changed(iface.signal_emitter()).await.unwrap();
    });
    let ethernet = bar.wait("ethernet", |u| {
        network(u)
            .flatten()
            .filter(|s| s.kind == NetworkKind::Ethernet)
    });
    assert_eq!(ethernet.name, "Wired connection 1");
    assert_eq!(ethernet.ssid, None);

    drop(nm);
    bar.wait("NetworkManager gone", |u| {
        network(u).filter(Option::is_none)
    });
}

#[test]
fn no_network_manager_hides_the_widget() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            network: true,
            ..DbusConfig::default()
        },
    );
    bar.wait("hidden", |u| network(u).filter(Option::is_none));
}

fn thread_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .map(|task| {
            let comm = task.unwrap().path().join("comm");
            std::fs::read_to_string(comm).unwrap().trim().to_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn the_dbus_thread_runs_its_buses_alone() {
    let daemon = Daemon::start();
    let before = thread_names();
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            network: true,
            mpris: Some(Vec::new()),
            ..tray_config()
        },
    );
    bar.wait("network hidden", |u| network(u).filter(Option::is_none));
    bar.wait("tray served", |u| tray(u).filter(Vec::is_empty));
    std::thread::sleep(Duration::from_millis(200));
    let mut expected = before;
    expected.push("locus-bar-dbus".to_owned());
    expected.sort();
    assert_eq!(thread_names(), expected);
}

struct FakeAdapter {
    powered: bool,
}

#[interface(name = "org.bluez.Adapter1")]
impl FakeAdapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.powered
    }
}

struct FakeDevice {
    alias: String,
    connected: bool,
}

#[interface(name = "org.bluez.Device1")]
impl FakeDevice {
    #[zbus(property)]
    fn alias(&self) -> String {
        self.alias.clone()
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        self.connected
    }
}

const HEADSET: &str = "/org/bluez/hci0/dev_00_11_22_33_44_55";

fn fake_bluez(daemon: &Daemon) -> Connection {
    bounded("serving BlueZ", async {
        daemon
            .builder()
            .name("org.bluez")
            .serve_at("/", zbus::fdo::ObjectManager)
            .serve_at("/org/bluez/hci0", FakeAdapter { powered: true })
            .serve_at(
                HEADSET,
                FakeDevice {
                    alias: "Headset".into(),
                    connected: true,
                },
            )
            .serve_at(
                "/org/bluez/hci0/dev_66_77_88_99_AA_BB",
                FakeDevice {
                    alias: "Phone".into(),
                    connected: false,
                },
            )
            .build()
            .await
    })
    .unwrap()
}

fn bluetooth(update: &SystemUpdate) -> Option<Option<BluetoothState>> {
    match update {
        SystemUpdate::Bluetooth(state) => Some(state.clone()),
        _ => None,
    }
}

#[test]
fn bluetooth_follows_bluez() {
    let daemon = Daemon::start();
    let bluez = fake_bluez(&daemon);
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            bluetooth: true,
            ..DbusConfig::default()
        },
    );
    assert_eq!(
        bar.wait("headset", |u| bluetooth(u).flatten()),
        BluetoothState {
            powered: true,
            devices: vec!["Headset".into()],
        }
    );

    bounded("disconnecting the headset", async {
        let iface = bluez
            .object_server()
            .interface::<_, FakeDevice>(HEADSET)
            .await
            .unwrap();
        let mut device = iface.get_mut().await;
        device.connected = false;
        device
            .connected_changed(iface.signal_emitter())
            .await
            .unwrap();
    });
    bar.wait("nothing connected", |u| {
        bluetooth(u).flatten().filter(|s| s.devices.is_empty())
    });

    bounded("removing the adapter", async {
        bluez
            .object_server()
            .remove::<FakeAdapter, _>("/org/bluez/hci0")
            .await
            .unwrap();
    });
    bar.wait("no adapter", |u| bluetooth(u).filter(Option::is_none));
}

#[test]
fn no_bluez_hides_the_widget() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            bluetooth: true,
            ..DbusConfig::default()
        },
    );
    bar.wait("hidden", |u| bluetooth(u).filter(Option::is_none));
}

fn props(pairs: &[(&str, Variant<'static>)]) -> HashMap<String, OwnedVariant> {
    pairs
        .iter()
        .map(|(k, v)| {
            (
                (*k).to_owned(),
                OwnedVariant::try_from(v.try_clone().unwrap()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn bluez_objects_parse_into_state() {
    let adapter = |powered: bool| {
        HashMap::from([(
            "org.bluez.Adapter1".to_owned(),
            props(&[("Powered", Variant::from(powered))]),
        )])
    };
    let device = |props_: HashMap<String, OwnedVariant>| {
        HashMap::from([("org.bluez.Device1".to_owned(), props_)])
    };
    let mut objects: Objects = HashMap::new();
    assert_eq!(state(&objects), None);
    objects.insert(path("/org/bluez/hci0"), adapter(false));
    objects.insert(path("/org/bluez/hci1"), adapter(true));
    objects.insert(
        path("/org/bluez/hci0/dev_1"),
        device(props(&[
            ("Connected", Variant::from(true)),
            ("Name", Variant::from("Zed")),
        ])),
    );
    objects.insert(
        path("/org/bluez/hci0/dev_2"),
        device(props(&[
            ("Connected", Variant::from(true)),
            ("Alias", Variant::from("")),
            ("Address", Variant::from("00:11")),
        ])),
    );
    objects.insert(
        path("/org/bluez/hci0/dev_3"),
        device(props(&[
            ("Connected", Variant::from(false)),
            ("Alias", Variant::from("Off")),
        ])),
    );
    assert_eq!(
        state(&objects),
        Some(BluetoothState {
            powered: true,
            devices: vec!["00:11".into(), "Zed".into()],
        })
    );
}

struct FakePlayer {
    status: String,
    title: String,
    calls: Arc<Mutex<Vec<String>>>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl FakePlayer {
    fn play_pause(&self) {
        self.calls.lock().unwrap().push("PlayPause".into());
    }

    fn next(&self) {
        self.calls.lock().unwrap().push("Next".into());
    }

    fn previous(&self) {
        self.calls.lock().unwrap().push("Previous".into());
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.status.clone()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        HashMap::from([
            (
                "xesam:title".to_owned(),
                OwnedVariant::try_from(Variant::from(self.title.clone())).unwrap(),
            ),
            (
                "xesam:artist".to_owned(),
                OwnedVariant::try_from(Variant::from(vec!["Artist".to_owned()])).unwrap(),
            ),
        ])
    }
}

fn player(daemon: &Daemon, name: &str, status: &str) -> (Connection, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let conn = bounded(&format!("serving player {name}"), async {
        daemon
            .builder()
            .name(format!("org.mpris.MediaPlayer2.{name}"))
            .serve_at(
                "/org/mpris/MediaPlayer2",
                FakePlayer {
                    status: status.into(),
                    title: name.into(),
                    calls: calls.clone(),
                },
            )
            .build()
            .await
    })
    .unwrap();
    (conn, calls)
}

fn set_status(conn: &Connection, status: &str) {
    bounded(&format!("announcing status {status}"), async {
        let iface = conn
            .object_server()
            .interface::<_, FakePlayer>("/org/mpris/MediaPlayer2")
            .await
            .unwrap();
        iface.get_mut().await.status = status.into();
        iface
            .get()
            .await
            .playback_status_changed(iface.signal_emitter())
            .await
            .unwrap();
    });
}

fn mpris(update: &SystemUpdate) -> Option<Option<MprisState>> {
    match update {
        SystemUpdate::Mpris(state) => Some(state.clone()),
        _ => None,
    }
}

fn shown_player(update: &SystemUpdate, name: &str, status: PlaybackStatus) -> Option<()> {
    mpris(update)
        .flatten()
        .filter(|s| s.name == name && s.status == status)
        .map(drop)
}

#[test]
fn the_player_that_starts_playing_is_shown() {
    let daemon = Daemon::start();
    let (one, one_calls) = player(&daemon, "one", "Paused");
    let (two, _) = player(&daemon, "two", "Paused");
    let (_ignored, _) = player(&daemon, "spotifyd.instance42", "Playing");
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            mpris: Some(vec!["spotifyd".into()]),
            ..DbusConfig::default()
        },
    );
    bar.wait("a paused player", |u| mpris(u).flatten().map(drop));
    set_status(&one, "Playing");
    bar.wait("one playing", |u| {
        shown_player(u, "one", PlaybackStatus::Playing)
    });
    set_status(&two, "Playing");
    let shown = bar.wait("two takes over", |u| {
        mpris(u)
            .flatten()
            .filter(|s| s.name == "two" && s.status == PlaybackStatus::Playing)
    });
    assert_eq!(shown.title.as_deref(), Some("two"));
    assert_eq!(shown.artist.as_deref(), Some("Artist"));
    assert_eq!(shown.player, "org.mpris.MediaPlayer2.two");
    assert!(
        bar.seen
            .iter()
            .filter_map(mpris)
            .flatten()
            .all(|s| s.name != "spotifyd"),
        "ignored"
    );

    bar.thread.send(DbusCommand::Mpris(MprisCommand {
        player: "org.mpris.MediaPlayer2.one".into(),
        action: MprisAction::PlayPause,
    }));
    bar.thread.send(DbusCommand::Mpris(MprisCommand {
        player: "org.mpris.MediaPlayer2.one".into(),
        action: MprisAction::Next,
    }));
    wait_calls(&one_calls, &["PlayPause", "Next"]);

    drop(two);
    bar.wait("one again", |u| {
        shown_player(u, "one", PlaybackStatus::Playing)
    });
}

fn wait_calls(calls: &Arc<Mutex<Vec<String>>>, expected: &[&str]) {
    let deadline = Instant::now() + STEP;
    loop {
        let got = calls.lock().unwrap().clone();
        if got == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "calls {got:?}, expected {expected:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn player_choice_is_pure() {
    let mut players = Players::default();
    players.add("org.mpris.MediaPlayer2.a", ":1.1");
    players.add("org.mpris.MediaPlayer2.b", ":1.2");
    assert_eq!(players.shown().unwrap().name, "b", "last to appear");
    players.update(
        "org.mpris.MediaPlayer2.a",
        PlaybackStatus::Playing,
        None,
        None,
    );
    assert_eq!(players.shown().unwrap().name, "a");
    players.update(
        "org.mpris.MediaPlayer2.a",
        PlaybackStatus::Paused,
        None,
        None,
    );
    assert_eq!(players.shown().unwrap().name, "a", "last to play");
    players.update(
        "org.mpris.MediaPlayer2.b",
        PlaybackStatus::Playing,
        None,
        None,
    );
    players.update(
        "org.mpris.MediaPlayer2.a",
        PlaybackStatus::Playing,
        None,
        None,
    );
    assert_eq!(players.shown().unwrap().name, "a", "most recent switch");
    players.update(
        "org.mpris.MediaPlayer2.a",
        PlaybackStatus::Playing,
        None,
        None,
    );
    assert_eq!(players.shown().unwrap().name, "a");
    players.remove("org.mpris.MediaPlayer2.a");
    assert_eq!(players.shown().unwrap().name, "b");
    assert_eq!(players.by_unique(":1.2"), ["org.mpris.MediaPlayer2.b"]);
}

struct FakeItem {
    status: String,
    calls: Arc<Mutex<Vec<String>>>,
}

/// A 2×2 icon: opaque red, half-transparent green, transparent, white.
fn pixmap() -> Vec<(i32, i32, Vec<u8>)> {
    vec![
        (1, 1, vec![255, 0, 0, 255]),
        (
            2,
            2,
            vec![
                255, 255, 0, 0, //
                128, 0, 255, 0, //
                0, 9, 9, 9, //
                255, 255, 255, 255,
            ],
        ),
    ]
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl FakeItem {
    fn activate(&self, x: i32, y: i32) {
        self.calls.lock().unwrap().push(format!("Activate {x} {y}"));
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("SecondaryActivate {x} {y}"));
    }

    fn context_menu(&self, x: i32, y: i32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("ContextMenu {x} {y}"));
    }

    fn scroll(&self, delta: i32, orientation: String) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("Scroll {delta} {orientation}"));
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "fake".into()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "Fake".into()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        self.status.clone()
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        pixmap()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        path(MENU_PATH)
    }

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

const MENU_PATH: &str = "/MenuBar";

/// A `com.canonical.dbusmenu` with one toggle, a separator and a submenu.
struct FakeMenu {
    first: String,
    calls: Arc<Mutex<Vec<String>>>,
}

fn node(
    id: i32,
    props: Vec<(&str, Variant<'static>)>,
    children: Vec<OwnedVariant>,
) -> OwnedVariant {
    OwnedVariant::try_from(Variant::from(raw_node(id, props, children))).unwrap()
}

type RawNode = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

fn raw_node(id: i32, props: Vec<(&str, Variant<'static>)>, children: Vec<OwnedVariant>) -> RawNode {
    let props = props
        .into_iter()
        .map(|(k, v)| (k.to_owned(), OwnedVariant::try_from(v).unwrap()))
        .collect();
    (id, props, children)
}

/// A layout like nm-applet's: mnemonics, a checkmark, a radio, a
/// separator, a disabled and a hidden item, a submenu.
fn recorded(first: &str) -> RawNode {
    raw_node(
        0,
        vec![("children-display", Variant::from("submenu"))],
        vec![
            node(
                1,
                vec![
                    ("label", Variant::from(first.to_owned())),
                    ("toggle-type", Variant::from("checkmark")),
                    ("toggle-state", Variant::from(1i32)),
                ],
                vec![],
            ),
            node(
                2,
                vec![
                    ("label", Variant::from("Wired")),
                    ("toggle-type", Variant::from("radio")),
                    ("toggle-state", Variant::from(0i32)),
                ],
                vec![],
            ),
            node(3, vec![("type", Variant::from("separator"))], vec![]),
            node(
                4,
                vec![
                    ("label", Variant::from("VPN")),
                    ("enabled", Variant::from(false)),
                ],
                vec![],
            ),
            node(
                5,
                vec![
                    ("label", Variant::from("Hidden")),
                    ("visible", Variant::from(false)),
                ],
                vec![],
            ),
            node(
                6,
                vec![
                    ("label", Variant::from("_Connections")),
                    ("children-display", Variant::from("submenu")),
                ],
                vec![node(7, vec![("label", Variant::from("Edit__me"))], vec![])],
            ),
        ],
    )
}

#[interface(name = "com.canonical.dbusmenu")]
#[allow(
    clippy::used_underscore_binding,
    reason = "zbus reads the ignored arguments"
)]
impl FakeMenu {
    fn get_layout(&self, _parent: i32, _depth: i32, _props: Vec<String>) -> (u32, RawNode) {
        (1, recorded(&self.first))
    }

    fn about_to_show(&self, id: i32) -> bool {
        self.calls.lock().unwrap().push(format!("AboutToShow {id}"));
        false
    }

    fn event(&self, id: i32, event: String, _data: OwnedVariant, _timestamp: u32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("Event {id} {event}"));
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

fn item(daemon: &Daemon, name: &str) -> (Connection, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let conn = bounded(&format!("registering item {name}"), async {
        let conn = daemon
            .builder()
            .name(name)
            .serve_at(
                "/StatusNotifierItem",
                FakeItem {
                    status: "Active".into(),
                    calls: calls.clone(),
                },
            )
            .serve_at(
                MENU_PATH,
                FakeMenu {
                    first: "_Enable Wi-Fi".into(),
                    calls: calls.clone(),
                },
            )
            .build()
            .await?;
        conn.call_method(
            Some("org.kde.StatusNotifierWatcher"),
            "/StatusNotifierWatcher",
            Some("org.kde.StatusNotifierWatcher"),
            "RegisterStatusNotifierItem",
            &(name,),
        )
        .await?;
        zbus::Result::Ok(conn)
    })
    .unwrap();
    (conn, calls)
}

fn tray(update: &SystemUpdate) -> Option<Vec<TrayItem>> {
    match update {
        SystemUpdate::Tray(items) => Some(items.clone()),
        _ => None,
    }
}

fn tray_config() -> DbusConfig {
    DbusConfig {
        tray: Some(TrayConfig {
            icon_theme: "hicolor".into(),
            icon_size: 2,
        }),
        ..DbusConfig::default()
    }
}

fn wait_owner(daemon: &Daemon, name: &str) -> String {
    let conn = daemon.connect();
    let deadline = Instant::now() + STEP;
    loop {
        if let Some(owner) = Daemon::owner(&conn, name) {
            return owner;
        }
        assert!(Instant::now() < deadline, "nobody owns {name}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_bar_serves_the_watcher_and_shows_items() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(&daemon, tray_config());
    wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    let name = "org.kde.StatusNotifierItem-4242-1";
    let (conn, calls) = item(&daemon, name);
    let items = bar.wait("an item", |u| tray(u).filter(|i| !i.is_empty()));
    assert_eq!(items.len(), 1);
    let id = format!("{name}/StatusNotifierItem");
    assert_eq!(items[0].id, id);
    assert_eq!(items[0].title, "Fake");
    assert_eq!(items[0].status, TrayStatus::Active);
    let icon = items[0].icon.clone().unwrap();
    assert_eq!((icon.width, icon.height), (2, 2));
    assert_eq!(&icon.rgba[..8], &[255, 0, 0, 255, 0, 128, 0, 128]);

    bounded("announcing NeedsAttention", async {
        let iface = conn
            .object_server()
            .interface::<_, FakeItem>("/StatusNotifierItem")
            .await
            .unwrap();
        iface.get_mut().await.status = "NeedsAttention".into();
        FakeItem::new_status(iface.signal_emitter(), "NeedsAttention")
            .await
            .unwrap();
    });
    bar.wait("attention", |u| {
        tray(u).filter(|i| {
            i.first()
                .is_some_and(|i| i.status == TrayStatus::NeedsAttention)
        })
    });

    for action in [
        TrayAction::Activate,
        TrayAction::SecondaryActivate,
        TrayAction::ContextMenu { x: 10, y: 28 },
        TrayAction::Scroll(-2),
    ] {
        bar.thread.send(DbusCommand::Tray(TrayCommand {
            item: id.clone(),
            action,
        }));
    }
    wait_calls(
        &calls,
        &[
            "Activate 0 0",
            "SecondaryActivate 0 0",
            "ContextMenu 10 28",
            "Scroll -2 vertical",
        ],
    );

    drop(conn);
    bar.wait("item gone", |u| tray(u).filter(Vec::is_empty));
}

/// A peer that registers tray item `/Silent` with the watcher over a raw
/// socket and then stops reading it, so calls to it are never answered.
struct Silent {
    stream: UnixStream,
}

impl Silent {
    fn register(daemon: &Daemon) -> Self {
        let socket = daemon
            .address
            .split(',')
            .find_map(|part| part.strip_prefix("unix:path="))
            .unwrap();
        let mut stream = UnixStream::connect(socket).unwrap();
        stream.set_read_timeout(Some(STEP)).unwrap();
        let uid = std::fs::metadata("/proc/self").unwrap().uid();
        let hex = uid.to_string().bytes().fold(String::new(), |mut hex, b| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{b:02x}");
            hex
        });
        stream
            .write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())
            .unwrap();
        let mut reply = Vec::new();
        while !reply.ends_with(b"\r\n") {
            let mut byte = [0];
            stream
                .read_exact(&mut byte)
                .expect("timed out: authenticating the silent peer");
            reply.push(byte[0]);
        }
        assert!(
            reply.starts_with(b"OK "),
            "{}",
            String::from_utf8_lossy(&reply)
        );
        stream.write_all(b"BEGIN\r\n").unwrap();
        let hello = zbus::Message::method_call("/org/freedesktop/DBus", "Hello")
            .destination("org.freedesktop.DBus")
            .interface("org.freedesktop.DBus")
            .serial(1.try_into().unwrap())
            .build(&())
            .unwrap();
        let register =
            zbus::Message::method_call("/StatusNotifierWatcher", "RegisterStatusNotifierItem")
                .destination("org.kde.StatusNotifierWatcher")
                .interface("org.kde.StatusNotifierWatcher")
                .serial(2.try_into().unwrap())
                .build(&("/Silent",))
                .unwrap();
        stream.write_all(hello.data().bytes()).unwrap();
        stream.write_all(register.data().bytes()).unwrap();
        Self { stream }
    }

    /// Reads until a message naming `member` arrives, then reads no more.
    fn wait_for(&mut self, member: &str) {
        let mut seen = Vec::new();
        while !seen.windows(member.len()).any(|w| w == member.as_bytes()) {
            let mut chunk = [0; 4096];
            let n = self
                .stream
                .read(&mut chunk)
                .unwrap_or_else(|err| panic!("timed out: the bar calling {member}: {err}"));
            assert!(n > 0, "the bus closed the silent peer");
            seen.extend_from_slice(&chunk[..n]);
        }
    }
}

#[test]
fn a_silent_tray_item_does_not_keep_the_thread_from_stopping() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(&daemon, tray_config());
    wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    let mut silent = Silent::register(&daemon);
    silent.wait_for("GetAll");
    let started = Instant::now();
    assert!(bar.thread.stop(STOP_LIMIT), "stuck on the silent item");
    assert!(started.elapsed() < STOP_LIMIT);
    drop(silent);
}

#[test]
fn a_silent_tray_item_does_not_stall_the_tray() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(&daemon, tray_config());
    wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    let mut silent = Silent::register(&daemon);
    silent.wait_for("GetAll");
    let (_conn, _) = item(&daemon, "org.kde.StatusNotifierItem-4245-1");
    let items = bar.wait("the item after the silent one", |u| {
        tray(u).filter(|i| !i.is_empty())
    });
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Fake");
    drop(silent);
}

#[test]
fn the_dbus_thread_stops_with_every_service_running() {
    let daemon = Daemon::start();
    let _nm = fake_nm(&daemon);
    let _bluez = fake_bluez(&daemon);
    let (_player, _) = player(&daemon, "one", "Playing");
    let mut bar = Bar::start(
        &daemon,
        DbusConfig {
            network: true,
            bluetooth: true,
            mpris: Some(Vec::new()),
            ..tray_config()
        },
    );
    wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    let (_item, _) = item(&daemon, "org.kde.StatusNotifierItem-4246-1");
    let mut missing = vec!["network", "bluetooth", "mpris", "tray"];
    bar.wait("every service", |u| {
        let shown = match u {
            SystemUpdate::Network(Some(_)) => "network",
            SystemUpdate::Bluetooth(Some(_)) => "bluetooth",
            SystemUpdate::Mpris(Some(_)) => "mpris",
            SystemUpdate::Tray(items) if !items.is_empty() => "tray",
            _ => return None,
        };
        missing.retain(|m| *m != shown);
        missing.is_empty().then_some(())
    });
    let started = Instant::now();
    assert!(bar.thread.stop(STEP), "still running after {STEP:?}");
    assert!(
        started.elapsed() < STOP_LIMIT,
        "took {:?}",
        started.elapsed()
    );
}

struct FakeWatcher {
    items: Vec<String>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl FakeWatcher {
    fn register_status_notifier_host(&self, service: String) {
        drop(service);
    }

    fn register_status_notifier_item(&self, service: String) {
        drop(service);
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.clone()
    }
}

#[test]
fn a_running_watcher_is_used_instead_of_claimed() {
    let daemon = Daemon::start();
    let name = "org.kde.StatusNotifierItem-77-1";
    let watcher = bounded("serving a watcher", async {
        daemon
            .builder()
            .name("org.kde.StatusNotifierWatcher")
            .serve_at(
                "/StatusNotifierWatcher",
                FakeWatcher {
                    items: vec![format!("{name}/StatusNotifierItem")],
                },
            )
            .build()
            .await
    })
    .unwrap();
    let (_item, _) = item(&daemon, name);
    let mut bar = Bar::start(&daemon, tray_config());
    let items = bar.wait("the listed item", |u| tray(u).filter(|i| !i.is_empty()));
    assert_eq!(items[0].title, "Fake");
    let owner = wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    assert_eq!(Some(owner), watcher.unique_name().map(ToString::to_string));
}

#[test]
fn icons_convert_and_resolve() {
    assert_eq!(
        argb_to_rgba(&[128, 255, 0, 0, 0, 1, 2, 3]),
        [128, 0, 0, 128, 0, 0, 0, 0]
    );
    let pixmaps = vec![
        (16, 16, vec![0; 16 * 16 * 4]),
        (32, 32, vec![0; 32 * 32 * 4]),
        (64, 64, vec![0; 64 * 64 * 4]),
        (24, 24, vec![0; 3]),
    ];
    let side = |size| pick(&pixmaps, size).map(|p| p.0);
    assert_eq!(side(16), Some(16));
    assert_eq!(side(20), Some(32));
    assert_eq!(side(100), Some(64));
    assert_eq!(side(1), Some(16));
    assert_eq!(pick(&[], 16), None);
    assert!(
        from_pixmaps(&pixmaps[3..], 16).is_none(),
        "data of the wrong size"
    );

    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("hicolor/22x22/apps");
    std::fs::create_dir_all(&nested).unwrap();
    let mut png = tiny_skia::Pixmap::new(22, 22).unwrap();
    png.fill(tiny_skia::Color::from_rgba8(0, 128, 255, 255));
    png.save_png(nested.join("fake-icon.png")).unwrap();
    let found = find("fake-icon", "hicolor", Some(dir.path()), 22).unwrap();
    assert_eq!(found, nested.join("fake-icon.png"));
    let icon = locus_bar::providers::dbus::icons::load(&found, 22).unwrap();
    assert_eq!((icon.width, icon.height), (22, 22));
    assert_eq!(&icon.rgba[..4], &[0, 128, 255, 255]);
    let svg = dir.path().join("vector.svg");
    std::fs::write(
        &svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##,
    )
    .unwrap();
    let icon = locus_bar::providers::dbus::icons::load(&svg, 20).unwrap();
    assert_eq!((icon.width, icon.height), (20, 20));
    assert_eq!(&icon.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(
        find("no-such-icon-anywhere", "hicolor", Some(dir.path()), 22),
        None
    );
}

#[test]
fn a_missing_icon_falls_back_to_the_title_initial() {
    use locus_bar::providers::dbus::tray::{ItemProps, Tray};
    let mut tray = Tray::new("hicolor".into());
    tray.upsert(
        "x/StatusNotifierItem",
        ":1.1",
        ItemProps {
            title: "Keepass".into(),
            icon_name: "no-such-icon-anywhere".into(),
            ..ItemProps::default()
        },
        16,
    );
    let items = tray.snapshot();
    assert_eq!(items[0].icon, None, "the widget draws the title's initial");
    assert_eq!(items[0].title, "Keepass");
}

#[test]
fn layout_parsing_from_a_recorded_reply() {
    let menu = locus_bar::providers::dbus::menu::menu(recorded("_Enable Wi-Fi"));
    let labels: Vec<&str> = menu.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Enable Wi-Fi", "Wired", "", "VPN", "Hidden", "Connections"]
    );
    assert_eq!(menu.items[0].toggle, Toggle::Check(true));
    assert_eq!(menu.items[1].toggle, Toggle::Radio(false));
    assert!(menu.items[2].separator);
    assert!(!menu.items[3].enabled);
    assert!(!menu.items[4].visible);
    assert_eq!(menu.items[5].children[0].label, "Edit_me");
    assert_eq!(menu.items[5].children[0].id, 7);
    assert!(menu.items[5].selectable() && !menu.items[2].selectable());
}

fn menu_update(update: &SystemUpdate) -> Option<Option<OpenMenu>> {
    match update {
        SystemUpdate::Menu(menu) => Some(menu.clone()),
        _ => None,
    }
}

#[test]
fn tray_menus_open_click_and_follow_layout_changes() {
    let daemon = Daemon::start();
    let mut bar = Bar::start(&daemon, tray_config());
    wait_owner(&daemon, "org.kde.StatusNotifierWatcher");
    let name = "org.kde.StatusNotifierItem-4243-1";
    let (conn, calls) = item(&daemon, name);
    let items = bar.wait("an item", |u| tray(u).filter(|i| !i.is_empty()));
    assert_eq!(items[0].menu.as_deref(), Some(MENU_PATH));
    let id = items[0].id.clone();

    bar.thread.send(DbusCommand::OpenMenu {
        item: id.clone(),
        path: MENU_PATH.into(),
    });
    let open = bar.wait("the menu", |u| menu_update(u).flatten());
    assert_eq!(open.item, id);
    assert_eq!(open.menu.items[0].label, "Enable Wi-Fi");
    wait_calls(&calls, &["AboutToShow 0"]);

    bar.thread.send(DbusCommand::MenuClicked {
        item: id.clone(),
        path: MENU_PATH.into(),
        id: 2,
    });
    wait_calls(&calls, &["AboutToShow 0", "Event 2 clicked"]);

    bounded("announcing a new menu layout", async {
        let iface = conn
            .object_server()
            .interface::<_, FakeMenu>(MENU_PATH)
            .await
            .unwrap();
        iface.get_mut().await.first = "Disable Wi-Fi".into();
        FakeMenu::layout_updated(iface.signal_emitter(), 2, 0)
            .await
            .unwrap();
    });
    let reread = bar.wait("the re-read menu", |u| {
        menu_update(u)
            .flatten()
            .filter(|m| m.menu.items[0].label == "Disable Wi-Fi")
    });
    assert_eq!(reread.item, id);

    bar.thread.send(DbusCommand::CloseMenu);
    bar.wait("the menu closed", |u| {
        menu_update(u).filter(Option::is_none)
    });
}

/// The `locus-bar` binary on a headless compositor, its session bus the
/// private daemon: a right click on a tray item with a `dbusmenu` opens
/// the menu as a popup of the bar, the keyboard picks an entry.
#[test]
#[allow(clippy::too_many_lines, reason = "one end-to-end scenario")]
fn tray_menu_opens_on_the_bar_and_keys_choose() {
    use locus_compositor::ShellLevel;
    use locus_compositor::{
        BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec,
    };
    use locus_config::{BarConfig, Config, KeyboardConfig, WidgetConfig};

    const FONT: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fonts/JetBrainsMono-Regular.ttf"
    );
    const BTN_RIGHT: u32 = 0x111;
    const KEY_DOWN: u32 = 108;
    const KEY_ENTER: u32 = 28;

    let daemon = Daemon::start();
    let dir = tempfile::tempdir().unwrap();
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
        .keyboard(KeyboardConfig {
            layout: "us".into(),
            ..KeyboardConfig::default()
        })
        .bar(BarConfig {
            left: vec![WidgetConfig::Workspaces(
                locus_config::WorkspacesOptions::default(),
            )],
            center: Vec::new(),
            right: vec![WidgetConfig::Tray(locus_config::TrayOptions::default())],
            ..BarConfig::default()
        })
        .build();
    let mut comp = Compositor::new(
        config.clone().validate().unwrap(),
        BackendChoice::Headless(HeadlessSpec {
            outputs: vec![OutputSpec::new("HDMI-A-1", 1280, 720)],
            socket: SocketSpec::Path(wayland.clone()),
            ipc: IpcSpec::Path(ipc.clone()),
            bar: ClientSpec::Disabled,
            ..HeadlessSpec::default()
        }),
    )
    .unwrap();
    let handoff =
        locus_bar::BarHandoff::new(&config.validate().unwrap(), locus_ipc::PROTOCOL_VERSION);
    let mut bar = std::process::Command::new(env!("CARGO_BIN_EXE_locus-bar"))
        .env("WAYLAND_DISPLAY", &wayland)
        .env("LOCUS_SOCKET", &ipc)
        .env("LOCUS_BAR_FONTS", FONT)
        .env("LOCUS_LOG", "warn")
        .env("DBUS_SESSION_BUS_ADDRESS", &daemon.address)
        .env_remove("WAYLAND_SOCKET")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut stdin = bar.stdin.take().unwrap();
        stdin
            .write_all(&serde_json::to_vec(&handoff).unwrap())
            .unwrap();
    }
    let mut wait =
        |comp: &mut Compositor, what: &str, done: &mut dyn FnMut(&mut Compositor) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !done(comp) {
                if let Ok(Some(status)) = bar.try_wait() {
                    panic!("locus-bar exited with {status} while waiting for {what}");
                }
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                comp.dispatch(Duration::from_millis(10)).unwrap();
            }
        };

    wait(&mut comp, "the bar", &mut |c| {
        c.frame("HDMI-A-1").is_some_and(|l| {
            l.iter()
                .any(|l| matches!(l, locus_compositor::Layer::Shell { .. }))
        })
    });
    let watcher = daemon.connect();
    wait(&mut comp, "the bar's tray watcher", &mut |_| {
        Daemon::owner(&watcher, "org.kde.StatusNotifierWatcher").is_some()
    });
    let name = "org.kde.StatusNotifierItem-4244-1";
    let (_conn, calls) = item(&daemon, name);

    let fonts = locus_bar::engine::text::Text::from_fonts([std::fs::read(FONT).unwrap()]);
    let mut engine = locus_bar::engine::Engine::new(handoff.clone(), fonts).unwrap();
    let system = locus_bar::model::SystemState {
        tray: vec![TrayItem {
            id: format!("{name}/StatusNotifierItem"),
            title: "Fake".into(),
            status: TrayStatus::Active,
            icon: None,
            item_is_menu: false,
            menu: Some(MENU_PATH.into()),
        }],
        ..locus_bar::model::SystemState::default()
    };
    let output = locus_bar::OutputView::default();
    let view = locus_bar::model::View {
        output: &output,
        system: &system,
    };
    let span = engine.place(view, 1280.0, 1.0).right[0].unwrap();
    let x = f64::from(span.x + span.width / 2.0);

    let opened = |c: &mut Compositor| {
        c.shell_popups("HDMI-A-1")
            .iter()
            .any(|(_, _, level)| *level == ShellLevel::Top)
    };
    let mut clicked = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    wait(&mut comp, "the menu open", &mut |c| {
        if opened(c) {
            return true;
        }
        if clicked.elapsed() >= Duration::from_millis(500) {
            clicked = Instant::now();
            c.pointer_move("HDMI-A-1", x, 14.0);
            c.pointer_button(BTN_RIGHT, true);
            c.pointer_button(BTN_RIGHT, false);
        }
        false
    });
    let popups = comp.shell_popups("HDMI-A-1");
    let (_, (px, py), _) = popups[0];
    assert!(py >= 28.0, "under the bar: {px},{py}");
    assert!(calls.lock().unwrap().iter().any(|c| c == "AboutToShow 0"));

    for key in [KEY_DOWN, KEY_ENTER] {
        comp.key(key, true);
        comp.key(key, false);
    }
    wait(&mut comp, "the entry chosen", &mut |_| {
        calls.lock().unwrap().iter().any(|c| c == "Event 1 clicked")
    });
    wait(&mut comp, "the menu closed", &mut |c| !opened(c));
    let _ = bar.kill();
    let _ = bar.wait();
}
