use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::process::Child;
use std::time::{Duration, Instant};

use locus_config::{Appearance, InputConfig, KeyboardConfig, OutputConfig};
use locus_core::hash::FastSet;
use locus_core::{
    Action, Clock, IdSequence, Logical, OutputId, OutputName, Point, Rect, Scale, ScaleChange, Size,
    WindowId,
};
use locus_ipc::KeyboardLayout;
use locus_render::Planner;
use locus_wm::anim::AnimationSet;
use locus_wm::log::Recorder;
use locus_wm::{Effect, Event, SceneKind};
use smithay::desktop::{LayerSurface, PopupGrab, PopupManager, layer_map_for_output};
use smithay::input::keyboard::{KeyboardHandle, Keycode, XkbConfig};
use smithay::input::pointer::{CursorIcon, CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::{LoopHandle, RegistrationToken};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode as KdeDefaultMode;
use smithay::utils::{ClockSource, Monotonic, Transform};
use smithay::wayland::presentation::PresentationState;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::fifo::FifoManagerState;
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::idle_notify::IdleNotifierState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::session_lock::SessionLockManagerState;
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::shell::kde::decoration::KdeDecorationState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelListState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::ext_data_control::DataControlState as ExtDataControlState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::selection::wlr_data_control::DataControlState as WlrDataControlState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::input_method::InputMethodManagerState;
use smithay::wayland::text_input::TextInputManagerState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use tracing::{debug_span, error, info, info_span, trace, warn};

use crate::backend::AnyBackend;
use crate::bindings::Keymap;
use crate::capture::Captures;
use crate::client_supervisor::{self, ClientSupervisor, Startup};
use crate::cursor::Cursors;
use crate::focus::GrabRoot;
use crate::frame::{CursorDraw, CursorImage};
use crate::frame_stats::{FrameStats, Sample, thread_cpu};
use crate::handlers::activation::Press;
use crate::handlers::image_copy_capture::ImageCopyState;
use crate::handlers::output_power::OutputPowerState;
use crate::handlers::screencopy;
use crate::handlers::selection::DndIcon;
use crate::handlers::session_lock::SessionLock;
use crate::ipc_server::IpcServer;
use crate::pointer::{CursorIdle, WheelSteps};
use crate::present::Presented;
use crate::windows::Windows;
use crate::{CompositorError, OutputSpec, convert, frame, outputs};

pub(crate) struct OutputEntry {
    pub(crate) id: OutputId,
    pub(crate) output: Output,
    /// As the backend describes it, before the configured or session scale.
    pub(crate) spec: OutputSpec,
    /// Global logical coordinates, the space `wm` areas live in.
    pub(crate) rect: Rect<Logical>,
    /// `rect` minus layer-shell exclusive zones: what `wm` arranges in.
    pub(crate) area: Rect<Logical>,
    #[cfg_attr(
        not(any(feature = "udev", feature = "test-support")),
        allow(dead_code, reason = "only udev unplugs outputs")
    )]
    global: GlobalId,
    /// Rendered at the end of the loop turn.
    pub(crate) dirty: bool,
    /// The windows the last frame drew.
    pub(crate) drawn: Vec<WindowId>,
    /// The display is on; an output that is off renders nothing.
    pub(crate) powered: bool,
    pub(crate) planner: Planner,
    pub(crate) stats: FrameStats,
    /// Frames drawn so far; tells a surface's latest frame from older ones.
    pub(crate) frames: u64,
    /// Every surface the last frame drew, for their FIFO barriers.
    pub(crate) fifo_drawn: Vec<WlSurface>,
}

/// An `xdg_popup.grab` in force and what its popups hang off.
pub(crate) struct ActiveGrab {
    pub(crate) grab: PopupGrab<LocusState>,
    pub(crate) root: GrabRoot<LayerSurface>,
}

/// Key repeat for intercepted bindings; clients repeat forwarded keys
/// themselves from `wl_keyboard.repeat_info`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Repeat {
    pub(crate) delay: Duration,
    /// `None` disables repeat.
    pub(crate) interval: Option<Duration>,
}

pub(crate) struct Shell {
    pub(crate) appearance: Appearance,
    /// Autostart spawns, then presets run at start; taken by
    /// `Compositor::autostart`.
    pub(crate) start: Vec<Action>,
    pub(crate) keymap: Keymap,
    pub(crate) repeat: Repeat,
    pub(crate) outputs: Vec<OutputConfig>,
    pub(crate) input: InputConfig,
}

/// Globals whose state nothing reads after creation: Smithay serves them.
struct Globals {
    _output_manager: OutputManagerState,
    _cursor_shape: CursorShapeManagerState,
    _xdg_decoration: XdgDecorationState,
    _viewporter: ViewporterState,
    _fractional_scale: FractionalScaleManagerState,
    _presentation: PresentationState,
    _idle_inhibit: IdleInhibitManagerState,
    _pointer_constraints: PointerConstraintsState,
    _relative_pointer: RelativePointerManagerState,
    _fifo: FifoManagerState,
    _commit_timing: CommitTimingManagerState,
    _input_method: Option<InputMethodGlobals>,
}

/// `input.input_method`'s globals.
struct InputMethodGlobals {
    _text_input: TextInputManagerState,
    _input_method: InputMethodManagerState,
    _virtual_keyboard: VirtualKeyboardManagerState,
}

impl Globals {
    fn new(display: &DisplayHandle, input_method: bool) -> Self {
        Self {
            _output_manager: OutputManagerState::new_with_xdg_output::<LocusState>(display),
            _cursor_shape: CursorShapeManagerState::new::<LocusState>(display),
            _xdg_decoration: XdgDecorationState::new::<LocusState>(display),
            _viewporter: ViewporterState::new::<LocusState>(display),
            _fractional_scale: FractionalScaleManagerState::new::<LocusState>(display),
            _presentation: PresentationState::new::<LocusState>(
                display,
                <Monotonic as ClockSource>::ID as u32,
            ),
            _idle_inhibit: IdleInhibitManagerState::new::<LocusState>(display),
            _pointer_constraints: PointerConstraintsState::new::<LocusState>(display),
            _relative_pointer: RelativePointerManagerState::new::<LocusState>(display),
            _fifo: FifoManagerState::new::<LocusState>(display),
            _commit_timing: CommitTimingManagerState::new::<LocusState>(display),
            _input_method: input_method.then(|| InputMethodGlobals {
                _text_input: TextInputManagerState::new::<LocusState>(display),
                _input_method: InputMethodManagerState::new::<LocusState, _>(display, |_| true),
                _virtual_keyboard: VirtualKeyboardManagerState::new::<LocusState, _>(
                    display,
                    |_| true,
                ),
            }),
        }
    }
}

/// Everything the event loop's callbacks share. One thread, no locks.
pub(crate) struct LocusState {
    pub(crate) display: DisplayHandle,
    pub(crate) handle: LoopHandle<'static, LocusState>,
    pub(crate) running: bool,
    pub(crate) wm: locus_wm::State,
    pub(crate) clock: Box<dyn Clock>,
    pub(crate) shell: Shell,
    /// Intercepted keys still held, with their repeat timer.
    pub(crate) held: HashMap<Keycode, Option<RegistrationToken>>,
    pub(crate) socket: Option<OsString>,
    pub(crate) compositor_state: CompositorState,
    pub(crate) xdg_shell_state: XdgShellState,
    pub(crate) shm_state: ShmState,
    pub(crate) data_device_state: DataDeviceState,
    pub(crate) primary_selection_state: PrimarySelectionState,
    pub(crate) ext_data_control_state: ExtDataControlState,
    pub(crate) wlr_data_control_state: WlrDataControlState,
    /// The icon of a client drag in progress.
    pub(crate) dnd_icon: Option<DndIcon>,
    pub(crate) layer_shell_state: WlrLayerShellState,
    pub(crate) dmabuf_state: DmabufState,
    /// Advertised once a backend with a GPU knows its formats.
    pub(crate) dmabuf_global: Option<DmabufGlobal>,
    _globals: Globals,
    pub(crate) seat_state: SeatState<Self>,
    pub(crate) seat: Seat<Self>,
    pub(crate) keyboard: KeyboardHandle<Self>,
    /// `keyboard.layout`'s entries, for [`KeyboardLayout::short`].
    pub(crate) layout_names: Vec<String>,
    /// The layout subscribers last heard of.
    pub(crate) keyboard_layout: Option<KeyboardLayout>,
    pub(crate) pointer: PointerHandle<Self>,
    /// Global logical position; `None` until the first motion.
    pub(crate) cursor: Option<Point<Logical>>,
    /// Something drawn changed: the surface under the cursor may differ.
    pub(crate) pointer_stale: bool,
    pub(crate) pointer_idle: CursorIdle,
    pub(crate) wheel_steps: WheelSteps,
    /// What the pointer focus asked the cursor to look like.
    pub(crate) cursor_status: CursorImageStatus,
    pub(crate) cursors: Cursors,
    pub(crate) next_shell_surface: u64,
    /// Layer surfaces unmapped by a null buffer, with their output.
    pub(crate) unmapped_layers: Vec<(LayerSurface, OutputId)>,
    pub(crate) popups: PopupManager,
    pub(crate) popup_grab: Option<ActiveGrab>,
    /// The `on_demand` layer surface last clicked, until a window is.
    pub(crate) layer_focus: Option<LayerSurface>,
    /// The client whose input method is bound; any other is refused.
    pub(crate) input_method_client: Option<smithay::reexports::wayland_server::backend::ClientId>,
    /// The latest key or button press: popup grabs and activation tokens
    /// must name it.
    pub(crate) press: Option<Press>,
    pub(crate) activation_state: XdgActivationState,
    pub(crate) kde_decoration_state: KdeDecorationState,
    pub(crate) session_lock_state: SessionLockManagerState,
    pub(crate) lock: SessionLock,
    pub(crate) idle_notifier_state: IdleNotifierState<Self>,
    /// Surfaces asking for idle to be inhibited while they show.
    pub(crate) inhibitors: Vec<WlSurface>,
    pub(crate) output_power: OutputPowerState,
    /// The surface whose pointer constraint was last looked at.
    pub(crate) constrained: Option<WlSurface>,
    /// Captures of both protocols waiting for a frame or a fence.
    pub(crate) captures: Captures,
    pub(crate) image_copy: ImageCopyState,
    pub(crate) foreign_toplevel_list: ForeignToplevelListState,
    /// A surface may need a new preferred scale.
    pub(crate) scales_stale: bool,
    pub(crate) windows: Windows,
    pub(crate) outputs: Vec<OutputEntry>,
    output_ids: IdSequence<OutputId>,
    /// Scales set in this session, by output name; kept while unplugged.
    session_scales: HashMap<String, f64>,
    /// Asked for by the effects being applied, done once they all are.
    pub(crate) scale_changes: Vec<(OutputId, ScaleChange)>,
    /// The window `SetKeyboardFocus` last named.
    pub(crate) focus: Option<WindowId>,
    pub(crate) animations: AnimationSet<WindowId>,
    /// Every window in a scene after the last batch of effects: its output
    /// and kind.
    pub(crate) shown: HashMap<WindowId, (OutputId, SceneKind)>,
    /// Windows whose animation started as they left the scene of this
    /// output: drawn until it ends (a scratchpad or a tile sliding out).
    pub(crate) ghosts: HashMap<WindowId, OutputId>,
    pub(crate) children: Vec<Child>,
    pub(crate) ipc: IpcServer,
    pub(crate) bar: ClientSupervisor,
    pub(crate) wallpaper: ClientSupervisor,
    pub(crate) polkit: ClientSupervisor,
    pub(crate) secrets: ClientSupervisor,
    pub(crate) greeter: ClientSupervisor,
    pub(crate) locker: ClientSupervisor,
    /// Why the session ended by itself; [`crate::Compositor::run`] returns it.
    pub(crate) failure: Option<CompositorError>,
    pub(crate) startup: Startup,
    #[cfg(feature = "xwayland")]
    pub(crate) xwayland: Option<crate::xwayland::Xwayland>,
    /// Every `Broadcast` effect so far, for tests.
    #[cfg(feature = "test-support")]
    pub(crate) broadcasts: Vec<locus_core::StateChange>,
    pub(crate) backend: AnyBackend,
    pub(crate) started: Instant,
    /// `LOCUS_RECORD`'s log; dropped after its first write error.
    pub(crate) recorder: Option<Recorder<Box<dyn Write>>>,
    pub(crate) log_control: Box<dyn crate::LogControl>,
}

/// The one instant `wm` reads while handling an event, so the recorder
/// logs exactly the time `wm` saw.
struct At(Instant);

impl Clock for At {
    fn now(&self) -> Instant {
        self.0
    }
}

impl LocusState {
    #[allow(clippy::too_many_lines, reason = "one constructor of every global")]
    pub(crate) fn new(
        display: DisplayHandle,
        handle: LoopHandle<'static, LocusState>,
        wm: locus_wm::State,
        clock: Box<dyn Clock>,
        shell: Shell,
        keyboard: &KeyboardConfig,
        backend: AnyBackend,
    ) -> Result<Self, CompositorError> {
        let compositor_state = CompositorState::new::<Self>(&display);
        let xdg_shell_state = XdgShellState::new::<Self>(&display);
        let shm_state = ShmState::new::<Self>(&display, Vec::new());
        let data_device_state = DataDeviceState::new::<Self>(&display);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&display);
        let ext_data_control_state =
            ExtDataControlState::new::<Self, _>(&display, Some(&primary_selection_state), |_| true);
        let wlr_data_control_state =
            WlrDataControlState::new::<Self, _>(&display, Some(&primary_selection_state), |_| true);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&display);
        let globals = Globals::new(&display, shell.input.input_method);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display, "seat0");
        let xkb = XkbConfig {
            rules: "",
            model: &keyboard.model,
            layout: &keyboard.layout,
            variant: &keyboard.variant,
            options: (!keyboard.options.is_empty()).then(|| keyboard.options.clone()),
        };
        let keyboard_handle = seat
            .add_keyboard(
                xkb,
                i32::try_from(keyboard.repeat_delay_ms).unwrap_or(i32::MAX),
                i32::try_from(keyboard.repeat_rate).unwrap_or(i32::MAX),
            )
            .map_err(|_| CompositorError::Keymap {
                layout: keyboard.layout.clone(),
                variant: keyboard.variant.clone(),
                options: keyboard.options.clone(),
                model: keyboard.model.clone(),
            })?;
        if keyboard.numlock {
            let mut mods = keyboard_handle.modifier_state();
            mods.num_lock = true;
            keyboard_handle.set_modifier_state(mods);
        }
        let pointer = seat.add_pointer();
        let session_lock_state = SessionLockManagerState::new::<Self, _>(&display, |_| true);
        let idle_notifier_state = IdleNotifierState::new(&display, handle.clone());
        let output_power = OutputPowerState::new(&display);
        screencopy::create_global(&display);
        let image_copy = ImageCopyState::new(&display);
        let foreign_toplevel_list = ForeignToplevelListState::new::<Self>(&display);
        let activation_state = XdgActivationState::new::<Self>(&display);
        let kde_decoration_state =
            KdeDecorationState::new::<Self>(&display, KdeDefaultMode::Server);
        let pointer_idle = CursorIdle::Since(clock.now());
        let mut state = Self {
            display,
            handle,
            running: true,
            wm,
            clock,
            shell,
            held: HashMap::new(),
            socket: None,
            compositor_state,
            xdg_shell_state,
            shm_state,
            data_device_state,
            primary_selection_state,
            ext_data_control_state,
            wlr_data_control_state,
            dnd_icon: None,
            layer_shell_state,
            dmabuf_state: DmabufState::new(),
            dmabuf_global: None,
            _globals: globals,
            seat_state,
            seat,
            keyboard: keyboard_handle,
            layout_names: keyboard
                .layout
                .split(',')
                .map(|name| name.trim().to_owned())
                .collect(),
            keyboard_layout: None,
            pointer,
            cursor: None,
            pointer_stale: false,
            pointer_idle,
            wheel_steps: WheelSteps::default(),
            cursor_status: CursorImageStatus::Named(CursorIcon::Default),
            cursors: Cursors::from_env(),
            next_shell_surface: 1,
            unmapped_layers: Vec::new(),
            popups: PopupManager::default(),
            popup_grab: None,
            layer_focus: None,
            input_method_client: None,
            press: None,
            activation_state,
            kde_decoration_state,
            session_lock_state,
            lock: SessionLock::default(),
            idle_notifier_state,
            inhibitors: Vec::new(),
            output_power,
            constrained: None,
            captures: Captures::default(),
            image_copy,
            foreign_toplevel_list,
            scales_stale: false,
            windows: Windows::default(),
            outputs: Vec::new(),
            output_ids: IdSequence::new(),
            session_scales: HashMap::new(),
            scale_changes: Vec::new(),
            focus: None,
            animations: AnimationSet::new(),
            shown: HashMap::new(),
            ghosts: HashMap::new(),
            children: Vec::new(),
            ipc: IpcServer::default(),
            bar: ClientSupervisor::none(client_supervisor::BAR),
            wallpaper: ClientSupervisor::none(client_supervisor::WALLPAPER),
            polkit: ClientSupervisor::none(client_supervisor::POLKIT),
            secrets: ClientSupervisor::none(client_supervisor::SECRETS),
            greeter: ClientSupervisor::none(client_supervisor::GREETER),
            locker: ClientSupervisor::none(client_supervisor::LOCK),
            failure: None,
            startup: Startup::default(),
            #[cfg(feature = "xwayland")]
            xwayland: None,
            #[cfg(feature = "test-support")]
            broadcasts: Vec::new(),
            backend,
            started: Instant::now(),
            recorder: None,
            log_control: Box::new(crate::log_control::StoredFilter::default()),
        };
        state.refresh_keyboard_layout();
        Ok(state)
    }

    /// The X display children get, if any.
    #[cfg(feature = "xwayland")]
    pub(crate) fn x_display(&self) -> Option<&OsStr> {
        self.xwayland
            .as_ref()
            .map(crate::xwayland::Xwayland::display)
    }

    #[cfg(not(feature = "xwayland"))]
    #[allow(clippy::unused_self, reason = "the same call with the feature")]
    pub(crate) fn x_display(&self) -> Option<&OsStr> {
        None
    }

    #[cfg(not(feature = "xwayland"))]
    #[allow(clippy::unused_self, reason = "the same call with the feature")]
    pub(crate) fn xwayland_status(&self) -> Option<locus_ipc::XwaylandStatus> {
        None
    }

    /// Runs `event` through `wm` and executes the effects.
    pub(crate) fn handle(&mut self, event: Event) {
        self.handle_all([event]);
    }

    /// Feeds `events` to `wm` in order and applies their effects together,
    /// so a window touched by several gets one configure.
    pub(crate) fn handle_all(&mut self, events: impl IntoIterator<Item = Event>) {
        let mut effects: Vec<Effect> = Vec::new();
        for event in events {
            let _span = debug_span!("event", kind = event.kind()).entered();
            if let Event::WindowUnmapped(id) = event {
                self.animations.remove(&id);
                self.ghosts.remove(&id);
            }
            let now = At(self.clock.now());
            if let Some(recorder) = &mut self.recorder
                && let Err(err) = recorder.event(now.0, &event)
            {
                self.stop_recording(&err);
            }
            effects.extend(self.wm.handle(event, &now));
            if let Some(recorder) = &mut self.recorder
                && let Err(err) = recorder.handled(&self.wm)
            {
                self.stop_recording(&err);
            }
        }
        self.apply(effects);
        self.enter_pending_outputs();
        for (id, change) in std::mem::take(&mut self.scale_changes) {
            self.scale_output(id, change);
        }
    }

    /// A window that has not drawn yet is on the output `wm` predicts for
    /// it, else the focused one, so its first buffer has that output's
    /// scale.
    fn enter_pending_outputs(&mut self) {
        let fallback = self.focused_output().map(|entry| entry.id);
        for entry in self.windows.mapped_mut() {
            let Some(id) = entry.id.filter(|_| !entry.has_buffer) else {
                continue;
            };
            let Some(surface) = entry.toplevel().map(|t| t.wl_surface().clone()) else {
                continue;
            };
            let target = self.wm.pending_output(id).or(fallback);
            for output in &self.outputs {
                if Some(output.id) == target {
                    if entry.outputs.insert(output.id) {
                        output.output.enter(&surface);
                        self.scales_stale = true;
                    }
                } else if entry.outputs.remove(&output.id) {
                    output.output.leave(&surface);
                    self.scales_stale = true;
                }
            }
        }
    }

    /// Starts the event log on `out`; `wm` must not have seen an event yet.
    pub(crate) fn record(&mut self, out: Box<dyn Write>) {
        match Recorder::new(out, self.clock.now(), &self.wm) {
            Ok(recorder) => self.recorder = Some(recorder),
            Err(err) => self.stop_recording(&err),
        }
    }

    fn stop_recording(&mut self, err: &std::io::Error) {
        warn!(%err, "writing the event log failed; recording stopped");
        self.recorder = None;
    }

    /// The final checkpoint of a clean exit.
    pub(crate) fn finish_recording(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            match recorder.finish(&self.wm) {
                Ok(_) => info!("event log complete"),
                Err(err) => self.stop_recording(&err),
            }
        }
    }

    /// The output `wm` has focused.
    pub(crate) fn focused_output(&self) -> Option<&OutputEntry> {
        let id = self.wm.snapshot().focused_output?;
        self.outputs.iter().find(|entry| entry.id == id)
    }

    #[cfg_attr(
        not(any(feature = "winit", feature = "test-support")),
        allow(dead_code, reason = "only winit and tests look outputs up by name")
    )]
    pub(crate) fn output_named(&self, name: &str) -> Option<&OutputEntry> {
        self.outputs
            .iter()
            .find(|entry| entry.output.name() == name)
    }

    /// Asks for a frame on `id`: headless renders it at the end of this
    /// loop turn, winit when the host compositor sends the redraw.
    pub(crate) fn schedule_frame(&mut self, id: OutputId) {
        self.pointer_stale = true;
        if !self
            .outputs
            .iter()
            .any(|entry| entry.id == id && entry.powered)
        {
            return;
        }
        if self.backend.schedule_frame(id)
            && let Some(entry) = self.outputs.iter_mut().find(|entry| entry.id == id)
        {
            entry.dirty = true;
        }
    }

    /// Turns output `id`'s display on or off. Off renders nothing (the
    /// output stays in `wm`); on redraws it.
    pub(crate) fn set_output_power(&mut self, id: OutputId, on: bool) {
        let Some(entry) = self.outputs.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        if entry.powered == on {
            return;
        }
        info!(output = entry.output.name(), on, "output power");
        entry.powered = on;
        entry.dirty = false;
        if !on && let Some(index) = self.outputs.iter().position(|entry| entry.id == id) {
            self.release_output_barriers(index);
        }
        self.backend.set_power(id, on);
        self.output_power.changed(id, on);
        if on {
            self.image_copy.all_changed();
            self.schedule_frame(id);
        } else {
            self.confirm_lock();
        }
    }

    /// Every output on or off.
    pub(crate) fn set_power(&mut self, on: bool) {
        let ids: Vec<OutputId> = self.outputs.iter().map(|entry| entry.id).collect();
        for id in ids {
            self.set_output_power(id, on);
        }
    }

    /// Input of any kind: activity for idle daemons, and outputs that are
    /// off come back on.
    pub(crate) fn input_activity(&mut self) {
        self.activity();
        if self.outputs.iter().any(|entry| !entry.powered) {
            self.set_power(true);
        }
    }

    pub(crate) fn schedule_all_frames(&mut self) {
        for index in 0..self.outputs.len() {
            self.schedule_frame(self.outputs[index].id);
        }
    }

    /// The backend is ready for frames on every output (winit's redraw).
    #[cfg_attr(
        not(feature = "winit"),
        allow(dead_code, reason = "only winit paces frames itself")
    )]
    pub(crate) fn frames_ready(&mut self) {
        for entry in self.outputs.iter_mut().filter(|entry| entry.powered) {
            entry.dirty = true;
        }
    }

    /// Advertises `zwp_linux_dmabuf_v1` once the backend has a feedback.
    pub(crate) fn advertise_dmabuf(&mut self) {
        if self.dmabuf_global.is_some() {
            return;
        }
        if let Some(feedback) = self.backend.take_dmabuf_feedback() {
            let global = self
                .dmabuf_state
                .create_global_with_default_feedback::<Self>(&self.display, &feedback);
            self.dmabuf_global = Some(global);
        }
    }

    /// The backend is ready for a frame on `id` (udev's vblank).
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only udev paces frames per output")
    )]
    pub(crate) fn frame_ready(&mut self, id: OutputId) {
        if let Some(entry) = self
            .outputs
            .iter_mut()
            .find(|entry| entry.id == id && entry.powered)
        {
            entry.dirty = true;
        }
    }

    /// Whether a frame waits for the end of a loop turn.
    pub(crate) fn frames_pending(&self) -> bool {
        self.outputs.iter().any(|entry| entry.dirty)
    }

    pub(crate) fn output_config(&self, name: &str) -> Option<&OutputConfig> {
        self.shell
            .outputs
            .iter()
            .find(|config| config.name.as_str() == name)
    }

    /// `spec` with the scale and position its output gets.
    pub(crate) fn resolved(&self, spec: &OutputSpec) -> OutputSpec {
        outputs::configured(
            spec,
            self.output_config(&spec.name),
            self.session_scales.get(&spec.name).copied(),
        )
    }

    pub(crate) fn add_output(&mut self, spec: &OutputSpec) -> Option<OutputId> {
        let native = spec.clone();
        let spec = &self.resolved(spec);
        let Ok(name) = OutputName::new(spec.name.clone()) else {
            warn!(name = spec.name, "output name rejected; output ignored");
            return None;
        };
        let id = match self.output_ids.next() {
            Ok(id) => id,
            Err(err) => {
                error!(%err, "no output id left; output ignored");
                return None;
            }
        };
        let output = Output::new(
            spec.name.clone(),
            PhysicalProperties {
                size: spec.physical.size_mm.into(),
                subpixel: Subpixel::Unknown,
                make: spec.physical.make.clone(),
                model: spec.physical.model.clone(),
            },
        );
        let global = output.create_global::<Self>(&self.display);
        let rect = spec.rect();
        configure_output(&output, spec);
        self.outputs.push(OutputEntry {
            id,
            output,
            spec: native,
            rect,
            area: rect,
            global,
            dirty: true,
            drawn: Vec::new(),
            powered: true,
            planner: Planner::new(),
            stats: FrameStats::default(),
            frames: 0,
            fifo_drawn: Vec::new(),
        });
        self.handle(Event::OutputAdded {
            id,
            name,
            area: rect,
            bounds: Some(rect),
            scale: Scale::new(spec.scale),
        });
        Some(id)
    }

    pub(crate) fn change_output(&mut self, id: OutputId, spec: &OutputSpec) {
        let native = spec.clone();
        let spec = &self.resolved(spec);
        let Some(entry) = self.outputs.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        configure_output(&entry.output, spec);
        entry.spec = native;
        entry.rect = spec.rect();
        self.scales_stale = true;
        layer_map_for_output(&entry.output).arrange();
        let zone = layer_map_for_output(&entry.output).non_exclusive_zone();
        let area = convert::from_rect(zone).translate(entry.rect.origin.to_vector());
        entry.area = area;
        let bounds = Some(entry.rect);
        self.handle(Event::OutputChanged {
            id,
            area,
            bounds,
            scale: Scale::new(spec.scale),
        });
        self.lock_output_changed(id);
        self.keep_cursor_on_outputs();
        self.backend.output_changed(id);
        self.schedule_frame(id);
    }

    /// Changes the scale of output `id` until the session ends. Displays
    /// without a configured position move along, and the cursor stays on
    /// its pixel.
    fn scale_output(&mut self, id: OutputId, change: ScaleChange) {
        let Some(entry) = self.outputs.iter().find(|entry| entry.id == id) else {
            return;
        };
        let spec = entry.spec.clone();
        let current = entry.output.current_scale().fractional_scale();
        let original = outputs::configured(&spec, self.output_config(&spec.name), None).scale;
        let scale = change.apply(current, original);
        if change == ScaleChange::Reset {
            self.session_scales.remove(&spec.name);
        }
        if (scale - current).abs() <= f64::EPSILON {
            return;
        }
        if change != ScaleChange::Reset {
            self.session_scales.insert(spec.name.clone(), scale);
        }
        info!(output = spec.name, scale, "output scale");
        let anchor = self.cursor.and_then(|cursor| {
            let on = self.outputs.iter().find(|e| e.rect.contains(cursor))?;
            Some((on.id, on.rect, cursor))
        });
        self.change_output(id, &spec);
        #[cfg(feature = "udev")]
        self.udev_arrange();
        if let Some((on, before, cursor)) = anchor
            && let Some(entry) = self.outputs.iter().find(|entry| entry.id == on)
        {
            let to = outputs::same_spot(cursor, &before, &entry.rect);
            self.move_cursor(to);
            self.pointer_stale = true;
        }
        self.warn_overlaps(id);
    }

    fn warn_overlaps(&self, id: OutputId) {
        let Some(entry) = self.outputs.iter().find(|entry| entry.id == id) else {
            return;
        };
        let others = self
            .outputs
            .iter()
            .filter(|other| other.id != id)
            .map(|other| (other.spec.name.as_str(), other.rect));
        for other in outputs::overlapping(&entry.rect, others) {
            warn!(
                output = entry.spec.name,
                other, "displays overlap at this scale; their configured positions are kept"
            );
        }
    }

    #[cfg_attr(
        not(any(feature = "udev", feature = "test-support")),
        allow(dead_code, reason = "only udev unplugs outputs")
    )]
    pub(crate) fn remove_output(&mut self, id: OutputId) {
        let Some(index) = self.outputs.iter().position(|entry| entry.id == id) else {
            return;
        };
        self.close_layers(index);
        self.release_output_barriers(index);
        let entry = self.outputs.remove(index);
        self.output_power.removed(id);
        self.fail_screencopies(Some(id));
        for window in self.windows.mapped_mut() {
            if window.outputs.remove(&id)
                && let Some(toplevel) = window.toplevel()
            {
                entry.output.leave(toplevel.wl_surface());
            }
        }
        self.display.remove_global::<Self>(entry.global);
        self.backend.output_removed(id);
        self.handle(Event::OutputRemoved(id));
        self.confirm_lock();
        self.keep_cursor_on_outputs();
    }

    /// A cursor left off every output (its output unplugged or moved)
    /// goes to the focused output's centre.
    fn keep_cursor_on_outputs(&mut self) {
        let Some(cursor) = self.cursor else {
            return;
        };
        if self.outputs.iter().any(|entry| entry.rect.contains(cursor)) {
            return;
        }
        if let Some(home) = self.home() {
            self.move_cursor(home);
        }
        self.pointer_stale = true;
    }

    /// Renders every output marked dirty since its last frame, all at one
    /// instant. Windows drawn get `wl_surface.enter` and a frame callback
    /// only when the frame rendered; an output still animating schedules
    /// its next frame. Finished animations are dropped afterwards, and
    /// commits held by the barriers the frames cleared apply.
    pub(crate) fn render_dirty(&mut self) {
        if !self.frames_pending() {
            return;
        }
        let now = self.clock.now();
        let mut cleared = Vec::new();
        for index in 0..self.outputs.len() {
            if !self.outputs[index].dirty {
                continue;
            }
            self.outputs[index].dirty = false;
            let id = self.outputs[index].id;
            let output = self.outputs[index].output.clone();
            let rect = self.outputs[index].rect;
            let _span = info_span!("frame", output = output.name()).entered();
            let (started, busy) = (Instant::now(), thread_cpu());
            let Some(frame) = frame::build(self, index, now) else {
                continue;
            };
            let plan_time = started.elapsed();
            let background = self.shell.appearance.background;
            let rendered = match self.backend.render(id, &output, rect, background, &frame) {
                Ok(rendered) => rendered,
                Err(err) => {
                    error!(code = err.code(), "{err}");
                    continue;
                }
            };
            self.outputs[index].stats.push(Sample {
                cpu: started.elapsed(),
                build: plan_time + rendered.elements,
                busy: thread_cpu().saturating_sub(busy),
                damage: rendered.damage,
                elements: frame.plan.layers.len(),
            });
            let damaged = rendered.damaged;
            self.lock_rendered(id);
            self.run_captures(id, &output, rect, &frame, damaged);
            self.outputs[index].drawn.clone_from(&frame.plan.windows);
            trace!(
                layers = frame.plan.layers.len(),
                animating = frame.plan.animating,
                damaged,
                "frame rendered"
            );
            let planned: FastSet<WindowId> = frame.plan.windows.iter().copied().collect();
            for entry in self.windows.mapped_mut() {
                if entry.has_buffer
                    && entry.id.is_some_and(|w| !planned.contains(&w))
                    && entry.outputs.remove(&id)
                    && let Some(toplevel) = entry.window.toplevel()
                {
                    output.leave(toplevel.wl_surface());
                }
            }
            let mut windows = Vec::with_capacity(frame.plan.windows.len());
            for &window in &frame.plan.windows {
                let Some(entry) = self.windows.by_id_mut(window) else {
                    continue;
                };
                if let Some(toplevel) = entry.window.toplevel()
                    && entry.outputs.insert(id)
                {
                    output.enter(toplevel.wl_surface());
                    self.scales_stale = true;
                }
                windows.push(entry.window.clone());
            }
            let mut surfaces: Vec<WlSurface> = Vec::new();
            if let Some(CursorDraw {
                image: CursorImage::Surface { surface, .. },
                ..
            }) = &frame.cursor
            {
                surfaces.push(surface.clone());
            }
            surfaces.extend(frame.dnd_icon.as_ref().map(|(icon, _)| icon.clone()));
            surfaces.extend(frame.lock.clone());
            let presented = Presented::collect(
                &output,
                windows,
                frame.shell.values().cloned().collect(),
                surfaces,
            );
            cleared.extend(self.present(index, presented, damaged));
            if frame.plan.animating || frame.cursor.as_ref().is_some_and(CursorDraw::animated) {
                self.schedule_frame(id);
            }
        }
        for window in self.animations.prune(now) {
            self.ghosts.remove(&window);
            self.pointer_stale = true;
        }
        self.update_inhibit();
        self.blockers_cleared(cleared);
    }

    /// Hands a rendered frame to its clients: discarded at once without
    /// damage, else presented now or at the backend's vblank. Returns the
    /// clients whose held commits may apply.
    fn present(&mut self, index: usize, mut presented: Presented, damaged: bool) -> Vec<Client> {
        let dropped = self.outputs[index].drew(presented.drawn());
        presented.take_barriers(dropped);
        let elapsed = self.started.elapsed();
        if !damaged {
            return presented.discard(elapsed);
        }
        let id = self.outputs[index].id;
        self.backend
            .hold(id, presented)
            .map_or_else(Vec::new, |presented| {
                presented.present(
                    smithay::utils::Clock::<Monotonic>::new().now(),
                    0,
                    Kind::empty(),
                    elapsed,
                )
            })
    }

    /// Children that exited are waited for so they do not linger as
    /// zombies.
    pub(crate) fn reap(&mut self) {
        self.children
            .retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_)) | Err(_)));
    }
}

fn configure_output(output: &Output, spec: &OutputSpec) {
    let mode = Mode {
        size: spec.pixels().into(),
        refresh: spec.physical.refresh_mhz,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(smithay::output::Scale::Fractional(spec.scale)),
        Some(spec.position.into()),
    );
    output.set_preferred(mode);
}

impl OutputSpec {
    /// The mode in physical pixels.
    pub(crate) fn pixels(&self) -> (i32, i32) {
        self.physical.pixels.unwrap_or((
            convert::round(f64::from(self.size.0) * self.scale),
            convert::round(f64::from(self.size.1) * self.scale),
        ))
    }

    pub(crate) fn rect(&self) -> Rect<Logical> {
        Rect::new(
            Point::new(f64::from(self.position.0), f64::from(self.position.1)),
            Size::new(f64::from(self.size.0), f64::from(self.size.1)),
        )
    }
}
