#![allow(
    dead_code,
    unused_imports,
    reason = "each test binary uses a different part of the harness"
)]

use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use locus_compositor::{
    BackendChoice, Compositor, CompositorError, HeadlessSpec, Layer, OutputSpec,
};
use locus_config::{Config, ConfigBuilder, KeyboardConfig, ValidConfig};
use locus_core::{Clock, Logical, ManualClock, Rect, StateSnapshot, WindowId};
use locus_ipc::LineBuffer;
use serde_json::{Value, json};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_callback::WlCallback, wl_compositor::WlCompositor,
    wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_pointer::WlPointer, wl_registry::WlRegistry,
    wl_seat::WlSeat, wl_shm::WlShm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, backend::WaylandError, delegate_noop,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup::XdgPopup, xdg_positioner::XdgPositioner, xdg_surface::XdgSurface,
    xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase,
};

use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
};

pub(crate) use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape;
pub(crate) use wayland_protocols::xdg::shell::client::xdg_toplevel::State as ToplevelState;
pub(crate) use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer as ShellLayer;
pub(crate) use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity,
};

pub(crate) const BTN_LEFT: u32 = 0x110;

pub(crate) mod key {
    pub(crate) const LEFTMETA: u32 = 125;
    pub(crate) const LEFTSHIFT: u32 = 42;
    pub(crate) const N1: u32 = 2;
    pub(crate) const N2: u32 = 3;
    pub(crate) const Q: u32 = 16;
    pub(crate) const E: u32 = 18;
    pub(crate) const A: u32 = 30;
    pub(crate) const H: u32 = 35;
    pub(crate) const L: u32 = 38;
    pub(crate) const MINUS: u32 = 12;
    pub(crate) const GRAVE: u32 = 41;
    pub(crate) const RETURN: u32 = 28;
    pub(crate) const DOT: u32 = 52;
    pub(crate) const NUMLOCK: u32 = 69;
}

pub(crate) const OUTPUT: &str = "HDMI-A-1";

/// A config builder with a fixed `us` keymap, no gaps and no border, so
/// tile sizes are easy to predict and the developer's xkb environment does
/// not leak in.
pub(crate) fn config() -> ConfigBuilder {
    Config::builder()
        .gaps(0.0, 0.0)
        .border(0.0, "#7aa2f7", "#3b4261", "#f7768e")
        .keyboard(us())
}

/// Each window's surface or solid rect in `layers`, bottom to top.
pub(crate) fn drawn(layers: &[Layer]) -> Vec<(WindowId, Rect<Logical>)> {
    layers
        .iter()
        .filter_map(|layer| match *layer {
            Layer::Surface {
                window, content, ..
            } => Some((window, content)),
            Layer::Solid { window, rect, .. } => Some((window, rect)),
            Layer::Border { .. } | Layer::Scrim { .. } | Layer::Shell { .. } => None,
        })
        .collect()
}

pub(crate) fn us() -> KeyboardConfig {
    KeyboardConfig {
        layout: "us".into(),
        ..KeyboardConfig::default()
    }
}

/// An in-memory event log the test can read while the compositor writes.
#[derive(Clone, Debug, Default)]
pub(crate) struct SharedLog(pub(crate) Rc<std::cell::RefCell<Vec<u8>>>);

impl Write for SharedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedLog {
    pub(crate) fn contents(&self) -> Vec<u8> {
        self.0.borrow().clone()
    }
}

struct SharedClock(Rc<ManualClock>);

impl Clock for SharedClock {
    fn now(&self) -> Instant {
        self.0.now()
    }
}

/// The compositor under test, its fake clock and a scratch directory.
pub(crate) struct Harness {
    pub(crate) comp: Compositor,
    pub(crate) clock: Rc<ManualClock>,
    pub(crate) dir: tempfile::TempDir,
}

impl Harness {
    /// One 1920×1080 output named [`OUTPUT`].
    pub(crate) fn new(config: Config) -> Self {
        Self::with_outputs(config, vec![OutputSpec::new(OUTPUT, 1920, 1080)])
    }

    pub(crate) fn with_outputs(config: Config, outputs: Vec<OutputSpec>) -> Self {
        Self::try_new(
            config,
            HeadlessSpec {
                outputs,
                ..HeadlessSpec::default()
            },
        )
        .unwrap_or_else(|err| panic!("{err}"))
    }

    pub(crate) fn try_new(config: Config, spec: HeadlessSpec) -> Result<Self, CompositorError> {
        Self::build(config, spec, None)
    }

    /// The login screen of `config`.
    pub(crate) fn try_greeter(config: Config, spec: HeadlessSpec) -> Result<Self, CompositorError> {
        Self::build_with(config, spec, None, ValidConfig::for_greeter)
    }

    /// Writes the session's event log to `log`.
    pub(crate) fn recording(config: Config, outputs: Vec<OutputSpec>, log: Box<dyn Write>) -> Self {
        let spec = HeadlessSpec {
            outputs,
            ..HeadlessSpec::default()
        };
        Self::build(config, spec, Some(log)).unwrap_or_else(|err| panic!("{err}"))
    }

    fn build(
        config: Config,
        spec: HeadlessSpec,
        log: Option<Box<dyn Write>>,
    ) -> Result<Self, CompositorError> {
        Self::build_with(config, spec, log, |valid| valid)
    }

    fn build_with(
        config: Config,
        spec: HeadlessSpec,
        log: Option<Box<dyn Write>>,
        mode: impl FnOnce(ValidConfig) -> ValidConfig,
    ) -> Result<Self, CompositorError> {
        let valid = mode(
            config
                .validate()
                .unwrap_or_else(|errors| panic!("{errors}")),
        );
        let clock = Rc::new(ManualClock::new());
        let backend = BackendChoice::Headless(spec);
        let shared = Box::new(SharedClock(Rc::clone(&clock)));
        let comp = match log {
            Some(log) => Compositor::recording(valid, backend, shared, log)?,
            None => Compositor::with_clock(valid, backend, shared)?,
        };
        Ok(Self {
            comp,
            clock,
            dir: tempfile::tempdir().unwrap(),
        })
    }

    pub(crate) fn client(&mut self) -> Client {
        let (server, client) = UnixStream::pair().unwrap();
        self.comp.insert_client(server).unwrap();
        Client::new(client, &mut self.comp)
    }

    /// An IPC connection on a socket pair.
    pub(crate) fn ipc(&mut self) -> Ipc {
        let (server, client) = UnixStream::pair().unwrap();
        self.comp.insert_ipc_client(server);
        client.set_nonblocking(true).unwrap();
        Ipc {
            stream: client,
            lines: LineBuffer::default(),
            next_id: 1,
        }
    }

    pub(crate) fn snapshot(&self) -> StateSnapshot {
        self.comp.wm().snapshot()
    }

    pub(crate) fn frame(&self, output: &str) -> Vec<Layer> {
        self.comp
            .frame(output)
            .unwrap_or_else(|| panic!("no frame on {output}"))
            .to_vec()
    }

    pub(crate) fn id(&self, app_id: &str) -> WindowId {
        self.comp
            .window(app_id)
            .unwrap_or_else(|| panic!("no window {app_id}\n{:#?}", self.snapshot()))
    }

    pub(crate) fn press(&mut self, keys: &[u32]) {
        for &key in keys {
            self.comp.key(key, true);
        }
        for &key in keys.iter().rev() {
            self.comp.key(key, false);
        }
    }

    pub(crate) fn idle(&mut self) {
        for _ in 0..4 {
            self.comp.dispatch(Duration::ZERO).unwrap();
        }
    }

    /// Dispatches until `done` holds, for work outside the loop (children).
    pub(crate) fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }
}

/// The client end of an IPC connection, read without blocking between
/// compositor dispatches.
pub(crate) struct Ipc {
    pub(crate) stream: UnixStream,
    lines: LineBuffer,
    next_id: u64,
}

impl Ipc {
    /// Writes `line` and a newline, dispatching while the socket is full.
    pub(crate) fn send_raw(&mut self, comp: &mut Compositor, line: &[u8]) {
        assert!(
            self.offer(comp, line),
            "the compositor closed the connection"
        );
    }

    /// [`Ipc::send_raw`], `false` once the compositor closed the connection.
    pub(crate) fn offer(&mut self, comp: &mut Compositor, line: &[u8]) -> bool {
        let mut data = line.to_vec();
        data.push(b'\n');
        let mut written = 0;
        let deadline = Instant::now() + Duration::from_secs(10);
        while written < data.len() {
            match (&self.stream).write(&data[written..]) {
                Ok(n) => written += n,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "ipc socket stays full");
                    comp.dispatch(Duration::ZERO).unwrap();
                }
                Err(err) if err.kind() == ErrorKind::BrokenPipe => return false,
                Err(err) => panic!("ipc write: {err}"),
            }
        }
        true
    }

    /// Sends `body` (a request without `v` and `id`) with the next id and
    /// returns that id.
    pub(crate) fn send(&mut self, comp: &mut Compositor, body: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut request = body;
        request["v"] = json!(1);
        request["id"] = json!(id);
        self.send_raw(comp, request.to_string().as_bytes());
        id
    }

    /// Sends `body` and returns its reply, checking the id; events before
    /// the reply are skipped.
    pub(crate) fn request(&mut self, comp: &mut Compositor, body: Value) -> Value {
        let id = self.send(comp, body);
        loop {
            let message = self.recv(comp);
            if message["id"] == json!(id) {
                return message;
            }
            assert_eq!(message["type"], "event", "unexpected reply {message}");
        }
    }

    /// The next message, dispatching until one arrives.
    pub(crate) fn recv(&mut self, comp: &mut Compositor) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(message) = self.try_recv() {
                return message;
            }
            assert!(Instant::now() < deadline, "no ipc message");
            comp.dispatch(Duration::ZERO).unwrap();
        }
    }

    /// Everything the compositor has written so far, after a few dispatches.
    pub(crate) fn drain(&mut self, comp: &mut Compositor) -> Vec<Value> {
        for _ in 0..4 {
            comp.dispatch(Duration::ZERO).unwrap();
        }
        std::iter::from_fn(|| self.try_recv()).collect()
    }

    /// Event bodies among everything received so far.
    pub(crate) fn events(&mut self, comp: &mut Compositor) -> Vec<Value> {
        self.drain(comp)
            .into_iter()
            .filter(|m| m["type"] == "event")
            .map(|m| m["event"].clone())
            .collect()
    }

    fn try_recv(&mut self) -> Option<Value> {
        loop {
            if let Some(line) = self.lines.pop().unwrap() {
                return Some(serde_json::from_slice(&line).unwrap());
            }
            let mut chunk = [0u8; 16384];
            match (&self.stream).read(&mut chunk) {
                Ok(0) => return None,
                Ok(n) => self.lines.push(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => return None,
                Err(err) => panic!("ipc read: {err}"),
            }
        }
    }

    /// Whether the compositor closed its end (reads report end of file).
    pub(crate) fn closed(&mut self, comp: &mut Compositor) -> bool {
        for _ in 0..4 {
            comp.dispatch(Duration::ZERO).unwrap();
        }
        let mut chunk = [0u8; 16384];
        loop {
            match (&self.stream).read(&mut chunk) {
                Ok(0) => return true,
                Ok(n) => self.lines.push(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => return false,
                Err(err) if err.kind() == ErrorKind::ConnectionReset => return true,
                Err(err) => panic!("ipc read: {err}"),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Configure {
    pub(crate) size: (i32, i32),
    pub(crate) states: Vec<ToplevelState>,
}

#[derive(Debug, Default)]
pub(crate) struct Window {
    pub(crate) configures: Vec<Configure>,
    pub(crate) closed: bool,
    pending: Option<Configure>,
}

#[derive(Debug, Default)]
pub(crate) struct PopupData {
    pub(crate) configures: Vec<(i32, i32, i32, i32)>,
    /// `xdg_popup.popup_done` received.
    pub(crate) done: bool,
}

/// What a popup hangs off.
#[derive(Clone, Copy)]
pub(crate) enum PopupParent<'a> {
    Window(&'a Toplevel),
    Layer(&'a ShellSurface),
}

pub(crate) struct Popup {
    /// Into [`ClientData::popups`].
    pub(crate) index: usize,
    pub(crate) surface: WlSurface,
    pub(crate) xdg: XdgSurface,
    pub(crate) role: XdgPopup,
}

#[derive(Debug, Default)]
pub(crate) struct LayerData {
    /// Sizes of the configures received, each acked.
    pub(crate) configures: Vec<(u32, u32)>,
    pub(crate) closed: bool,
}

/// What the client's `wl_pointer` received; surfaces are indexes into the
/// client's surfaces (toplevels and layer surfaces in creation order).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PointerEvent {
    Enter {
        surface: Option<usize>,
        x: f64,
        y: f64,
    },
    Leave {
        surface: Option<usize>,
    },
    Motion {
        x: f64,
        y: f64,
    },
    Button {
        button: u32,
        pressed: bool,
    },
    Axis {
        value: f64,
    },
    AxisStop {
        horizontal: bool,
    },
}

#[derive(Debug, Default)]
pub(crate) struct ClientData {
    pub(crate) globals: Vec<String>,
    registry: Option<WlRegistry>,
    /// Every global: name, interface, version.
    advertised: Vec<(u32, String, u32)>,
    /// Free-form events a test binary's own dispatchers record.
    pub(crate) log: Vec<String>,
    /// Surfaces on at least one output: entered and not left as often.
    pub(crate) on_output: Vec<wayland_client::backend::ObjectId>,
    /// Mime types offered so far, by offer object.
    pub(crate) offered: Vec<(wayland_client::backend::ObjectId, String)>,
    pub(crate) primary_offer: Option<
        wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
    >,
    pub(crate) ext_offer: Option<
        wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::ExtDataControlOfferV1,
    >,
    /// The size of the last lock surface configure.
    pub(crate) lock_size: Option<(i32, i32)>,
    /// The offer of the drag over this client and its enter serial.
    pub(crate) dnd_offer: Option<(wayland_client::protocol::wl_data_offer::WlDataOffer, u32)>,
    compositor: Option<WlCompositor>,
    pub(crate) wm_base: Option<XdgWmBase>,
    shm: Option<WlShm>,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    layer_shell: Option<ZwlrLayerShellV1>,
    cursor_shape: Option<WpCursorShapeManagerV1>,
    /// The serial of the last `wl_pointer.enter`.
    pub(crate) enter_serial: Option<u32>,
    /// The serial of the last `wl_pointer.button`.
    pub(crate) button_serial: Option<u32>,
    /// Bound outputs with their `name` once received.
    outputs: Vec<(WlOutput, Option<String>)>,
    /// Sizes of every `wl_output.mode` received.
    pub(crate) modes: Vec<(i32, i32)>,
    pub(crate) layers: Vec<LayerData>,
    pub(crate) pointer_events: Vec<PointerEvent>,
    pub(crate) windows: Vec<Window>,
    pub(crate) popups: Vec<PopupData>,
    surfaces: Vec<WlSurface>,
    /// `Some(window index)` on enter, `None` on leave.
    pub(crate) focus: Vec<Option<usize>>,
    /// Evdev keycode and whether it was a press.
    pub(crate) keys: Vec<(u32, bool)>,
    /// `mods_locked` of the last `wl_keyboard.modifiers`.
    pub(crate) locked_mods: Option<u32>,
}

pub(crate) struct Toplevel {
    pub(crate) index: usize,
    pub(crate) surface: WlSurface,
    pub(crate) xdg: XdgSurface,
    pub(crate) role: XdgToplevel,
}

impl Toplevel {
    /// Its index among the client's surfaces, as pointer and keyboard
    /// events name it.
    pub(crate) fn surface_index(&self, client: &Client) -> usize {
        client.surface_index(&self.surface)
    }
}

pub(crate) struct ShellSurface {
    /// Into [`ClientData::layers`].
    pub(crate) index: usize,
    pub(crate) surface: WlSurface,
    pub(crate) role: ZwlrLayerSurfaceV1,
}

/// A `wayland-client` connection in the same thread as the compositor:
/// every wait alternates compositor dispatch and client reads.
pub(crate) struct Client {
    conn: Connection,
    queue: EventQueue<ClientData>,
    qh: QueueHandle<ClientData>,
    pub(crate) data: ClientData,
}

impl Client {
    fn new(stream: UnixStream, comp: &mut Compositor) -> Self {
        stream.set_nonblocking(true).unwrap();
        let conn = Connection::from_socket(stream).unwrap();
        let queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut client = Self {
            conn,
            queue,
            qh,
            data: ClientData::default(),
        };
        client.roundtrip(comp);
        client.roundtrip(comp);
        client
    }

    pub(crate) fn roundtrip(&mut self, comp: &mut Compositor) {
        if let Err(err) = self.try_roundtrip(comp) {
            panic!("{err}");
        }
    }

    /// [`Client::roundtrip`], an error once the connection failed (the
    /// compositor posted a protocol error or hung up).
    pub(crate) fn try_roundtrip(&mut self, comp: &mut Compositor) -> Result<(), String> {
        let done = Arc::new(AtomicBool::new(false));
        self.conn.display().sync(&self.qh, Arc::clone(&done));
        for _ in 0..1000 {
            if let Err(err) = self.conn.flush() {
                comp.dispatch(Duration::ZERO).unwrap();
                return Err(format!("client flush: {err}"));
            }
            comp.dispatch(Duration::ZERO).unwrap();
            if let Some(guard) = self.queue.prepare_read() {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {}
                    Err(err) => return Err(format!("client read: {err}")),
                }
            }
            if let Err(err) = self.queue.dispatch_pending(&mut self.data) {
                return Err(format!("client dispatch: {err}"));
            }
            if done.load(Ordering::SeqCst) {
                return Ok(());
            }
        }
        Err("roundtrip never completed".into())
    }

    /// The protocol error that ended the connection.
    pub(crate) fn protocol_error(
        &self,
    ) -> Option<wayland_client::backend::protocol::ProtocolError> {
        self.conn.protocol_error()
    }

    /// Sends what is queued without reading anything back.
    pub(crate) fn flush(&self) {
        let _ = self.conn.flush();
    }

    /// Reads and handles what already arrived, without waiting.
    pub(crate) fn pump(&mut self) {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {}
                Err(err) => panic!("client read: {err}"),
            }
        }
        self.queue.dispatch_pending(&mut self.data).unwrap();
    }

    /// A toplevel set up with `setup` (app id first) that draws its first
    /// buffer at the size of the first configure (100 for a dimension left
    /// to the client): the compositor places it.
    pub(crate) fn toplevel_with(
        &mut self,
        comp: &mut Compositor,
        app_id: &str,
        setup: impl FnOnce(&XdgToplevel),
    ) -> Toplevel {
        let toplevel = self.pending_toplevel_with(comp, app_id, setup);
        let (w, h) = self.last_configure(&toplevel).size;
        let or = |v: i32| if v > 0 { v } else { 100 };
        self.draw(comp, &toplevel.surface.clone(), or(w), or(h));
        toplevel
    }

    /// A toplevel set up with `setup` (app id first) and committed without
    /// a buffer: the compositor sends the first configure but does not place
    /// it until it draws.
    pub(crate) fn pending_toplevel_with(
        &mut self,
        comp: &mut Compositor,
        app_id: &str,
        setup: impl FnOnce(&XdgToplevel),
    ) -> Toplevel {
        let index = self.data.windows.len();
        self.data.windows.push(Window::default());
        let surface = self
            .data
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&self.qh, ());
        let xdg = self
            .data
            .wm_base
            .as_ref()
            .unwrap()
            .get_xdg_surface(&surface, &self.qh, index);
        let toplevel = xdg.get_toplevel(&self.qh, index);
        toplevel.set_app_id(app_id.into());
        setup(&toplevel);
        surface.commit();
        self.data.surfaces.push(surface.clone());
        self.roundtrip(comp);
        Toplevel {
            index,
            surface,
            xdg,
            role: toplevel,
        }
    }

    /// Binds the global `I` at `version` at most, with `udata`.
    pub(crate) fn bind<I, U>(&mut self, version: u32, udata: U) -> I
    where
        I: wayland_client::Proxy + 'static,
        U: Send + Sync + 'static,
        ClientData: Dispatch<I, U>,
    {
        let interface = I::interface().name;
        let &(name, _, advertised) = self
            .data
            .advertised
            .iter()
            .find(|(_, i, _)| i == interface)
            .unwrap_or_else(|| panic!("no global {interface}"));
        self.data
            .registry
            .as_ref()
            .unwrap()
            .bind(name, version.min(advertised), &self.qh, udata)
    }

    pub(crate) fn qh(&self) -> &QueueHandle<ClientData> {
        &self.qh
    }

    /// Bound outputs, in the order they were advertised.
    pub(crate) fn outputs(&self) -> Vec<WlOutput> {
        self.data.outputs.iter().map(|(o, _)| o.clone()).collect()
    }

    pub(crate) fn pointer(&self) -> &WlPointer {
        self.data.pointer.as_ref().unwrap()
    }

    pub(crate) fn compositor(&self) -> &WlCompositor {
        self.data.compositor.as_ref().unwrap()
    }

    pub(crate) fn seat(&self) -> &WlSeat {
        self.data.seat.as_ref().unwrap()
    }

    pub(crate) fn surface_index(&self, surface: &WlSurface) -> usize {
        self.data
            .surfaces
            .iter()
            .position(|s| s == surface)
            .expect("unknown surface")
    }

    /// A layer surface on the output named `output` (else the
    /// compositor's choice), set up with `setup` and committed without a
    /// buffer: the compositor answers with the initial configure, acked.
    pub(crate) fn layer_surface(
        &mut self,
        comp: &mut Compositor,
        output: Option<&str>,
        layer: ShellLayer,
        setup: impl FnOnce(&ZwlrLayerSurfaceV1),
    ) -> ShellSurface {
        self.layer_surface_named(comp, output, layer, "test", setup)
    }

    /// [`Client::layer_surface`] with the layer namespace `namespace`.
    pub(crate) fn layer_surface_named(
        &mut self,
        comp: &mut Compositor,
        output: Option<&str>,
        layer: ShellLayer,
        namespace: &str,
        setup: impl FnOnce(&ZwlrLayerSurfaceV1),
    ) -> ShellSurface {
        let index = self.data.layers.len();
        self.data.layers.push(LayerData::default());
        let surface = self
            .data
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&self.qh, ());
        let output = output.map(|name| {
            self.data
                .outputs
                .iter()
                .find(|(_, n)| n.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no output {name}"))
                .0
                .clone()
        });
        let role = self
            .data
            .layer_shell
            .as_ref()
            .expect("no zwlr_layer_shell_v1")
            .get_layer_surface(
                &surface,
                output.as_ref(),
                layer,
                namespace.into(),
                &self.qh,
                index,
            );
        setup(&role);
        surface.commit();
        self.data.surfaces.push(surface.clone());
        self.roundtrip(comp);
        ShellSurface {
            index,
            surface,
            role,
        }
    }

    /// A bar: anchored to `edge` and both sides, `height` tall, an
    /// exclusive zone of `height`, drawn at the configured size.
    pub(crate) fn bar(
        &mut self,
        comp: &mut Compositor,
        output: Option<&str>,
        edge: Anchor,
        height: u32,
    ) -> ShellSurface {
        let bar = self.layer_surface(comp, output, ShellLayer::Top, |role| {
            role.set_anchor(edge | Anchor::Left | Anchor::Right);
            role.set_size(0, height);
            role.set_exclusive_zone(i32::try_from(height).unwrap());
        });
        let (w, h) = *self.data.layers[bar.index]
            .configures
            .last()
            .expect("no layer configure");
        let surface = bar.surface.clone();
        self.draw(
            comp,
            &surface,
            i32::try_from(w).unwrap(),
            i32::try_from(h).unwrap(),
        );
        bar
    }

    /// A surface with no role yet.
    pub(crate) fn surface(&mut self) -> WlSurface {
        self.data
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&self.qh, ())
    }

    /// A surface with no role yet, named in keyboard and pointer events
    /// by its index.
    pub(crate) fn tracked_surface(&mut self) -> WlSurface {
        let surface = self.surface();
        self.data.surfaces.push(surface.clone());
        surface
    }

    /// `wl_pointer.set_cursor` with `serial`, the last enter's by default.
    pub(crate) fn set_cursor(
        &mut self,
        comp: &mut Compositor,
        surface: Option<&WlSurface>,
        hotspot: (i32, i32),
        serial: Option<u32>,
    ) {
        let serial = serial.or(self.data.enter_serial).expect("no pointer enter");
        self.data
            .pointer
            .as_ref()
            .unwrap()
            .set_cursor(serial, surface, hotspot.0, hotspot.1);
        self.roundtrip(comp);
    }

    /// `wp_cursor_shape_device_v1.set_shape` with the last enter's serial.
    pub(crate) fn set_shape(&mut self, comp: &mut Compositor, shape: Shape) {
        let serial = self.data.enter_serial.expect("no pointer enter");
        let device = self
            .data
            .cursor_shape
            .as_ref()
            .expect("no wp_cursor_shape_manager_v1")
            .get_pointer(self.data.pointer.as_ref().unwrap(), &self.qh, ());
        device.set_shape(serial, shape);
        device.destroy();
        self.roundtrip(comp);
    }

    pub(crate) fn toplevel(&mut self, comp: &mut Compositor, app_id: &str) -> Toplevel {
        self.toplevel_with(comp, app_id, |_| {})
    }

    /// A toplevel with a client-side shadow: its window geometry is the
    /// size of the first configure at (`shadow`, `shadow`) inside a buffer
    /// `shadow` larger on every side.
    pub(crate) fn shadowed_toplevel(
        &mut self,
        comp: &mut Compositor,
        app_id: &str,
        shadow: i32,
    ) -> Toplevel {
        let toplevel = self.pending_toplevel(comp, app_id);
        let (w, h) = self.last_configure(&toplevel).size;
        let or = |v: i32| if v > 0 { v } else { 100 };
        let (w, h) = (or(w), or(h));
        toplevel.xdg.set_window_geometry(shadow, shadow, w, h);
        self.draw(
            comp,
            &toplevel.surface.clone(),
            w + 2 * shadow,
            h + 2 * shadow,
        );
        toplevel
    }

    pub(crate) fn pending_toplevel(&mut self, comp: &mut Compositor, app_id: &str) -> Toplevel {
        self.pending_toplevel_with(comp, app_id, |_| {})
    }

    /// Attaches a `width`×`height` shm buffer and commits.
    pub(crate) fn draw(
        &mut self,
        comp: &mut Compositor,
        surface: &WlSurface,
        width: i32,
        height: i32,
    ) {
        let buffer = self.buffer(width, height);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        self.roundtrip(comp);
    }

    pub(crate) fn unmap(&mut self, comp: &mut Compositor, surface: &WlSurface) {
        surface.attach(None, 0, 0);
        surface.commit();
        self.roundtrip(comp);
    }

    pub(crate) fn destroy(&mut self, comp: &mut Compositor, window: &Toplevel) {
        window.role.destroy();
        window.xdg.destroy();
        window.surface.destroy();
        self.roundtrip(comp);
    }

    pub(crate) fn popup(
        &mut self,
        comp: &mut Compositor,
        parent: &Toplevel,
        size: (i32, i32),
        anchor: (i32, i32, i32, i32),
    ) -> usize {
        self.popup_on(
            comp,
            PopupParent::Window(parent),
            size,
            anchor,
            |_| {},
            None,
        )
        .index
    }

    /// A popup of `size` anchored at `anchor` (parent-local) on `parent`,
    /// `xdg_popup.grab` with `grab` as serial when given, then committed.
    /// The positioner slides unless `setup` says otherwise.
    pub(crate) fn popup_on(
        &mut self,
        comp: &mut Compositor,
        parent: PopupParent<'_>,
        size: (i32, i32),
        anchor: (i32, i32, i32, i32),
        setup: impl FnOnce(&XdgPositioner),
        grab: Option<u32>,
    ) -> Popup {
        let index = self.data.popups.len();
        self.data.popups.push(PopupData::default());
        let positioner = self
            .data
            .wm_base
            .as_ref()
            .unwrap()
            .create_positioner(&self.qh, ());
        positioner.set_size(size.0, size.1);
        positioner.set_anchor_rect(anchor.0, anchor.1, anchor.2, anchor.3);
        positioner.set_constraint_adjustment(
            wayland_protocols::xdg::shell::client::xdg_positioner::ConstraintAdjustment::SlideX
                | wayland_protocols::xdg::shell::client::xdg_positioner::ConstraintAdjustment::SlideY,
        );
        setup(&positioner);
        let surface = self
            .data
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&self.qh, ());
        let xdg =
            self.data
                .wm_base
                .as_ref()
                .unwrap()
                .get_xdg_surface(&surface, &self.qh, usize::MAX);
        let role = match parent {
            PopupParent::Window(parent) => {
                xdg.get_popup(Some(&parent.xdg), &positioner, &self.qh, index)
            }
            PopupParent::Layer(parent) => {
                let role = xdg.get_popup(None, &positioner, &self.qh, index);
                parent.role.get_popup(&role);
                role
            }
        };
        if let Some(serial) = grab {
            role.grab(self.data.seat.as_ref().unwrap(), serial);
        }
        surface.commit();
        self.data.surfaces.push(surface.clone());
        self.roundtrip(comp);
        Popup {
            index,
            surface,
            xdg,
            role,
        }
    }

    pub(crate) fn last_configure(&self, window: &Toplevel) -> &Configure {
        self.data.windows[window.index]
            .configures
            .last()
            .expect("no configure received")
    }

    pub(crate) fn window(&self, window: &Toplevel) -> &Window {
        &self.data.windows[window.index]
    }

    /// A `width`×`height` shm buffer in `format` and the file behind it.
    pub(crate) fn shm_buffer(
        &self,
        width: i32,
        height: i32,
        format: wayland_client::protocol::wl_shm::Format,
    ) -> (WlBuffer, std::fs::File) {
        let stride = width * 4;
        let len = stride * height;
        let file = tempfile::tempfile().unwrap();
        file.set_len(u64::try_from(len).unwrap()).unwrap();
        let pool = self
            .data
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), len, &self.qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, format, &self.qh, ());
        pool.destroy();
        (buffer, file)
    }

    pub(crate) fn buffer(&self, width: i32, height: i32) -> WlBuffer {
        let stride = width * 4;
        let len = stride * height;
        let file = tempfile::tempfile().unwrap();
        file.set_len(u64::try_from(len).unwrap()).unwrap();
        let pool = self
            .data
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), len, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            width,
            height,
            stride,
            wayland_client::protocol::wl_shm::Format::Argb8888,
            &self.qh,
            (),
        );
        pool.destroy();
        buffer
    }
}

impl Dispatch<WlRegistry, ()> for ClientData {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wayland_client::protocol::wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wayland_client::protocol::wl_registry::Event;
        let Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        state.registry = Some(registry.clone());
        state.advertised.push((name, interface.clone(), version));
        match interface.as_str() {
            "wl_compositor" => {
                state.compositor = Some(registry.bind(name, version.min(5), qh, ()));
            }
            "xdg_wm_base" => state.wm_base = Some(registry.bind(name, version.min(6), qh, ())),
            "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
            "wl_seat" => {
                let seat: WlSeat = registry.bind(name, version.min(7), qh, ());
                state.keyboard = Some(seat.get_keyboard(qh, ()));
                state.pointer = Some(seat.get_pointer(qh, ()));
                state.seat = Some(seat);
            }
            "wl_output" => {
                let index = state.outputs.len();
                let output: WlOutput = registry.bind(name, version.min(4), qh, index);
                state.outputs.push((output, None));
            }
            "zwlr_layer_shell_v1" => {
                state.layer_shell = Some(registry.bind(name, version.min(4), qh, ()));
            }
            "wp_cursor_shape_manager_v1" => {
                state.cursor_shape = Some(registry.bind(name, 1, qh, ()));
            }
            _ => {}
        }
        state.globals.push(interface);
    }
}

impl Dispatch<WlCallback, Arc<AtomicBool>> for ClientData {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        _: wayland_client::protocol::wl_callback::Event,
        done: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        done.store(true, Ordering::SeqCst);
    }
}

impl Dispatch<XdgWmBase, ()> for ClientData {
    fn event(
        _: &mut Self,
        wm_base: &XdgWmBase,
        event: wayland_protocols::xdg::shell::client::xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, usize> for ClientData {
    fn event(
        state: &mut Self,
        xdg: &XdgSurface,
        event: wayland_protocols::xdg::shell::client::xdg_surface::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_surface::Event::Configure { serial } =
            event
        {
            xdg.ack_configure(serial);
            if let Some(window) = state.windows.get_mut(index)
                && let Some(configure) = window.pending.take()
            {
                window.configures.push(configure);
            }
        }
    }
}

impl Dispatch<XdgToplevel, usize> for ClientData {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: wayland_protocols::xdg::shell::client::xdg_toplevel::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_protocols::xdg::shell::client::xdg_toplevel::Event;
        let window = &mut state.windows[index];
        match event {
            Event::Configure {
                width,
                height,
                states,
            } => {
                let states = states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter_map(|&bytes| {
                        let raw = u32::from_ne_bytes(bytes);
                        match WEnum::<ToplevelState>::from(raw) {
                            WEnum::Value(state) => Some(state),
                            WEnum::Unknown(_) => None,
                        }
                    })
                    .collect();
                window.pending = Some(Configure {
                    size: (width, height),
                    states,
                });
            }
            Event::Close => window.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<XdgPopup, usize> for ClientData {
    fn event(
        state: &mut Self,
        _: &XdgPopup,
        event: wayland_protocols::xdg::shell::client::xdg_popup::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_popup::Event::Configure {
            x,
            y,
            width,
            height,
        } = event
        {
            state.popups[index].configures.push((x, y, width, height));
        } else if let wayland_protocols::xdg::shell::client::xdg_popup::Event::PopupDone = event {
            state.popups[index].done = true;
        }
    }
}

impl Dispatch<WlKeyboard, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wayland_client::protocol::wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_client::protocol::wl_keyboard::{Event, KeyState};
        match event {
            Event::Enter { surface, .. } => {
                let index = state.surfaces.iter().position(|s| *s == surface);
                state.focus.push(index);
            }
            Event::Leave { .. } => state.focus.push(None),
            Event::Key {
                key,
                state: pressed,
                ..
            } => state
                .keys
                .push((key, pressed == WEnum::Value(KeyState::Pressed))),
            Event::Modifiers { mods_locked, .. } => state.locked_mods = Some(mods_locked),
            _ => {}
        }
    }
}

delegate_noop!(ClientData: ignore WlCompositor);
impl Dispatch<WlSurface, ()> for ClientData {
    fn event(
        state: &mut Self,
        surface: &WlSurface,
        event: wayland_client::protocol::wl_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_client::protocol::wl_surface::Event;
        match event {
            Event::Enter { .. } => state.on_output.push(wayland_client::Proxy::id(surface)),
            Event::Leave { .. } => {
                if let Some(i) = state
                    .on_output
                    .iter()
                    .position(|id| *id == wayland_client::Proxy::id(surface))
                {
                    state.on_output.remove(i);
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(ClientData: ignore WlShm);
delegate_noop!(ClientData: ignore WlShmPool);
delegate_noop!(ClientData: ignore WlBuffer);
delegate_noop!(ClientData: ignore WlSeat);
delegate_noop!(ClientData: ignore ZwlrLayerShellV1);

impl Dispatch<WlOutput, usize> for ClientData {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wayland_client::protocol::wl_output::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_client::protocol::wl_output::Event;
        match event {
            Event::Name { name } => state.outputs[index].1 = Some(name),
            Event::Mode { width, height, .. } => state.modes.push((width, height)),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for ClientData {
    fn event(
        state: &mut Self,
        role: &ZwlrLayerSurfaceV1,
        event: wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Event;
        match event {
            Event::Configure {
                serial,
                width,
                height,
            } => {
                role.ack_configure(serial);
                state.layers[index].configures.push((width, height));
            }
            Event::Closed => state.layers[index].closed = true,
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wayland_client::protocol::wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wayland_client::protocol::wl_pointer::{Axis, ButtonState, Event};
        let index = |surface: &WlSurface| state.surfaces.iter().position(|s| s == surface);
        let event = match event {
            Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => PointerEvent::Enter {
                surface: {
                    state.enter_serial = Some(serial);
                    index(&surface)
                },
                x: surface_x,
                y: surface_y,
            },
            Event::Leave { surface, .. } => PointerEvent::Leave {
                surface: index(&surface),
            },
            Event::Motion {
                surface_x,
                surface_y,
                ..
            } => PointerEvent::Motion {
                x: surface_x,
                y: surface_y,
            },
            Event::Button {
                serial,
                button,
                state: pressed,
                ..
            } => {
                state.button_serial = Some(serial);
                PointerEvent::Button {
                    button,
                    pressed: pressed == WEnum::Value(ButtonState::Pressed),
                }
            }
            Event::Axis { value, .. } => PointerEvent::Axis { value },
            Event::AxisStop { axis, .. } => PointerEvent::AxisStop {
                horizontal: axis == WEnum::Value(Axis::HorizontalScroll),
            },
            _ => return,
        };
        state.pointer_events.push(event);
    }
}
delegate_noop!(ClientData: ignore XdgPositioner);
delegate_noop!(ClientData: ignore WpCursorShapeManagerV1);
delegate_noop!(ClientData: ignore WpCursorShapeDeviceV1);
