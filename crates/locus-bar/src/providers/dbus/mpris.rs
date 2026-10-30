//! MPRIS players on the session bus. The one shown is the player that
//! most recently switched to `Playing` among those playing, else the one
//! that last played, else the one that appeared last.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use futures_lite::{StreamExt, stream};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant};

use super::{Ctx, get};
use crate::engine::{MprisAction, MprisCommand};
use crate::model::{MprisState, PlaybackStatus, SystemUpdate};

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Player {
    name: String,
    unique: String,
    status: PlaybackStatus,
    artist: Option<String>,
    title: Option<String>,
    appeared: u64,
    played: Option<u64>,
}

/// The known players and which one to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Players {
    players: Vec<Player>,
    clock: u64,
}

/// `name` after the MPRIS prefix, up to its first `.`.
#[must_use]
pub fn short_name(name: &str) -> &str {
    let rest = name.strip_prefix(PREFIX).unwrap_or(name);
    rest.split('.').next().unwrap_or(rest)
}

/// Whether `name` is a player not listed in `ignore`.
#[must_use]
pub fn wanted(name: &str, ignore: &[String]) -> bool {
    name.starts_with(PREFIX) && !ignore.iter().any(|i| i == short_name(name))
}

impl Players {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// A player owned by `unique` appeared.
    pub fn add(&mut self, name: &str, unique: &str) {
        let tick = self.tick();
        if let Some(p) = self.players.iter_mut().find(|p| p.name == name) {
            unique.clone_into(&mut p.unique);
            return;
        }
        self.players.push(Player {
            name: name.to_owned(),
            unique: unique.to_owned(),
            status: PlaybackStatus::Stopped,
            artist: None,
            title: None,
            appeared: tick,
            played: None,
        });
    }

    pub fn remove(&mut self, name: &str) {
        self.players.retain(|p| p.name != name);
    }

    /// The players owned by `unique`.
    #[must_use]
    pub fn by_unique(&self, unique: &str) -> Vec<String> {
        self.players
            .iter()
            .filter(|p| p.unique == unique)
            .map(|p| p.name.clone())
            .collect()
    }

    /// What `name` reports now.
    pub fn update(
        &mut self,
        name: &str,
        status: PlaybackStatus,
        artist: Option<String>,
        title: Option<String>,
    ) {
        let tick = self.clock + 1;
        let Some(p) = self.players.iter_mut().find(|p| p.name == name) else {
            return;
        };
        if status == PlaybackStatus::Playing && p.status != PlaybackStatus::Playing {
            p.played = Some(tick);
            self.clock = tick;
        }
        p.status = status;
        p.artist = artist;
        p.title = title;
    }

    #[must_use]
    pub fn shown(&self) -> Option<MprisState> {
        let playing = self
            .players
            .iter()
            .filter(|p| p.status == PlaybackStatus::Playing)
            .max_by_key(|p| p.played);
        let player = playing
            .or_else(|| {
                self.players
                    .iter()
                    .filter(|p| p.played.is_some())
                    .max_by_key(|p| p.played)
            })
            .or_else(|| self.players.iter().max_by_key(|p| p.appeared))?;
        Some(MprisState {
            player: player.name.clone(),
            name: short_name(&player.name).to_owned(),
            status: player.status,
            artist: player.artist.clone(),
            title: player.title.clone(),
        })
    }
}

fn status(text: &str) -> PlaybackStatus {
    match text {
        "Playing" => PlaybackStatus::Playing,
        "Paused" => PlaybackStatus::Paused,
        _ => PlaybackStatus::Stopped,
    }
}

async fn refresh(conn: &Connection, players: &mut Players, name: &str) {
    let playback: String = get(conn, name, PATH, PLAYER, "PlaybackStatus")
        .await
        .unwrap_or_default();
    let metadata: HashMap<String, OwnedVariant> = get(conn, name, PATH, PLAYER, "Metadata")
        .await
        .unwrap_or_default();
    let title = metadata
        .get("xesam:title")
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .filter(|t| !t.is_empty());
    let artist = metadata
        .get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .map(|a| a.join(", "))
        .filter(|a| !a.is_empty());
    players.update(name, status(&playback), artist, title);
}

/// Follows the players until the connection fails.
pub(crate) async fn run(ctx: &Ctx, conn: &Connection, ignore: &[String]) -> zbus::Error {
    match watch(ctx, conn, ignore).await {
        Ok(()) => zbus::Error::Failure("the session bus connection closed".into()),
        Err(err) => err,
    }
}

async fn watch(ctx: &Ctx, conn: &Connection, ignore: &[String]) -> zbus::Result<()> {
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg0ns("org.mpris.MediaPlayer2")
        .build()?;
    let changes = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path(PATH)
        .build()?;
    let owners = MessageStream::for_match_rule(owners, conn, NonZeroUsize::new(64)).await?;
    let changes = MessageStream::for_match_rule(changes, conn, NonZeroUsize::new(64)).await?;
    let mut events = stream::or(owners, changes);

    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    let mut players = Players::default();
    for name in dbus.list_names().await? {
        if !wanted(&name, ignore) {
            continue;
        }
        if let Ok(owner) = dbus.get_name_owner(name.as_ref()).await {
            players.add(&name, &owner);
            refresh(conn, &mut players, &name).await;
        }
    }
    let mut last = players.shown();
    ctx.send(SystemUpdate::Mpris(last.clone()));
    while let Some(message) = events.next().await {
        let message = message?;
        let header = message.header();
        if header
            .member()
            .is_some_and(|m| m.as_str() == "NameOwnerChanged")
        {
            let (name, _, new): (String, String, String) = message.body().deserialize()?;
            if !wanted(&name, ignore) {
                continue;
            }
            if new.is_empty() {
                players.remove(&name);
            } else {
                players.add(&name, &new);
                refresh(conn, &mut players, &name).await;
            }
        } else if let Some(sender) = header.sender() {
            for name in players.by_unique(sender.as_str()) {
                refresh(conn, &mut players, &name).await;
            }
        }
        let shown = players.shown();
        if shown != last {
            ctx.send(SystemUpdate::Mpris(shown.clone()));
            last = shown;
        }
    }
    Ok(())
}

/// Sends `command` to its player.
///
/// # Errors
///
/// When the call fails.
pub async fn command(conn: &Connection, command: &MprisCommand) -> zbus::Result<()> {
    let method = match command.action {
        MprisAction::PlayPause => "PlayPause",
        MprisAction::Next => "Next",
        MprisAction::Previous => "Previous",
    };
    conn.call_method(
        Some(command.player.as_str()),
        PATH,
        Some(PLAYER),
        method,
        &(),
    )
    .await?;
    Ok(())
}
