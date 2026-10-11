//! `NetworkManager`'s primary connection on the system bus. Any property
//! change NM signals, and NM appearing or leaving, re-reads the state.

use std::rc::Rc;

use futures_lite::{StreamExt, stream};
use zbus::message::Type;
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, MatchRule, MessageStream};

use super::{Ctx, RETRY, connect, get, report};
use crate::model::{NetworkKind, NetworkState, SystemUpdate};

pub const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";

pub(crate) async fn run(ctx: Rc<Ctx>, address: Option<String>) {
    let mut warned = false;
    loop {
        let bus = match &address {
            Some(address) => connect(&ctx, address).await,
            None => Err(zbus::Error::Address("no system bus address".into())),
        };
        match bus {
            Ok(bus) => {
                warned = false;
                let err = watch(&ctx, &bus.conn).await;
                report(&mut warned, "system bus", &err);
            }
            Err(err) => report(&mut warned, "system bus not reachable", &err),
        }
        ctx.send(SystemUpdate::Network(None));
        async_io::Timer::after(RETRY).await;
    }
}

async fn watch(ctx: &Ctx, conn: &Connection) -> zbus::Error {
    match watch_inner(ctx, conn).await {
        Ok(()) => zbus::Error::Failure("the system bus connection closed".into()),
        Err(err) => err,
    }
}

async fn watch_inner(ctx: &Ctx, conn: &Connection) -> zbus::Result<()> {
    let changes = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(NM)?
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .build();
    let owner = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, NM)?
        .build();
    let changes = MessageStream::for_match_rule(changes, conn, Some(64)).await?;
    let owner = MessageStream::for_match_rule(owner, conn, Some(8)).await?;
    let mut events = stream::or(changes, owner);
    let mut last: Option<Option<NetworkState>> = None;
    loop {
        let state = read(conn).await;
        if last.as_ref() != Some(&state) {
            ctx.send(SystemUpdate::Network(state.clone()));
            last = Some(state);
        }
        match events.next().await {
            Some(Ok(_)) => {}
            Some(Err(err)) => return Err(err),
            None => return Ok(()),
        }
    }
}

/// The state NM reports; `None` without NM.
pub async fn read(conn: &Connection) -> Option<NetworkState> {
    let primary: OwnedObjectPath = get(conn, NM, NM_PATH, NM, "PrimaryConnection").await.ok()?;
    if primary.as_str() == "/" {
        return Some(NetworkState {
            kind: NetworkKind::Disconnected,
            name: String::new(),
            ssid: None,
            strength: None,
        });
    }
    let kind: String = get(conn, NM, &primary, ACTIVE, "Type")
        .await
        .unwrap_or_default();
    let name: String = get(conn, NM, &primary, ACTIVE, "Id")
        .await
        .unwrap_or_default();
    let mut state = NetworkState {
        kind: match kind.as_str() {
            "802-11-wireless" => NetworkKind::Wifi,
            "802-3-ethernet" => NetworkKind::Ethernet,
            _ => NetworkKind::Other,
        },
        name,
        ssid: None,
        strength: None,
    };
    if state.kind == NetworkKind::Wifi
        && let Some((ssid, strength)) = access_point(conn, &primary).await
    {
        state.ssid = Some(ssid);
        state.strength = Some(strength);
    }
    Some(state)
}

async fn access_point(conn: &Connection, active: &OwnedObjectPath) -> Option<(String, u8)> {
    let devices: Vec<OwnedObjectPath> = get(conn, NM, active, ACTIVE, "Devices").await.ok()?;
    let device = devices.first()?;
    let ap: OwnedObjectPath = get(conn, NM, device, WIRELESS, "ActiveAccessPoint")
        .await
        .ok()?;
    if ap.as_str() == "/" {
        return None;
    }
    let ssid: Vec<u8> = get(conn, NM, &ap, ACCESS_POINT, "Ssid").await.ok()?;
    let strength: u8 = get(conn, NM, &ap, ACCESS_POINT, "Strength").await.ok()?;
    Some((String::from_utf8_lossy(&ssid).into_owned(), strength))
}
