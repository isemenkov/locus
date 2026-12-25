//! The imperative shell around `locus-wm`: a Smithay compositor on one
//! calloop thread.
//!
//! [`Compositor::new`] builds the Wayland display, the protocol globals
//! (`wl_compositor`, `wl_subcompositor`, `wl_shm`, `xdg_wm_base`, `wl_seat`
//! with a keyboard, `wl_output` + `xdg_output`) and the chosen backend;
//! [`Compositor::run`] drives it until an [`Action::Quit`] or the backend
//! window closes.
//!
//! Protocol traffic becomes [`locus_wm::Event`]s: a toplevel maps on its
//! initial commit, before it has a buffer, so its first configure already
//! carries the tile size; it unmaps when destroyed or on a null-buffer
//! commit. Key presses matching a binding become actions and never reach
//! the client, nor do their releases. Every [`locus_wm::Effect`] is executed
//! here; `Broadcast` goes to the IPC subscribers.
//!
//! IPC: a [`locus_ipc`] socket served on the same loop. Requests are
//! answered from `wm`'s snapshot; an `action` request runs through the same
//! `handle` and effects as a key binding and is answered after them.
//! Replies and events are queued per connection and written at the end of
//! each loop turn; a connection with more than 4 MiB unwritten is dropped.
//! Spawned processes find the socket in `LOCUS_SOCKET`.
//!
//! Frames: `locus_render` plans each output's [`Layer`]s from the scene and
//! the running animations; an output keeps asking for frames while
//! something on it moves, and only then.
//!
//! X11 apps (feature `xwayland`): Locus reserves an X display at startup
//! and starts `xwayland-satellite` on its first client; children get
//! `DISPLAY`.
//!
//! Backends: `winit` (feature, default) opens a nested session in a window
//! of the host compositor, draws with GLES and renders on the host's redraw
//! requests; `headless` has no GPU, records each frame's layers and renders
//! at the end of the loop turn that asked for a frame, for tests and CI.
//!
//! [`Action::Quit`]: locus_core::Action::Quit

mod backend;
mod bindings;
mod capture;
mod client_supervisor;
mod convert;
mod cursor;
mod effects;
mod error;
mod focus;
mod frame;
mod frame_stats;
mod handlers;
mod input;
mod ipc_server;
mod log_control;
mod outputs;
mod pacing;
mod pointer;
mod present;
mod spawn;
mod state;
mod windows;
#[cfg(feature = "xwayland")]
mod xwayland;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use locus_config::ValidConfig;
use locus_core::{Action, Clock, Command, SystemClock};
use locus_wm::{Event, WmConfig};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::wayland_server::{Display, ListeningSocket};
use tracing::{debug, info, warn};

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub use backend::headless::{CursorShown, WindowCapture};
pub use client_supervisor::ClientSpec;
pub use error::CompositorError;
pub use locus_render::{Layer, ShellLevel};
pub use log_control::LogControl;

use crate::backend::AnyBackend;
use crate::bindings::Keymap;
use crate::client_supervisor::Need;
use crate::handlers::ClientState;
#[cfg(feature = "test-support")]
use crate::pointer::PointerInput;
use crate::state::{LocusState, Repeat, Shell};

const TICK: Duration = Duration::from_secs(1);

/// How long the loop waits while a frame is pending on a backend that
/// renders at the end of a turn (headless): its frame interval.
const FRAME: Duration = Duration::from_millis(16);

#[derive(Clone, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "made once at startup; the other variants exist only with the winit or udev feature"
)]
pub enum BackendChoice {
    #[cfg(feature = "winit")]
    Winit,
    /// The session on real hardware, from a text console: outputs come
    /// from the connected monitors.
    #[cfg(feature = "udev")]
    Udev,
    Headless(HeadlessSpec),
}

/// A compositor without a GPU or display server.
#[derive(Clone, Debug, Default)]
pub struct HeadlessSpec {
    /// Connected at startup, in order; the first is the primary.
    pub outputs: Vec<OutputSpec>,
    pub socket: SocketSpec,
    pub ipc: IpcSpec,
    pub bar: ClientSpec,
    /// Runs only when the config names a wallpaper image.
    pub wallpaper: ClientSpec,
    /// Runs only when the config enables the polkit agent.
    pub polkit: ClientSpec,
    /// Runs unless the config turns the Secret Service off.
    pub secrets: ClientSpec,
    /// Runs only for a config made by [`ValidConfig::for_greeter`], and
    /// then the session ends with it.
    pub greeter: ClientSpec,
    /// Runs when `Action::Lock` asks for it, never for the login screen.
    pub lock: ClientSpec,
    pub xwayland: XwaylandSpec,
    /// Where X locks and sockets go instead of `/tmp`, without an abstract
    /// socket.
    pub x11_dir: Option<PathBuf>,
}

impl HeadlessSpec {
    /// A real session's endpoints: every socket, the bar, the wallpaper,
    /// the polkit agent, the Secret Service, the lock screen and X11 apps
    /// found automatically.
    #[cfg_attr(
        not(any(feature = "winit", feature = "udev")),
        allow(dead_code, reason = "only GPU backends run a real session")
    )]
    fn session(outputs: Vec<OutputSpec>) -> Self {
        Self {
            outputs,
            socket: SocketSpec::Auto,
            ipc: IpcSpec::Auto,
            bar: ClientSpec::Auto,
            wallpaper: ClientSpec::Auto,
            polkit: ClientSpec::Auto,
            secrets: ClientSpec::Auto,
            greeter: ClientSpec::Auto,
            lock: ClientSpec::Auto,
            xwayland: XwaylandSpec::Auto,
            x11_dir: None,
        }
    }
}

/// Which `xwayland-satellite` serves X11 apps. Needs the `xwayland`
/// feature; without it every spec means none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum XwaylandSpec {
    /// None, and no `DISPLAY`.
    #[default]
    Disabled,
    /// `LOCUS_XWAYLAND_SATELLITE`, else `xwayland-satellite` on `PATH`;
    /// none found means no X11 apps.
    Auto,
    Command(Command),
}

/// Where clients connect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SocketSpec {
    /// No listening socket: clients can only be inserted directly and
    /// children get no `WAYLAND_DISPLAY`.
    #[default]
    None,
    /// The first free `wayland-N` in `XDG_RUNTIME_DIR`.
    Auto,
    Path(PathBuf),
}

/// Where IPC clients connect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IpcSpec {
    /// No IPC socket: connections can only be inserted directly and
    /// children get no `LOCUS_SOCKET`.
    #[default]
    None,
    /// `$XDG_RUNTIME_DIR/locus/<Wayland socket name>.sock`; none when Locus
    /// listens on no Wayland socket.
    Auto,
    Path(PathBuf),
}

/// An output in global logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputSpec {
    pub name: String,
    pub position: (i32, i32),
    pub size: (i32, i32),
    pub scale: f64,
    pub physical: Physical,
}

/// What `wl_output` tells clients about the monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Physical {
    pub make: String,
    pub model: String,
    pub serial: String,
    /// Millimetres; `(0, 0)` when unknown.
    pub size_mm: (i32, i32),
    /// Millihertz.
    pub refresh_mhz: i32,
    /// The mode in physical pixels; `None` derives it from the logical
    /// size and scale.
    pub pixels: Option<(i32, i32)>,
}

impl Physical {
    /// "Locus" with `model`, unknown size, 60 Hz: an output that has no
    /// monitor behind it.
    #[must_use]
    pub fn virtual_output(model: impl Into<String>) -> Self {
        Self {
            make: "Locus".into(),
            model: model.into(),
            serial: String::new(),
            size_mm: (0, 0),
            refresh_mhz: 60_000,
            pixels: None,
        }
    }
}

impl OutputSpec {
    /// At `0,0`, scale 1.
    #[must_use]
    pub fn new(name: impl Into<String>, width: i32, height: i32) -> Self {
        let name = name.into();
        Self {
            physical: Physical::virtual_output(name.clone()),
            name,
            position: (0, 0),
            size: (width, height),
            scale: 1.0,
        }
    }

    #[must_use]
    pub fn at(mut self, x: i32, y: i32) -> Self {
        self.position = (x, y);
        self
    }

    #[must_use]
    pub fn scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }
}

pub struct Compositor {
    event_loop: EventLoop<'static, LocusState>,
    display: Display<LocusState>,
    state: LocusState,
}

impl fmt::Debug for Compositor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Compositor")
            .field("socket", &self.state.socket)
            .field("ipc", &self.state.ipc.path())
            .field("outputs", &self.state.outputs.len())
            .field("running", &self.state.running)
            .finish_non_exhaustive()
    }
}

fn event_loop_error(err: impl fmt::Display) -> CompositorError {
    CompositorError::EventLoop(err.to_string())
}

impl Compositor {
    /// # Errors
    ///
    /// When the backend, the socket, the event loop or the xkb keymap
    /// cannot be set up; see [`CompositorError::code`].
    pub fn new(config: ValidConfig, backend: BackendChoice) -> Result<Self, CompositorError> {
        Self::with_clock(config, backend, Box::new(SystemClock))
    }

    /// [`Compositor::new`] with the clock `wm` reads, for deterministic
    /// timeouts in tests.
    ///
    /// # Errors
    ///
    /// As [`Compositor::new`].
    pub fn with_clock(
        config: ValidConfig,
        backend: BackendChoice,
        clock: Box<dyn Clock>,
    ) -> Result<Self, CompositorError> {
        Self::build(config, backend, clock, None)
    }

    /// [`Compositor::with_clock`] writing every `wm` event to `log` as a
    /// [`locus_wm::log`], from the first output on. The log ends with a
    /// checkpoint when [`Compositor::run`] returns; a write error is logged
    /// once and stops the recording, not the session.
    ///
    /// # Errors
    ///
    /// As [`Compositor::new`].
    pub fn recording(
        config: ValidConfig,
        backend: BackendChoice,
        clock: Box<dyn Clock>,
        log: Box<dyn Write>,
    ) -> Result<Self, CompositorError> {
        Self::build(config, backend, clock, Some(log))
    }

    fn build(
        config: ValidConfig,
        backend: BackendChoice,
        clock: Box<dyn Clock>,
        log: Option<Box<dyn Write>>,
    ) -> Result<Self, CompositorError> {
        let event_loop: EventLoop<'static, LocusState> =
            EventLoop::try_new().map_err(event_loop_error)?;
        let mut display: Display<LocusState> = Display::new().map_err(event_loop_error)?;
        let handoffs = client_supervisor::Handoffs::new(&config);
        let (wm_config, rules, shell) = config.into_parts();
        let wm = locus_wm::State::new(&wm_config, rules);

        let (backend, spec) = match backend {
            #[cfg(feature = "winit")]
            BackendChoice::Winit => {
                let (winit, output) = backend::winit::init(&event_loop.handle())?;
                (
                    AnyBackend::Winit(Box::new(winit)),
                    HeadlessSpec::session(vec![output]),
                )
            }
            #[cfg(feature = "udev")]
            BackendChoice::Udev => (
                AnyBackend::Udev(Box::new(backend::udev::init(&event_loop.handle())?)),
                HeadlessSpec::session(Vec::new()),
            ),
            BackendChoice::Headless(spec) => (AnyBackend::Headless(Box::default()), spec),
        };

        let rate = shell.keyboard.repeat_rate;
        let repeat = Repeat {
            delay: Duration::from_millis(u64::from(shell.keyboard.repeat_delay_ms)),
            interval: (rate > 0).then(|| Duration::from_secs(1) / rate),
        };
        let keyboard = shell.keyboard.clone();
        let mut state = LocusState::new(
            display.handle(),
            event_loop.handle(),
            wm,
            clock,
            Shell {
                appearance: shell.appearance,
                start: start_actions(shell.autostart, &wm_config),
                keymap: Keymap::new(&shell.bindings, &shell.wheel_bindings),
                repeat,
                outputs: shell.outputs,
                input: shell.input,
            },
            &keyboard,
            backend,
        )?;
        if let Some(log) = log {
            state.record(log);
        }
        let supervisors = handoffs.supervisors(
            spec.bar,
            spec.wallpaper,
            spec.polkit,
            spec.secrets,
            spec.greeter,
            spec.lock,
        );
        state.bar = supervisors.bar;
        state.wallpaper = supervisors.wallpaper;
        state.polkit = supervisors.polkit;
        state.secrets = supervisors.secrets;
        state.greeter = supervisors.greeter;
        state.locker = supervisors.lock;
        #[cfg(feature = "xwayland")]
        {
            state.xwayland = xwayland::Xwayland::new(
                spec.xwayland,
                shell.xwayland.enabled,
                spec.x11_dir.as_deref(),
            );
        }

        let handle = event_loop.handle();
        let poll_fd = display
            .backend()
            .poll_fd()
            .try_clone_to_owned()
            .map_err(event_loop_error)?;
        handle
            .insert_source(
                Generic::new(poll_fd, Interest::READ, Mode::Level),
                |_, _, _| Ok(PostAction::Continue),
            )
            .map_err(event_loop_error)?;

        state.socket = listen_wayland(&handle, spec.socket)?;
        if let Some(path) = ipc_path(spec.ipc, state.socket.as_deref()) {
            state.ipc_listen(&path)?;
        }
        #[cfg(feature = "xwayland")]
        state.xwayland_watch();

        handle
            .insert_source(Timer::from_duration(TICK), |_, (), state| {
                state.tick();
                TimeoutAction::ToDuration(TICK)
            })
            .map_err(event_loop_error)?;

        state.hide_timer()?;

        state.begin(&spec.outputs)?;
        Ok(Self {
            event_loop,
            display,
            state,
        })
    }

    /// The socket clients connect to (`WAYLAND_DISPLAY`), if Locus listens
    /// on one.
    #[must_use]
    pub fn socket_name(&self) -> Option<&OsStr> {
        self.state.socket.as_deref()
    }

    /// The IPC socket (`LOCUS_SOCKET`), if Locus listens on one.
    #[must_use]
    pub fn ipc_socket(&self) -> Option<&Path> {
        self.state.ipc.path()
    }

    /// The X display children get (`DISPLAY`), if X11 apps are served.
    #[must_use]
    pub fn x_display(&self) -> Option<&OsStr> {
        self.state.x_display()
    }

    /// Lets the `log_filter` IPC request read and replace the log filter
    /// through `control`. Until then it only stores the string.
    pub fn set_log_control(&mut self, control: Box<dyn LogControl>) {
        self.state.log_control = control;
    }

    /// Spawns the configured autostart commands, in order, then runs every
    /// preset marked to run at start, in configuration order. While the
    /// Secret Service started with the session has not reported ready
    /// (at most 1 s) this only asks; the event loop runs them then.
    pub fn autostart(&mut self) {
        self.state.request_start();
    }

    /// Runs until `wm` asks to exit. Children are left running.
    ///
    /// # Errors
    ///
    /// When the event loop or the display fails, or the login screen's
    /// greeter cannot run.
    pub fn run(mut self) -> Result<(), CompositorError> {
        info!(
            backend = self.state.backend.kind(),
            socket = ?self.state.socket,
            ipc = ?self.state.ipc.path(),
            display = ?self.x_display(),
            "compositor running"
        );
        while self.state.running {
            let timeout = self.state.frames_pending().then_some(FRAME);
            self.turn(timeout)?;
        }
        self.state.finish_recording();
        info!("compositor exiting");
        self.state.failure.take().map_or(Ok(()), Err)
    }

    /// One loop turn: event sources, client requests, frames for outputs
    /// that asked for one, then everything queued for clients is sent.
    fn turn(&mut self, timeout: Option<Duration>) -> Result<(), CompositorError> {
        self.event_loop
            .dispatch(timeout, &mut self.state)
            .map_err(event_loop_error)?;
        #[cfg(feature = "xwayland")]
        self.state.xwayland_connected();
        self.display
            .dispatch_clients(&mut self.state)
            .map_err(event_loop_error)?;
        self.state.popups.cleanup();
        self.state.update_image_copy();
        self.state.render_dirty();
        self.state.run_window_captures();
        if std::mem::take(&mut self.state.scales_stale) {
            self.state.send_scales();
        }
        if std::mem::take(&mut self.state.pointer_stale) {
            let time = convert::millis(self.state.started.elapsed());
            self.state.pointer_refresh(time);
        }
        if let Err(err) = self.display.flush_clients() {
            warn!(%err, "flushing clients");
        }
        self.state.ipc_flush();
        Ok(())
    }
}

/// Binds the Wayland socket `spec` names, if any, and returns its name.
fn listen_wayland(
    handle: &LoopHandle<'static, LocusState>,
    spec: SocketSpec,
) -> Result<Option<OsString>, CompositorError> {
    let listening = match spec {
        SocketSpec::Auto => ListeningSocket::bind_auto("wayland", 1..33).map(|l| {
            let name = l.socket_name().map(OsStr::to_os_string);
            (l, name)
        }),
        SocketSpec::Path(path) => {
            ListeningSocket::bind_absolute(path.clone()).map(|l| (l, Some(path.into())))
        }
        SocketSpec::None => return Ok(None),
    };
    let (listening, name) =
        listening.map_err(|err| CompositorError::Socket(io::Error::other(err)))?;
    handle
        .insert_source(
            Generic::new(listening, Interest::READ, Mode::Level),
            |_, socket, state| {
                while let Some(stream) = socket.accept()? {
                    if let Err(err) = state
                        .display
                        .insert_client(stream, Arc::new(ClientState::default()))
                    {
                        warn!(%err, "client rejected");
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(event_loop_error)?;
    Ok(name)
}

/// Where `spec` puts the IPC socket, given the Wayland socket's name.
fn ipc_path(spec: IpcSpec, wayland: Option<&OsStr>) -> Option<PathBuf> {
    match spec {
        IpcSpec::None => None,
        IpcSpec::Path(path) => Some(path),
        IpcSpec::Auto => {
            let Some(wayland) = wayland else {
                warn!("no Wayland socket, so no IPC socket");
                return None;
            };
            let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())
            else {
                warn!("XDG_RUNTIME_DIR is unset, so no IPC socket");
                return None;
            };
            Some(locus_ipc::socket_path(Path::new(&runtime), wayland))
        }
    }
}

impl LocusState {
    fn tick(&mut self) {
        self.handle(Event::Tick);
        self.reap();
        self.expire_tokens();
        self.lock_check();
        self.hide_check(convert::millis(self.started.elapsed()));
        #[cfg(feature = "xwayland")]
        self.xwayland_tick();
        let now = self.clock.now();
        let display = self.x_display().map(OsStr::to_os_string);
        let session = spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: display.as_deref(),
            activation: None,
        };
        self.wallpaper.tick(now, session, &self.handle);
        self.bar.tick(now, session, &self.handle);
        self.polkit.tick(now, session, &self.handle);
        self.secrets.tick(now, session, &self.handle);
        let end = self.greeter.tick(now, session, &self.handle);
        self.locker.need = self.lock_need();
        self.locker.tick(now, session, &self.handle);
        self.greeter_ended(end);
        self.startup_check();
    }

    /// Checks for an idle cursor when the last pointer input is
    /// `input.cursor.hide_after_ms` old; no timer when that is 0.
    fn hide_timer(&self) -> Result<(), CompositorError> {
        let hide_after = Duration::from_millis(u64::from(self.shell.input.cursor.hide_after_ms));
        if hide_after.is_zero() {
            return Ok(());
        }
        self.handle
            .insert_source(Timer::from_duration(hide_after), move |_, (), state| {
                let time = convert::millis(state.started.elapsed());
                TimeoutAction::ToDuration(state.hide_check(time).unwrap_or(hide_after))
            })
            .map_err(event_loop_error)?;
        Ok(())
    }

    /// Runs `locus-lock`, which locks the session once it is ready to
    /// unlock it. Nothing while it runs or the session is locked.
    pub(crate) fn start_locker(&mut self) {
        if self.locked() || self.locker.pid().is_some() {
            debug!("already locked or about to be");
            return;
        }
        let now = self.clock.now();
        let display = self.x_display().map(OsStr::to_os_string);
        let session = spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: display.as_deref(),
            activation: None,
        };
        self.locker.need = Need::Unlocked;
        self.locker.start_on_demand(now, session, &self.handle);
    }

    /// Brings up the outputs, then the first-party clients.
    fn begin(&mut self, outputs: &[OutputSpec]) -> Result<(), CompositorError> {
        for output in outputs {
            self.add_output(output);
        }
        #[cfg(feature = "udev")]
        self.udev_start();
        #[cfg(feature = "udev")]
        if !self.greeter.ends_session() {
            self.udev_activation_environment();
        }
        self.advertise_dmabuf();
        self.clients_start();
        self.failure.take().map_or(Ok(()), Err)
    }

    /// The wallpaper, the bar, the polkit agent, then the Secret Service:
    /// all before autostart, which waits for the last.
    fn clients_start(&mut self) {
        let now = self.clock.now();
        let display = self.x_display().map(OsStr::to_os_string);
        let session = spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: display.as_deref(),
            activation: None,
        };
        self.wallpaper.start(now, session, &self.handle);
        self.bar.start(now, session, &self.handle);
        self.polkit.start(now, session, &self.handle);
        self.secrets.start(now, session, &self.handle);
        let end = self.greeter.start(now, session, &self.handle);
        self.greeter_ended(end);
        self.startup_wait();
    }
}

/// A viewport's source rect and destination size, as committed.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub type ViewportShown = (Option<(f64, f64, f64, f64)>, Option<(i32, i32)>);

#[cfg(feature = "test-support")]
mod test_support {
    use std::os::unix::net::UnixStream;

    use locus_core::{OutputId, WindowId};
    use smithay::input::keyboard::Keycode;

    use super::{
        Arc, ClientState, Compositor, CompositorError, Duration, Layer, OutputSpec, PointerInput,
        ViewportShown, convert, io,
    };

    #[doc(hidden)]
    impl Compositor {
        /// One loop turn waiting at most `timeout`.
        ///
        /// # Errors
        ///
        /// As [`Compositor::run`].
        pub fn dispatch(&mut self, timeout: Duration) -> Result<(), CompositorError> {
            self.turn(Some(timeout))
        }

        /// # Errors
        ///
        /// When the display rejects the stream.
        pub fn insert_client(&mut self, stream: UnixStream) -> io::Result<()> {
            self.display
                .handle()
                .insert_client(stream, Arc::new(ClientState::default()))
                .map(drop)
        }

        /// Serves `stream` as an IPC connection.
        pub fn insert_ipc_client(&mut self, stream: UnixStream) {
            self.state.ipc_insert(stream);
        }

        /// Every state change broadcast so far, in order.
        #[must_use]
        pub fn broadcasts(&self) -> &[locus_core::StateChange] {
            &self.state.broadcasts
        }

        /// Open IPC connections.
        #[must_use]
        pub fn ipc_clients(&self) -> usize {
            self.state.ipc.len()
        }

        #[must_use]
        pub fn wm(&self) -> &locus_wm::State {
            &self.state.wm
        }

        #[must_use]
        pub fn is_running(&self) -> bool {
            self.state.running
        }

        /// Whether the event log is still being written.
        #[must_use]
        pub fn is_recording(&self) -> bool {
            self.state.recorder.is_some()
        }

        /// What [`Compositor::run`] does to the event log on exit.
        pub fn finish_recording(&mut self) {
            self.state.finish_recording();
        }

        /// The headless backend's last frame on `output`, bottom to top.
        #[must_use]
        pub fn frame(&self, output: &str) -> Option<&[Layer]> {
            let id = self.state.output_named(output)?.id;
            Some(self.state.backend.headless()?.frames.get(&id)?.as_slice())
        }

        /// The cursor the headless backend's last frame on `output` drew.
        #[must_use]
        pub fn cursor_shown(&self, output: &str) -> Option<&super::CursorShown> {
            let id = self.state.output_named(output)?.id;
            self.state.backend.headless()?.cursors.get(&id)
        }

        /// Window popups the headless backend's last frame on `output`
        /// drew, each window's bottom to top: protocol id and global
        /// top-left.
        #[must_use]
        pub fn window_popups(&self, output: &str) -> Vec<(u32, (f64, f64))> {
            let Some(id) = self.state.output_named(output).map(|o| o.id) else {
                return Vec::new();
            };
            self.state
                .backend
                .headless()
                .and_then(|h| h.window_popups.get(&id).cloned())
                .unwrap_or_default()
        }

        /// Layer-surface popups the headless backend's last frame on
        /// `output` drew, bottom to top: protocol id, global top-left and
        /// level.
        #[must_use]
        pub fn shell_popups(
            &self,
            output: &str,
        ) -> Vec<(u32, (f64, f64), locus_render::ShellLevel)> {
            let Some(id) = self.state.output_named(output).map(|o| o.id) else {
                return Vec::new();
            };
            self.state
                .backend
                .headless()
                .and_then(|h| h.shell_popups.get(&id).cloned())
                .unwrap_or_default()
        }

        /// The drag icon the headless backend's last frame on `output`
        /// drew: protocol id and global top-left.
        #[must_use]
        pub fn dnd_icon(&self, output: &str) -> Option<(u32, (f64, f64))> {
            let id = self.state.output_named(output)?.id;
            self.state.backend.headless()?.dnd_icons.get(&id).copied()
        }

        /// The `wp_viewport` source (x, y, w, h) and destination (w, h)
        /// committed on the newest window with this app id.
        #[must_use]
        pub fn viewport(&self, app_id: &str) -> Option<ViewportShown> {
            use smithay::wayland::compositor::with_states;
            use smithay::wayland::viewporter::ViewportCachedState;
            let entry = self.state.windows.by_id(self.window(app_id)?)?;
            let surface = entry.toplevel()?.wl_surface().clone();
            with_states(&surface, |states| {
                let mut cached = states.cached_state.get::<ViewportCachedState>();
                let current = cached.current();
                Some((
                    current.src.map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h)),
                    current.dst.map(|s| (s.w, s.h)),
                ))
            })
        }

        /// Makes the headless backend act like a session that switches VTs.
        pub fn fake_session(&mut self) {
            if let Some(headless) = self.state.backend.headless_mut() {
                headless.session = true;
            }
        }

        /// Makes headless captures return fences that start signalled or
        /// wait for [`Compositor::signal_capture_fences`]; `None` goes back
        /// to captures that are done at once.
        pub fn capture_fences(&mut self, signalled: Option<bool>) {
            if let Some(headless) = self.state.backend.headless_mut() {
                headless.capture_fences = signalled;
            }
        }

        /// Signals every fence headless captures returned so far.
        pub fn signal_capture_fences(&mut self) {
            if let Some(headless) = self.state.backend.headless_mut() {
                for fence in headless.fences.drain(..) {
                    fence.signal();
                }
            }
        }

        /// Window captures the headless backend made, oldest first.
        #[must_use]
        pub fn window_captures(&self) -> &[super::WindowCapture] {
            self.state
                .backend
                .headless()
                .map_or(&[], |h| h.window_captures.as_slice())
        }

        /// Puts the headless session's VT in the background or back, as
        /// udev's session events do.
        pub fn background_session(&mut self, background: bool) {
            if let Some(headless) = self.state.backend.headless_mut() {
                headless.background = background;
            }
            if !background {
                self.state.image_copy.all_changed();
                self.state.schedule_all_frames();
            }
        }

        /// Keeps the outputs from rendering, as while a GPU frame waits
        /// for its vblank, or lets them catch up.
        pub fn busy_outputs(&mut self, busy: bool) {
            if let Some(headless) = self.state.backend.headless_mut() {
                headless.busy = busy;
            }
            if !busy {
                self.state.schedule_all_frames();
            }
        }

        /// VTs the fake session switched to.
        #[must_use]
        pub fn vt_switches(&self) -> Vec<i32> {
            self.state
                .backend
                .headless()
                .map_or_default(|h| h.vt_switches.clone())
        }

        /// The power the headless backend last set on `output`; `None`
        /// when never set.
        #[must_use]
        pub fn output_power(&self, output: &str) -> Option<bool> {
            let id = self.state.output_named(output)?.id;
            self.state.backend.headless()?.power.get(&id).copied()
        }

        #[must_use]
        pub fn is_locked(&self) -> bool {
            self.state.locked()
        }

        /// Whether a drawn surface inhibits idle.
        pub fn idle_inhibited(&mut self) -> bool {
            self.state.idle_notifier_state.is_inhibited()
        }

        /// What the headless backend's last damaged frame on `output`
        /// damaged, in global logical coordinates.
        #[must_use]
        pub fn damage(&self, output: &str) -> Vec<locus_core::Rect<locus_core::Logical>> {
            let Some(id) = self.output_id(output) else {
                return Vec::new();
            };
            self.state
                .backend
                .headless()
                .and_then(|h| h.damage.get(&id).cloned())
                .unwrap_or_default()
        }

        /// `CLOCK_MONOTONIC` now, the clock of presentation feedback and
        /// commit timer targets.
        #[must_use]
        pub fn monotonic() -> Duration {
            smithay::utils::Clock::<smithay::utils::Monotonic>::new()
                .now()
                .into()
        }

        /// Frames rendered so far by the headless backend.
        #[must_use]
        pub fn renders(&self) -> u64 {
            self.state.backend.headless().map_or(0, |h| h.renders)
        }

        #[must_use]
        pub fn output_id(&self, name: &str) -> Option<OutputId> {
            Some(self.state.output_named(name)?.id)
        }

        /// The newest mapped window with this app id.
        #[must_use]
        pub fn window(&self, app_id: &str) -> Option<WindowId> {
            self.state
                .windows
                .mapped()
                .filter(|(_, entry)| {
                    entry
                        .props
                        .as_ref()
                        .is_some_and(|p| p.app_id.as_deref() == Some(app_id))
                })
                .map(|(id, _)| id)
                .max()
        }

        /// A key event as an evdev keycode, through the same filter as a
        /// backend's.
        pub fn key(&mut self, evdev: u32, pressed: bool) {
            let state = if pressed {
                smithay::backend::input::KeyState::Pressed
            } else {
                smithay::backend::input::KeyState::Released
            };
            let time = convert::millis(self.state.started.elapsed());
            self.state.key(Keycode::new(evdev + 8), state, time);
        }

        pub fn add_output(&mut self, spec: &OutputSpec) -> Option<OutputId> {
            self.state.add_output(spec)
        }

        pub fn change_output(&mut self, name: &str, spec: &OutputSpec) {
            if let Some(id) = self.output_id(name) {
                self.state.change_output(id, spec);
            }
        }

        pub fn remove_output(&mut self, name: &str) {
            if let Some(id) = self.output_id(name) {
                self.state.remove_output(id);
            }
        }

        /// What the 1 s timer does: `Event::Tick`, child reaping and the
        /// idle cursor check.
        pub fn tick(&mut self) {
            self.state.tick();
        }

        /// Absolute pointer motion to `x`, `y` on `output`, in its logical
        /// coordinates, through the same path as a backend's.
        pub fn pointer_move(&mut self, output: &str, x: f64, y: f64) {
            let Some(output) = self.output_id(output) else {
                return;
            };
            let input = PointerInput::Motion {
                output,
                position: locus_core::Point::new(x, y),
            };
            self.pointer(input);
        }

        /// Relative motion in logical pixels, as libinput reports it.
        pub fn pointer_motion(&mut self, dx: f64, dy: f64) {
            self.pointer_motion_unaccel((dx, dy), (dx, dy));
        }

        /// Relative motion with distinct accelerated and raw deltas.
        pub fn pointer_motion_unaccel(&mut self, delta: (f64, f64), unaccel: (f64, f64)) {
            self.pointer(PointerInput::Relative {
                dx: delta.0,
                dy: delta.1,
                dx_unaccel: unaccel.0,
                dy_unaccel: unaccel.1,
            });
        }

        /// The cursor in global logical coordinates.
        #[must_use]
        pub fn cursor(&self) -> Option<(f64, f64)> {
            self.state.cursor.map(|c| (c.x, c.y))
        }

        /// A button as a Linux evdev code (`BTN_LEFT` = `0x110`).
        pub fn pointer_button(&mut self, code: u32, pressed: bool) {
            self.pointer(PointerInput::Button { code, pressed });
        }

        /// One wheel step per 15 logical pixels of `dy`.
        pub fn pointer_axis(&mut self, dy: f64) {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "test scroll amounts are small"
            )]
            let steps = (dy / 15.0 * 120.0).round() as i32;
            self.pointer(PointerInput::Axis {
                source: smithay::backend::input::AxisSource::Wheel,
                dx: 0.0,
                dy,
                discrete: Some((0, steps)),
                stop: (false, false),
            });
        }

        /// Wheel steps × 120 per axis, 15 logical pixels per step.
        pub fn pointer_wheel(&mut self, horizontal: i32, vertical: i32) {
            let px = |v120: i32| f64::from(v120) / 120.0 * 15.0;
            self.pointer(PointerInput::Axis {
                source: smithay::backend::input::AxisSource::Wheel,
                dx: px(horizontal),
                dy: px(vertical),
                discrete: Some((horizontal, vertical)),
                stop: (false, false),
            });
        }

        /// Touchpad scroll in logical pixels, as libinput reports it:
        /// `None` for an axis not scrolled, 0 when its scroll ends.
        pub fn pointer_finger(&mut self, dx: Option<f64>, dy: Option<f64>) {
            let source = smithay::backend::input::AxisSource::Finger;
            self.pointer(PointerInput::Axis {
                source,
                dx: dx.unwrap_or(0.0),
                dy: dy.unwrap_or(0.0),
                discrete: None,
                stop: (
                    crate::pointer::stops(source, dx),
                    crate::pointer::stops(source, dy),
                ),
            });
        }

        fn pointer(&mut self, input: PointerInput) {
            let time = convert::millis(self.state.started.elapsed());
            self.state.pointer_input(input, time);
        }

        /// The running bar's process id.
        #[must_use]
        pub fn bar_pid(&self) -> Option<u32> {
            self.state.bar.pid()
        }

        /// Bars spawned so far.
        #[must_use]
        pub fn bar_spawns(&self) -> u32 {
            self.state.bar.spawns()
        }

        /// How long until the bar is restarted, by the compositor's clock;
        /// `None` while none is scheduled.
        #[must_use]
        pub fn bar_restart_in(&self) -> Option<Duration> {
            let at = self.state.bar.restart_at()?;
            Some(at.saturating_duration_since(self.state.clock.now()))
        }

        /// The shm buffer last committed on `output`'s lowest `background`
        /// layer surface.
        fn background_buffer(
            &self,
            output: &str,
        ) -> Option<smithay::backend::renderer::utils::Buffer> {
            use smithay::backend::renderer::utils::with_renderer_surface_state;
            use smithay::desktop::layer_map_for_output;
            use smithay::wayland::shell::wlr_layer::Layer as WlrLayer;

            let entry = self.state.output_named(output)?;
            let surface = layer_map_for_output(&entry.output)
                .layers_on(WlrLayer::Background)
                .next()?
                .wl_surface()
                .clone();
            with_renderer_surface_state(&surface, |s| s.buffer().cloned())?
        }

        /// The protocol id of the buffer on `output`'s `background`
        /// surface: it changes with every commit of a new buffer.
        #[must_use]
        pub fn background_buffer_id(&self, output: &str) -> Option<u32> {
            use smithay::reexports::wayland_server::Resource;
            Some(self.background_buffer(output)?.id().protocol_id())
        }

        /// The size in pixels of the buffer on `output`'s `background`
        /// surface.
        #[must_use]
        pub fn background_buffer_size(&self, output: &str) -> Option<(i32, i32)> {
            let buffer = self.background_buffer(output)?;
            smithay::wayland::shm::with_buffer_contents(&buffer, |_, _, data| {
                (data.width, data.height)
            })
            .ok()
        }

        /// The centre pixel, `[r, g, b, a]`, of the buffer on `output`'s
        /// `background` surface; `None` without such a surface or buffer.
        #[must_use]
        pub fn background_pixel(&self, output: &str) -> Option<[u8; 4]> {
            use smithay::reexports::wayland_server::protocol::wl_shm::Format;
            use smithay::wayland::shm::with_buffer_contents;

            let buffer = self.background_buffer(output)?;
            with_buffer_contents(&buffer, |ptr, len, data| {
                let column = usize::try_from(data.width / 2).ok()?;
                let row = usize::try_from(data.height / 2).ok()?;
                let at = usize::try_from(data.offset).ok()?
                    + row * usize::try_from(data.stride).ok()?
                    + column * 4;
                if at + 4 > len {
                    return None;
                }
                let mut bgra = [0u8; 4];
                // SAFETY: `at + 4 <= len`, and Smithay maps the pool's
                // `len` bytes for the duration of this closure. Test
                // support only; a client writing meanwhile only garbles
                // the pixel read.
                #[allow(unsafe_code)]
                unsafe {
                    std::ptr::copy_nonoverlapping(ptr.add(at), bgra.as_mut_ptr(), 4);
                }
                let [b, g, r, a] = bgra;
                Some([
                    r,
                    g,
                    b,
                    if data.format == Format::Xrgb8888 {
                        0xff
                    } else {
                        a
                    },
                ])
            })
            .ok()?
        }

        /// Turns every output on or off, as `Action::PowerOutputs` does.
        pub fn power_outputs(&mut self, on: bool) {
            self.state.set_power(on);
        }

        /// The width in pixels and the bytes, in the client's format, last
        /// committed on what covers `output`: its lock surface, else its
        /// `overlay` layer surface.
        #[must_use]
        pub fn cover_pixels(&self, output: &str) -> Option<(usize, Vec<u8>)> {
            use smithay::backend::renderer::utils::with_renderer_surface_state;
            use smithay::desktop::layer_map_for_output;
            use smithay::wayland::shell::wlr_layer::Layer as WlrLayer;
            use smithay::wayland::shm::with_buffer_contents;

            let entry = self.state.output_named(output)?;
            let surface = self.state.lock_surface(entry.id).or_else(|| {
                layer_map_for_output(&entry.output)
                    .layers_on(WlrLayer::Overlay)
                    .next()
                    .map(|layer| layer.wl_surface().clone())
            })?;
            let buffer = with_renderer_surface_state(&surface, |s| s.buffer().cloned())??;
            with_buffer_contents(&buffer, |ptr, len, data| {
                let from = usize::try_from(data.offset).ok()?;
                let size =
                    usize::try_from(data.stride).ok()? * usize::try_from(data.height).ok()?;
                if from + size > len {
                    return None;
                }
                let mut bytes = vec![0u8; size];
                // SAFETY: `from + size <= len`, and Smithay maps the pool's
                // `len` bytes for the duration of this closure. Test
                // support only; a client writing meanwhile only garbles
                // the pixels read.
                #[allow(unsafe_code)]
                unsafe {
                    std::ptr::copy_nonoverlapping(ptr.add(from), bytes.as_mut_ptr(), size);
                }
                Some((usize::try_from(data.width).ok()?, bytes))
            })
            .ok()?
        }

        /// The running wallpaper client's process id.
        #[must_use]
        pub fn wallpaper_pid(&self) -> Option<u32> {
            self.state.wallpaper.pid()
        }

        /// Wallpaper clients spawned so far.
        #[must_use]
        pub fn wallpaper_spawns(&self) -> u32 {
            self.state.wallpaper.spawns()
        }

        /// How long until the wallpaper client is restarted, by the
        /// compositor's clock; `None` while none is scheduled.
        #[must_use]
        pub fn wallpaper_restart_in(&self) -> Option<Duration> {
            let at = self.state.wallpaper.restart_at()?;
            Some(at.saturating_duration_since(self.state.clock.now()))
        }

        /// The running polkit agent's process id.
        #[must_use]
        pub fn polkit_pid(&self) -> Option<u32> {
            self.state.polkit.pid()
        }

        /// Polkit agents spawned so far.
        #[must_use]
        pub fn polkit_spawns(&self) -> u32 {
            self.state.polkit.spawns()
        }

        /// How long until the polkit agent is restarted, by the
        /// compositor's clock; `None` while none is scheduled.
        #[must_use]
        pub fn polkit_restart_in(&self) -> Option<Duration> {
            let at = self.state.polkit.restart_at()?;
            Some(at.saturating_duration_since(self.state.clock.now()))
        }

        /// The running Secret Service's process id.
        #[must_use]
        pub fn secrets_pid(&self) -> Option<u32> {
            self.state.secrets.pid()
        }

        /// Secret Services spawned so far.
        #[must_use]
        pub fn secrets_spawns(&self) -> u32 {
            self.state.secrets.spawns()
        }

        /// How long until the Secret Service is restarted, by the
        /// compositor's clock; `None` while none is scheduled.
        #[must_use]
        pub fn secrets_restart_in(&self) -> Option<Duration> {
            let at = self.state.secrets.restart_at()?;
            Some(at.saturating_duration_since(self.state.clock.now()))
        }

        /// The running greeter's process id.
        #[must_use]
        pub fn greeter_pid(&self) -> Option<u32> {
            self.state.greeter.pid()
        }

        /// Greeters spawned so far.
        #[must_use]
        pub fn greeter_spawns(&self) -> u32 {
            self.state.greeter.spawns()
        }

        /// The running lock screen's process id.
        #[must_use]
        pub fn lock_pid(&self) -> Option<u32> {
            self.state.locker.pid()
        }

        /// Lock screens spawned so far.
        #[must_use]
        pub fn lock_spawns(&self) -> u32 {
            self.state.locker.spawns()
        }

        /// How long until the lock screen is restarted, by the
        /// compositor's clock; `None` while none is scheduled.
        #[must_use]
        pub fn lock_restart_in(&self) -> Option<Duration> {
            let at = self.state.locker.restart_at()?;
            Some(at.saturating_duration_since(self.state.clock.now()))
        }

        /// Autostart waits for the Secret Service.
        #[must_use]
        pub fn autostart_waiting(&self) -> bool {
            self.state.startup_waiting()
        }

        /// The running satellite's process id.
        #[cfg(feature = "xwayland")]
        #[must_use]
        pub fn satellite_pid(&self) -> Option<u32> {
            self.state.xwayland.as_ref()?.pid()
        }

        /// Satellites spawned so far.
        #[cfg(feature = "xwayland")]
        #[must_use]
        pub fn satellite_spawns(&self) -> u32 {
            self.state
                .xwayland
                .as_ref()
                .map_or(0, super::xwayland::Xwayland::spawns)
        }

        /// Counts the windows of clients with `pid` as X11 windows, as if
        /// that were satellite's.
        #[cfg(feature = "xwayland")]
        pub fn pretend_satellite_pid(&mut self, pid: u32) {
            if let Some(xwayland) = &mut self.state.xwayland {
                xwayland.client_pid = Some(pid);
            }
        }

        /// The usable area `wm` arranges `output` in.
        #[must_use]
        pub fn usable_area(&self, output: &str) -> Option<locus_core::Rect<locus_core::Logical>> {
            Some(self.state.output_named(output)?.area)
        }
    }
}

/// The plain autostart commands as spawns, then a `RunPreset` per preset
/// that runs at start.
fn start_actions(autostart: Vec<Command>, wm: &WmConfig) -> Vec<Action> {
    let presets = wm
        .presets
        .iter()
        .filter(|p| p.at_start)
        .map(|p| Action::RunPreset(p.name.clone()));
    autostart
        .into_iter()
        .map(Action::Spawn)
        .chain(presets)
        .collect()
}

#[cfg(test)]
mod tests {
    use locus_core::PresetName;
    use locus_wm::PresetDef;

    use super::*;

    #[test]
    fn autostart_commands_come_before_presets_at_start() {
        let preset = |name: &str, at_start| PresetDef {
            name: PresetName::new(name).unwrap(),
            at_start,
            apps: Vec::new(),
        };
        let wm = WmConfig {
            presets: vec![preset("b", true), preset("off", false), preset("a", true)],
            ..WmConfig::default()
        };
        let bar = Command::new(["waybar"]).unwrap();
        assert_eq!(
            start_actions(vec![bar.clone()], &wm),
            [
                Action::Spawn(bar),
                Action::RunPreset(PresetName::new("b").unwrap()),
                Action::RunPreset(PresetName::new("a").unwrap()),
            ]
        );
    }
}
