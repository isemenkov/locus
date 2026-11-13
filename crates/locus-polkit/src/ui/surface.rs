//! The Wayland side: while a request is shown, one `zwlr_layer_shell_v1`
//! surface per output on the `overlay` layer, anchored to every edge with
//! exclusive zone `-1`, dimming the output. The surface on the card's
//! output (the focused output when the request was shown, else the
//! first) draws the card and takes the keyboard exclusively; the others
//! take none. All are destroyed when the queue empties.
//!
//! One calloop loop runs Wayland, the agent's events from the D-Bus
//! thread, helper lines from each helper's reader thread and the IPC
//! connection. Buffers are the outputs' physical size, sharp at
//! fractional scales through `wp_fractional_scale_v1` and
//! `wp_viewporter`. While an animation runs the loop wakes every 16 ms.

use std::collections::HashMap;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use calloop::channel::{Channel, Event as ChannelEvent, Sender};
use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use locus_core::{OutputName, StateSnapshot};
use locus_ipc::KeyboardLayout;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use tracing::{debug, info, warn};
use wayland_client::globals::{GlobalList, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_output, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use super::anim::Anim;
use super::keys;
use super::paint::{self, Card, Theme};
use super::text::Text;
use crate::agent::{AgentEvent, Reply};
use crate::helper::{self, Helper, HelperLine, HelperPaths};
use crate::ipc::{Ipc, Update};
use crate::session::{Agent, Effect, Event, RequestId, Stage};
use crate::{PolkitError, PolkitHandoff};

/// The layer namespace the compositor recognises the prompt by.
pub const NAMESPACE: &str = "locus-polkit";

const FLUSH_RETRY: Duration = Duration::from_millis(50);
const FRAME: Duration = Duration::from_millis(16);
const SCALE_DENOMINATOR: u32 = 120;

/// What a helper's reader thread reports.
#[derive(Debug)]
enum HelperEvent {
    Line(u64, HelperLine),
    Closed(u64),
}

struct Surface {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    fractional: Option<(WpFractionalScaleV1, WpViewport)>,
    pool: Option<SlotPool>,
    /// Logical; `(0, 0)` until the first configure.
    size: (u32, u32),
    /// In 120ths.
    scale: u32,
    card: bool,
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

struct App {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    seat: SeatState,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: Modifiers,
    fractional: Option<Fractional>,
    surfaces: Vec<Surface>,
    handle: LoopHandle<'static, App>,

    agent: Agent,
    replies: HashMap<RequestId, Reply>,
    next_id: RequestId,
    /// The request the surfaces were set up for.
    shown: Option<RequestId>,
    command: Option<String>,
    helper: Option<Helper>,
    helper_paths: HelperPaths,
    helper_events: Sender<HelperEvent>,

    ipc: Option<Ipc>,
    reconnecting: bool,
    snapshot: Option<StateSnapshot>,
    layout: Option<KeyboardLayout>,

    theme: Theme,
    text: Text,
    anim: Anim,
    dirty: bool,
    exit: Option<PolkitError>,
}

/// Runs until the compositor goes away or polkit restarts.
///
/// # Errors
///
/// [`PolkitError::Wayland`] without a compositor, layer shell or shm;
/// [`PolkitError::AuthorityGone`] when polkit restarted.
pub fn run(
    handoff: &PolkitHandoff,
    agent_events: Channel<AgentEvent>,
    helper_paths: HelperPaths,
    text: Text,
) -> Result<(), PolkitError> {
    let socket = locus_ipc::resolve(None, |name| std::env::var_os(name));
    let conn = Connection::connect_to_env().map_err(PolkitError::wayland)?;
    let (globals, queue) = registry_queue_init::<App>(&conn).map_err(PolkitError::wayland)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, App> =
        EventLoop::try_new().map_err(PolkitError::wayland)?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|err| PolkitError::wayland(err.error))?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| PolkitError::Wayland("no wl_compositor".into()))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|_| PolkitError::Wayland("no zwlr_layer_shell_v1".into()))?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| PolkitError::Wayland("no wl_shm".into()))?;

    handle
        .insert_source(agent_events, |event, (), app: &mut App| {
            if let ChannelEvent::Msg(event) = event {
                app.agent_event(event);
            }
        })
        .map_err(|err| PolkitError::wayland(err.error))?;
    let (helper_events, helper_channel) = calloop::channel::channel();
    handle
        .insert_source(helper_channel, |event, (), app: &mut App| {
            if let ChannelEvent::Msg(event) = event {
                let event = match event {
                    HelperEvent::Line(attempt, line) => Event::Helper(attempt, line),
                    HelperEvent::Closed(attempt) => Event::HelperClosed(attempt),
                };
                app.session(event);
            }
        })
        .map_err(|err| PolkitError::wayland(err.error))?;

    let mut app = App {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        seat: SeatState::new(&globals, &qh),
        keyboard: None,
        modifiers: Modifiers::default(),
        fractional: bind_fractional(&globals, &qh),
        surfaces: Vec::new(),
        handle: handle.clone(),
        agent: Agent::new(),
        replies: HashMap::new(),
        next_id: 1,
        shown: None,
        command: None,
        helper: None,
        helper_paths,
        helper_events,
        ipc: socket.map(Ipc::new),
        reconnecting: false,
        snapshot: None,
        layout: None,
        theme: Theme::new(handoff),
        text,
        anim: Anim::default(),
        dirty: false,
        exit: None,
    };
    app.connect_ipc();
    info!("polkit agent running");

    loop {
        let now = Instant::now();
        let timeout = if app.anim.running(now) {
            Some(FRAME)
        } else {
            app.ipc
                .as_ref()
                .is_some_and(Ipc::pending_output)
                .then_some(FLUSH_RETRY)
        };
        if let Err(err) = event_loop.dispatch(timeout, &mut app) {
            if let Some(protocol) = conn.protocol_error() {
                return Err(PolkitError::Wayland(format!("{protocol:?}")));
            }
            info!(%err, "compositor gone");
            return Ok(());
        }
        if let Some(err) = app.exit.take() {
            return Err(err);
        }
        if let Some(ipc) = &mut app.ipc {
            let updates = ipc.flush();
            app.apply(updates);
        }
        app.sync(&qh);
        app.redraw();
        if let Err(err) = conn.flush() {
            info!(%err, "compositor gone");
            return Ok(());
        }
    }
}

fn bind_fractional(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Fractional> {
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

/// The command a request is for: polkit's `command_line` detail (set by
/// `pkexec`), else the command line of `polkit.subject-pid`.
#[must_use]
pub fn command_line(
    details: &std::collections::BTreeMap<String, String>,
    read_cmdline: impl Fn(u32) -> Option<Vec<u8>>,
) -> Option<String> {
    if let Some(command) = details.get("command_line").filter(|c| !c.is_empty()) {
        return Some(command.clone());
    }
    let pid = details.get("polkit.subject-pid")?.parse().ok()?;
    let raw = read_cmdline(pid)?;
    let words: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

impl App {
    fn agent_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::Begin { request, reply } => {
                let id = self.next_id;
                self.next_id += 1;
                debug!(id, action = request.action_id, "authentication requested");
                self.replies.insert(id, reply);
                self.session(Event::Begin(id, request));
            }
            AgentEvent::Cancel { cookie } => self.session(Event::Cancel(cookie)),
            AgentEvent::Gone => self.exit = Some(PolkitError::AuthorityGone),
        }
    }

    fn session(&mut self, event: Event) {
        let effects = self.agent.handle(event);
        for effect in effects {
            self.effect(effect);
        }
        self.dirty = true;
    }

    fn effect(&mut self, effect: Effect) {
        match effect {
            Effect::StartHelper {
                attempt,
                user,
                cookie,
            } => {
                self.helper = None;
                match Helper::open(&self.helper_paths, &user, &cookie) {
                    Ok((helper, reader)) => {
                        self.helper = Some(helper);
                        let events = self.helper_events.clone();
                        let spawned = std::thread::Builder::new()
                            .name("locus-polkit-helper".into())
                            .spawn(move || {
                                helper::read_lines(reader, |line| {
                                    events.send(HelperEvent::Line(attempt, line)).is_ok()
                                });
                                let _ = events.send(HelperEvent::Closed(attempt));
                            });
                        if let Err(err) = spawned {
                            warn!(%err, "reading the polkit helper");
                            self.helper = None;
                            self.session(Event::HelperFailed(attempt));
                        }
                    }
                    Err(err) => {
                        warn!(%err, "the polkit helper could not be started");
                        self.session(Event::HelperFailed(attempt));
                    }
                }
            }
            Effect::StopHelper => self.helper = None,
            Effect::Respond(secret) => match &mut self.helper {
                Some(helper) => {
                    if let Err(err) = helper.respond(secret) {
                        debug!(%err, "answering the polkit helper");
                    }
                }
                None => drop(secret),
            },
            Effect::Finish(id, outcome) => {
                debug!(id, ?outcome, "authentication finished");
                if let Some(reply) = self.replies.remove(&id) {
                    reply.send(outcome);
                }
            }
            Effect::Pulse => self.anim.pulse(Instant::now()),
            Effect::Shake => self.anim.shake(Instant::now()),
        }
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
            .insert_source(source, move |_, _, app: &mut App| {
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
        let inserted = self.handle.insert_source(timer, |_, (), app: &mut App| {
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

    /// Creates or destroys surfaces to match the shown request.
    fn sync(&mut self, qh: &QueueHandle<Self>) {
        let shown = self.agent.shown().map(|s| s.id);
        if shown.is_none() {
            if !self.surfaces.is_empty() {
                debug!("prompt closed");
                self.surfaces.clear();
            }
            self.shown = None;
            self.command = None;
            return;
        }
        let outputs = self.named_outputs();
        self.surfaces
            .retain(|s| outputs.iter().any(|(o, _)| *o == s.output));
        let request_changed = shown != self.shown;
        if request_changed {
            self.shown = shown;
            self.command = self.agent.shown().and_then(|s| {
                command_line(&s.request.details, |pid| {
                    std::fs::read(format!("/proc/{pid}/cmdline")).ok()
                })
            });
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
                    surface
                        .layer
                        .set_keyboard_interactivity(interactivity(is_card));
                    self.dirty = true;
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
        let layer = self.layer_shell.create_layer_surface(
            qh,
            wl,
            Layer::Overlay,
            Some(NAMESPACE),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(interactivity(card));
        if fractional.is_none() {
            layer.wl_surface().set_buffer_scale(integer);
        }
        layer.commit();
        debug!(card, "prompt surface created");
        self.surfaces.push(Surface {
            output: output.clone(),
            layer,
            fractional,
            pool: None,
            size: (0, 0),
            scale: u32::try_from(integer).unwrap_or(1) * SCALE_DENOMINATOR,
            card,
        });
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        if !self.dirty && !self.anim.running(now) {
            return;
        }
        self.dirty = false;
        let Some(shown) = self.agent.shown() else {
            return;
        };
        let prompt = match &shown.stage {
            Stage::Prompt { text, .. } => text.trim_end().to_owned(),
            Stage::Starting | Stage::Checking | Stage::Stopped => "Password:".to_owned(),
        };
        let card = Card {
            message: &shown.request.message,
            action: &shown.request.action_id,
            command: self.command.as_deref(),
            user: &shown.user().name,
            users: shown.request.users.len(),
            prompt: &prompt,
            busy: !matches!(shown.stage, Stage::Prompt { .. }),
            layout: self.layout.as_ref().map(|l| l.short.as_str()),
            caps_lock: self.modifiers.caps_lock,
            info: shown.info.as_deref(),
            error: shown.error.as_deref(),
            pulse: self.anim.pulse_at(now),
            shake: self.anim.shake_at(now),
        };
        for surface in &mut self.surfaces {
            let (lw, lh) = surface.size;
            if lw == 0 || lh == 0 {
                continue;
            }
            let (w, h) = (physical(lw, surface.scale), physical(lh, surface.scale));
            #[expect(clippy::cast_precision_loss, reason = "a scale in 120ths")]
            let scale = surface.scale as f32 / SCALE_DENOMINATOR as f32;
            let Some(pixmap) = paint::paint(
                w,
                h,
                scale,
                &self.theme,
                surface.card.then_some(&card),
                &mut self.text,
            ) else {
                continue;
            };
            let pixels = paint::argb(&pixmap);
            let (Ok(bw), Ok(bh)) = (i32::try_from(w), i32::try_from(h)) else {
                continue;
            };
            let pool = match &mut surface.pool {
                Some(pool) => pool,
                None => match SlotPool::new(pixels.len(), &self.shm) {
                    Ok(pool) => surface.pool.insert(pool),
                    Err(err) => {
                        warn!(%err, "prompt buffer pool");
                        continue;
                    }
                },
            };
            let buffer = match pool.create_buffer(bw, bh, bw * 4, wl_shm::Format::Argb8888) {
                Ok((buffer, canvas)) => {
                    canvas.copy_from_slice(&pixels);
                    buffer
                }
                Err(err) => {
                    warn!(%err, "prompt buffer");
                    continue;
                }
            };
            let wl = surface.layer.wl_surface();
            if let Some((_, viewport)) = &surface.fractional {
                viewport.set_destination(
                    i32::try_from(lw).unwrap_or(i32::MAX),
                    i32::try_from(lh).unwrap_or(i32::MAX),
                );
            }
            wl.damage_buffer(0, 0, bw, bh);
            if let Err(err) = buffer.attach_to(wl) {
                warn!(%err, "prompt buffer attach");
                continue;
            }
            surface.layer.commit();
        }
    }

    fn surface_of(&mut self, wl: &wl_surface::WlSurface) -> Option<&mut Surface> {
        self.surfaces
            .iter_mut()
            .find(|s| s.layer.wl_surface() == wl)
    }

    fn press(&mut self, event: &KeyEvent) {
        if let Some(key) = keys::key(event, self.modifiers) {
            self.session(Event::Key(key));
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

impl Dispatch2<WpFractionalScaleManagerV1, App> for Global {
    fn event(
        &self,
        _: &mut App,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpViewporter, App> for Global {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewporter,
        _: <WpViewporter as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpViewport, App> for Global {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewport,
        _: <WpViewport as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}

impl Dispatch2<WpFractionalScaleV1, App> for ScaleData {
    fn event(
        &self,
        app: &mut App,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(surface) = app.surface_of(&self.0)
        {
            surface.scale = scale.max(1);
            app.dirty = true;
        }
    }
}

impl CompositorHandler for App {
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
            surface.layer.wl_surface().set_buffer_scale(factor);
            surface.scale = u32::try_from(factor).unwrap_or(1) * SCALE_DENOMINATOR;
            self.dirty = true;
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

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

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

impl OutputHandler for App {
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

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.surfaces.retain(|s| s.layer != *layer);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(surface) = self.surfaces.iter_mut().find(|s| s.layer == *layer) else {
            return;
        };
        let (mut w, mut h) = configure.new_size;
        if (w == 0 || h == 0)
            && let Some((lw, lh)) = self
                .outputs
                .info(&surface.output)
                .and_then(|info| info.logical_size)
        {
            w = u32::try_from(lw).unwrap_or(0);
            h = u32::try_from(lh).unwrap_or(0);
        }
        surface.size = (w, h);
        self.dirty = true;
    }
}

impl SeatHandler for App {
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
                |app: &mut App, _: &wl_keyboard::WlKeyboard, event: KeyEvent| {
                    app.press(&event);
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

impl KeyboardHandler for App {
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
        self.press(&event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.press(&event);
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

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
delegate_dispatch2!(App);

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{command_line, physical};

    #[test]
    fn physical_rounds_half_away_from_zero() {
        assert_eq!(physical(1920, 120), 1920);
        assert_eq!(physical(1, 180), 2);
        assert_eq!(physical(1707, 180), 2561);
    }

    #[test]
    fn command_line_prefers_pkexec_then_the_subject() {
        let mut details = BTreeMap::new();
        details.insert("polkit.subject-pid".to_owned(), "42".to_owned());
        let read = |pid| (pid == 42).then(|| b"systemctl\0restart\0sshd\0".to_vec());
        assert_eq!(
            command_line(&details, read).as_deref(),
            Some("systemctl restart sshd")
        );
        details.insert("command_line".to_owned(), "/usr/bin/true".to_owned());
        assert_eq!(
            command_line(&details, read).as_deref(),
            Some("/usr/bin/true")
        );
        assert_eq!(command_line(&BTreeMap::new(), read), None);
    }
}
