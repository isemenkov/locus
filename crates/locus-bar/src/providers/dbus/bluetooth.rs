//! `BlueZ` adapters and connected devices on the system bus. Objects
//! added or removed, any property `BlueZ` signals, and `BlueZ` appearing
//! or leaving re-read every managed object.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use futures_lite::{StreamExt, stream};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant};

use super::Ctx;
use crate::model::{BluetoothState, SystemUpdate};

pub const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

/// What `GetManagedObjects` returns.
pub type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

pub(crate) async fn watch(ctx: &Ctx, conn: &Connection) -> zbus::Result<()> {
    let signals = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BLUEZ)
        .build()?;
    let owner = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, BLUEZ)
        .build()?;
    let signals = MessageStream::for_match_rule(signals, conn, NonZeroUsize::new(64)).await?;
    let owner = MessageStream::for_match_rule(owner, conn, NonZeroUsize::new(8)).await?;
    let mut events = stream::or(signals, owner);
    let mut last: Option<Option<BluetoothState>> = None;
    loop {
        let state = read(conn).await;
        if last.as_ref() != Some(&state) {
            ctx.send(SystemUpdate::Bluetooth(state.clone()));
            last = Some(state);
        }
        match events.next().await {
            Some(Ok(_)) => {}
            Some(Err(err)) => return Err(err),
            None => return Ok(()),
        }
    }
}

/// The state `BlueZ` reports; `None` without `BlueZ` or an adapter.
pub async fn read(conn: &Connection) -> Option<BluetoothState> {
    let reply = conn
        .call_method(
            Some(BLUEZ),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await
        .ok()?;
    let objects: Objects = reply.body().deserialize().ok()?;
    state(&objects)
}

fn property<T>(properties: &HashMap<String, OwnedVariant>, name: &str) -> Option<T>
where
    T: TryFrom<OwnedVariant>,
{
    T::try_from(properties.get(name)?.try_clone().ok()?).ok()
}

/// Whether an adapter is powered and which devices are connected, by
/// `Alias`, else `Name`, else `Address`. `None` without an adapter.
#[must_use]
pub fn state(objects: &Objects) -> Option<BluetoothState> {
    let mut adapters = objects.values().filter_map(|i| i.get(ADAPTER)).peekable();
    adapters.peek()?;
    let powered = adapters.any(|a| property::<bool>(a, "Powered").unwrap_or(false));
    let mut devices: Vec<String> = objects
        .values()
        .filter_map(|i| i.get(DEVICE))
        .filter(|d| property::<bool>(d, "Connected").unwrap_or(false))
        .filter_map(|d| {
            ["Alias", "Name", "Address"]
                .into_iter()
                .find_map(|name| property::<String>(d, name).filter(|v| !v.is_empty()))
        })
        .collect();
    devices.sort();
    Some(BluetoothState { powered, devices })
}
