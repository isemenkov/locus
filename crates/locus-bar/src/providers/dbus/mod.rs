//! Network, Bluetooth, MPRIS and the tray over D-Bus, on one thread of
//! their own.
//!
//! zbus runs on `async-io` there: connections are built without zbus's
//! internal executor thread and ticked by this thread's executor. State
//! goes to the bar's loop as [`SystemUpdate`]s over a calloop channel;
//! clicks come back as [`DbusCommand`]s. A bus that cannot be reached
//! hides its widgets (warned about once) and is retried every 30 s.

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
use std::time::Duration;

use async_executor::{LocalExecutor, Task};
use futures_lite::future;
use tracing::{debug, warn};
use zbus::Connection;

use crate::engine::{MprisCommand, TrayCommand};
use crate::model::SystemUpdate;

/// How long a bus that could not be reached waits for the next try.
pub const RETRY: Duration = Duration::from_secs(30);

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

/// The running thread; dropping it stops and joins it.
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
}

impl Drop for DbusThread {
    fn drop(&mut self) {
        let _ = self.commands.try_send(Message::Stop);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            warn!("the D-Bus thread panicked");
        }
    }
}

/// What every service on the thread shares.
pub(crate) struct Ctx {
    pub(crate) executor: Rc<LocalExecutor<'static>>,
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
}

/// A connection and the task that drives it.
pub(crate) struct Bus {
    pub(crate) conn: Connection,
    _ticker: Task<()>,
}

/// Connects to `address` without zbus's own executor thread.
pub(crate) async fn connect(ctx: &Ctx, address: &str) -> zbus::Result<Bus> {
    let conn = zbus::connection::Builder::address(address)?
        .internal_executor(false)
        .build()
        .await?;
    let executor = conn.executor().clone();
    let ticker = ctx.executor.spawn(async move {
        loop {
            executor.tick().await;
        }
    });
    Ok(Bus {
        conn,
        _ticker: ticker,
    })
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
    let executor = Rc::new(LocalExecutor::new());
    let icon_size = config.tray.as_ref().map_or(16, |t| t.icon_size);
    let theme = config
        .tray
        .as_ref()
        .map_or_else(|| "hicolor".to_owned(), |t| t.icon_theme.clone());
    let ctx = Rc::new(Ctx {
        executor: executor.clone(),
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
    async_io::block_on(executor.run(async {
        while let Ok(Message::Command(command)) = commands.recv().await {
            handle(&ctx, command);
        }
    }));
    drop(tasks);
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
        let bus = match &address {
            Some(address) => connect(&ctx, address).await,
            None => Err(zbus::Error::Address("no system bus address".into())),
        };
        match bus {
            Ok(bus) => {
                warned = false;
                let networks = async {
                    if network {
                        network::watch(&ctx, &bus.conn).await
                    } else {
                        future::pending().await
                    }
                };
                let devices = async {
                    if bluetooth {
                        bluetooth::watch(&ctx, &bus.conn).await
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
        async_io::Timer::after(RETRY).await;
    }
}

/// The session bus: MPRIS and the tray share one connection.
async fn session(ctx: Rc<Ctx>, address: Option<String>, mpris: Option<Vec<String>>, tray: bool) {
    let mut warned = false;
    loop {
        let bus = match &address {
            Some(address) => connect(&ctx, address).await,
            None => Err(zbus::Error::Address(
                "DBUS_SESSION_BUS_ADDRESS is unset".into(),
            )),
        };
        match bus {
            Ok(bus) => {
                warned = false;
                *ctx.session.borrow_mut() = Some(bus.conn.clone());
                let players = async {
                    match &mpris {
                        Some(ignore) => mpris::run(&ctx, &bus.conn, ignore).await,
                        None => future::pending().await,
                    }
                };
                let items = async {
                    if tray {
                        tray::run(&ctx, &bus.conn).await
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
        async_io::Timer::after(RETRY).await;
    }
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
    T: TryFrom<zbus::zvariant::OwnedValue>,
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
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize()?;
    T::try_from(value).map_err(Into::into)
}
