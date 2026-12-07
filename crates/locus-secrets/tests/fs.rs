#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::io;
use std::os::unix::fs::PermissionsExt;

use locus_secrets::store::fs::{ensure_dir, keyring_dir, write_atomic, write_atomic_with};

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_failed_write_leaves_the_old_file_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("login.keyring");
    write_atomic(&path, b"old contents").unwrap();
    let failed = write_atomic_with(&path, b"new", |_| Err(io::Error::other("stop")));
    assert!(failed.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"old contents");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    write_atomic(&path, b"new").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn the_keyring_directory_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let keyrings = dir.path().join("a/b/keyrings");
    ensure_dir(&keyrings).unwrap();
    assert_eq!(mode(&keyrings), 0o700);
    std::fs::set_permissions(&keyrings, std::fs::Permissions::from_mode(0o755)).unwrap();
    ensure_dir(&keyrings).unwrap();
    assert_eq!(mode(&keyrings), 0o700);
}

#[test]
fn keyrings_live_under_the_data_home() {
    let data = keyring_dir(|name| (name == "XDG_DATA_HOME").then(|| "/d".into()));
    assert_eq!(data.unwrap(), std::path::Path::new("/d/locus/keyrings"));
    let home = keyring_dir(|name| (name == "HOME").then(|| "/h".into()));
    assert_eq!(
        home.unwrap(),
        std::path::Path::new("/h/.local/share/locus/keyrings")
    );
    assert_eq!(keyring_dir(|_| None), None);
}
