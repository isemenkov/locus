//! One `zwlr_layer_shell_v1` surface per output, drawn into shm buffers,
//! with the IPC provider and the system providers on the same calloop
//! loop (the D-Bus services excepted, on their own thread).
//!
//! A surface is created once its `wl_output` has a name (v4) and matched
//! to the snapshot's outputs by that name; it is redrawn only when its
//! [`OutputView`], size, scale or the system state's generation changed,
//! so an idle session commits nothing but clock ticks. Clicks and wheel
//! steps become [`Click`]s: compositor actions go over IPC, the rest to
//! their provider.

use std::os::fd::AsFd;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use locus_config::{BarPosition, WidgetConfig};
use locus_core::OutputName;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use tracing::{debug, info, warn};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::engine::text::Text;
use crate::engine::{Button, Click, Engine, ScrollAccumulator};
use crate::model::{SystemUpdate, View};
use crate::providers::locus_ipc::{IpcProvider, SocketConnector, Update};
use crate::providers::{clock, script, stats, sysfs};
use crate::widgets;
use crate::{BarError, BarHandoff, BarModel, OutputView};

mod menu;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

/// How long the loop sleeps at most while IPC output waits for the socket.
const FLUSH_RETRY: Duration = Duration::from_millis(50);

/// The system's fonts, or only the files listed in `LOCUS_BAR_FONTS`
/// (colon-separated), so tests do not depend on the machine.
fn fonts() -> Result<Text, BarError> {
    let Some(list) = std::env::var_os("LOCUS_BAR_FONTS").filter(|v| !v.is_empty()) else {
        return Ok(Text::system());
    };
    let files = std::env::split_paths(&list)
        .map(|path| {
            std::fs::read(&path)
                .map_err(|err| BarError::io(format!("reading font {}", path.display()), err))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Text::from_fonts(files))
}

struct Surface {
    output: wl_output::WlOutput,
    name: OutputName,
    layer: LayerSurface,
    /// Logical; `0` until the first configure.
    width: u32,
    scale: i32,
    /// What the committed buffer shows: view, width, scale, generation.
    drawn: Option<(OutputView, u32, i32, u64)>,
    pointer_x: f64,
    scroll: ScrollAccumulator,
}

struct Bar {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    seat: SeatState,
    pool: SlotPool,
    pointer: Option<wl_pointer::WlPointer>,
    surfaces: Vec<Surface>,
    engine: Engine,
    model: BarModel,
    ipc: IpcProvider<SocketConnector>,
    handle: LoopHandle<'static, Bar>,
    /// IPC reconnect timer armed.
    reconnecting: bool,
    #[cfg(feature = "pipewire")]
    pipewire: Option<crate::providers::pipewire::PipewireHandle>,
    #[cfg(feature = "dbus")]
    dbus: Option<crate::providers::dbus::DbusThread>,
    /// Physical pixels the D-Bus thread resolves tray icons at.
    tray_icon_size: u32,
    /// For tray menus; `None` without `xdg_wm_base`.
    xdg: Option<XdgShell>,
    seat_handle: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// The bar surface and serial of the latest button press.
    press: Option<(usize, u32)>,
    menu: Option<menu::MenuSession>,
}

/// Runs the bar until the compositor goes away.
///
/// # Errors
///
/// [`BarError::Wayland`] without a compositor or layer shell,
/// [`BarError::Font`] when the font stack has no installed family,
/// [`BarError::Io`] when the IPC socket is unknown.
pub fn run(handoff: BarHandoff) -> Result<(), BarError> {
    let started = std::time::Instant::now();
    let engine = Engine::new(handoff.clone(), fonts()?)?;
    debug!(elapsed = ?started.elapsed(), "fonts loaded");
    let socket = locus_ipc::resolve(None, |name| std::env::var_os(name)).ok_or_else(|| {
        BarError::io(
            "finding the IPC socket",
            std::io::Error::other("LOCUS_SOCKET is unset"),
        )
    })?;

    let conn = Connection::connect_to_env().map_err(BarError::wayland)?;
    let (globals, queue) = registry_queue_init::<Bar>(&conn).map_err(BarError::wayland)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, Bar> =
        EventLoop::try_new().map_err(BarError::wayland)?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|err| BarError::wayland(err.error))?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| BarError::Wayland("no wl_compositor".into()))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|_| BarError::Wayland("no zwlr_layer_shell_v1".into()))?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| BarError::Wayland("no wl_shm".into()))?;
    let pool = SlotPool::new(1, &shm).map_err(BarError::wayland)?;

    let mut bar = Bar {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        seat: SeatState::new(&globals, &qh),
        pool,
        pointer: None,
        surfaces: Vec::new(),
        model: BarModel::new(handoff),
        engine,
        ipc: IpcProvider::new(SocketConnector(socket)),
        handle: handle.clone(),
        reconnecting: false,
        #[cfg(feature = "pipewire")]
        pipewire: None,
        #[cfg(feature = "dbus")]
        dbus: None,
        tray_icon_size: 0,
        xdg: XdgShell::bind(&globals, &qh)
            .inspect_err(|err| info!(%err, "no xdg_wm_base; tray menus are off"))
            .ok(),
        seat_handle: None,
        keyboard: None,
        press: None,
        menu: None,
    };
    bar.start_providers()?;
    bar.connect_ipc();
    info!("bar running");

    loop {
        let timeout = bar.ipc.pending_output().then_some(FLUSH_RETRY);
        if let Err(err) = event_loop.dispatch(timeout, &mut bar) {
            if let Some(protocol) = conn.protocol_error() {
                return Err(BarError::Wayland(format!("{protocol:?}")));
            }
            info!(%err, "compositor gone");
            return Ok(());
        }
        let updates = bar.ipc.flush();
        bar.apply(updates);
        bar.sync_menu(&qh);
        bar.redraw();
        if let Err(err) = conn.flush() {
            info!(%err, "compositor gone");
            return Ok(());
        }
    }
}

fn apply_system(bar: &mut Bar, update: SystemUpdate) {
    bar.model.system.apply(update);
}

/// Which widget kinds the bar shows.
#[derive(Clone, Copy, Debug, Default)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per widget kind")]
struct Kinds {
    clock: bool,
    date: bool,
    battery: bool,
    volume: bool,
    microphone: bool,
    network: bool,
    net_speed: bool,
    bluetooth: bool,
    temperature: bool,
    cpu: bool,
    memory: bool,
    tray: bool,
    mpris: bool,
}

impl Kinds {
    fn of(handoff: &BarHandoff) -> Self {
        let bar = &handoff.bar;
        let mut kinds = Self::default();
        for widget in bar.left.iter().chain(&bar.center).chain(&bar.right) {
            match widget {
                WidgetConfig::Clock => kinds.clock = true,
                WidgetConfig::Date => kinds.date = true,
                WidgetConfig::Battery => kinds.battery = true,
                WidgetConfig::Volume => kinds.volume = true,
                WidgetConfig::Microphone => kinds.microphone = true,
                WidgetConfig::Network => kinds.network = true,
                WidgetConfig::NetSpeed => kinds.net_speed = true,
                WidgetConfig::Bluetooth => kinds.bluetooth = true,
                WidgetConfig::Temperature => kinds.temperature = true,
                WidgetConfig::Cpu => kinds.cpu = true,
                WidgetConfig::Memory => kinds.memory = true,
                WidgetConfig::Tray => kinds.tray = true,
                WidgetConfig::Mpris => kinds.mpris = true,
                _ => {}
            }
        }
        kinds
    }
}

impl Bar {
    /// Starts a provider for each configured kind of system widget.
    fn start_providers(&mut self) -> Result<(), BarError> {
        let handoff = self.model.handoff.clone();
        let kinds = Kinds::of(&handoff);
        let options = &handoff.bar.widgets;
        for (shown, clock_options, update) in [
            (
                kinds.clock,
                &options.clock,
                SystemUpdate::Clock as fn(jiff::Zoned) -> SystemUpdate,
            ),
            (kinds.date, &options.date, SystemUpdate::Date),
        ] {
            if !shown {
                continue;
            }
            let zone = clock::time_zone(clock_options.timezone.as_deref())?;
            self.model.system.apply(update(clock::now(&zone)));
            clock::start(
                &self.handle,
                zone,
                clock::options_unit(clock_options),
                update,
                apply_system,
            )?;
        }
        if kinds.battery {
            let reader =
                sysfs::BatteryReader::new(sysfs::ROOT.into(), options.battery.device.clone());
            let first = sysfs::start(&self.handle, reader, apply_system)?;
            self.model.system.apply(SystemUpdate::Battery(first));
        }
        self.start_stats(kinds)?;
        for spec in widgets::scripts(&handoff) {
            script::start(&self.handle, spec, apply_system);
        }
        if kinds.volume || kinds.microphone {
            self.start_volume(kinds);
        }
        self.start_dbus(kinds);
        Ok(())
    }

    /// The polled `/proc` and `/sys` widgets.
    fn start_stats(&mut self, kinds: Kinds) -> Result<(), BarError> {
        let options = self.model.handoff.bar.widgets.clone();
        let every = |ms: u32| Duration::from_millis(u64::from(ms));
        let mut firsts = Vec::new();
        if kinds.cpu {
            let mut reader = stats::CpuReader::new(stats::PROC.as_ref());
            firsts.push(stats::start(
                &self.handle,
                "cpu",
                every(options.cpu.interval_ms),
                move || reader.sample().map(SystemUpdate::Cpu),
                apply_system,
            )?);
        }
        if kinds.memory {
            firsts.push(stats::start(
                &self.handle,
                "memory",
                every(options.memory.interval_ms),
                || stats::read_memory(stats::PROC.as_ref()).map(|m| SystemUpdate::Memory(Some(m))),
                apply_system,
            )?);
        }
        if kinds.temperature {
            let sensors = options.temperature.sensors.clone();
            firsts.push(stats::start(
                &self.handle,
                "temperature",
                every(options.temperature.interval_ms),
                move || {
                    stats::read_temperatures(stats::HWMON.as_ref(), &sensors)
                        .map(SystemUpdate::Temperature)
                },
                apply_system,
            )?);
        }
        if kinds.net_speed {
            let mut reader = stats::NetSpeedReader::new(
                stats::PROC.into(),
                stats::NET.into(),
                options.net_speed.interface.clone(),
            );
            firsts.push(stats::start(
                &self.handle,
                "net_speed",
                every(options.net_speed.interval_ms),
                move || {
                    reader
                        .sample(std::time::Instant::now())
                        .map(SystemUpdate::NetSpeed)
                },
                apply_system,
            )?);
        }
        for update in firsts.into_iter().flatten() {
            self.model.system.apply(update);
        }
        Ok(())
    }

    #[cfg(feature = "pipewire")]
    fn start_volume(&mut self, kinds: Kinds) {
        let endpoints = crate::providers::pipewire::Endpoints {
            sink: kinds.volume,
            source: kinds.microphone,
        };
        self.pipewire = Some(crate::providers::pipewire::start(
            &self.handle,
            endpoints,
            apply_system,
        ));
    }

    #[cfg(not(feature = "pipewire"))]
    #[expect(clippy::unused_self, reason = "the same call as with the feature")]
    fn start_volume(&mut self, _: Kinds) {
        info!(
            "volume and microphone need locus-bar built with the `pipewire` feature; they are hidden"
        );
    }

    #[cfg(feature = "dbus")]
    fn start_dbus(&mut self, kinds: Kinds) {
        use crate::providers::dbus::{DbusAddresses, DbusConfig, DbusThread, TrayConfig};
        let options = &self.model.handoff.bar.widgets;
        self.tray_icon_size = self.engine.tray_icon_size(1);
        let config = DbusConfig {
            network: kinds.network,
            bluetooth: kinds.bluetooth,
            mpris: kinds.mpris.then(|| options.mpris.ignore.clone()),
            tray: kinds.tray.then(|| TrayConfig {
                icon_theme: options.tray.icon_theme.clone(),
                icon_size: self.tray_icon_size,
            }),
        };
        if config.is_empty() {
            return;
        }
        let (sender, receiver) = calloop::channel::channel();
        let inserted = self.handle.insert_source(receiver, |event, (), bar| {
            if let calloop::channel::Event::Msg(update) = event {
                bar.model.system.apply(update);
            }
        });
        if let Err(err) = inserted {
            warn!(%err, "D-Bus updates not watched");
            return;
        }
        let addresses = DbusAddresses::from_env(|name| std::env::var_os(name));
        match DbusThread::spawn(addresses, config, sender) {
            Ok(thread) => self.dbus = Some(thread),
            Err(err) => warn!(
                %err,
                "D-Bus thread not started; network, Bluetooth, MPRIS and tray are hidden"
            ),
        }
    }

    #[cfg(not(feature = "dbus"))]
    #[expect(clippy::unused_self, reason = "the same call as with the feature")]
    fn start_dbus(&mut self, kinds: Kinds) {
        if kinds.network || kinds.bluetooth || kinds.mpris || kinds.tray {
            info!(
                "network, Bluetooth, MPRIS and tray need locus-bar built with the `dbus` feature; they are hidden"
            );
        }
    }

    /// Tray icons follow the largest scale of any output.
    fn update_icon_size(&mut self) {
        let scale = self
            .surfaces
            .iter()
            .map(|s| u32::try_from(s.scale).unwrap_or(1))
            .max()
            .unwrap_or(1);
        let size = self.engine.tray_icon_size(scale);
        if size == self.tray_icon_size {
            return;
        }
        self.tray_icon_size = size;
        #[cfg(feature = "dbus")]
        if let Some(dbus) = &self.dbus {
            dbus.send(crate::providers::dbus::DbusCommand::IconSize(size));
        }
    }

    /// `command` for the default source if `source`, else the sink.
    #[cfg(feature = "pipewire")]
    fn volume(&self, source: bool, command: crate::engine::VolumeCommand) {
        use crate::providers::pipewire::{self, Endpoint};
        if let Some(handle) = &self.pipewire {
            let endpoint = if source {
                Endpoint::Source
            } else {
                Endpoint::Sink
            };
            pipewire::command(handle, endpoint, command);
        }
    }

    #[cfg(not(feature = "pipewire"))]
    #[expect(clippy::unused_self, reason = "the same call as with the feature")]
    fn volume(&self, _: bool, _: crate::engine::VolumeCommand) {}

    /// Sends each click where it belongs, compositor actions in order.
    fn dispatch(&mut self, clicks: Vec<Click>) {
        let mut actions = Vec::new();
        for click in clicks {
            match click {
                Click::Wm(action) => actions.push(action),
                Click::ToggleClock(index) => {
                    self.model.system.apply(SystemUpdate::ToggleClock(index));
                }
                Click::Volume(command) => self.volume(false, command),
                Click::Microphone(command) => self.volume(true, command),
                Click::Mpris(command) => {
                    #[cfg(feature = "dbus")]
                    if let Some(dbus) = &self.dbus {
                        dbus.send(crate::providers::dbus::DbusCommand::Mpris(command));
                    }
                    #[cfg(not(feature = "dbus"))]
                    let _ = command;
                }
                Click::TrayMenu(click) => self.open_menu(click),
                Click::Tray(command) => {
                    #[cfg(feature = "dbus")]
                    if let Some(dbus) = &self.dbus {
                        dbus.send(crate::providers::dbus::DbusCommand::Tray(command));
                    }
                    #[cfg(not(feature = "dbus"))]
                    let _ = command;
                }
            }
        }
        if !actions.is_empty() {
            self.ipc.send_actions(actions);
        }
    }

    /// Connects, watches the socket, or arms the reconnect timer.
    fn connect_ipc(&mut self) {
        if !self.ipc.connect() {
            self.retry_ipc();
            return;
        }
        let Some(stream) = self.ipc.stream() else {
            return;
        };
        let fd = match stream.as_fd().try_clone_to_owned() {
            Ok(fd) => fd,
            Err(err) => {
                warn!(%err, "IPC socket");
                return;
            }
        };
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let generation = self.ipc.generation();
        let inserted = self
            .handle
            .insert_source(source, move |_, _, bar: &mut Bar| {
                if !bar.ipc.is_connected() || bar.ipc.generation() != generation {
                    return Ok(PostAction::Remove);
                }
                let updates = bar.ipc.read();
                bar.apply(updates);
                if bar.ipc.is_connected() {
                    Ok(PostAction::Continue)
                } else {
                    Ok(PostAction::Remove)
                }
            });
        if let Err(err) = inserted {
            warn!(%err, "IPC socket not watched");
        }
    }

    fn retry_ipc(&mut self) {
        if self.reconnecting {
            return;
        }
        self.reconnecting = true;
        let delay = self.ipc.retry_delay();
        let timer = Timer::from_duration(delay);
        let inserted = self.handle.insert_source(timer, |_, (), bar: &mut Bar| {
            bar.reconnecting = false;
            bar.connect_ipc();
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            warn!(%err, "IPC reconnect timer");
        }
    }

    fn apply(&mut self, updates: Vec<Update>) {
        for update in updates {
            match update {
                Update::Snapshot(snapshot) => self.model.snapshot = Some(snapshot),
                Update::System(update) => {
                    self.model.system.apply(update);
                }
                Update::Disconnected => {
                    self.model.snapshot = None;
                    self.retry_ipc();
                }
            }
        }
    }

    fn create_surface(&mut self, qh: &QueueHandle<Self>, output: &wl_output::WlOutput) {
        if self.surfaces.iter().any(|s| s.output == *output) {
            return;
        }
        let Some(info) = self.outputs.info(output) else {
            return;
        };
        let Some(name) = info.name.and_then(|n| OutputName::new(n).ok()) else {
            return;
        };
        let height = self.engine.height();
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Top,
            Some("locus-bar"),
            Some(output),
        );
        let edge = match self.model.handoff.bar.position {
            BarPosition::Top => Anchor::TOP,
            BarPosition::Bottom => Anchor::BOTTOM,
        };
        layer.set_anchor(edge | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, height);
        layer.set_exclusive_zone(i32::try_from(height).unwrap_or(i32::MAX));
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let scale = info.scale_factor.max(1);
        layer.wl_surface().set_buffer_scale(scale);
        layer.commit();
        debug!(output = %name, "bar surface created");
        self.surfaces.push(Surface {
            output: output.clone(),
            name,
            layer,
            width: 0,
            scale,
            drawn: None,
            pointer_x: 0.0,
            scroll: ScrollAccumulator::default(),
        });
        self.update_icon_size();
    }

    /// Paints every configured surface whose view, size or scale changed.
    fn redraw(&mut self) {
        for index in 0..self.surfaces.len() {
            let surface = &self.surfaces[index];
            if surface.width == 0 {
                continue;
            }
            let view = OutputView::new(&self.model, &surface.name);
            let key = (
                view,
                surface.width,
                surface.scale,
                self.model.system.generation,
            );
            if surface.drawn.as_ref() == Some(&key) {
                continue;
            }
            let scale = u32::try_from(surface.scale).unwrap_or(1);
            let view = View {
                output: &key.0,
                system: &self.model.system,
            };
            let Some(pixmap) = self.engine.paint(view, surface.width, scale) else {
                continue;
            };
            let (width, height) = (pixmap.width(), pixmap.height());
            let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
                continue;
            };
            let buffer = match self
                .pool
                .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
            {
                Ok((buffer, canvas)) => {
                    argb(pixmap.data(), canvas);
                    buffer
                }
                Err(err) => {
                    warn!(%err, "bar buffer");
                    continue;
                }
            };
            let surface = &mut self.surfaces[index];
            let wl = surface.layer.wl_surface();
            wl.damage_buffer(0, 0, w, h);
            if let Err(err) = buffer.attach_to(wl) {
                warn!(%err, "bar buffer attach");
                continue;
            }
            surface.layer.commit();
            surface.drawn = Some(key);
        }
    }

    fn surface_of(&mut self, wl: &wl_surface::WlSurface) -> Option<usize> {
        self.surfaces
            .iter()
            .position(|s| s.layer.wl_surface() == wl)
    }
}

/// tiny-skia's premultiplied RGBA bytes as `wl_shm` ARGB8888
/// (premultiplied, little-endian B, G, R, A).
fn argb(rgba: &[u8], out: &mut [u8]) {
    for (src, dst) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0)
    {
        *dst = [src[2], src[1], src[0], src[3]];
    }
}

impl CompositorHandler for Bar {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        wl: &wl_surface::WlSurface,
        factor: i32,
    ) {
        if let Some(index) = self.surface_of(wl) {
            let surface = &mut self.surfaces[index];
            surface.scale = factor.max(1);
            surface.layer.wl_surface().set_buffer_scale(surface.scale);
            self.update_icon_size();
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

impl OutputHandler for Bar {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.create_surface(qh, &output);
    }

    fn update_output(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.create_surface(qh, &output);
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.surfaces.retain(|s| s.output != output);
    }
}

impl LayerShellHandler for Bar {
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
        if let Some(surface) = self.surfaces.iter_mut().find(|s| s.layer == *layer) {
            surface.width = configure.new_size.0;
        }
    }
}

impl SeatHandler for Bar {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.seat_handle.get_or_insert(seat);
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        self.seat_handle.get_or_insert_with(|| seat.clone());
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, menu::KeyboardData));
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat.get_pointer(qh, &seat) {
                Ok(pointer) => {
                    debug!("pointer available");
                    self.pointer = Some(pointer);
                }
                Err(err) => warn!(%err, "no pointer"),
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
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for Bar {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            tracing::trace!(kind = ?event.kind, position = ?event.position, "pointer");
            if let Some(level) = self.menu_level(&event.surface) {
                match event.kind {
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                        self.menu_pointer(level, event.position.1, false);
                    }
                    PointerEventKind::Press {
                        button: BTN_LEFT, ..
                    } => {
                        self.menu_pointer(level, event.position.1, true);
                    }
                    _ => {}
                }
                continue;
            }
            let Some(index) = self.surface_of(&event.surface) else {
                continue;
            };
            if let PointerEventKind::Press { serial, .. } = event.kind {
                self.press = Some((index, serial));
            }
            self.surfaces[index].pointer_x = event.position.0;
            let surface = &mut self.surfaces[index];
            #[expect(clippy::cast_precision_loss, reason = "bar widths")]
            let width = surface.width as f32;
            #[expect(clippy::cast_possible_truncation, reason = "surface coordinates")]
            let x = surface.pointer_x as f32;
            #[expect(clippy::cast_precision_loss, reason = "small scale")]
            let scale = surface.scale as f32;
            let name = surface.name.clone();
            let clicks = match event.kind {
                PointerEventKind::Press { button, .. } => {
                    let button = match button {
                        BTN_LEFT => Button::Left,
                        BTN_MIDDLE => Button::Middle,
                        BTN_RIGHT => Button::Right,
                        _ => continue,
                    };
                    let output = OutputView::new(&self.model, &name);
                    let view = View {
                        output: &output,
                        system: &self.model.system,
                    };
                    self.engine.click(view, width, x, button, scale)
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let discrete = (vertical.value120 != 0)
                        .then_some(vertical.value120 / 120)
                        .or((vertical.discrete != 0).then_some(vertical.discrete));
                    let steps = surface.scroll.feed(discrete, vertical.absolute);
                    let output = OutputView::new(&self.model, &name);
                    let view = View {
                        output: &output,
                        system: &self.model.system,
                    };
                    self.engine.scroll(view, width, x, steps, scale)
                }
                _ => continue,
            };
            if !clicks.is_empty() {
                debug!(?clicks, "bar input");
                self.dispatch(clicks);
            }
        }
    }
}

impl ShmHandler for Bar {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Bar {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Bar);
delegate_dispatch2!(Bar);
