//! Keeps a first-party client (`locus-bar`, `locus-wallpaper`,
//! `locus-polkit`, `locus-secrets`, `locus-greeter`, `locus-lock`) running
//! beside the compositor.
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
//!
//! `locus-secrets` also gets a pipe as stdout and writes `ready` on it
//! once it owns `org.freedesktop.secrets` (or never, when it gives way).
//! At session start autostart waits for it: until that line, the client's
//! exit (stdout closes), or 1 s by the compositor's clock, whichever comes
//! first. A failed spawn or a disabled client opens no wait; restarts
//! release nothing, since autostart already ran.
//!
//! `locus-greeter` runs alone, for the login screen, and the session ends
//! with it: exit `0` (the user is logged in) stops the compositor. Exit
//! `3`, a binary that is missing or does not start, and the third exit in
//! a row within 10 s of its start stop it with an error, so whatever
//! started the compositor can fall back to a text login.
//!
//! `locus-lock` runs on demand, for `Action::Lock`. An exit while the
//! session is unlocked is its end. While the session is locked every exit,
//! `3` and a failed spawn included, is followed by a restart after the
//! usual delay, until the session is unlocked or another locker holds it.

use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, ExitStatus, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use locus_config::{
    BarHandoff, GreeterHandoff, LockHandoff, PolkitHandoff, SecretsHandoff, SecretsMode,
    ValidConfig, WallpaperHandoff,
};
use locus_core::{Action, Command};
use serde::Serialize;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::rustix;
use smithay::reexports::rustix::fs::OFlags;
use tracing::{debug, error, info, warn};

use crate::error::CompositorError;
use crate::spawn;
use crate::state::LocusState;

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);
const HEALTHY: Duration = Duration::from_secs(60);

/// Exit code with which a client asks not to be restarted.
const INCOMPATIBLE: i32 = 3;

/// How long autostart waits for `locus-secrets` at session start.
pub(crate) const READY_LIMIT: Duration = Duration::from_secs(1);
const READY_LINE: &[u8] = b"ready\n";

/// A greeter that exits sooner than this after its start failed quickly;
/// [`QUICK_EXITS`] of those in a row end the session.
const QUICK: Duration = Duration::from_secs(10);
const QUICK_EXITS: u32 = 3;

/// Which binary the compositor runs for a first-party client.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClientSpec {
    /// None.
    #[default]
    Disabled,
    /// The client's environment variable (`LOCUS_BAR`, `LOCUS_WALLPAPER`,
    /// `LOCUS_POLKIT`, `LOCUS_SECRETS`, `LOCUS_GREETER_BIN`, `LOCUS_LOCK`),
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

pub(crate) const SECRETS: Client = Client {
    name: "locus-secrets",
    env: "LOCUS_SECRETS",
};

pub(crate) const GREETER: Client = Client {
    name: "locus-greeter",
    env: "LOCUS_GREETER_BIN",
};

pub(crate) const LOCK: Client = Client {
    name: "locus-lock",
    env: "LOCUS_LOCK",
};

/// The clients' hand-offs, taken from the config before it is split.
#[derive(Debug)]
pub(crate) struct Handoffs {
    bar: BarHandoff,
    wallpaper: WallpaperHandoff,
    polkit: PolkitHandoff,
    secrets: SecretsHandoff,
    greeter: Option<GreeterHandoff>,
    /// `None` for the login screen, where nobody is logged in.
    lock: Option<LockHandoff>,
}

/// One supervisor per first-party client.
#[derive(Debug)]
pub(crate) struct Supervisors {
    pub(crate) bar: ClientSupervisor,
    pub(crate) wallpaper: ClientSupervisor,
    pub(crate) polkit: ClientSupervisor,
    pub(crate) secrets: ClientSupervisor,
    pub(crate) greeter: ClientSupervisor,
    pub(crate) lock: ClientSupervisor,
}

impl Handoffs {
    pub(crate) fn new(config: &ValidConfig) -> Self {
        Self {
            bar: BarHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            wallpaper: WallpaperHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            polkit: PolkitHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            secrets: SecretsHandoff::new(config, locus_ipc::PROTOCOL_VERSION),
            greeter: config
                .is_greeter()
                .then(|| GreeterHandoff::new(config, locus_ipc::PROTOCOL_VERSION)),
            lock: (!config.is_greeter())
                .then(|| LockHandoff::new(config, locus_ipc::PROTOCOL_VERSION)),
        }
    }

    /// The bar when the config enables it, the wallpaper when the config
    /// names an image, the polkit agent when the config enables it, the
    /// Secret Service unless its mode is off, the greeter only for the
    /// login screen, the lock screen (on demand) for every other session.
    pub(crate) fn supervisors(
        &self,
        bar: ClientSpec,
        wallpaper: ClientSpec,
        polkit: ClientSpec,
        secrets: ClientSpec,
        greeter: ClientSpec,
        lock: ClientSpec,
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
            secrets: ClientSupervisor::new(
                SECRETS,
                secrets,
                self.secrets.mode != SecretsMode::Off,
                &self.secrets,
            )
            .reporting_ready(),
            greeter: ClientSupervisor::new(GREETER, greeter, self.greeter.is_some(), &self.greeter)
                .ending_session(self.greeter.is_some()),
            lock: ClientSupervisor::new(LOCK, lock, self.lock.is_some(), &self.lock).on_demand(),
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
    /// Stdout is a pipe the client writes `ready` on.
    ready: bool,
    /// The session ends with this client.
    ends_session: bool,
    quick_exits: u32,
    /// Started by [`ClientSupervisor::start_on_demand`] and restarted only
    /// while the session needs a locker.
    on_demand: bool,
    /// Only for the client on demand; set before each tick.
    pub(crate) need: Need,
}

/// Whether the session needs a locker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Need {
    #[default]
    Unlocked,
    /// Locked by a locker that still runs.
    Held,
    /// Locked, and the locker is gone.
    Locker,
}

/// How a client the session depends on ended it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum End {
    Done,
    Failed(String),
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
            ready: false,
            ends_session: false,
            quick_exits: 0,
            on_demand: false,
            need: Need::Unlocked,
        }
    }

    fn on_demand(mut self) -> Self {
        self.on_demand = true;
        self
    }

    /// Spawns the client on demand, with the first restart delay again.
    pub(crate) fn start_on_demand(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) {
        if self.command.is_none() {
            error!("there is no {} to run", self.client.name);
            return;
        }
        self.delay = FIRST_DELAY;
        self.start(now, session, handle);
    }

    /// Restarts after the delay, which doubles.
    fn restart_later(&mut self, now: Instant) {
        self.restart_at = Some(now + self.delay);
        self.delay = (self.delay * 2).min(MAX_DELAY);
    }

    /// The client on demand exited after running `ran`.
    fn on_demand_exited(&mut self, status: ExitStatus, ran: Duration, now: Instant) {
        let name = self.client.name;
        if self.need == Need::Unlocked {
            if status.success() {
                debug!("{name} is done");
            } else {
                error!(%status, "{name} failed; the session is not locked");
            }
            return;
        }
        if ran >= HEALTHY {
            self.delay = FIRST_DELAY;
        }
        // The dead client's connection may not have been noticed yet, so
        // whether another locker holds the lock is checked at the restart.
        error!(%status, restart_in = ?self.delay, "{name} exited while the session is locked");
        self.restart_later(now);
    }

    fn ending_session(mut self, ends_session: bool) -> Self {
        self.ends_session = ends_session;
        self
    }

    /// The session is a login screen, which ends with this client.
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only a real session exports its environment")
    )]
    pub(crate) fn ends_session(&self) -> bool {
        self.ends_session
    }

    /// `Some` when this client ends the session because nothing runs it
    /// (any more).
    fn unstarted(&self) -> Option<End> {
        (self.ends_session && self.command.is_none()).then(|| {
            End::Failed(format!(
                "{} was not found or could not be started",
                self.client.name
            ))
        })
    }

    /// What an exit with `status` after running `ran` means for the
    /// session; `None` leaves the client to the restart rules.
    fn ended(&mut self, status: ExitStatus, ran: Duration) -> Option<End> {
        if !self.ends_session {
            return None;
        }
        let name = self.client.name;
        if status.success() {
            return Some(End::Done);
        }
        if status.code() == Some(INCOMPATIBLE) {
            return Some(End::Failed(format!("{name} gave up ({status})")));
        }
        self.quick_exits = if ran < QUICK { self.quick_exits + 1 } else { 0 };
        (self.quick_exits >= QUICK_EXITS).then(|| {
            End::Failed(format!(
                "{name} exited {QUICK_EXITS} times right after its start ({status})"
            ))
        })
    }

    fn reporting_ready(mut self) -> Self {
        self.ready = true;
        self
    }

    /// Whether autostart waits for this client: it reports ready and runs.
    pub(crate) fn awaited(&self) -> bool {
        self.ready && self.child.is_some()
    }

    /// Spawns the client now; its hand-off is written from `handle`. `Some`
    /// when the session cannot go on without it.
    pub(crate) fn start(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) -> Option<End> {
        let Some(command) = &self.command else {
            return self.unstarted();
        };
        let name = self.client.name;
        self.restart_at = None;
        let stdout = self.ready.then(Stdio::piped);
        let Some(mut child) = spawn::spawn_with(command, session, Stdio::piped(), stdout) else {
            if self.on_demand {
                error!("{name} could not be started");
                if self.need != Need::Unlocked {
                    self.restart_later(now);
                }
                return None;
            }
            error!("{name} could not be started; not running it this session");
            self.command = None;
            return self.unstarted();
        };
        if let Some(stdin) = child.stdin.take() {
            write_handoff(handle, stdin, Rc::clone(&self.handoff), name);
        }
        if let Some(stdout) = child.stdout.take() {
            read_ready(handle, stdout, name);
        }
        self.spawns += 1;
        self.child = Some((child, now));
        None
    }

    /// Notices an exited client and restarts it when its delay has passed.
    /// `Some` when the session ends with it.
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        session: spawn::Session<'_>,
        handle: &LoopHandle<'static, LocusState>,
    ) -> Option<End> {
        let name = self.client.name;
        if let Some((child, started)) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    let started = *started;
                    self.child = None;
                    let ran = now.saturating_duration_since(started);
                    if let Some(end) = self.ended(status, ran) {
                        self.command = None;
                        return Some(end);
                    }
                    if self.on_demand {
                        self.on_demand_exited(status, ran, now);
                        return None;
                    }
                    if status.code() == Some(INCOMPATIBLE) {
                        error!(
                            %status,
                            "{name} does not match this compositor; not restarting it"
                        );
                        self.command = None;
                        return None;
                    }
                    if ran >= HEALTHY {
                        self.delay = FIRST_DELAY;
                    }
                    warn!(%status, restart_in = ?self.delay, "{name} exited");
                    self.restart_later(now);
                }
                Err(err) => warn!(%err, "waiting for {name}"),
            }
        }
        if self.restart_at.is_some_and(|at| now >= at) {
            if self.on_demand && self.need != Need::Locker {
                self.restart_at = None;
                return None;
            }
            return self.start(now, session, handle);
        }
        None
    }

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

/// Reads the client's stdout until it closes; `ready` or the close
/// releases a startup wait.
fn read_ready(handle: &LoopHandle<'static, LocusState>, stdout: ChildStdout, name: &'static str) {
    if let Err(err) = rustix::fs::fcntl_setfl(&stdout, OFlags::NONBLOCK) {
        warn!(%err, "{name} stdout left blocking; not waiting for it");
        return;
    }
    let mut seen = Vec::new();
    let stdout = std::fs::File::from(std::os::fd::OwnedFd::from(stdout));
    let source = Generic::new(stdout, Interest::READ, Mode::Level);
    let inserted = handle.insert_source(source, move |_, stdout, state: &mut LocusState| {
        let mut chunk = [0u8; 256];
        loop {
            match (&**stdout).read(&mut chunk) {
                Ok(0) => {
                    state.startup_release(Release::Exited);
                    return Ok(PostAction::Remove);
                }
                Ok(n) => {
                    if seen.len() < READY_LINE.len() {
                        seen.extend_from_slice(&chunk[..n]);
                        if seen.starts_with(READY_LINE) {
                            state.startup_release(Release::Ready);
                        }
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    warn!(%err, "reading {name}'s stdout");
                    state.startup_release(Release::Exited);
                    return Ok(PostAction::Remove);
                }
            }
        }
    });
    if let Err(err) = inserted {
        warn!(%err, "{name} stdout not watched");
    }
}

/// What ends the startup wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Release {
    Ready,
    /// Stdout closed: the client gave way, failed or exited.
    Exited,
    Timeout,
}

/// Autostart's wait for `locus-secrets` at session start.
#[derive(Debug, Default)]
pub(crate) struct Startup {
    /// When the wait opened, by the compositor's clock.
    wait: Option<Instant>,
    /// `Compositor::autostart` was called; it runs when the wait closes.
    requested: bool,
}

impl LocusState {
    /// Stops the session when the greeter ended it.
    pub(crate) fn greeter_ended(&mut self, end: Option<End>) {
        match end {
            Some(End::Done) => info!("logged in"),
            Some(End::Failed(why)) => self.failure = Some(CompositorError::Greeter(why)),
            None => return,
        }
        self.running = false;
    }

    /// Opens the wait when the Secret Service was started and reports
    /// ready; checked again after [`READY_LIMIT`].
    pub(crate) fn startup_wait(&mut self) {
        if !self.secrets.awaited() {
            return;
        }
        self.startup.wait = Some(self.clock.now());
        let inserted = self.handle.insert_source(
            Timer::from_duration(READY_LIMIT),
            |_, (), state: &mut LocusState| {
                state.startup_check();
                TimeoutAction::Drop
            },
        );
        if let Err(err) = inserted {
            warn!(%err, "startup wait timer");
        }
    }

    /// Ends the wait once it is [`READY_LIMIT`] old.
    pub(crate) fn startup_check(&mut self) {
        if self
            .startup
            .wait
            .is_some_and(|at| self.clock.now().saturating_duration_since(at) >= READY_LIMIT)
        {
            self.startup_release(Release::Timeout);
        }
    }

    pub(crate) fn startup_release(&mut self, why: Release) {
        let Some(at) = self.startup.wait.take() else {
            return;
        };
        let waited = self.clock.now().saturating_duration_since(at);
        match why {
            Release::Ready => debug!(?waited, "locus-secrets ready"),
            Release::Exited => debug!(?waited, "locus-secrets closed its stdout"),
            Release::Timeout => warn!(
                code = "secrets_not_ready",
                "locus-secrets did not report ready within 1 s; autostart runs now"
            ),
        }
        if self.startup.requested {
            self.run_start();
        }
    }

    /// Asks for autostart: now, or when the startup wait closes.
    pub(crate) fn request_start(&mut self) {
        self.startup.requested = true;
        if self.startup.wait.is_none() {
            self.run_start();
        }
    }

    pub(crate) fn startup_waiting(&self) -> bool {
        self.startup.wait.is_some()
    }

    fn run_start(&mut self) {
        for action in std::mem::take(&mut self.shell.start) {
            match action {
                Action::Spawn(command) => self.spawn(&command),
                action => self.handle(locus_wm::Event::Action(action)),
            }
        }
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
