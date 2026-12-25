//! One `zwlr_layer_shell_v1` surface per output that has an image, drawn
//! into shm buffers, with the IPC connection on the same calloop loop.
//!
//! An output is matched to the snapshot's outputs by its `wl_output` name
//! (v4). Until the first snapshot nothing is shown, unless there is no
//! IPC socket at all (a manual run): then every output shows the default
//! image. A surface's buffer is the output's physical size: with
//! `wp_fractional_scale_v1` and `wp_viewporter` the preferred scale and a
//! viewport to the logical size, else the integer buffer scale.

use std::collections::BTreeMap;
use std::os::fd::AsFd;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use locus_config::{Color, WallpaperConfig, WallpaperImage};
use locus_core::{OutputName, StateSnapshot};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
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
use wayland_client::protocol::{wl_output, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use crate::compose::{self, Recent};
use crate::image::Sources;
use crate::ipc::{Ipc, Update};
use crate::{WallpaperError, WallpaperHandoff, choice};

/// How long the loop sleeps at most while IPC output waits for the socket.
const FLUSH_RETRY: Duration = Duration::from_millis(50);

/// Buffers kept per output, so flipping between workspaces does not
/// scale again.
const RECENT: usize = 3;

/// `wp_fractional_scale_v1` scales are in 120ths.
const SCALE_DENOMINATOR: u32 = 120;

/// What a committed buffer shows.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    image: WallpaperImage,
    /// Physical pixels.
    size: (u32, u32),
    scale: u32,
}

struct Surface {
    output: wl_output::WlOutput,
    name: OutputName,
    layer: LayerSurface,
    fractional: Option<(WpFractionalScaleV1, WpViewport)>,
    pool: Option<SlotPool>,
    /// Logical; `(0, 0)` until the first configure.
    size: (u32, u32),
    /// In 120ths.
    scale: u32,
    image: WallpaperImage,
    drawn: Option<Drawn>,
    recent: Recent<Drawn, Vec<u8>>,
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
    fractional: Option<Fractional>,
    surfaces: Vec<Surface>,
    config: WallpaperConfig,
    background: Color,
    sources: Sources,
    snapshot: Option<StateSnapshot>,
    ipc: Option<Ipc>,
    handle: LoopHandle<'static, App>,
    reconnecting: bool,
}

/// Runs until the compositor goes away.
///
/// # Errors
///
/// [`WallpaperError::Wayland`] without a compositor, layer shell or shm.
pub fn run(handoff: WallpaperHandoff) -> Result<(), WallpaperError> {
    let socket = locus_ipc::resolve(None, |name| std::env::var_os(name));
    if socket.is_none() {
        info!("LOCUS_SOCKET is unset; every output shows the default image");
    }

    let conn = Connection::connect_to_env().map_err(WallpaperError::wayland)?;
    let (globals, queue) = registry_queue_init::<App>(&conn).map_err(WallpaperError::wayland)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, App> =
        EventLoop::try_new().map_err(WallpaperError::wayland)?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|err| WallpaperError::wayland(err.error))?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| WallpaperError::Wayland("no wl_compositor".into()))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|_| WallpaperError::Wayland("no zwlr_layer_shell_v1".into()))?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| WallpaperError::Wayland("no wl_shm".into()))?;

    let mut app = App {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        fractional: bind_fractional(&globals, &qh),
        surfaces: Vec::new(),
        config: handoff.wallpaper,
        background: handoff.background,
        sources: Sources::new(std::env::var_os("HOME")),
        snapshot: None,
        ipc: socket.map(Ipc::new),
        handle: handle.clone(),
        reconnecting: false,
    };
    app.connect_ipc();
    info!("wallpaper running");

    loop {
        let timeout = app
            .ipc
            .as_ref()
            .is_some_and(Ipc::pending_output)
            .then_some(FLUSH_RETRY);
        if let Err(err) = event_loop.dispatch(timeout, &mut app) {
            if let Some(protocol) = conn.protocol_error() {
                return Err(WallpaperError::Wayland(format!("{protocol:?}")));
            }
            info!(%err, "compositor gone");
            return Ok(());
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
        info!("no fractional scale or viewporter; integer buffer scales");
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

impl App {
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
                Update::Snapshot(snapshot) => self.snapshot = Some(snapshot),
                Update::Disconnected => self.retry_ipc(),
            }
        }
    }

    /// The image each named output should show now.
    fn wanted(&self) -> BTreeMap<OutputName, WallpaperImage> {
        let chosen = match &self.snapshot {
            Some(snapshot) => choice::for_snapshot(&self.config, snapshot),
            None if self.ipc.is_none() => self
                .named_outputs()
                .filter_map(|(_, name)| Some((name, self.config.default.as_ref()?)))
                .collect(),
            None => BTreeMap::new(),
        };
        chosen
            .into_iter()
            .map(|(name, image)| (name, image.clone()))
            .collect()
    }

    fn named_outputs(&self) -> impl Iterator<Item = (wl_output::WlOutput, OutputName)> + '_ {
        self.outputs.outputs().filter_map(|output| {
            let name = self.outputs.info(&output)?.name?;
            Some((output, OutputName::new(name).ok()?))
        })
    }

    /// Creates, updates and destroys surfaces to match [`App::wanted`].
    fn sync(&mut self, qh: &QueueHandle<Self>) {
        let mut wanted = self.wanted();
        let outputs: Vec<_> = self.named_outputs().collect();
        self.surfaces.retain(|s| {
            let keep = wanted.contains_key(&s.name) && outputs.iter().any(|(o, _)| *o == s.output);
            if !keep {
                debug!(output = %s.name, "wallpaper surface destroyed");
            }
            keep
        });
        for (output, name) in outputs {
            let Some(image) = wanted.remove(&name) else {
                continue;
            };
            if let Some(surface) = self.surfaces.iter_mut().find(|s| s.output == output) {
                surface.image = image;
            } else {
                self.create_surface(qh, &output, name, image);
            }
        }
    }

    fn create_surface(
        &mut self,
        qh: &QueueHandle<Self>,
        output: &wl_output::WlOutput,
        name: OutputName,
        image: WallpaperImage,
    ) {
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
            Layer::Background,
            Some("locus-wallpaper"),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        match Region::new(&self.compositor) {
            Ok(empty) => layer.wl_surface().set_input_region(Some(empty.wl_region())),
            Err(err) => warn!(%err, "wallpaper input region"),
        }
        if fractional.is_none() {
            layer.wl_surface().set_buffer_scale(integer);
        }
        layer.commit();
        debug!(output = %name, "wallpaper surface created");
        self.surfaces.push(Surface {
            output: output.clone(),
            name,
            layer,
            fractional,
            pool: None,
            size: (0, 0),
            scale: u32::try_from(integer).unwrap_or(1) * SCALE_DENOMINATOR,
            image,
            drawn: None,
            recent: Recent::new(RECENT),
        });
    }

    /// Commits a buffer on every configured surface whose image, size or
    /// scale changed.
    fn redraw(&mut self) {
        for surface in &mut self.surfaces {
            let (lw, lh) = surface.size;
            if lw == 0 || lh == 0 {
                continue;
            }
            let key = Drawn {
                image: surface.image.clone(),
                size: (physical(lw, surface.scale), physical(lh, surface.scale)),
                scale: surface.scale,
            };
            if surface.drawn.as_ref() == Some(&key) {
                continue;
            }
            let (w, h) = key.size;
            let colour = key.image.color.unwrap_or(self.background);
            let sources = &mut self.sources;
            let started = std::time::Instant::now();
            let Some(pixels) = surface.recent.get_or_insert_with(key.clone(), || {
                let source = sources.get(&key.image.path);
                let pixmap = compose::compose(source.as_deref(), key.image.mode, colour, w, h)?;
                debug!(output = %surface.name, width = w, height = h, elapsed = ?started.elapsed(), "wallpaper scaled");
                Some(compose::xrgb(&pixmap))
            }) else {
                continue;
            };
            let (Ok(bw), Ok(bh)) = (i32::try_from(w), i32::try_from(h)) else {
                continue;
            };
            let pool = match &mut surface.pool {
                Some(pool) => pool,
                None => match SlotPool::new(pixels.len(), &self.shm) {
                    Ok(pool) => surface.pool.insert(pool),
                    Err(err) => {
                        warn!(%err, "wallpaper buffer pool");
                        continue;
                    }
                },
            };
            let buffer = match pool.create_buffer(bw, bh, bw * 4, wl_shm::Format::Xrgb8888) {
                Ok((buffer, canvas)) => {
                    // The slot is rounded up to 64 bytes.
                    canvas[..pixels.len()].copy_from_slice(pixels);
                    buffer
                }
                Err(err) => {
                    warn!(%err, "wallpaper buffer");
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
            match Region::new(&self.compositor) {
                Ok(opaque) => {
                    opaque.add(
                        0,
                        0,
                        i32::try_from(lw).unwrap_or(i32::MAX),
                        i32::try_from(lh).unwrap_or(i32::MAX),
                    );
                    wl.set_opaque_region(Some(opaque.wl_region()));
                }
                Err(err) => warn!(%err, "wallpaper opaque region"),
            }
            wl.damage_buffer(0, 0, bw, bh);
            if let Err(err) = buffer.attach_to(wl) {
                warn!(%err, "wallpaper buffer attach");
                continue;
            }
            surface.layer.commit();
            debug!(output = %surface.name, path = key.image.path, "wallpaper committed");
            surface.drawn = Some(key);
        }
    }

    fn surface_of(&mut self, wl: &wl_surface::WlSurface) -> Option<&mut Surface> {
        self.surfaces
            .iter_mut()
            .find(|s| s.layer.wl_surface() == wl)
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

    registry_handlers![OutputState];
}

delegate_registry!(App);
delegate_dispatch2!(App);

#[cfg(test)]
mod tests {
    use super::physical;

    #[test]
    fn physical_rounds_half_away_from_zero() {
        assert_eq!(physical(1920, 120), 1920);
        assert_eq!(physical(1280, 180), 1920);
        assert_eq!(physical(1, 180), 2);
        assert_eq!(physical(1707, 180), 2561);
        assert_eq!(physical(0, 240), 0);
    }
}
