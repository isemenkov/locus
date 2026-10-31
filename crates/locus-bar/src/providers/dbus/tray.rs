//! `StatusNotifierItem` tray on the session bus.
//!
//! The bar owns `org.kde.StatusNotifierWatcher` when nobody does and
//! serves it; otherwise it follows the running watcher. Either way it
//! registers `org.kde.StatusNotifierHost-<pid>`, reads each item's
//! properties, refetches them on the item's `New*` signals and drops an
//! item when its bus name goes away. Each read runs as a task of its own,
//! so an item that never answers holds up only itself. When the watcher
//! changes owner the host starts over. Icons are resolved here, off the
//! bar's loop.

use std::cell::Cell;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_executor::Task;
use futures_lite::{Stream, StreamExt, stream};
use tracing::debug;
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::message::{Header, Type};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant};

use super::icons::{self, NameCache, RawPixmap};
use super::{Ctx, get};
use crate::engine::{TrayAction, TrayCommand};
use crate::model::{SystemUpdate, TrayIcon, TrayItem, TrayStatus};

pub const WATCHER: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
pub const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";

/// An item's properties as it reports them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemProps {
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon_name: String,
    pub icon_pixmap: Vec<RawPixmap>,
    pub attention_name: String,
    pub attention_pixmap: Vec<RawPixmap>,
    pub theme_path: String,
    pub item_is_menu: bool,
    /// The `Menu` object path; empty without one.
    pub menu: String,
}

#[derive(Clone, Debug)]
struct Item {
    /// `bus` + `path`, what the watcher lists.
    id: String,
    bus: String,
    path: String,
    /// The bus name's owner, which sends the item's signals.
    unique: String,
    props: ItemProps,
    icon: Option<TrayIcon>,
}

/// Every item, in registration order, with resolved icons.
#[derive(Debug)]
pub struct Tray {
    items: Vec<Item>,
    theme: String,
    names: NameCache,
}

/// `(bus, path)` of a watcher entry: `bus/path`, or a bare bus name at
/// the default path.
#[must_use]
pub fn split_id(id: &str) -> (String, String) {
    match id.find('/') {
        Some(at) => (id[..at].to_owned(), id[at..].to_owned()),
        None => (id.to_owned(), ITEM_PATH.to_owned()),
    }
}

fn status(text: &str) -> TrayStatus {
    match text {
        "Passive" => TrayStatus::Passive,
        "NeedsAttention" => TrayStatus::NeedsAttention,
        _ => TrayStatus::Active,
    }
}

impl Tray {
    #[must_use]
    pub fn new(theme: String) -> Self {
        Self {
            items: Vec::new(),
            theme,
            names: NameCache::default(),
        }
    }

    fn resolve(&mut self, props: &ItemProps, size: u32) -> Option<TrayIcon> {
        let theme_path = Some(Path::new(&props.theme_path)).filter(|p| !p.as_os_str().is_empty());
        let mut by = |name: &str, pixmaps: &[RawPixmap]| {
            let named = (!name.is_empty())
                .then(|| self.names.get(name, &self.theme, theme_path, size))
                .flatten();
            named.or_else(|| icons::from_pixmaps(pixmaps, size))
        };
        let attention = (status(&props.status) == TrayStatus::NeedsAttention)
            .then(|| by(&props.attention_name, &props.attention_pixmap))
            .flatten();
        attention.or_else(|| by(&props.icon_name, &props.icon_pixmap))
    }

    /// Adds or replaces the item `id`; `false` when nothing changed.
    pub fn upsert(&mut self, id: &str, unique: &str, props: ItemProps, size: u32) -> bool {
        let icon = self.resolve(&props, size);
        let (bus, path) = split_id(id);
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            if item.props == props && item.icon == icon && item.unique == unique {
                return false;
            }
            item.props = props;
            item.icon = icon;
            unique.clone_into(&mut item.unique);
            return true;
        }
        self.items.push(Item {
            id: id.to_owned(),
            bus,
            path,
            unique: unique.to_owned(),
            props,
            icon,
        });
        true
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != before
    }

    /// Drops the items `name` (a bus name or an owner) served; their ids.
    pub fn remove_bus(&mut self, name: &str) -> Vec<String> {
        let gone: Vec<String> = self
            .items
            .iter()
            .filter(|i| i.bus == name || i.unique == name)
            .map(|i| i.id.clone())
            .collect();
        self.items.retain(|i| !gone.contains(&i.id));
        gone
    }

    /// The items whose signals come from `unique`.
    #[must_use]
    pub fn sent_by(&self, unique: &str) -> Vec<(String, String)> {
        self.items
            .iter()
            .filter(|i| i.unique == unique)
            .map(|i| (i.id.clone(), i.unique.clone()))
            .collect()
    }

    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.items.iter().any(|i| i.id == id)
    }

    /// Re-resolves every icon for `size` physical pixels.
    pub fn resize(&mut self, size: u32) -> Vec<TrayItem> {
        self.names.clear();
        let items = std::mem::take(&mut self.items);
        self.items = items
            .into_iter()
            .map(|mut item| {
                item.icon = self.resolve(&item.props, size);
                item
            })
            .collect();
        self.snapshot()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.names.clear();
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<TrayItem> {
        self.items
            .iter()
            .map(|i| TrayItem {
                id: i.id.clone(),
                title: if i.props.title.is_empty() {
                    i.props.id.clone()
                } else {
                    i.props.title.clone()
                },
                status: status(&i.props.status),
                icon: i.icon.clone(),
                item_is_menu: i.props.item_is_menu,
                menu: Some(i.props.menu.clone()).filter(|m| !m.is_empty() && m != "/"),
            })
            .collect()
    }

    #[must_use]
    pub fn path_of(&self, id: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.path.as_str())
    }
}

/// What the bar's own watcher tells the host.
#[derive(Clone, Debug, PartialEq, Eq)]
enum WatcherEvent {
    Registered(String),
}

/// The watcher the bar serves when nobody else does.
#[derive(Debug)]
struct Watcher {
    items: Vec<String>,
    events: async_channel::Sender<WatcherEvent>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &mut self,
        service: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        let id = if service.starts_with('/') {
            let sender = header.sender().map(ToString::to_string).unwrap_or_default();
            format!("{sender}{service}")
        } else {
            format!("{service}{ITEM_PATH}")
        };
        if self.items.contains(&id) {
            return;
        }
        self.items.push(id.clone());
        if let Err(err) = Self::status_notifier_item_registered(&emitter, &id).await {
            debug!(%err, "StatusNotifierItemRegistered");
        }
        let _ = self.events.try_send(WatcherEvent::Registered(id));
    }

    async fn register_status_notifier_host(
        &mut self,
        #[expect(unused_variables, reason = "every host is welcome")] service: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        if let Err(err) = Self::status_notifier_host_registered(&emitter).await {
            debug!(%err, "StatusNotifierHostRegistered");
        }
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.clone()
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "a D-Bus property")]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    #[expect(clippy::unused_self, reason = "a D-Bus property")]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Follows the tray until the connection fails.
pub(crate) async fn run(ctx: &Rc<Ctx>, conn: &Connection) -> zbus::Error {
    loop {
        match serve(ctx, conn).await {
            Ok(()) => {
                debug!("the tray watcher changed; starting over");
                ctx.tray.borrow_mut().clear();
                ctx.send(SystemUpdate::Tray(Vec::new()));
                ctx.sleep(Duration::from_millis(100)).await;
            }
            Err(err) => return err,
        }
    }
}

enum Event {
    Registered(String),
    Unregistered(String),
    /// An item signalled from this owner.
    Changed(String),
    /// A bus name changed hands: name, new owner (empty: gone).
    Owner(String, String),
}

fn signal_rule(
    sender: Option<&str>,
    interface: &str,
    member: Option<&str>,
) -> zbus::Result<MatchRule<'static>> {
    let mut rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(interface.to_owned());
    if let Some(sender) = sender {
        rule = rule.sender(sender.to_owned());
    }
    if let Some(member) = member {
        rule = rule.member(member.to_owned());
    }
    rule.build()
}

async fn events(
    conn: &Connection,
    watched: Option<async_channel::Receiver<WatcherEvent>>,
) -> zbus::Result<impl Stream<Item = zbus::Result<Event>> + Unpin> {
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .build()?;
    let owners = MessageStream::for_match_rule(owners, conn, NonZeroUsize::new(256))
        .await?
        .map(|m| {
            let m = m?;
            let (name, _, new): (String, String, String) = m.body().deserialize()?;
            Ok(Event::Owner(name, new))
        });
    let items =
        MessageStream::for_match_rule(signal_rule(None, ITEM, None)?, conn, NonZeroUsize::new(256))
            .await?
            .map(|m| {
                let m = m?;
                let sender = m
                    .header()
                    .sender()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                Ok(Event::Changed(sender))
            });
    let Some(own) = watched else {
        return Ok(stream::or(
            stream::or(owners.boxed_local(), items.boxed_local()),
            watcher_signals(conn).await?.boxed_local(),
        ));
    };
    let own = own.map(|WatcherEvent::Registered(id)| Ok(Event::Registered(id)));
    Ok(stream::or(
        stream::or(owners.boxed_local(), items.boxed_local()),
        own.boxed_local(),
    ))
}

/// The running watcher's registrations. The bar's own watcher reports
/// them over its channel instead: its signals come back to it as well.
async fn watcher_signals(
    conn: &Connection,
) -> zbus::Result<impl Stream<Item = zbus::Result<Event>> + use<>> {
    let stream = MessageStream::for_match_rule(
        signal_rule(Some(WATCHER), WATCHER, None)?,
        conn,
        NonZeroUsize::new(64),
    )
    .await?
    .filter_map(|m| {
        let m = match m {
            Ok(m) => m,
            Err(err) => return Some(Err(err)),
        };
        let member = m.header().member().map(ToString::to_string);
        let id: String = m.body().deserialize().ok()?;
        match member.as_deref() {
            Some("StatusNotifierItemRegistered") => Some(Ok(Event::Registered(id))),
            Some("StatusNotifierItemUnregistered") => Some(Ok(Event::Unregistered(id))),
            _ => None,
        }
    });
    Ok(stream)
}

async fn props(conn: &Connection, bus: &str, path: &str) -> zbus::Result<ItemProps> {
    let reply = conn
        .call_method(
            Some(bus),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(ITEM,),
        )
        .await?;
    let mut all: std::collections::HashMap<String, OwnedVariant> = reply.body().deserialize()?;
    let mut take = |key: &str| all.remove(key);
    let text =
        |v: Option<OwnedVariant>| v.and_then(|v| String::try_from(v).ok()).unwrap_or_default();
    let pixmaps = |v: Option<OwnedVariant>| {
        v.and_then(|v| Vec::<(i32, i32, Vec<u8>)>::try_from(v).ok())
            .unwrap_or_default()
    };
    Ok(ItemProps {
        id: text(take("Id")),
        title: text(take("Title")),
        status: text(take("Status")),
        icon_name: text(take("IconName")),
        icon_pixmap: pixmaps(take("IconPixmap")),
        attention_name: text(take("AttentionIconName")),
        attention_pixmap: pixmaps(take("AttentionIconPixmap")),
        theme_path: text(take("IconThemePath")),
        item_is_menu: take("ItemIsMenu")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false),
        menu: take("Menu")
            .and_then(|v| zbus::OwnedObjectPath::try_from(v).ok())
            .map(|path| path.to_string())
            .unwrap_or_default(),
    })
}

/// Reads item `id` and adds or refreshes it; `true` when the tray changed.
async fn fetch(ctx: &Ctx, conn: &Connection, dbus: &DBusProxy<'_>, id: &str) -> bool {
    let (bus, path) = split_id(id);
    let unique = if bus.starts_with(':') {
        bus.clone()
    } else {
        match zbus::names::BusName::try_from(bus.as_str()) {
            Ok(name) => match dbus.get_name_owner(name).await {
                Ok(owner) => owner.to_string(),
                Err(err) => {
                    debug!(%err, item = id, "tray item has no owner");
                    return ctx.tray.borrow_mut().remove(id);
                }
            },
            Err(err) => {
                debug!(%err, item = id, "tray item name");
                return false;
            }
        }
    };
    match props(conn, &bus, &path).await {
        Ok(props) => {
            let size = ctx.icon_size.get();
            ctx.tray.borrow_mut().upsert(id, &unique, props, size)
        }
        Err(err) => {
            debug!(%err, item = id, "tray item properties");
            false
        }
    }
}

/// Serves the watcher if nobody does; the channel of its registrations.
async fn claim_watcher(
    conn: &Connection,
    dbus: &DBusProxy<'_>,
) -> zbus::Result<Option<async_channel::Receiver<WatcherEvent>>> {
    let (sender, receiver) = async_channel::unbounded();
    let server = conn.object_server();
    let _ = server.remove::<Watcher, _>(WATCHER_PATH).await;
    server
        .at(
            WATCHER_PATH,
            Watcher {
                items: Vec::new(),
                events: sender,
            },
        )
        .await?;
    let owned = matches!(
        dbus.request_name(WATCHER.try_into()?, RequestNameFlags::DO_NOT_QUEUE)
            .await,
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner)
    );
    if !owned {
        let _ = server.remove::<Watcher, _>(WATCHER_PATH).await;
        return Ok(None);
    }
    debug!("serving the tray watcher");
    Ok(Some(receiver))
}

/// Takes `org.kde.StatusNotifierHost-<pid>` and tells the watcher.
async fn register_host(conn: &Connection, dbus: &DBusProxy<'_>) {
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    if let Ok(name) = zbus::names::WellKnownName::try_from(host.as_str()) {
        let _ = dbus
            .request_name(name, RequestNameFlags::DO_NOT_QUEUE)
            .await;
    }
    let registered: zbus::Result<zbus::Message> = conn
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierHost",
            &(host.as_str(),),
        )
        .await;
    if let Err(err) = registered {
        debug!(%err, "RegisterStatusNotifierHost");
    }
}

/// The item reads in flight, one per item. A read asked for while one
/// runs makes that one read again when it is done, so the latest state
/// is always read; a read of an item that went away is dropped, which
/// cancels it.
#[derive(Default)]
struct Fetches(HashMap<String, (Task<()>, Rc<Cell<bool>>)>);

impl Fetches {
    fn start(&mut self, ctx: &Rc<Ctx>, conn: &Connection, dbus: &DBusProxy<'static>, id: String) {
        self.0.retain(|_, (task, _)| !task.is_finished());
        if let Some((_, again)) = self.0.get(&id) {
            again.set(true);
            return;
        }
        let again = Rc::new(Cell::new(false));
        let (task_ctx, conn, dbus, item, task_again) = (
            ctx.clone(),
            conn.clone(),
            dbus.clone(),
            id.clone(),
            again.clone(),
        );
        let task = ctx.executor.spawn(async move {
            loop {
                task_again.set(false);
                if fetch(&task_ctx, &conn, &dbus, &item).await {
                    task_ctx.send(SystemUpdate::Tray(task_ctx.tray.borrow().snapshot()));
                }
                if !task_again.get() {
                    break;
                }
            }
        });
        self.0.insert(id, (task, again));
    }

    fn cancel(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// Cancels the reads of items on bus name `name`.
    fn cancel_bus(&mut self, name: &str) {
        self.0.retain(|id, _| split_id(id).0 != name);
    }
}

/// One host session; `Ok` when the watcher changed hands.
async fn serve(ctx: &Rc<Ctx>, conn: &Connection) -> zbus::Result<()> {
    let dbus = DBusProxy::new(conn).await?;
    let watched = claim_watcher(conn, &dbus).await?;
    let owned = watched.is_some();
    let mut events = events(conn, watched).await?;
    register_host(conn, &dbus).await;
    let watcher_owner = dbus
        .get_name_owner(WATCHER.try_into()?)
        .await
        .map(|o| o.to_string())
        .unwrap_or_default();
    let mut fetches = Fetches::default();

    if !owned {
        let ids: Vec<String> = get(
            conn,
            WATCHER,
            WATCHER_PATH,
            WATCHER,
            "RegisteredStatusNotifierItems",
        )
        .await
        .unwrap_or_default();
        for id in ids {
            fetches.start(ctx, conn, &dbus, id);
        }
    }
    ctx.send(SystemUpdate::Tray(ctx.tray.borrow().snapshot()));

    while let Some(event) = events.next().await {
        let changed = match event? {
            Event::Registered(id) => {
                fetches.start(ctx, conn, &dbus, id);
                false
            }
            Event::Unregistered(id) => {
                fetches.cancel(&id);
                ctx.tray.borrow_mut().remove(&id)
            }
            Event::Changed(sender) => {
                let items = ctx.tray.borrow().sent_by(&sender);
                for (id, _) in items {
                    fetches.start(ctx, conn, &dbus, id);
                }
                false
            }
            Event::Owner(name, new) if name == WATCHER => {
                if new != watcher_owner {
                    if owned {
                        let _ = conn
                            .object_server()
                            .remove::<Watcher, _>(WATCHER_PATH)
                            .await;
                    }
                    return Ok(());
                }
                false
            }
            Event::Owner(name, new) if new.is_empty() => {
                fetches.cancel_bus(&name);
                let gone = ctx.tray.borrow_mut().remove_bus(&name);
                if owned && !gone.is_empty() {
                    unregister(conn, &gone).await;
                }
                !gone.is_empty()
            }
            Event::Owner(..) => false,
        };
        if changed {
            ctx.send(SystemUpdate::Tray(ctx.tray.borrow().snapshot()));
        }
    }
    Err(zbus::Error::Failure(
        "the session bus connection closed".into(),
    ))
}

/// Drops `ids` from the bar's own watcher and announces it.
async fn unregister(conn: &Connection, ids: &[String]) {
    let Ok(iface) = conn
        .object_server()
        .interface::<_, Watcher>(WATCHER_PATH)
        .await
    else {
        return;
    };
    iface.get_mut().await.items.retain(|i| !ids.contains(i));
    for id in ids {
        if let Err(err) =
            Watcher::status_notifier_item_unregistered(iface.signal_emitter(), id).await
        {
            debug!(%err, "StatusNotifierItemUnregistered");
        }
    }
}

/// Sends `command` to its item.
///
/// # Errors
///
/// When the call fails.
pub async fn command(conn: &Connection, command: &TrayCommand) -> zbus::Result<()> {
    let (bus, path) = split_id(&command.item);
    let call = |method: &'static str| {
        conn.call_method(
            Some(bus.as_str()),
            path.as_str(),
            Some(ITEM),
            method,
            &(0i32, 0i32),
        )
    };
    match command.action {
        TrayAction::Activate => call("Activate").await?,
        TrayAction::SecondaryActivate => call("SecondaryActivate").await?,
        TrayAction::ContextMenu { x, y } => {
            conn.call_method(
                Some(bus.as_str()),
                path.as_str(),
                Some(ITEM),
                "ContextMenu",
                &(x, y),
            )
            .await?
        }
        TrayAction::Scroll(steps) => {
            conn.call_method(
                Some(bus.as_str()),
                path.as_str(),
                Some(ITEM),
                "Scroll",
                &(steps, "vertical"),
            )
            .await?
        }
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_split_into_bus_and_path() {
        assert_eq!(
            split_id(":1.42/org/ayatana/NotificationItem/nm"),
            (":1.42".into(), "/org/ayatana/NotificationItem/nm".into())
        );
        assert_eq!(
            split_id("org.kde.StatusNotifierItem-7-1"),
            (
                "org.kde.StatusNotifierItem-7-1".into(),
                "/StatusNotifierItem".into()
            )
        );
    }

    #[test]
    fn items_keep_registration_order_and_leave_with_their_bus() {
        let mut tray = Tray::new("hicolor".into());
        let props = |title: &str| ItemProps {
            title: title.into(),
            status: "Active".into(),
            ..ItemProps::default()
        };
        assert!(tray.upsert("b/StatusNotifierItem", ":1.2", props("B"), 16));
        assert!(tray.upsert("a/StatusNotifierItem", ":1.1", props("A"), 16));
        assert!(!tray.upsert("b/StatusNotifierItem", ":1.2", props("B"), 16));
        let titles: Vec<String> = tray.snapshot().into_iter().map(|i| i.title).collect();
        assert_eq!(titles, ["B", "A"]);
        assert_eq!(tray.remove_bus(":1.2"), ["b/StatusNotifierItem"]);
        assert_eq!(tray.snapshot().len(), 1);
        assert_eq!(
            tray.path_of("a/StatusNotifierItem"),
            Some("/StatusNotifierItem")
        );
    }
}
