//! `com.canonical.dbusmenu`: the menus tray items export.
//!
//! Opening a menu calls `AboutToShow` on its root (Electron and Qt fill
//! the menu only then), reads the whole tree with `GetLayout` and watches
//! `LayoutUpdated` and `ItemsPropertiesUpdated` from the item's owner,
//! re-reading the tree on each, until the menu closes. A click is
//! `Event(id, "clicked")`.

use std::collections::HashMap;

use futures_lite::StreamExt;
use tracing::debug;
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

use super::Ctx;
use super::tray::split_id;
use crate::model::{Menu, MenuItem, OpenMenu, SystemUpdate, Toggle};

pub const INTERFACE: &str = "com.canonical.dbusmenu";

/// One node of a `GetLayout` reply: id, properties, children (each a
/// variant holding another node).
pub type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// `label` without its mnemonic: `_` marks the access key, `__` is a
/// literal underscore.
#[must_use]
pub fn strip_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One node and everything under it.
#[must_use]
pub fn parse(layout: Layout) -> MenuItem {
    let (id, mut props, children) = layout;
    let mut take = |key: &str| props.remove(key);
    let text = |v: Option<OwnedValue>| v.and_then(|v| String::try_from(v).ok());
    let flag = |v: Option<OwnedValue>, default: bool| {
        v.and_then(|v| bool::try_from(v).ok()).unwrap_or(default)
    };
    let label = text(take("label")).map_or_else(String::new, |l| strip_mnemonic(&l));
    let enabled = flag(take("enabled"), true);
    let visible = flag(take("visible"), true);
    let separator = text(take("type")).as_deref() == Some("separator");
    let on = take("toggle-state")
        .and_then(|v| i32::try_from(v).ok())
        .is_some_and(|state| state == 1);
    let toggle = match text(take("toggle-type")).as_deref() {
        Some("checkmark") => Toggle::Check(on),
        Some("radio") => Toggle::Radio(on),
        _ => Toggle::None,
    };
    let children = children
        .into_iter()
        .filter_map(|child| Layout::try_from(child).ok())
        .map(parse)
        .collect();
    MenuItem {
        id,
        label,
        enabled,
        visible,
        toggle,
        separator,
        children,
    }
}

/// The menu under the root node.
#[must_use]
pub fn menu(root: Layout) -> Menu {
    Menu {
        items: parse(root).children,
    }
}

/// Reads the whole menu at `path` on `bus`.
///
/// # Errors
///
/// When `GetLayout` fails.
pub async fn fetch(conn: &Connection, bus: &str, path: &str) -> zbus::Result<Menu> {
    let shown = conn
        .call_method(Some(bus), path, Some(INTERFACE), "AboutToShow", &(0i32,))
        .await;
    if let Err(err) = shown {
        debug!(%err, "AboutToShow");
    }
    let reply = conn
        .call_method(
            Some(bus),
            path,
            Some(INTERFACE),
            "GetLayout",
            &(0i32, -1i32, Vec::<String>::new()),
        )
        .await?;
    let (_revision, root): (u32, Layout) = reply.body().deserialize()?;
    Ok(menu(root))
}

/// Tells the menu at `path` its item `id` was clicked.
///
/// # Errors
///
/// When the call fails.
pub async fn click(conn: &Connection, bus: &str, path: &str, id: i32) -> zbus::Result<()> {
    let timestamp = 0u32;
    conn.call_method(
        Some(bus),
        path,
        Some(INTERFACE),
        "Event",
        &(id, "clicked", Value::from(0i32), timestamp),
    )
    .await?;
    Ok(())
}

/// Shows tray item `item`'s menu at `path` until the task is dropped:
/// reads it, then re-reads it whenever its layout or items change.
pub(crate) async fn follow(ctx: &Ctx, conn: &Connection, item: String, path: String) {
    let (bus, _) = split_id(&item);
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(INTERFACE)
        .and_then(|rule| rule.path(path.clone()))
        .map(zbus::match_rule::Builder::build);
    let changes = match rule {
        Ok(rule) => MessageStream::for_match_rule(rule, conn, Some(64)).await,
        Err(err) => Err(err),
    };
    let mut changes = match changes {
        Ok(stream) => Some(stream),
        Err(err) => {
            debug!(%err, "menu changes not watched");
            None
        }
    };
    loop {
        match fetch(conn, &bus, &path).await {
            Ok(menu) => ctx.send(SystemUpdate::Menu(Some(OpenMenu {
                item: item.clone(),
                menu,
            }))),
            Err(err) => {
                debug!(%err, item, "menu not read");
                ctx.send(SystemUpdate::Menu(None));
                return;
            }
        }
        let Some(stream) = changes.as_mut() else {
            return;
        };
        let reread = loop {
            match stream.next().await {
                Some(Ok(message)) => {
                    let member = message.header().member().map(ToString::to_string);
                    if matches!(
                        member.as_deref(),
                        Some("LayoutUpdated" | "ItemsPropertiesUpdated")
                    ) {
                        break true;
                    }
                }
                Some(Err(_)) | None => break false,
            }
        };
        if !reread {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics() {
        assert_eq!(strip_mnemonic("_File"), "File");
        assert_eq!(strip_mnemonic("Save _As…"), "Save As…");
        assert_eq!(strip_mnemonic("snake__case"), "snake_case");
        assert_eq!(strip_mnemonic("plain"), "plain");
    }
}
