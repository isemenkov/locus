#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::collections::BTreeMap;

use common::FAST;
use locus_secrets::store::format::{FormatError, SecretBytes};
use locus_secrets::store::{Keyring, KeyringError, NewItem};

fn attrs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn item(label: &str, pairs: &[(&str, &str)], secret: &[u8]) -> NewItem {
    NewItem {
        label: label.into(),
        attributes: attrs(pairs),
        secret: SecretBytes::copy_of(secret),
        content_type: "text/plain".into(),
    }
}

fn filled() -> Keyring {
    let mut keyring = Keyring::create("Login", b"pw", FAST, 100).unwrap();
    keyring
        .create_item(
            item("Gramdy", &[("service", "gramdy"), ("user", "ann")], b"s1"),
            false,
            101,
        )
        .unwrap();
    keyring
        .create_item(
            item("Mail", &[("service", "mail"), ("user", "ann")], b"s2"),
            false,
            102,
        )
        .unwrap();
    keyring
}

#[test]
fn items_are_found_unlocked_and_locked_alike() {
    let mut keyring = filled();
    assert_eq!(keyring.search(&attrs(&[("user", "ann")])), [1, 2]);
    assert_eq!(keyring.search(&attrs(&[("service", "mail")])), [2]);
    assert_eq!(
        keyring.search(&attrs(&[("service", "nope")])),
        Vec::<u32>::new()
    );
    let bytes = keyring.encode().unwrap();
    let mut locked = Keyring::decode(&bytes).unwrap();
    assert!(locked.is_locked());
    assert_eq!(locked.ids(), [1, 2]);
    assert_eq!(locked.search(&attrs(&[("user", "ann")])), [1, 2]);
    assert_eq!(locked.search(&attrs(&[("service", "mail")])), [2]);
    assert_eq!(locked.item(1), None);
    assert_eq!(locked.label(), None);
    locked.unlock(b"pw").unwrap();
    assert_eq!(locked.label(), Some("Login"));
    assert_eq!(locked.item(2).unwrap().secret.0, b"s2");
    assert_eq!(locked.times(), Some((100, 102)));
}

#[test]
fn a_wrong_password_is_refused_and_leaves_it_locked() {
    let bytes = filled().encode().unwrap();
    let mut keyring = Keyring::decode(&bytes).unwrap();
    assert!(matches!(
        keyring.unlock(b"nope"),
        Err(KeyringError::WrongPassword)
    ));
    assert!(keyring.is_locked());
    keyring.unlock(b"pw").unwrap();
}

#[test]
fn locking_drops_the_key_and_the_plain_data() {
    let mut keyring = filled();
    keyring.lock();
    assert!(keyring.is_locked());
    assert_eq!(keyring.item(1), None);
    assert!(matches!(
        keyring.create_item(item("x", &[], b"x"), false, 1),
        Err(KeyringError::Locked)
    ));
    assert!(matches!(
        keyring.set_label("x", 1),
        Err(KeyringError::Locked)
    ));
    let bytes = keyring.encode().unwrap();
    let mut again = Keyring::decode(&bytes).unwrap();
    again.unlock(b"pw").unwrap();
    assert_eq!(again.ids(), [1, 2]);
}

#[test]
fn replace_overwrites_the_item_with_the_same_attributes() {
    let mut keyring = filled();
    let pairs = [("service", "gramdy"), ("user", "ann")];
    let (id, replaced) = keyring
        .create_item(item("Gramdy 2", &pairs, b"new"), true, 200)
        .unwrap();
    assert_eq!((id, replaced), (1, true));
    assert_eq!(keyring.item(1).unwrap().secret.0, b"new");
    assert_eq!(keyring.item(1).unwrap().created, 101);
    let (id, replaced) = keyring
        .create_item(item("dup", &pairs, b"3"), false, 201)
        .unwrap();
    assert_eq!((id, replaced), (3, false));
    assert_eq!(keyring.search(&attrs(&pairs)), [1, 3]);
}

#[test]
fn changed_attributes_are_found_by_their_new_hashes_while_locked() {
    let mut keyring = filled();
    keyring
        .update_item(1, 300, |i| {
            i.attributes = attrs(&[("service", "renamed")]);
        })
        .unwrap();
    keyring.delete_item(2, 301).unwrap();
    assert!(matches!(
        keyring.delete_item(2, 302),
        Err(KeyringError::NoItem)
    ));
    let mut locked = Keyring::decode(&keyring.encode().unwrap()).unwrap();
    assert_eq!(locked.ids(), [1]);
    assert_eq!(locked.search(&attrs(&[("service", "renamed")])), [1]);
    assert_eq!(
        locked.search(&attrs(&[("service", "gramdy")])),
        Vec::<u32>::new()
    );
    locked.unlock(b"pw").unwrap();
    assert_eq!(locked.item(1).unwrap().modified, 300);
}

#[test]
fn any_flipped_byte_keeps_the_file_from_unlocking() {
    let bytes = filled().encode().unwrap();
    for at in 0..bytes.len() {
        let mut flipped = bytes.clone();
        flipped[at] ^= 0x01;
        let opened = Keyring::decode(&flipped).and_then(|mut k| {
            if !k.params().bounded() || k.params().memory_kib > 64 {
                return Err(KeyringError::Format(FormatError::Corrupt("costs".into())));
            }
            k.unlock(b"pw").map(|()| k)
        });
        assert!(opened.is_err(), "byte {at} flipped still unlocks");
    }
}
