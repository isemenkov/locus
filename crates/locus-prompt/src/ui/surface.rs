//! The Wayland side: while the controller shows a card, one
//! `zwlr_layer_shell_v1` surface per output on the `overlay` layer,
//! anchored to every edge with exclusive zone `-1`, dimming the output.
//! The surface on the card's output (the focused output when the card
//! was shown, else the first) draws the card and takes the keyboard
//! exclusively; the others take none. All are destroyed when nothing is
//! shown.
//!
//! In the [`Role::SessionLock`] the first shown prompt locks the session
//! over `ext-session-lock-v1` and every output gets a lock surface. The
//! compositor gives one of them the keyboard, the last clicked one, so
//! keys count whichever surface has it. The lock waits up to 500 ms for
//! the compositor's state, which names the focused output.
//!
//! One calloop loop runs Wayland, the IPC connection and whatever sources
//! the prompt adds through `setup`. Buffers are the outputs' physical
//! size, sharp at fractional scales through `wp_fractional_scale_v1` and
//! `wp_viewporter`. While an animation runs the loop wakes every 16 ms.
//!
//! Each surface keeps its picture and two buffers, and damages only what
//! changed. With a [`Settings::backdrop`] a maze runs behind the content.
//! Its next update is timed from the frame callback of the last one: with
//! the display off none comes, so the process sleeps.

use std::os::fd::AsFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use locus_config::{BackdropHandoff, BackdropMode};
use locus_core::{OutputName, StateSnapshot};
use locus_ipc::KeyboardLayout;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, FrameCallbackData};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::session_lock::{
    SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
    SessionLockSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use tracing::{debug, info, warn};
use wayland_client::globals::{GlobalList, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_output, wl_seat, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use super::anim::Anim;
use super::buffers::Buffers;
use super::damage::Px;
use super::keys::{self, Key};
use super::paint::{Content, Theme};
use super::scene::Scene;
use super::text::Text;
use crate::WaylandError;
use crate::backdrop::{self, UPDATE};
use crate::card::{Card, LockView};
use crate::ipc::{Ipc, Update};

const FLUSH_RETRY: Duration = Duration::from_millis(50);
const FRAME: Duration = Duration::from_millis(16);
/// How long the compositor has to act on [`Overlay::quit`].
const QUIT_LIMIT: Duration = Duration::from_millis(500);
/// How long a session lock waits for the compositor's state.
const STATE_LIMIT: Duration = Duration::from_millis(500);
const SCALE_DENOMINATOR: u32 = 120;
/// Without a key for this long the maze stays once it is solved.
const REST_AFTER: Duration = Duration::from_mins(5);
/// How late an update may be and still count in full. The maze stands
/// still for longer gaps, such as a display that was off.
const LATE: Duration = Duration::from_millis(100);

/// The prompt's side of the overlay.
pub trait Controller: Sized + 'static {
    type Error: From<WaylandError>;

    /// The shown prompt; a new one puts the card on the focused output
    /// again. `None` removes the overlay.
    fn shown(&self) -> Option<u64>;

    /// The shown prompt's card; the overlay fills in the layout, Caps
    /// Lock and the animations.
    fn card(&self) -> Option<Card>;

    fn key(ui: &mut Overlay<Self>, key: Key);

    /// The lock screen on every output; only in [`Role::SessionLock`].
    fn lock_view(&self) -> Option<LockView> {
        None
    }

    /// The compositor locked the session for this client, or refused to;
    /// only in [`Role::SessionLock`].
    fn lock_answered(ui: &mut Overlay<Self>, granted: bool) {
        let _ = (ui, granted);
    }

    /// The session was locked or unlocked; only with [`Settings::lock`].
    fn locked(ui: &mut Overlay<Self>, locked: bool) {
        let _ = (ui, locked);
    }
}

/// What the prompt's surfaces are to the compositor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Layers above every window while a prompt is shown.
    Overlay,
    /// The session lock, from the first shown prompt to
    /// [`Overlay::unlock_session`].
    SessionLock,
}

#[derive(Debug)]
pub struct Settings {
    /// The layer namespace the compositor recognises the prompt by.
    pub namespace: &'static str,
    pub role: Role,
    pub theme: Theme,
    pub text: Text,
    /// Follow the session lock over IPC.
    pub lock: bool,
    /// The maze behind the content and the key that switches it; `None`
    /// for a prompt without one.
    pub backdrop: Option<BackdropHandoff>,
}

/// What makes surfaces for the outputs.
enum Shell {
    Layer(LayerShell),
    Lock {
        manager: SessionLockState,
        /// Set once the lock was asked for.
        lock: Option<SessionLock>,
        /// When the wait for the compositor's state began.
        waiting: Option<Instant>,
    },
}

#[derive(PartialEq)]
enum RoleSurface {
    Layer(LayerSurface),
    Lock(LockSurface),
}

struct LockSurface(SessionLockSurface);

impl PartialEq for LockSurface {
    fn eq(&self, other: &Self) -> bool {
        self.0.wl_surface() == other.0.wl_surface()
    }
}

impl RoleSurface {
    fn wl_surface(&self) -> &wl_surface::WlSurface {
        match self {
            Self::Layer(layer) => layer.wl_surface(),
            Self::Lock(lock) => lock.0.wl_surface(),
        }
    }

    /// A lock surface has no such setting: the compositor chooses.
    fn set_keyboard(&self, card: bool) {
        if let Self::Layer(layer) = self {
            layer.set_keyboard_interactivity(interactivity(card));
        }
    }
}

struct Surface {
    output: wl_output::WlOutput,
    role: RoleSurface,
    fractional: Option<(WpFractionalScaleV1, WpViewport)>,
    /// `None` until drawn at the current size and scale.
    view: Option<View>,
    /// A frame callback was asked for and did not come yet.
    callback: bool,
    /// Logical; `(0, 0)` until the first configure.
    size: (u32, u32),
    /// In 120ths.
    scale: u32,
    card: bool,
    /// Not drawn since its content changed. The card's changes and
    /// animations are the overlay's `dirty` and `anim`.
    dirty: bool,
}

struct View {
    scene: Scene,
    buffers: Buffers,
    /// The plain screen was committed: the maze may start.
    shown: bool,
    /// When the maze last moved.
    moved: Instant,
}

impl View {
    fn changed(&mut self, areas: &[Px]) {
        self.buffers.changed(self.scene.picture(), areas);
    }

    /// How long after `moved` the maze moves next; `None` when it does
    /// not.
    fn wait(&self, keep: bool) -> Option<Duration> {
        Some(self.scene.maze()?.wait(keep)?.max(UPDATE))
    }

    /// The maze starts or moves on, when it is time to.
    fn animate(&mut self, now: Instant, theme: &Theme, keep: bool) {
        if !self.scene.started() {
            self.scene.start(theme, backdrop::random_seed());
            self.moved = now;
            return;
        }
        let Some(wait) = self.wait(keep) else {
            return;
        };
        let passed = now.saturating_duration_since(self.moved);
        if passed < wait {
            return;
        }
        self.moved = now;
        let areas = self.scene.advance(passed.min(wait + LATE), keep);
        self.changed(&areas);
    }
}

impl Surface {
    /// Its pixels no longer fit: the next redraw starts over.
    fn reset(&mut self) {
        self.view = None;
    }

    /// Physical pixels and the scale; `None` before the first configure.
    fn pixels(&self) -> Option<(u32, u32, f32)> {
        let (w, h) = self.size;
        #[expect(clippy::cast_precision_loss, reason = "a scale in 120ths")]
        let scale = self.scale as f32 / SCALE_DENOMINATOR as f32;
        (w > 0 && h > 0).then(|| (physical(w, self.scale), physical(h, self.scale), scale))
    }

    /// When the maze moves next, unless a frame callback comes first.
    fn due(&self, keep: bool) -> Option<Instant> {
        let view = self.view.as_ref()?;
        if self.callback || view.buffers.pending() {
            return None;
        }
        Some(view.moved + view.wait(keep)?)
    }

    /// Shows what changed; with `animated` it asks for the callback the
    /// maze goes on from.
    fn commit<C: Controller>(&mut self, qh: &QueueHandle<Overlay<C>>, animated: bool, keep: bool) {
        let Some(view) = &mut self.view else {
            return;
        };
        let wl = self.role.wl_surface();
        if !view.buffers.pending() || !view.buffers.attach(view.scene.picture(), wl) {
            return;
        }
        if let Some((_, viewport)) = &self.fractional {
            let (w, h) = self.size;
            viewport.set_destination(
                i32::try_from(w).unwrap_or(i32::MAX),
                i32::try_from(h).unwrap_or(i32::MAX),
            );
        }
        view.shown = true;
        let moves = !view.scene.started() || view.wait(keep).is_some();
        if animated && moves && !self.callback {
            wl.frame(qh, FrameCallbackData(wl.clone()));
            self.callback = true;
        }
        wl.commit();
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if let Some((fractional, viewport)) = self.fractional.take() {
            fractional.destroy();
            viewport.destroy();
        }
    }
}

struct Fractional {
    manager: WpFractionalScaleManagerV1,
    viewporter: WpViewporter,
}

/// The overlay's state, with the prompt's [`Controller`].
pub struct Overlay<C: Controller> {
    pub controller: C,
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    shell: Shell,
    shm: Shm,
    seat: SeatState,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: Modifiers,
    fractional: Option<Fractional>,
    surfaces: Vec<Surface>,
    handle: LoopHandle<'static, Self>,
    namespace: &'static str,
    /// The prompt the surfaces were set up for.
    shown: Option<u64>,

    ipc: Option<Ipc>,
    reconnecting: bool,
    snapshot: Option<StateSnapshot>,
    layout: Option<KeyboardLayout>,

    theme: Theme,
    text: Text,
    anim: Anim,
    /// The last redraw was a step of `anim`, so one more shows its end.
    animating: bool,
    dirty: bool,
    /// Its mode changes with the key.
    backdrop: Option<BackdropHandoff>,
    /// The last key press.
    key_at: Instant,
    exit: Option<Result<(), C::Error>>,
}

impl<C: Controller> std::fmt::Debug for Overlay<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Overlay")
            .field("namespace", &self.namespace)
            .field("shown", &self.shown)
            .field("surfaces", &self.surfaces.len())
            .finish_non_exhaustive()
    }
}

/// Runs until the compositor goes away or the controller asks to exit
/// through [`Overlay::exit`]. `setup` adds the prompt's own sources.
///
/// # Errors
///
/// [`WaylandError`] without a compositor, layer shell or shm, or the
/// controller's error.
pub fn run<C: Controller>(
    settings: Settings,
    controller: C,
    setup: impl FnOnce(&LoopHandle<'static, Overlay<C>>) -> Result<(), C::Error>,
) -> Result<(), C::Error> {
    let socket = locus_ipc::resolve(None, |name| std::env::var_os(name));
    let conn = Connection::connect_to_env().map_err(WaylandError::new)?;
    let (globals, queue) = registry_queue_init::<Overlay<C>>(&conn).map_err(WaylandError::new)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, Overlay<C>> =
        EventLoop::try_new().map_err(WaylandError::new)?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|err| WaylandError::new(err.error))?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| WaylandError("no wl_compositor".into()))?;
    let shell = match settings.role {
        Role::Overlay => Shell::Layer(
            LayerShell::bind(&globals, &qh)
                .map_err(|_| WaylandError("no zwlr_layer_shell_v1".into()))?,
        ),
        Role::SessionLock => Shell::Lock {
            manager: SessionLockState::new(&globals, &qh),
            lock: None,
            waiting: None,
        },
    };
    let shm = Shm::bind(&globals, &qh).map_err(|_| WaylandError("no wl_shm".into()))?;
    setup(&handle)?;

    let ipc = socket.map(|socket| {
        let ipc = Ipc::new(socket);
        if settings.lock { ipc.with_lock() } else { ipc }
    });
    let mut app = Overlay {
        controller,
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        shell,
        shm,
        seat: SeatState::new(&globals, &qh),
        keyboard: None,
        modifiers: Modifiers::default(),
        fractional: bind_fractional(&globals, &qh),
        surfaces: Vec::new(),
        handle: handle.clone(),
        namespace: settings.namespace,
        shown: None,
        ipc,
        reconnecting: false,
        snapshot: None,
        layout: None,
        theme: settings.theme,
        text: settings.text,
        anim: Anim::default(),
        animating: false,
        dirty: false,
        backdrop: settings.backdrop,
        key_at: Instant::now(),
        exit: None,
    };
    app.connect_ipc();
    info!(namespace = settings.namespace, "prompt running");

    loop {
        let timeout = app.timeout(Instant::now());
        if let Err(err) = event_loop.dispatch(timeout, &mut app) {
            if let Some(protocol) = conn.protocol_error() {
                return Err(WaylandError(format!("{protocol:?}")).into());
            }
            info!(%err, "compositor gone");
            return Ok(());
        }
        if let Some(result) = app.exit.take() {
            if let Shell::Lock { .. } = app.shell {
                // An unlock must have arrived before the connection closes.
                let _ = conn.roundtrip();
            }
            return result;
        }
        if let Some(ipc) = &mut app.ipc {
            let updates = ipc.flush();
            app.apply(updates);
        }
        app.sync(&qh);
        app.redraw(&qh);
        if let Err(err) = conn.flush() {
            info!(%err, "compositor gone");
            return Ok(());
        }
    }
}

fn bind_fractional<C: Controller>(
    globals: &GlobalList,
    qh: &QueueHandle<Overlay<C>>,
) -> Option<Fractional> {
    let manager = globals.bind(qh, 1..=1, Global).ok();
    let viewporter = globals.bind(qh, 1..=1, Global).ok();
    if let (Some(manager), Some(viewporter)) = (manager, viewporter) {
        Some(Fractional {
            manager,
            viewporter,
        })
    } else {
        None
    }
}

/// Physical pixels for `logical` at `scale` 120ths, rounded half away
/// from zero as `wp_fractional_scale_v1` asks.
fn physical(logical: u32, scale: u32) -> u32 {
    let scaled = u64::from(logical) * u64::from(scale);
    let half = u64::from(SCALE_DENOMINATOR / 2);
    u32::try_from((scaled + half) / u64::from(SCALE_DENOMINATOR)).unwrap_or(u32::MAX)
}

impl<C: Controller> Overlay<C> {
    /// A key reached the field: the padlock pulses.
    pub fn pulse(&mut self) {
        self.anim.pulse(Instant::now());
    }

    /// An attempt failed: the fields shake.
    pub fn shake(&mut self) {
        self.anim.shake(Instant::now());
    }

    /// The card changed and is drawn again.
    pub fn changed(&mut self) {
        self.dirty = true;
    }

    /// Every surface is drawn again: the [`LockView`] changed.
    pub fn changed_everywhere(&mut self) {
        for surface in &mut self.surfaces {
            surface.dirty = true;
        }
    }

    /// Unlocks the session and ends [`run`] without an error. Only after
    /// [`Controller::lock_answered`] granted the lock: before that the
    /// protocol has no unlock, and the session stays locked.
    pub fn unlock_session(&mut self) {
        if let Shell::Lock {
            lock: Some(lock), ..
        } = &self.shell
        {
            lock.unlock();
        }
        self.exit = Some(Ok(()));
    }

    /// How long the loop may sleep; `None` until an event.
    fn timeout(&self, now: Instant) -> Option<Duration> {
        let frame =
            (self.anim.running(now) || self.animating || self.awaiting_state()).then_some(FRAME);
        let flush = self
            .ipc
            .as_ref()
            .is_some_and(Ipc::pending_output)
            .then_some(FLUSH_RETRY);
        let keep = self.keep(now);
        let maze = self
            .surfaces
            .iter()
            .filter(|_| self.animated())
            .filter_map(|surface| surface.due(keep))
            .min()
            .map(|due| due.saturating_duration_since(now));
        frame.into_iter().chain(flush).chain(maze).min()
    }

    fn animated(&self) -> bool {
        self.backdrop
            .is_some_and(|backdrop| backdrop.mode == BackdropMode::Animated)
    }

    /// Whether a solved maze stays, as nobody is there.
    fn keep(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.key_at) >= REST_AFTER
    }

    /// The lock waits for the compositor's state.
    fn awaiting_state(&self) -> bool {
        matches!(
            self.shell,
            Shell::Lock {
                lock: None,
                waiting: Some(_),
                ..
            }
        )
    }

    /// Ends [`run`] with `err` after this dispatch.
    pub fn exit(&mut self, err: C::Error) {
        self.exit = Some(Err(err));
    }

    /// Asks the compositor to quit and ends [`run`] without an error: when
    /// the compositor is gone, at once when it cannot be asked, or 500 ms
    /// later.
    pub fn quit(&mut self) {
        if !self.ipc.as_mut().is_some_and(Ipc::quit) {
            self.exit = Some(Ok(()));
            return;
        }
        let timer = Timer::from_duration(QUIT_LIMIT);
        let inserted = self.handle.insert_source(timer, |_, (), app: &mut Self| {
            app.exit = Some(Ok(()));
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            warn!(%err, "quit timer");
            self.exit = Some(Ok(()));
        }
    }

    #[must_use]
    pub fn handle(&self) -> &LoopHandle<'static, Self> {
        &self.handle
    }

    fn connect_ipc(&mut self) {
        let Some(ipc) = &mut self.ipc else {
            return;
        };
        if !ipc.connect() {
            self.retry_ipc();
            return;
        }
        let Some(stream) = ipc.stream() else {
            return;
        };
        let fd = match stream.as_fd().try_clone_to_owned() {
            Ok(fd) => fd,
            Err(err) => {
                warn!(%err, "IPC socket");
                return;
            }
        };
        let generation = ipc.generation();
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let inserted = self
            .handle
            .insert_source(source, move |_, _, app: &mut Self| {
                let Some(ipc) = &mut app.ipc else {
                    return Ok(PostAction::Remove);
                };
                if !ipc.is_connected() || ipc.generation() != generation {
                    return Ok(PostAction::Remove);
                }
                let updates = ipc.read();
                let connected = ipc.is_connected();
                app.apply(updates);
                Ok(if connected {
                    PostAction::Continue
                } else {
                    PostAction::Remove
                })
            });
        if let Err(err) = inserted {
            warn!(%err, "IPC socket not watched");
        }
    }

    fn retry_ipc(&mut self) {
        let Some(ipc) = &mut self.ipc else {
            return;
        };
        if self.reconnecting {
            return;
        }
        self.reconnecting = true;
        let timer = Timer::from_duration(ipc.retry_delay());
        let inserted = self.handle.insert_source(timer, |_, (), app: &mut Self| {
            app.reconnecting = false;
            app.connect_ipc();
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            warn!(%err, "IPC reconnect timer");
        }
    }

    fn apply(&mut self, updates: Vec<Update>) {
        for update in updates {
            match update {
                Update::Snapshot(snapshot, layout) => {
                    self.snapshot = Some(snapshot);
                    if layout.is_some() {
                        self.layout = layout;
                    }
                    self.dirty = true;
                }
                Update::Layout(layout) => {
                    self.layout = Some(layout);
                    self.dirty = true;
                }
                Update::Locked(locked) => C::locked(self, locked),
                Update::Disconnected => self.retry_ipc(),
            }
        }
    }

    fn named_outputs(&self) -> Vec<(wl_output::WlOutput, Option<OutputName>)> {
        self.outputs
            .outputs()
            .map(|output| {
                let name = self
                    .outputs
                    .info(&output)
                    .and_then(|info| info.name)
                    .and_then(|name| OutputName::new(name).ok());
                (output, name)
            })
            .collect()
    }

    /// The output the card goes on: the focused one, else the first.
    fn card_output(
        &self,
        outputs: &[(wl_output::WlOutput, Option<OutputName>)],
    ) -> Option<wl_output::WlOutput> {
        let focused = self.snapshot.as_ref().and_then(|snapshot| {
            let id = snapshot.focused_output?;
            snapshot
                .outputs
                .iter()
                .find(|o| o.id == id)
                .map(|o| o.name.clone())
        });
        focused
            .and_then(|name| {
                outputs
                    .iter()
                    .find(|(_, n)| n.as_ref() == Some(&name))
                    .map(|(o, _)| o.clone())
            })
            .or_else(|| outputs.first().map(|(o, _)| o.clone()))
    }

    /// In [`Role::SessionLock`], asks for the lock once the focused output
    /// is known or the wait for it is over. `false` while there is none.
    fn lock_session(&mut self, qh: &QueueHandle<Self>) -> bool {
        let known = self.snapshot.is_some() || self.ipc.is_none();
        let Shell::Lock {
            manager,
            lock,
            waiting,
        } = &mut self.shell
        else {
            return true;
        };
        if lock.is_some() {
            return true;
        }
        let since = *waiting.get_or_insert_with(Instant::now);
        if !known && since.elapsed() < STATE_LIMIT {
            return false;
        }
        if let Ok(asked) = manager.lock(qh) {
            *lock = Some(asked);
            return true;
        }
        self.exit = Some(Err(
            WaylandError("no ext_session_lock_manager_v1".into()).into()
        ));
        false
    }

    /// Creates or destroys surfaces to match the shown prompt.
    fn sync(&mut self, qh: &QueueHandle<Self>) {
        let shown = self.controller.shown();
        if shown.is_none() {
            if !self.surfaces.is_empty() {
                debug!("prompt closed");
                self.surfaces.clear();
            }
            self.shown = None;
            return;
        }
        if !self.lock_session(qh) {
            return;
        }
        let outputs = self.named_outputs();
        self.surfaces
            .retain(|s| outputs.iter().any(|(o, _)| *o == s.output));
        let request_changed = shown != self.shown;
        if request_changed {
            self.shown = shown;
        }
        let card = if request_changed || !self.surfaces.iter().any(|s| s.card) {
            self.card_output(&outputs)
        } else {
            self.surfaces
                .iter()
                .find(|s| s.card)
                .map(|s| s.output.clone())
        };
        for (output, _) in &outputs {
            let is_card = card.as_ref() == Some(output);
            if let Some(surface) = self.surfaces.iter_mut().find(|s| s.output == *output) {
                if surface.card != is_card {
                    surface.card = is_card;
                    surface.role.set_keyboard(is_card);
                    surface.reset();
                }
            } else {
                self.create_surface(qh, output, is_card);
            }
        }
    }

    fn create_surface(&mut self, qh: &QueueHandle<Self>, output: &wl_output::WlOutput, card: bool) {
        let integer = self
            .outputs
            .info(output)
            .map_or(1, |info| info.scale_factor.max(1));
        let wl = self.compositor.create_surface(qh);
        let fractional = self.fractional.as_ref().map(|f| {
            (
                f.manager
                    .get_fractional_scale(&wl, qh, ScaleData(wl.clone())),
                f.viewporter.get_viewport(&wl, qh, Global),
            )
        });
        if fractional.is_none() {
            wl.set_buffer_scale(integer);
        }
        let role = match &self.shell {
            Shell::Layer(shell) => {
                let layer = shell.create_layer_surface(
                    qh,
                    wl,
                    Layer::Overlay,
                    Some(self.namespace),
                    Some(output),
                );
                layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
                layer.set_size(0, 0);
                layer.set_exclusive_zone(-1);
                layer.set_keyboard_interactivity(interactivity(card));
                layer.commit();
                RoleSurface::Layer(layer)
            }
            // Its first commit must follow the first configure.
            Shell::Lock {
                lock: Some(lock), ..
            } => RoleSurface::Lock(LockSurface(lock.create_lock_surface(wl, output, qh))),
            Shell::Lock { lock: None, .. } => return,
        };
        debug!(card, "prompt surface created");
        self.surfaces.push(Surface {
            output: output.clone(),
            role,
            fractional,
            view: None,
            callback: false,
            size: (0, 0),
            scale: u32::try_from(integer).unwrap_or(1) * SCALE_DENOMINATOR,
            card,
            dirty: true,
        });
    }

    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        let now = Instant::now();
        let keep = self.keep(now);
        self.animate(now, keep);
        let running = self.anim.running(now);
        let card_dirty = self.dirty || running || self.animating;
        let outdated = |surface: &Surface| {
            surface.dirty
                || (surface.card && card_dirty)
                || surface.view.as_ref().is_none_or(|v| v.scene.covered())
        };
        if self
            .surfaces
            .iter()
            .any(|surface| surface.pixels().is_some() && outdated(surface))
        {
            let Some(mut card) = self.controller.card() else {
                self.dirty = false;
                self.animating = false;
                return;
            };
            card.layout = self.layout.as_ref().map(|l| l.short.clone());
            card.caps_lock = self.modifiers.caps_lock;
            card.pulse = self.anim.pulse_at(now);
            card.shake = self.anim.shake_at(now);
            let lock = self.controller.lock_view();
            for surface in self.surfaces.iter_mut().filter(|surface| outdated(surface)) {
                let Some((w, h, scale)) = surface.pixels() else {
                    continue;
                };
                let card = surface.card.then_some(&card);
                let content = match &lock {
                    Some(lock) => Content::Lock(lock, card),
                    None => Content::Card(card),
                };
                let (theme, text) = (&self.theme, &mut self.text);
                if let Some(view) = &mut surface.view {
                    let area = view.scene.redraw(theme, content, text);
                    view.changed(&[area]);
                } else {
                    let scene = Scene::new(w, h, scale, theme, content, text);
                    surface.view = scene.and_then(|scene| {
                        Some(View {
                            buffers: Buffers::new(&self.shm, scene.picture())?,
                            scene,
                            shown: false,
                            moved: now,
                        })
                    });
                }
                surface.dirty = false;
            }
        }
        self.dirty = false;
        self.animating = running;
        let animated = self.animated();
        for surface in &mut self.surfaces {
            surface.commit(qh, animated, keep);
        }
    }

    /// Moves the mazes on. A panic in one takes them all away and leaves
    /// the plain screen: decoration must not end a lock screen.
    fn animate(&mut self, now: Instant, keep: bool) {
        if !self.animated() {
            return;
        }
        let (surfaces, theme) = (&mut self.surfaces, &self.theme);
        let moved = catch_unwind(AssertUnwindSafe(|| {
            for surface in surfaces.iter_mut().filter(|s| !s.callback) {
                if let Some(view) = &mut surface.view
                    && view.shown
                    && !view.buffers.pending()
                {
                    view.animate(now, theme, keep);
                }
            }
        }));
        if moved.is_err() {
            warn!("the animated background failed and is off");
            self.backdrop = None;
            self.hide_backdrop();
        }
    }

    fn hide_backdrop(&mut self) {
        if let Some(backdrop) = &mut self.backdrop {
            backdrop.mode = BackdropMode::Hidden;
        }
        for view in self.surfaces.iter_mut().filter_map(|s| s.view.as_mut()) {
            if view.scene.started() {
                let area = view.scene.stop();
                view.changed(&[area]);
            }
        }
    }

    fn surface_of(&mut self, wl: &wl_surface::WlSurface) -> Option<&mut Surface> {
        self.surfaces.iter_mut().find(|s| s.role.wl_surface() == wl)
    }

    /// `role` got a size; a zero one means the output's.
    fn configured(&mut self, role: &RoleSurface, (mut w, mut h): (u32, u32)) {
        let Some(surface) = self.surfaces.iter_mut().find(|s| s.role == *role) else {
            return;
        };
        if (w == 0 || h == 0)
            && let Some((lw, lh)) = self
                .outputs
                .info(&surface.output)
                .and_then(|info| info.logical_size)
        {
            w = u32::try_from(lw).unwrap_or(0);
            h = u32::try_from(lh).unwrap_or(0);
        }
        if surface.size != (w, h) {
            surface.size = (w, h);
            surface.reset();
        }
        // Each configure is answered with a commit.
        surface.dirty = true;
    }

    fn press(&mut self, event: &KeyEvent, repeated: bool) {
        self.key_at = Instant::now();
        if let Some(backdrop) = &mut self.backdrop
            && keys::is_toggle(backdrop, event.keysym, self.modifiers)
        {
            match backdrop.mode {
                _ if repeated => {}
                BackdropMode::Animated => self.hide_backdrop(),
                BackdropMode::Hidden => backdrop.mode = BackdropMode::Animated,
            }
            return;
        }
        if let Some(key) = keys::key(event, self.modifiers) {
            C::key(self, key);
            self.dirty = true;
        }
    }
}

fn interactivity(card: bool) -> KeyboardInteractivity {
    if card {
        KeyboardInteractivity::Exclusive
    } else {
        KeyboardInteractivity::None
    }
}

/// User data of the protocol objects without events.
struct Global;

/// A `wp_fractional_scale_v1`'s surface.
struct ScaleData(wl_surface::WlSurface);

impl<C: Controller> Dispatch2<WpFractionalScaleManagerV1, Overlay<C>> for Global {
    fn event(
        &self,
        _: &mut Overlay<C>,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<Overlay<C>>,
    ) {
    }
}

impl<C: Controller> Dispatch2<WpViewporter, Overlay<C>> for Global {
    fn event(
        &self,
        _: &mut Overlay<C>,
        _: &WpViewporter,
        _: <WpViewporter as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<Overlay<C>>,
    ) {
    }
}

impl<C: Controller> Dispatch2<WpViewport, Overlay<C>> for Global {
    fn event(
        &self,
        _: &mut Overlay<C>,
        _: &WpViewport,
        _: <WpViewport as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<Overlay<C>>,
    ) {
    }
}

impl<C: Controller> Dispatch2<WpFractionalScaleV1, Overlay<C>> for ScaleData {
    fn event(
        &self,
        app: &mut Overlay<C>,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<Overlay<C>>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(surface) = app.surface_of(&self.0)
        {
            surface.scale = scale.max(1);
            surface.reset();
        }
    }
}

impl<C: Controller> CompositorHandler for Overlay<C> {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        wl: &wl_surface::WlSurface,
        factor: i32,
    ) {
        if let Some(surface) = self.surface_of(wl)
            && surface.fractional.is_none()
        {
            let factor = factor.max(1);
            surface.role.wl_surface().set_buffer_scale(factor);
            surface.scale = u32::try_from(factor).unwrap_or(1) * SCALE_DENOMINATOR;
            surface.reset();
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, wl: &wl_surface::WlSurface, _: u32) {
        if let Some(surface) = self.surface_of(wl) {
            surface.callback = false;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl<C: Controller> OutputHandler for Overlay<C> {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.surfaces.retain(|s| s.output != output);
    }
}

impl<C: Controller> LayerShellHandler for Overlay<C> {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        let closed = RoleSurface::Layer(layer.clone());
        self.surfaces.retain(|s| s.role != closed);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.configured(&RoleSurface::Layer(layer.clone()), configure.new_size);
    }
}

impl<C: Controller> SessionLockHandler for Overlay<C> {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        C::lock_answered(self, true);
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        C::lock_answered(self, false);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        let role = RoleSurface::Lock(LockSurface(surface));
        self.configured(&role, configure.new_size);
    }
}

impl<C: Controller> SeatHandler for Overlay<C> {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let repeat = Box::new(
                |app: &mut Overlay<C>, _: &wl_keyboard::WlKeyboard, event: KeyEvent| {
                    app.press(&event, true);
                },
            );
            match self
                .seat
                .get_keyboard_with_repeat(qh, &seat, None, self.handle.clone(), repeat)
            {
                Ok(keyboard) => self.keyboard = Some(keyboard),
                Err(err) => warn!(%err, "no keyboard"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl<C: Controller> KeyboardHandler for Overlay<C> {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.press(&event, false);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.press(&event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        if modifiers.caps_lock != self.modifiers.caps_lock {
            self.dirty = true;
        }
        self.modifiers = modifiers;
    }
}

impl<C: Controller> ShmHandler for Overlay<C> {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl<C: Controller> ProvidesRegistryState for Overlay<C> {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(@<C: Controller> Overlay<C>);
delegate_dispatch2!(@<C: Controller> Overlay<C>);

#[cfg(test)]
mod tests {
    use super::physical;

    #[test]
    fn physical_rounds_half_away_from_zero() {
        assert_eq!(physical(1920, 120), 1920);
        assert_eq!(physical(1, 180), 2);
        assert_eq!(physical(1707, 180), 2561);
    }
}
