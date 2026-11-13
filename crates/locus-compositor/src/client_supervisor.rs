//! Keeps a first-party client (`locus-bar`, `locus-wallpaper`,
//! `locus-polkit`) running beside the compositor.
//!
//! The client is spawned like any child (so it gets `WAYLAND_DISPLAY`,
//! `LOCUS_SOCKET` and `DISPLAY`) with its hand-off written to stdin as one
//! JSON object, then stdin closed. The pipe is non-blocking and written
//! from the event loop as the client reads it: a stopped client must not
//! stop the compositor. Its exit is noticed by the 1 s tick. It is
//! restarted after 1 s, the delay doubling up to 30 s and reset once a
//! client ran 60 s; exit code `3` (incompatible protocol) or a failed
//! spawn stops the supervision. Times come from the compositor's clock.
//! When the compositor exits the client is left to end on Wayland EOF.

use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use locus_config::{BarHandoff, PolkitHandoff, ValidConfig, WallpaperHandoff};
use locus_core::Command;
use serde::Serialize;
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

/// Exit code with which a client asks not to be restarted.
const INCOMPATIBLE: i32 = 3;

/// Which binary the compositor runs for a first-party client.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClientSpec {
    /// None.
    #[default]
    Disabled,
    /// The client's environment variable (`LOCUS_BAR`, `LOCUS_WALLPAPER`,
    /// `LOCUS_POLKIT`),
    /// else the binary of its name next to the running executable, else on
    /// `PATH`; none found is a warning, not an error.
    Auto,
    Command(Command),
}

/// A client's name and the variable naming its binary.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Client {
    pub(crate) name: &'static str,
    pub(crate) env: &'static str,
}

pub(crate) const BAR: Client = Client {
    name: "locus-bar",
    env: "LOCUS_BAR",
};

pub(crate) const WALLPAPER: Client = Client {
    name: "locus-wallpaper",
    env: "LOCUS_WALLPAPER",
};

pub(crate) const POLKIT: Client = Client {
    name: "locus-polkit",
    env: "LOCUS_POLKIT",
};

/// The clients' hand-offs, taken from the config before it is split.
#[derive(Debug)]
pub(crate) struct Handoffs {
    bar: BarHandoff,
    wallpaper: WallpaperHandoff,
    polkit: PolkitHandoff,
}

/// One supervisor per first-party client.
#[derive(Debug)]
pub(crate) struct Supervisors {
    pub(crate) bar: ClientSupervisor,
    pub(crate) wallpaper: ClientSupervisor,
    pub(crate) polkit: ClientSupervisor,
}

impl Handoffs {
    pub(crate) fn new(config: &ValidConfig) -> Self {
        Self {
            bar: BarHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            wallpaper: WallpaperHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            polkit: PolkitHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
        }
    }

    /// The bar when the config enables it, the wallpaper when the config
    /// names an image, the polkit agent when the config enables it.
    pub(crate) fn supervisors(
        &self,
        bar: ClientSpec,
        wallpaper: ClientSpec,
        polkit: ClientSpec,
    ) -> Supervisors {
        Supervisors {
            bar: ClientSupervisor::new(BAR, bar, self.bar.bar.enabled, &self.bar),
            wallpaper: ClientSupervisor::new(
                WALLPAPER,
                wallpaper,
                !self.wallpaper.wallpaper.is_empty(),
                &self.wallpaper,
            ),
            polkit: ClientSupervisor::new(POLKIT, polkit, self.polkit.enabled, &self.polkit),
        }
    }
}

#[derive(Debug)]
pub(crate) struct ClientSupervisor {
    client: Client,
    command: Option<Command>,
    handoff: Rc<[u8]>,
    child: Option<(Child, Instant)>,
    delay: Duration,
    restart_at: Option<Instant>,
    spawns: u32,
}

impl ClientSupervisor {
    /// Nothing runs for `ClientSpec::Disabled` or when the config does not
    /// `want` the client.
    pub(crate) fn new(
        client: Client,
        spec: ClientSpec,
        want: bool,
        handoff: &impl Serialize,
    ) -> Self {
        let command = if want {
            match spec {
                ClientSpec::Disabled => None,
                ClientSpec::Auto => discover(client),
                ClientSpec::Command(command) => Some(command),
            }
        } else {
            None
        };
        let handoff = match serde_json::to_vec(handoff) {
            Ok(json) => json.into(),
            Err(err) => {
                error!(%err, client = client.name, "hand-off not encoded; not started");
                return Self::none(client);
            }
        };
        Self {
            command,
            handoff,
            ..Self::none(client)
        }
    }

    /// Runs nothing.
    pub(crate) fn none(client: Client) -> Self {
        Self {
            client,
            command: None,
            handoff: Rc::from(&[][..]),
            child: None,
            delay: FIRST_DELAY,
            restart_at: None,
            spawns: 0,
        }
    }

    /// Spawns the client now; its hand-off is written from `handle`.
    pub(crate) fn start(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) {
        let Some(command) = &self.command else {
            return;
        };
        let name = self.client.name;
        self.restart_at = None;
        let Some(mut child) = spawn::spawn_with(command, session, Stdio::piped()) else {
            error!("{name} could not be started; not running it this session");
            self.command = None;
            return;
        };
        if let Some(stdin) = child.stdin.take() {
            write_handoff(handle, stdin, Rc::clone(&self.handoff), name);
        }
        self.spawns += 1;
        self.child = Some((child, now));
    }

    /// Notices an exited client and restarts it when its delay has passed.
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) {
        let name = self.client.name;
        if let Some((child, started)) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    let started = *started;
                    self.child = None;
                    if status.code() == Some(INCOMPATIBLE) {
                        error!(
                            %status,
                            "{name} does not match this compositor; not restarting it"
                        );
                        self.command = None;
                        return;
                    }
                    if now.saturating_duration_since(started) >= HEALTHY {
                        self.delay = FIRST_DELAY;
                    }
                    warn!(%status, restart_in = ?self.delay, "{name} exited");
                    self.restart_at = Some(now + self.delay);
                    self.delay = (self.delay * 2).min(MAX_DELAY);
                }
                Err(err) => warn!(%err, "waiting for {name}"),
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

/// Writes `handoff` to the client's stdin whenever the pipe has room, then
/// closes it. A client that exits first ends the write with `EPIPE`.
fn write_handoff(
    handle: &LoopHandle<'static, LocusState>,
    stdin: ChildStdin,
    handoff: Rc<[u8]>,
    name: &'static str,
) {
    if let Err(err) = rustix::fs::fcntl_setfl(&stdin, OFlags::NONBLOCK) {
        warn!(%err, "{name} hand-off pipe left blocking; no hand-off");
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
                    warn!(%err, "writing the {name} hand-off");
                    return Ok(PostAction::Remove);
                }
            }
        }
        Ok(PostAction::Remove)
    });
    if let Err(err) = inserted {
        warn!(%err, "{name} hand-off not written");
    }
}

fn discover(client: Client) -> Option<Command> {
    let Client { name, env } = client;
    let found = std::env::var_os(env)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let beside = std::env::current_exe().ok()?.with_file_name(name);
            beside.is_file().then_some(beside)
        })
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|dir| dir.join(name))
                .find(|path| path.is_file())
        });
    let Some(path) = found else {
        warn!("no {name} found ({env}, next to this executable, PATH); not running it");
        return None;
    };
    info!(path = %path.display(), "{name}");
    Command::new([path.to_string_lossy().into_owned()]).ok()
}
