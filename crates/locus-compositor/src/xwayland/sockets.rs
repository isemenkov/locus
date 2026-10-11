//! The X display Locus reserves for satellite: a lock file and its
//! listening sockets, held for the whole session.
//!
//! From `:0` up to `:32`, the lock `{base}/.X{N}-lock` is created with
//! `O_EXCL` (holding the owner's pid, as X servers write it); a lock whose
//! pid is dead or unreadable is removed and taken again once. With the lock
//! held, the abstract `@/tmp/.X11-unix/X{N}` and the path
//! `{base}/.X11-unix/X{N}` are bound. Any step failing moves on to `N+1`.
//! Dropping removes the path socket and the lock.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::{Path, PathBuf};

use smithay::reexports::rustix;
use tracing::{debug, info, warn};

/// The last display tried.
pub(crate) const MAX_DISPLAY: u32 = 32;

/// Where X servers keep their locks and sockets.
const DEFAULT_BASE: &str = "/tmp";

pub(crate) struct Sockets {
    display: u32,
    lock: PathBuf,
    path: PathBuf,
    listeners: Vec<UnixListener>,
}

impl std::fmt::Debug for Sockets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sockets")
            .field("display", &self.display)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Sockets {
    /// The first free display under `/tmp` with its abstract socket, or
    /// under `base` without one.
    pub(crate) fn bind(base: Option<&Path>) -> Option<Self> {
        let (base, abstract_socket) = match base {
            Some(base) => (base, false),
            None => (Path::new(DEFAULT_BASE), true),
        };
        let found = first_free(|n| match Self::bind_display(base, n, abstract_socket) {
            Ok(sockets) => sockets,
            Err(err) => {
                debug!(display = n, %err, "X display taken");
                None
            }
        });
        if let Some(sockets) = &found {
            info!(display = sockets.display, "X display reserved");
        } else {
            warn!("no free X display in :0..=:{MAX_DISPLAY}; no X11 apps");
        }
        found
    }

    fn bind_display(base: &Path, display: u32, abstract_socket: bool) -> io::Result<Option<Self>> {
        let lock = base.join(format!(".X{display}-lock"));
        if !take_lock(&lock)? {
            return Ok(None);
        }
        let mut sockets = Self {
            display,
            lock,
            path: base.join(".X11-unix").join(format!("X{display}")),
            listeners: Vec::with_capacity(2),
        };
        if abstract_socket {
            let name = format!("/tmp/.X11-unix/X{display}");
            let addr = SocketAddr::from_abstract_name(name.as_bytes())?;
            sockets.listeners.push(UnixListener::bind_addr(&addr)?);
        }
        let dir = base.join(".X11-unix");
        if !dir.is_dir() {
            fs::create_dir(&dir)?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o1777))?;
        }
        match fs::remove_file(&sockets.path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        sockets.listeners.push(UnixListener::bind(&sockets.path)?);
        for listener in &sockets.listeners {
            listener.set_nonblocking(true)?;
        }
        Ok(Some(sockets))
    }

    pub(crate) fn display(&self) -> u32 {
        self.display
    }

    /// Closes the listeners and removes the socket file, keeping the lock:
    /// X clients then fail to connect instead of waiting.
    pub(crate) fn close(&mut self) {
        self.listeners.clear();
        if let Err(err) = fs::remove_file(&self.path)
            && err.kind() != io::ErrorKind::NotFound
        {
            warn!(path = %self.path.display(), %err, "X socket not removed");
        }
    }

    /// The abstract socket first, when there is one.
    pub(crate) fn listeners(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.listeners.iter().map(AsFd::as_fd)
    }
}

impl Drop for Sockets {
    fn drop(&mut self) {
        for path in [&self.path, &self.lock] {
            if let Err(err) = fs::remove_file(path)
                && err.kind() != io::ErrorKind::NotFound
            {
                warn!(path = %path.display(), %err, "X display not cleaned up");
            }
        }
    }
}

/// The first display from `:0` to `:MAX_DISPLAY` that `take` reserves.
pub(crate) fn first_free<T>(take: impl FnMut(u32) -> Option<T>) -> Option<T> {
    (0..=MAX_DISPLAY).find_map(take)
}

/// A lock file's content: the pid right-aligned in ten characters.
pub(crate) fn lock_content(pid: u32) -> String {
    format!("{pid:>10}\n")
}

/// The pid a lock file names; `None` when it names none.
pub(crate) fn lock_pid(content: &str) -> Option<i32> {
    content.trim().parse().ok().filter(|&pid| pid > 0)
}

fn alive(pid: i32) -> bool {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return false;
    };
    !matches!(
        rustix::process::test_kill_process(pid),
        Err(rustix::io::Errno::SRCH)
    )
}

/// Creates `path` for this process. An existing lock whose owner is dead
/// or unknown is replaced once; a live one means the display is taken.
fn take_lock(path: &Path) -> io::Result<bool> {
    for _ in 0..2 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o444)
            .open(path)
        {
            Ok(mut file) => {
                file.write_all(lock_content(std::process::id()).as_bytes())?;
                return Ok(true);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let owner = fs::read_to_string(path).ok().and_then(|c| lock_pid(&c));
                if owner.is_some_and(alive) {
                    return Ok(false);
                }
                debug!(path = %path.display(), ?owner, "stale X lock removed");
                fs::remove_file(path)?;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn the_search_skips_taken_displays_and_stops_at_32() {
        let taken: HashSet<u32> = [0, 1, 3].into();
        assert_eq!(first_free(|d| (!taken.contains(&d)).then_some(d)), Some(2));
        let mut tried = Vec::new();
        let none: Option<u32> = first_free(|d| {
            tried.push(d);
            None
        });
        assert_eq!(none, None);
        assert_eq!(tried, (0..=32).collect::<Vec<_>>());
    }

    #[test]
    fn the_lock_names_the_pid_like_an_x_server() {
        assert_eq!(lock_content(1234), "      1234\n");
        assert_eq!(lock_pid("      1234\n"), Some(1234));
        assert_eq!(lock_pid("garbage"), None);
        assert_eq!(lock_pid(""), None);
        assert_eq!(lock_pid("0"), None);
    }

    #[test]
    fn a_stale_lock_is_reclaimed_and_a_live_one_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let dead = std::process::Command::new("true").spawn().unwrap();
        let dead_pid = dead.id();
        let mut dead = dead;
        dead.wait().unwrap();
        fs::write(dir.path().join(".X0-lock"), lock_content(dead_pid)).unwrap();
        fs::write(dir.path().join(".X1-lock"), "not a pid").unwrap();
        fs::write(
            dir.path().join(".X2-lock"),
            lock_content(std::process::id()),
        )
        .unwrap();
        let first = Sockets::bind(Some(dir.path())).unwrap();
        assert_eq!(first.display(), 0);
        let second = Sockets::bind(Some(dir.path())).unwrap();
        assert_eq!(second.display(), 1);
        let third = Sockets::bind(Some(dir.path())).unwrap();
        assert_eq!(third.display(), 3);
        assert_eq!(
            fs::read_to_string(dir.path().join(".X0-lock")).unwrap(),
            lock_content(std::process::id())
        );
    }

    #[test]
    fn the_socket_lives_as_long_as_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let sockets = Sockets::bind(Some(dir.path())).unwrap();
        let socket = dir.path().join(".X11-unix/X0");
        let lock = dir.path().join(".X0-lock");
        assert!(socket.exists() && lock.exists());
        assert_eq!(sockets.listeners().count(), 1);
        let mode = fs::metadata(dir.path().join(".X11-unix"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o1777);
        UnixStream::connect(&socket).unwrap();
        drop(sockets);
        assert!(!socket.exists() && !lock.exists());
    }

    #[test]
    fn closing_keeps_the_display_reserved() {
        let dir = tempfile::tempdir().unwrap();
        let mut sockets = Sockets::bind(Some(dir.path())).unwrap();
        sockets.close();
        assert!(UnixStream::connect(dir.path().join(".X11-unix/X0")).is_err());
        assert_eq!(sockets.listeners().count(), 0);
        let other = Sockets::bind(Some(dir.path())).unwrap();
        assert_eq!(other.display(), 1);
        drop(sockets);
        assert!(!dir.path().join(".X0-lock").exists());
    }

    #[test]
    fn two_reservations_get_different_displays() {
        let dir = tempfile::tempdir().unwrap();
        let a = Sockets::bind(Some(dir.path())).unwrap();
        let b = Sockets::bind(Some(dir.path())).unwrap();
        assert_ne!(a.display(), b.display());
    }

    #[test]
    fn a_leftover_socket_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".X11-unix")).unwrap();
        fs::write(dir.path().join(".X11-unix/X0"), "").unwrap();
        let sockets = Sockets::bind(Some(dir.path())).unwrap();
        assert_eq!(sockets.display(), 0);
        UnixStream::connect(dir.path().join(".X11-unix/X0")).unwrap();
    }
}
