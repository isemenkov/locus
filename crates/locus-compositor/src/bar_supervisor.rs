//! Keeps `locus-bar` running beside the compositor.
//!
//! The bar is spawned like any child (so it gets `WAYLAND_DISPLAY`,
//! `LOCUS_SOCKET` and `DISPLAY`) with its [`BarHandoff`] written to stdin as one JSON
//! object, then stdin closed. The pipe is non-blocking and written from the
//! event loop as the bar reads it: a stopped bar must not stop the
//! compositor. Its exit is noticed by the 1 s tick. It is
//! restarted after 1 s, the delay doubling up to 30 s and reset once a bar
//! ran 60 s; exit code `3` (incompatible protocol) or a failed spawn stops
//! the supervision. Times come from the compositor's clock. When the
//! compositor exits the bar is left to end on Wayland EOF.

use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use locus_config::BarHandoff;
use locus_core::Command;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::rustix;
use smithay::reexports::rustix::fs::OFlags;
use tracing::{error, info, warn};

use crate::spawn;
use crate::state::LocusState;

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);
const HEALTHY: Duration = Duration::from_secs(60);

/// Exit code with which a bar asks not to be restarted.
const INCOMPATIBLE: i32 = 3;

/// Which bar the compositor runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BarSpec {
    /// None.
    #[default]
    Disabled,
    /// `LOCUS_BAR`, else `locus-bar` next to the running executable, else
    /// `locus-bar` on `PATH`; none found is a warning, not an error.
    Auto,
    Command(Command),
}

#[derive(Debug)]
pub(crate) struct BarSupervisor {
    command: Option<Command>,
    handoff: Rc<[u8]>,
    child: Option<(Child, Instant)>,
    delay: Duration,
    restart_at: Option<Instant>,
    spawns: u32,
}

impl BarSupervisor {
    /// No bar for `BarSpec::Disabled` or a disabled bar config.
    pub(crate) fn new(spec: BarSpec, handoff: &BarHandoff) -> Self {
        let command = if handoff.bar.enabled {
            match spec {
                BarSpec::Disabled => None,
                BarSpec::Auto => discover(),
                BarSpec::Command(command) => Some(command),
            }
        } else {
            None
        };
        let handoff = match serde_json::to_vec(handoff) {
            Ok(json) => json.into(),
            Err(err) => {
                error!(%err, "bar hand-off not encoded; no bar");
                return Self::default();
            }
        };
        Self {
            command,
            handoff,
            child: None,
            delay: FIRST_DELAY,
            restart_at: None,
            spawns: 0,
        }
    }
}

/// No bar.
impl Default for BarSupervisor {
    fn default() -> Self {
        Self {
            command: None,
            handoff: Rc::from(&[][..]),
            child: None,
            delay: FIRST_DELAY,
            restart_at: None,
            spawns: 0,
        }
    }
}

impl BarSupervisor {
    /// Spawns the bar now; its hand-off is written from `handle`.
    pub(crate) fn start(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) {
        let Some(command) = &self.command else {
            return;
        };
        self.restart_at = None;
        let Some(mut child) = spawn::spawn_with(command, session, Stdio::piped()) else {
            error!("locus-bar could not be started; no bar this session");
            self.command = None;
            return;
        };
        if let Some(stdin) = child.stdin.take() {
            write_handoff(handle, stdin, Rc::clone(&self.handoff));
        }
        self.spawns += 1;
        self.child = Some((child, now));
    }

    /// Notices an exited bar and restarts it when its delay has passed.
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) {
        if let Some((child, started)) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    let started = *started;
                    self.child = None;
                    if status.code() == Some(INCOMPATIBLE) {
                        error!(
                            %status,
                            "locus-bar does not match this compositor; not restarting it"
                        );
                        self.command = None;
                        return;
                    }
                    if now.saturating_duration_since(started) >= HEALTHY {
                        self.delay = FIRST_DELAY;
                    }
                    warn!(%status, restart_in = ?self.delay, "locus-bar exited");
                    self.restart_at = Some(now + self.delay);
                    self.delay = (self.delay * 2).min(MAX_DELAY);
                }
                Err(err) => warn!(%err, "waiting for locus-bar"),
            }
        }
        if self.restart_at.is_some_and(|at| now >= at) {
            self.start(now, session, handle);
        }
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

    #[cfg_attr(
        not(feature = "test-support"),
        allow(dead_code, reason = "inspected by tests")
    )]
    pub(crate) fn restart_at(&self) -> Option<Instant> {
        self.restart_at
    }
}

/// Writes `handoff` to the bar's stdin whenever the pipe has room, then
/// closes it. A bar that exits first ends the write with `EPIPE`.
fn write_handoff(handle: &LoopHandle<'static, LocusState>, stdin: ChildStdin, handoff: Rc<[u8]>) {
    if let Err(err) = rustix::fs::fcntl_setfl(&stdin, OFlags::NONBLOCK) {
        warn!(%err, "bar hand-off pipe left blocking; no hand-off");
        return;
    }
    let mut written = 0;
    let source = Generic::new(stdin, Interest::WRITE, Mode::Level);
    let inserted = handle.insert_source(source, move |_, stdin, _| {
        while written < handoff.len() {
            match (&**stdin).write(&handoff[written..]) {
                Ok(n) => written += n,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    warn!(%err, "writing the bar hand-off");
                    return Ok(PostAction::Remove);
                }
            }
        }
        Ok(PostAction::Remove)
    });
    if let Err(err) = inserted {
        warn!(%err, "bar hand-off not written");
    }
}

fn discover() -> Option<Command> {
    let found = std::env::var_os("LOCUS_BAR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let beside = std::env::current_exe().ok()?.with_file_name("locus-bar");
            beside.is_file().then_some(beside)
        })
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|dir| dir.join("locus-bar"))
                .find(|path| path.is_file())
        });
    let Some(path) = found else {
        warn!("no locus-bar found (LOCUS_BAR, next to this executable, PATH); no bar");
        return None;
    };
    info!(path = %path.display(), "bar");
    Command::new([path.to_string_lossy().into_owned()]).ok()
}
