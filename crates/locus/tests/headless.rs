use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn headless_session_listens_on_a_socket() {
    let runtime = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_locus"))
        .env("LOCUS_BACKEND", "headless")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("RUST_LOG", "error")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let socket = runtime.path().join("wayland-1");
    let deadline = Instant::now() + Duration::from_secs(20);
    let connected = loop {
        if let Ok(stream) = UnixStream::connect(&socket) {
            break Some(stream);
        }
        if Instant::now() > deadline || child.try_wait().unwrap().is_some() {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let ipc = runtime.path().join("locus").join("wayland-1.sock");
    let ipc_reply = connected.as_ref().and_then(|_| version(&ipc));
    let alive = child.try_wait().unwrap().is_none();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(connected.is_some(), "no socket at {}", socket.display());
    assert!(alive, "locus exited early");
    let reply = ipc_reply.unwrap_or_else(|| panic!("no IPC socket at {}", ipc.display()));
    assert!(reply.contains("\"type\":\"version\""), "{reply}");
}

/// A `version` request over the IPC socket at `path`.
fn version(path: &Path) -> Option<String> {
    let mut stream = UnixStream::connect(path).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    stream
        .write_all(b"{\"v\":1,\"id\":1,\"type\":\"version\"}\n")
        .ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    Some(line)
}

#[test]
fn locus_record_writes_a_log_that_ends_with_a_checkpoint() {
    use std::os::unix::fs::PermissionsExt;

    let runtime = tempfile::tempdir().unwrap();
    let log = runtime.path().join("session.jsonl");
    std::fs::write(&log, "old contents\n").unwrap();
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_locus"))
        .env("LOCUS_BACKEND", "headless")
        .env("LOCUS_RECORD", &log)
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("RUST_LOG", "error")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let ipc = runtime.path().join("locus").join("wayland-1.sock");
    let deadline = Instant::now() + Duration::from_secs(20);
    let stream = loop {
        if let Ok(stream) = UnixStream::connect(&ipc) {
            break Some(stream);
        }
        if Instant::now() > deadline || child.try_wait().unwrap().is_some() {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let Some(mut stream) = stream else {
        child.kill().unwrap();
        panic!("no IPC socket at {}", ipc.display());
    };
    stream
        .write_all(b"{\"v\":1,\"id\":1,\"type\":\"action\",\"action\":{\"type\":\"quit\"}}\n")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.is_some_and(|s| s.success()), "{status:?}");
    let mode = std::fs::metadata(&log).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("{\"type\":\"header\",\"v\":1,"),
        "{text}"
    );
    assert!(text.contains("\"output_added\""), "{text}");
    assert!(text.contains("\"quit\""), "{text}");
    let last = lines.last().unwrap();
    assert!(last.starts_with("{\"type\":\"checkpoint\""), "{text}");
}
