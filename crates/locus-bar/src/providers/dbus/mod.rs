//! Network, Bluetooth, MPRIS and the tray over D-Bus, on one thread of
//! their own.
//!
//! The thread runs zbus's own runtime (zruntime) under `zbus::block_on`,
//! so the connections, their I/O and the timers all run on it, with the
//! services as local tasks of an executor inside that call. State
//! goes to the bar's loop as [`SystemUpdate`]s over a calloop channel;
//! clicks come back as [`DbusCommand`]s. A bus that cannot be reached
//! hides its widgets (warned about once) and is retried every 30 s.
//! Every call the bar makes gives up after 25 s, and the bar's exit waits
//! at most 2 s for the thread.

pub mod bluetooth;
pub mod icons;
pub mod menu;
pub mod mpris;
pub mod network;
pub mod tray;

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_executor::{LocalExecutor, Task};
use futures_lite::future;
use tracing::{debug, warn};
use zbus::Connection;
use zruntime::SharedRuntime;

use crate::engine::{MprisCommand, TrayCommand};
use crate::model::SystemUpdate;

/// How long a bus that could not be reached waits for the next try.
pub const RETRY: Duration = Duration::from_secs(30);

/// How long a call on the bar's connections waits for its reply: the
/// reference implementation's default.
pub const METHOD_TIMEOUT: Duration = Duration::from_secs(25);

/// How long dropping a [`DbusThread`] waits for the thread.
pub const STOP_LIMIT: Duration = Duration::from_secs(2);

const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// Where the buses are; `None` when unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DbusAddresses {
    pub session: Option<String>,
    pub system: Option<String>,
}

impl DbusAddresses {
    /// `DBUS_SESSION_BUS_ADDRESS`, and `DBUS_SYSTEM_BUS_ADDRESS` or the
    /// standard system socket.
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let get = |name| {
            var(name)
                .and_then(|v| v.into_string().ok())
                .filter(|v| !v.is_empty())
        };
        Self {
            session: get("DBUS_SESSION_BUS_ADDRESS"),
            system: get("DBUS_SYSTEM_BUS_ADDRESS").or_else(|| Some(SYSTEM_BUS.to_owned())),
        }
    }
}

/// Which services to run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DbusConfig {
    pub network: bool,
    pub bluetooth: bool,
    /// MPRIS, with the players to ignore.
    pub mpris: Option<Vec<String>>,
    pub tray: Option<TrayConfig>,
}

impl DbusConfig {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.network && !self.bluetooth && self.mpris.is_none() && self.tray.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayConfig {
    pub icon_theme: String,
    /// Physical pixels.
    pub icon_size: u32,
}

/// What the bar asks of the D-Bus thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbusCommand {
    Mpris(MprisCommand),
    Tray(TrayCommand),
    /// Reads tray item `item`'s menu at `path` and keeps it current
    /// until [`DbusCommand::CloseMenu`].
    OpenMenu {
        item: String,
        path: String,
    },
    /// Item `id` of the open menu was chosen.
    MenuClicked {
        item: String,
        path: String,
        id: i32,
    },
    CloseMenu,
    /// Physical pixels of tray icons from now on.
    IconSize(u32),
}

enum Message {
    Command(DbusCommand),
    Stop,
}

/// The running thread; dropping it stops it, waiting at most
/// [`STOP_LIMIT`].
#[derive(Debug)]
pub struct DbusThread {
    commands: async_channel::Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Command(c) => c.fmt(f),
            Self::Stop => f.write_str("Stop"),
        }
    }
}

impl DbusThread {
    /// Starts the services `config` names.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub fn spawn(
        addresses: DbusAddresses,
        config: DbusConfig,
        updates: calloop::channel::Sender<SystemUpdate>,
    ) -> std::io::Result<Self> {
        let (commands, receiver) = async_channel::unbounded();
        let thread = std::thread::Builder::new()
            .name("locus-bar-dbus".into())
            .spawn(move || run(&addresses, &config, updates, &receiver))?;
        Ok(Self {
            commands,
            thread: Some(thread),
        })
    }

    pub fn send(&self, command: DbusCommand) {
        if self.commands.try_send(Message::Command(command)).is_err() {
            debug!("D-Bus thread gone; command dropped");
        }
    }

    /// Asks the thread to stop and waits up to `limit` for it; `false`
    /// when it is still running, which leaves it to end with the process.
    pub fn stop(&mut self, limit: Duration) -> bool {
        let _ = self.commands.try_send(Message::Stop);
        let Some(thread) = self.thread.take() else {
            return true;
        };
        let deadline = Instant::now() + limit;
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                self.thread = Some(thread);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.join().is_err() {
            warn!("the D-Bus thread panicked");
        }
        true
    }
}

impl Drop for DbusThread {
    fn drop(&mut self) {
        if !self.stop(STOP_LIMIT) {
            warn!("the D-Bus thread did not stop within 2 s; leaving it to end with the bar");
        }
    }
}

/// What every service on the thread shares.
pub(crate) struct Ctx {
    pub(crate) executor: Rc<LocalExecutor<'static>>,
    runtime: SharedRuntime,
    updates: calloop::channel::Sender<SystemUpdate>,
    /// The session bus while connected, for commands.
    pub(crate) session: RefCell<Option<Connection>>,
    pub(crate) tray: RefCell<tray::Tray>,
    pub(crate) icon_size: Cell<u32>,
    /// Follows the open tray menu; dropping it stops.
    menu: RefCell<Option<Task<()>>>,
}

impl Ctx {
    pub(crate) fn send(&self, update: SystemUpdate) {
        if self.updates.send(update).is_err() {
            debug!("bar loop gone; update dropped");
        }
    }

    pub(crate) async fn sleep(&self, duration: Duration) {
        self.runtime.sleep(duration).await;
    }
}

/// Logs a bus failure once per outage.
pub(crate) fn report(warned: &mut bool, what: &str, err: &dyn std::fmt::Display) {
    if std::mem::replace(warned, true) {
        debug!(%err, "{what}");
    } else {
        warn!(%err, "{what}; its widgets are hidden, retrying every 30 s");
    }
}

fn run(
    addresses: &DbusAddresses,
    config: &DbusConfig,
    updates: calloop::channel::Sender<SystemUpdate>,
    commands: &async_channel::Receiver<Message>,
) {
    zbus::block_on(async {
        let runtime = match SharedRuntime::current() {
            Ok(runtime) => runtime,
            Err(err) => {
                warn!(%err, "no D-Bus runtime; network, Bluetooth, MPRIS and tray are hidden");
                return;
            }
        };
        let executor = Rc::new(LocalExecutor::new());
        let icon_size = config.tray.as_ref().map_or(16, |t| t.icon_size);
        let theme = config
            .tray
            .as_ref()
            .map_or_else(|| "hicolor".to_owned(), |t| t.icon_theme.clone());
        let ctx = Rc::new(Ctx {
            executor: executor.clone(),
            runtime,
            updates,
            session: RefCell::new(None),
            tray: RefCell::new(tray::Tray::new(theme)),
            icon_size: Cell::new(icon_size),
            menu: RefCell::new(None),
        });
        let mut tasks = Vec::new();
        if config.network || config.bluetooth {
            tasks.push(executor.spawn(system(
                ctx.clone(),
                addresses.system.clone(),
                config.network,
                config.bluetooth,
            )));
        }
        if config.mpris.is_some() || config.tray.is_some() {
            tasks.push(executor.spawn(session(
                ctx.clone(),
                addresses.session.clone(),
                config.mpris.clone(),
                config.tray.is_some(),
            )));
        }
        executor
            .run(async {
                while let Ok(Message::Command(command)) = commands.recv().await {
                    handle(&ctx, command);
                }
            })
            .await;
        drop(tasks);
    });
    debug!("D-Bus thread stopped");
}

fn handle(ctx: &Rc<Ctx>, command: DbusCommand) {
    match command {
        DbusCommand::IconSize(size) => {
            if ctx.icon_size.replace(size) != size {
                let items = ctx.tray.borrow_mut().resize(size);
                ctx.send(SystemUpdate::Tray(items));
            }
        }
        DbusCommand::Mpris(command) => {
            let Some(conn) = ctx.session.borrow().clone() else {
                return;
            };
            ctx.executor
                .spawn(async move {
                    if let Err(err) = mpris::command(&conn, &command).await {
                        debug!(%err, player = command.player, "MPRIS command");
                    }
                })
                .detach();
        }
        DbusCommand::OpenMenu { item, path } => {
            let Some(conn) = ctx.session.borrow().clone() else {
                ctx.send(SystemUpdate::Menu(None));
                return;
            };
            let follower = ctx.clone();
            let task = ctx.executor.spawn(async move {
                menu::follow(&follower, &conn, item, path).await;
            });
            ctx.menu.replace(Some(task));
        }
        DbusCommand::MenuClicked { item, path, id } => {
            let Some(conn) = ctx.session.borrow().clone() else {
                return;
            };
            let (bus, _) = tray::split_id(&item);
            ctx.executor
                .spawn(async move {
                    if let Err(err) = menu::click(&conn, &bus, &path, id).await {
                        debug!(%err, item, id, "menu click");
                    }
                })
                .detach();
        }
        DbusCommand::CloseMenu => {
            ctx.menu.replace(None);
            ctx.send(SystemUpdate::Menu(None));
        }
        DbusCommand::Tray(command) => {
            let Some(conn) = ctx.session.borrow().clone() else {
                return;
            };
            ctx.executor
                .spawn(async move {
                    if let Err(err) = tray::command(&conn, &command).await {
                        debug!(%err, item = command.item, "tray command");
                    }
                })
                .detach();
        }
    }
}

/// The system bus: `NetworkManager` and `BlueZ` share one connection.
async fn system(ctx: Rc<Ctx>, address: Option<String>, network: bool, bluetooth: bool) {
    let mut warned = false;
    loop {
        let conn = match &address {
            Some(address) => connect(address).await,
            None => Err(zbus::Error::Address("no system bus address".into())),
        };
        match conn {
            Ok(conn) => {
                warned = false;
                let networks = async {
                    if network {
                        network::watch(&ctx, &conn).await
                    } else {
                        future::pending().await
                    }
                };
                let devices = async {
                    if bluetooth {
                        bluetooth::watch(&ctx, &conn).await
                    } else {
                        future::pending().await
                    }
                };
                let err = future::or(networks, devices)
                    .await
                    .err()
                    .unwrap_or_else(|| {
                        zbus::Error::Failure("the system bus connection closed".into())
                    });
                report(&mut warned, "system bus", &err);
            }
            Err(err) => report(&mut warned, "system bus not reachable", &err),
        }
        if network {
            ctx.send(SystemUpdate::Network(None));
        }
        if bluetooth {
            ctx.send(SystemUpdate::Bluetooth(None));
        }
        ctx.sleep(RETRY).await;
    }
}

/// The session bus: MPRIS and the tray share one connection.
async fn session(ctx: Rc<Ctx>, address: Option<String>, mpris: Option<Vec<String>>, tray: bool) {
    let mut warned = false;
    loop {
        let conn = match &address {
            Some(address) => connect(address).await,
            None => Err(zbus::Error::Address(
                "DBUS_SESSION_BUS_ADDRESS is unset".into(),
            )),
        };
        match conn {
            Ok(conn) => {
                warned = false;
                *ctx.session.borrow_mut() = Some(conn.clone());
                let players = async {
                    match &mpris {
                        Some(ignore) => mpris::run(&ctx, &conn, ignore).await,
                        None => future::pending().await,
                    }
                };
                let items = async {
                    if tray {
                        tray::run(&ctx, &conn).await
                    } else {
                        future::pending().await
                    }
                };
                let err = future::or(players, items).await;
                report(&mut warned, "session bus", &err);
                *ctx.session.borrow_mut() = None;
            }
            Err(err) => report(&mut warned, "session bus not reachable", &err),
        }
        if mpris.is_some() {
            ctx.send(SystemUpdate::Mpris(None));
        }
        if tray {
            ctx.tray.borrow_mut().clear();
            ctx.send(SystemUpdate::Tray(Vec::new()));
        }
        ctx.sleep(RETRY).await;
    }
}

async fn connect(address: &str) -> zbus::Result<Connection> {
    zbus::connection::Builder::address(address)
        .method_timeout(METHOD_TIMEOUT)
        .build()
        .await
}

/// `Properties.Get` of one property.
pub(crate) async fn get<T>(
    conn: &Connection,
    destination: &str,
    path: &str,
    interface: &str,
    name: &str,
) -> zbus::Result<T>
where
    T: TryFrom<zbus::OwnedVariant>,
    T::Error: Into<zbus::Error>,
{
    let reply = conn
        .call_method(
            Some(destination),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(interface, name),
        )
        .await?;
    let value: zbus::OwnedVariant = reply.body().deserialize()?;
    T::try_from(value).map_err(Into::into)
}
