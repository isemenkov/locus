#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Harness, OUTPUT, config};
use locus_compositor::{CompositorError, HeadlessSpec, IpcSpec, OutputSpec};

fn listen(path: &Path) -> Result<Harness, CompositorError> {
    Harness::try_new(
        config().build(),
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            ipc: IpcSpec::Path(path.to_path_buf()),
            ..HeadlessSpec::default()
        },
    )
}

fn socket(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("locus").join("wayland-9.sock")
}

/// Sends a `version` request over a real connection, dispatching the
/// compositor until the reply arrives.
fn version(h: &mut Harness, path: &Path) -> String {
    let stream = UnixStream::connect(path).unwrap();
    stream.set_nonblocking(true).unwrap();
    (&stream)
        .write_all(b"{\"v\":1,\"id\":1,\"type\":\"version\"}\n")
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    h.wait_for("the version reply", |h| {
        h.comp.dispatch(Duration::ZERO).unwrap();
        reader.read_line(&mut line).is_ok_and(|n| n > 0)
    });
    line
}

#[test]
fn directory_is_created_private_and_the_socket_answers() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    let mut h = listen(&path).unwrap();
    let mode = fs::metadata(path.parent().unwrap())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(h.comp.ipc_socket(), Some(path.as_path()));
    let reply = version(&mut h, &path);
    assert!(reply.contains("\"type\":\"version\""), "{reply}");
}

#[test]
fn an_open_directory_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    fs::DirBuilder::new()
        .mode(0o755)
        .create(path.parent().unwrap())
        .unwrap();
    fs::set_permissions(path.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
    let err = listen(&path).err().expect("0755 directory accepted");
    assert_eq!(err.code(), "ipc");
    assert!(err.to_string().contains("755"), "{err}");
    assert!(!path.exists());
}

#[test]
fn a_file_in_place_of_the_directory_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    fs::write(path.parent().unwrap(), "").unwrap();
    let err = listen(&path).err().expect("file accepted as directory");
    assert_eq!(err.code(), "ipc");
}

#[test]
fn a_stale_socket_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    let mut h = listen(&path).unwrap();
    let reply = version(&mut h, &path);
    assert!(reply.contains("\"type\":\"version\""), "{reply}");
}

#[test]
fn a_live_socket_is_not_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    let mut first = listen(&path).unwrap();
    let err = listen(&path)
        .err()
        .expect("second compositor on one socket");
    assert_eq!(err.code(), "ipc");
    assert!(err.to_string().contains("another Locus"), "{err}");
    let reply = version(&mut first, &path);
    assert!(reply.contains("\"type\":\"version\""), "{reply}");
}

#[test]
fn the_socket_file_is_removed_on_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = socket(&dir);
    let h = listen(&path).unwrap();
    assert!(path.exists());
    drop(h);
    assert!(!path.exists());
}
