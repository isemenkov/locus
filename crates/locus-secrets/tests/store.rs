#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::FAST;
use locus_secrets::store::{Store, StoreError, valid_name};

#[test]
fn keyrings_and_aliases_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), FAST).unwrap();
    store.create("login", "Login", b"pw", 5).unwrap();
    store.set_alias("default", Some("login")).unwrap();
    assert!(matches!(
        store.create("login", "Again", b"pw", 6),
        Err(StoreError::Exists(_))
    ));
    assert!(matches!(
        store.set_alias("x", Some("nope")),
        Err(StoreError::NoSuch(_))
    ));
    let mut again = Store::open(dir.path(), FAST).unwrap();
    assert_eq!(again.names().collect::<Vec<_>>(), ["login"]);
    assert_eq!(again.alias("default"), Some("login"));
    assert!(again.get("login").unwrap().is_locked());
    again.get_mut("login").unwrap().unlock(b"pw").unwrap();
    assert_eq!(again.get("login").unwrap().label(), Some("Login"));
    again.delete("login").unwrap();
    assert_eq!(again.alias("default"), None);
    let last = Store::open(dir.path(), FAST).unwrap();
    assert_eq!(last.names().count(), 0);
    assert_eq!(last.alias("default"), None);
}

#[test]
fn a_corrupt_file_is_left_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login.keyring");
    let junk = b"LSK1\x01 not really a keyring".to_vec();
    std::fs::write(&path, &junk).unwrap();
    let mut store = Store::open(dir.path(), FAST).unwrap();
    assert_eq!(store.names().count(), 0);
    assert!(matches!(
        store.create("login", "Login", b"pw", 1),
        Err(StoreError::Broken { .. })
    ));
    assert_ne!(store.fresh_name("Login"), "login");
    assert_eq!(std::fs::read(&path).unwrap(), junk);
}

#[test]
fn fresh_names_come_from_labels() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), FAST).unwrap();
    assert_eq!(store.fresh_name("My Keys!"), "my_keys");
    assert_eq!(store.fresh_name("!!!"), "keyring");
    store.create("my_keys", "My Keys", b"pw", 1).unwrap();
    assert_eq!(store.fresh_name("My Keys"), "my_keys_2");
    assert!(valid_name(&store.fresh_name(&"x".repeat(300))));
}

#[test]
fn names_that_could_escape_the_directory_are_not_valid() {
    for bad in ["", "..", "a/b", ".hidden", "a b", "a\0"] {
        assert!(!valid_name(bad), "{bad:?}");
    }
    assert!(valid_name("login"));
}
