//! X11 apps through `xwayland-satellite`, started on demand.
//!
//! Locus reserves an X display at startup ([`Sockets`]), so children get a
//! `DISPLAY` that a satellite restart never changes. While no satellite
//! runs, the listeners are calloop sources; the first readable one makes
//! Locus stop watching and spawn `xwayland-satellite :N -listenfd A
//! -listenfd B`, which accepts the waiting connection itself. Its exit is
//! noticed by the 1 s tick and Locus watches again; three exits within
//! 5 s of their spawn in a row stop it for the session: the sockets close
//! (X clients fail to connect) but the display stays reserved and
//! `DISPLAY` set.
//!
//! Satellite needs `-listenfd` (0.7 and later), checked once at startup
//! with `--test-listenfd-support`. Nothing here stops the compositor:
//! every failure means a session without X11 apps.

mod sockets;

use std::ffi::{OsStr, OsString};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use locus_core::Command;
use locus_ipc::XwaylandStatus;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::rustix;
use smithay::reexports::rustix::io::FdFlags;
use smithay::reexports::wayland_server::Resource;
use tracing::{error, info, warn};

pub(crate) use self::sockets::Sockets;
use crate::XwaylandSpec;
use crate::spawn;
use crate::state::LocusState;

/// Environment variable naming the satellite binary.
pub(crate) const SATELLITE_ENV: &str = "LOCUS_XWAYLAND_SATELLITE";

/// A satellite exiting sooner than this after its spawn failed to start.
const QUICK_EXIT: Duration = Duration::from_secs(5);

/// Quick exits in a row after which satellite is not started again.
const MAX_QUICK_EXITS: u32 = 3;

const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(1);

/// Counts satellites that failed to start, in a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CrashLoop {
    quick: u32,
}

impl CrashLoop {
    /// A satellite exited after running `ran`; `false` once too many quick
    /// exits came in a row.
    pub(crate) fn exited(&mut self, ran: Duration) -> bool {
        if ran < QUICK_EXIT {
            self.quick += 1;
        } else {
            self.quick = 0;
        }
        self.quick < MAX_QUICK_EXITS
    }
}

#[derive(Debug)]
pub(crate) struct Xwayland {
    command: Command,
    sockets: Sockets,
    display: OsString,
    watching: Vec<RegistrationToken>,
    /// A listener became readable since the last loop turn.
    connected: bool,
    child: Option<(Child, Instant)>,
    crashes: CrashLoop,
    /// Crash-looped: nothing is watched or spawned any more.
    stopped: bool,
    spawns: u32,
    /// The pid whose Wayland windows count as X11 windows, instead of the
    /// satellite's.
    #[cfg(feature = "test-support")]
    pub(crate) client_pid: Option<u32>,
}

impl Xwayland {
    /// The display for `spec`, when enabled, found, recent enough and a
    /// display is free. Locks and sockets go under `base` instead of
    /// `/tmp` when given, without an abstract socket.
    pub(crate) fn new(spec: XwaylandSpec, enabled: bool, base: Option<&Path>) -> Option<Self> {
        if !enabled {
            info!("xwayland disabled in the config; no X11 apps");
            return None;
        }
        let command = match spec {
            XwaylandSpec::Disabled => return None,
            XwaylandSpec::Auto => discover()?,
            XwaylandSpec::Command(command) => command,
        };
        if !supports_listenfd(&command) {
            warn!("xwayland-satellite too old (needs ≥ 0.7 for -listenfd); no X11 apps");
            return None;
        }
        let sockets = Sockets::bind(base)?;
        let display = OsString::from(format!(":{}", sockets.display()));
        Some(Self {
            command,
            sockets,
            display,
            watching: Vec::new(),
            connected: false,
            child: None,
            crashes: CrashLoop::default(),
            stopped: false,
            spawns: 0,
            #[cfg(feature = "test-support")]
            client_pid: None,
        })
    }

    /// `DISPLAY` for children.
    pub(crate) fn display(&self) -> &OsStr {
        &self.display
    }

    pub(crate) fn status(&self, client_windows: u32) -> XwaylandStatus {
        XwaylandStatus {
            display: self.display.to_string_lossy().into_owned(),
            running: self.child.is_some(),
            client_windows,
        }
    }

    /// The pid of the satellite's Wayland connection.
    fn client_pid(&self) -> Option<u32> {
        #[cfg(feature = "test-support")]
        if let Some(pid) = self.client_pid {
            return Some(pid);
        }
        self.child.as_ref().map(|(child, _)| child.id())
    }

    #[cfg_attr(
        not(feature = "test-support"),
        allow(dead_code, reason = "inspected by tests")
    )]
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|(child, _)| child.id())
    }

    #[cfg_attr(
        not(feature = "test-support"),
        allow(dead_code, reason = "inspected by tests")
    )]
    pub(crate) fn spawns(&self) -> u32 {
        self.spawns
    }

    /// The command line satellite is started with.
    fn argv(&self) -> Option<Command> {
        let mut argv: Vec<String> = std::iter::once(self.command.program().to_owned())
            .chain(self.command.args().iter().cloned())
            .collect();
        argv.push(self.display.to_string_lossy().into_owned());
        for fd in self.sockets.listeners() {
            argv.push("-listenfd".to_owned());
            argv.push(fd.as_raw_fd().to_string());
        }
        Command::new(argv).ok()
    }
}

impl LocusState {
    /// Watches the X sockets for the first client.
    pub(crate) fn xwayland_watch(&mut self) {
        let Some(xwayland) = &mut self.xwayland else {
            return;
        };
        if xwayland.stopped || !xwayland.watching.is_empty() {
            return;
        }
        let fds: Vec<_> = xwayland
            .sockets
            .listeners()
            .map(|fd| fd.try_clone_to_owned())
            .collect();
        for fd in fds {
            let fd = match fd {
                Ok(fd) => fd,
                Err(err) => {
                    error!(%err, "X socket not watched");
                    continue;
                }
            };
            let source = Generic::new(fd, Interest::READ, Mode::Level);
            match self.handle.insert_source(source, |_, _, state| {
                if let Some(xwayland) = &mut state.xwayland {
                    xwayland.connected = true;
                }
                Ok(PostAction::Continue)
            }) {
                Ok(token) => xwayland.watching.push(token),
                Err(err) => error!(%err, "X socket not watched"),
            }
        }
    }

    /// Starts satellite for a client waiting on an X socket. Called after
    /// the event sources, outside their callbacks, so the sources can go.
    pub(crate) fn xwayland_connected(&mut self) {
        let Some(xwayland) = &mut self.xwayland else {
            return;
        };
        if !std::mem::take(&mut xwayland.connected) {
            return;
        }
        for token in xwayland.watching.drain(..) {
            self.handle.remove(token);
        }
        let now = self.clock.now();
        let session = spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: None,
            activation: None,
        };
        let child = spawn_satellite(xwayland, session);
        xwayland.spawns += 1;
        match child {
            Some(child) => xwayland.child = Some((child, now)),
            None => self.xwayland_exited(Duration::ZERO),
        }
    }

    /// Notices an exited satellite.
    pub(crate) fn xwayland_tick(&mut self) {
        let Some(xwayland) = &mut self.xwayland else {
            return;
        };
        let Some((child, started)) = &mut xwayland.child else {
            return;
        };
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                let ran = self.clock.now().saturating_duration_since(*started);
                xwayland.child = None;
                warn!(%status, ?ran, "xwayland-satellite exited");
                self.xwayland_exited(ran);
            }
            Err(err) => warn!(%err, "waiting for xwayland-satellite"),
        }
    }

    fn xwayland_exited(&mut self, ran: Duration) {
        let Some(xwayland) = &mut self.xwayland else {
            return;
        };
        if xwayland.crashes.exited(ran) {
            self.xwayland_watch();
        } else {
            error!("xwayland-satellite keeps failing; no X11 apps this session");
            xwayland.stopped = true;
            xwayland.sockets.close();
        }
    }

    /// `debug state`'s view of the X display.
    pub(crate) fn xwayland_status(&self) -> Option<XwaylandStatus> {
        let xwayland = self.xwayland.as_ref()?;
        let pid = xwayland.client_pid();
        let windows = self
            .windows
            .mapped()
            .filter_map(|(_, entry)| entry.toplevel()?.wl_surface().client())
            .filter_map(|client| client.get_credentials(&self.display).ok())
            .filter(|credentials| {
                pid.is_some_and(|pid| u32::try_from(credentials.pid).is_ok_and(|p| p == pid))
            })
            .count();
        Some(xwayland.status(u32::try_from(windows).unwrap_or(u32::MAX)))
    }
}

/// Spawns satellite with the listeners inherited. Their `FD_CLOEXEC` is
/// cleared only around the spawn: safe while the compositor is the one
/// thread that spawns (docs/architecture/compositor.md).
fn spawn_satellite(xwayland: &Xwayland, session: spawn::Session<'_>) -> Option<Child> {
    let argv = xwayland.argv()?;
    let fds: Vec<BorrowedFd<'_>> = xwayland.sockets.listeners().collect();
    let inherit = fds
        .iter()
        .try_for_each(|fd| rustix::io::fcntl_setfd(fd, FdFlags::empty()));
    let child = match inherit {
        Ok(()) => spawn::spawn(&argv, session),
        Err(err) => {
            error!(%err, "X sockets not passed to xwayland-satellite");
            None
        }
    };
    for fd in &fds {
        if let Err(err) = rustix::io::fcntl_setfd(fd, FdFlags::CLOEXEC) {
            error!(%err, "X socket left inheritable");
        }
    }
    child
}

/// `LOCUS_XWAYLAND_SATELLITE`, else `xwayland-satellite` on `PATH`.
fn discover() -> Option<Command> {
    let found = std::env::var_os(SATELLITE_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|dir| dir.join("xwayland-satellite"))
                .find(|path| path.is_file())
        });
    let Some(path) = found else {
        info!("no xwayland-satellite found ({SATELLITE_ENV}, PATH); no X11 apps");
        return None;
    };
    info!(path = %path.display(), "xwayland-satellite");
    Command::new([path.to_string_lossy().into_owned()]).ok()
}

/// Whether `command` takes `-listenfd`: `--test-listenfd-support` exits 0
/// within a second.
fn supports_listenfd(command: &Command) -> bool {
    let spawned = std::process::Command::new(command.program())
        .args(command.args())
        .arg("--test-listenfd-support")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            warn!(program = command.program(), %err, "xwayland-satellite not started");
            return false;
        }
    };
    let deadline = Instant::now() + VERSION_CHECK_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_quick_exits_in_a_row_stop_satellite() {
        let mut crashes = CrashLoop::default();
        assert!(crashes.exited(Duration::from_secs(1)));
        assert!(crashes.exited(Duration::from_millis(4999)));
        assert!(crashes.exited(Duration::from_secs(5)), "ran long enough");
        assert!(crashes.exited(Duration::ZERO));
        assert!(crashes.exited(Duration::ZERO));
        assert!(!crashes.exited(Duration::ZERO));
    }
}
