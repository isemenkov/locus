//! Object paths of the Secret Service API.

use zbus::{ObjectPath, OwnedObjectPath};

pub const SERVICE: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/collection/";
const ALIAS: &str = "/org/freedesktop/secrets/aliases/";
const SESSION: &str = "/org/freedesktop/secrets/session/s";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p";

/// What a path names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    Collection(String),
    Alias(String),
    Item(String, u32),
}

fn owned(path: String) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap_or_else(|_| none())
}

/// `/`: no object.
#[must_use]
pub fn none() -> OwnedObjectPath {
    OwnedObjectPath::from(ObjectPath::from_static_str_unchecked("/"))
}

#[must_use]
pub fn collection(name: &str) -> OwnedObjectPath {
    owned(format!("{COLLECTION}{name}"))
}

#[must_use]
pub fn alias(alias: &str) -> OwnedObjectPath {
    owned(format!("{ALIAS}{alias}"))
}

#[must_use]
pub fn item(collection: &str, id: u32) -> OwnedObjectPath {
    owned(format!("{COLLECTION}{collection}/{id}"))
}

#[must_use]
pub fn session(n: u64) -> OwnedObjectPath {
    owned(format!("{SESSION}{n}"))
}

#[must_use]
pub fn prompt(n: u64) -> OwnedObjectPath {
    owned(format!("{PROMPT}{n}"))
}

/// The collection, alias or item `path` names.
#[must_use]
pub fn parse(path: &str) -> Option<Object> {
    if let Some(alias) = path.strip_prefix(ALIAS) {
        return crate::store::valid_name(alias).then(|| Object::Alias(alias.to_owned()));
    }
    let rest = path.strip_prefix(COLLECTION)?;
    match rest.split_once('/') {
        None => crate::store::valid_name(rest).then(|| Object::Collection(rest.to_owned())),
        Some((name, id)) => {
            let id = id.parse().ok().filter(|id| *id > 0)?;
            crate::store::valid_name(name).then(|| Object::Item(name.to_owned(), id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        assert_eq!(
            parse(collection("login").as_str()),
            Some(Object::Collection("login".into()))
        );
        assert_eq!(
            parse(item("login", 7).as_str()),
            Some(Object::Item("login".into(), 7))
        );
        assert_eq!(
            parse(alias("default").as_str()),
            Some(Object::Alias("default".into()))
        );
        assert_eq!(parse("/org/freedesktop/secrets/collection/login/x"), None);
        assert_eq!(parse("/org/freedesktop/secrets/collection/a-b"), None);
        assert_eq!(parse("/org/freedesktop/secrets/collection/login/0"), None);
        assert_eq!(parse("/elsewhere"), None);
        assert_eq!(session(3).as_str(), "/org/freedesktop/secrets/session/s3");
        assert_eq!(prompt(4).as_str(), "/org/freedesktop/secrets/prompt/p4");
        assert_eq!(none().as_str(), "/");
    }
}
