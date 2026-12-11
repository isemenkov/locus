//! Locus as the session on real hardware, started from a text console.
//!
//! - **Session**: libseat (seatd or logind) opens devices for us and tells
//!   us when the VT is switched away and back. Away: DRM devices pause,
//!   libinput suspends, held keys are dropped, no frame renders. Back:
//!   devices reactivate, connectors are rescanned (monitors may have
//!   changed meanwhile), every output redraws.
//! - **GPUs**: every DRM device udev reports becomes a [`Device`]. All
//!   drawing happens on the primary GPU (`LOCUS_DRM_DEVICE`, else the
//!   seat's boot GPU); outputs of another GPU get a copy of the frame.
//!   Losing a secondary GPU removes its outputs; losing the primary quits.
//! - **Outputs**: each connected connector gets a CRTC, a mode
//!   ([`pick_mode`](crate::outputs::pick_mode)) and a place
//!   ([`arrange`](crate::outputs::arrange)), and is drawn through Smithay's
//!   `DrmCompositor`, which puts the cursor on the cursor plane.
//! - **Frames**: one in flight per output, paced by vblank ([`Pacing`]).
//! - **Input**: libinput feeds the same entry points as winit.

mod device;
mod edid;
mod input;

use std::path::PathBuf;
use std::time::Instant;

use locus_config::Color;
use locus_core::{Logical, OutputId, Rect};
use locus_render::gles::{GbmBackend, GbmMultiRenderer, RenderCache};
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::{DrmNode, NodeType};
use smithay::backend::egl::context::ContextPriority;
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::element::RenderElementStates;
use smithay::backend::renderer::element::utils::select_dmabuf_feedback;
use smithay::backend::renderer::multigpu::GpuManager;
use smithay::backend::renderer::multigpu::gbm::GbmGlesBackend;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{self, UdevBackend, UdevEvent};
use smithay::desktop::utils::send_dmabuf_feedback_surface_tree;
use smithay::input::keyboard::LedState;
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::input::{self as libinput, Libinput};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::dmabuf::DmabufFeedback;
use tracing::{debug, error, info, warn};

use self::device::Device;
use super::{AnyBackend, Backend, Rendered, elements};
use crate::CompositorError;
use crate::capture::{Capture, CaptureDmabuf, CaptureError};
use crate::frame::{Frame, WindowPicture};
use crate::pacing::Pacing;
use crate::present::Presented;
use crate::state::LocusState;

const BACKEND: &str = "udev";

/// Overrides the primary GPU: a `/dev/dri/cardN` path.
const DRM_DEVICE: &str = "LOCUS_DRM_DEVICE";

pub(crate) struct Udev {
    session: LibSeatSession,
    libinput: Libinput,
    /// Keyboards whose LEDs follow the lock state.
    keyboards: Vec<libinput::Device>,
    /// The render node of the GPU everything is drawn on.
    primary: DrmNode,
    gpus: GpuManager<GbmBackend>,
    /// In the order udev reported them.
    devices: Vec<Device>,
    /// Shaders compiled on the primary GPU; each output's cache starts
    /// from it.
    cache: Option<RenderCache>,
    dmabuf: Option<DmabufFeedback>,
    capture_dmabuf: Option<CaptureDmabuf>,
    /// The formats the primary GPU's renderer imports.
    render_formats: Option<FormatSet>,
    /// GPUs present at startup, added once the compositor state exists.
    initial: Vec<(DrmNode, PathBuf)>,
}

fn backend_error(message: impl std::fmt::Display) -> CompositorError {
    CompositorError::Backend {
        backend: BACKEND,
        message: message.to_string(),
    }
}

fn event_loop_error(err: impl std::fmt::Display) -> CompositorError {
    CompositorError::EventLoop(err.to_string())
}

/// Takes the seat, finds the GPUs and registers the session, udev and
/// libinput sources. Devices are added by [`LocusState::udev_start`].
pub(crate) fn init(handle: &LoopHandle<'static, LocusState>) -> Result<Udev, CompositorError> {
    let (session, notifier) =
        LibSeatSession::new().map_err(|err| CompositorError::Session(err.to_string()))?;
    let seat = session.seat();
    let primary = primary_gpu(&seat)?;
    info!(seat, gpu = ?primary.dev_path(), "session started");
    let gpus = GpuManager::new(GbmGlesBackend::with_context_priority(ContextPriority::High))
        .map_err(backend_error)?;
    let monitor = UdevBackend::new(&seat).map_err(backend_error)?;
    let initial = monitor
        .device_list()
        .filter_map(|(id, path)| Some((DrmNode::from_dev_id(id).ok()?, path.to_owned())))
        .collect();
    handle
        .insert_source(monitor, |event, (), state| state.udev_event(event))
        .map_err(event_loop_error)?;
    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput
        .udev_assign_seat(&seat)
        .map_err(|()| backend_error(format!("libinput cannot use seat {seat}")))?;
    handle
        .insert_source(
            LibinputInputBackend::new(libinput.clone()),
            |event, (), state| state.libinput_event(event),
        )
        .map_err(event_loop_error)?;
    handle
        .insert_source(notifier, |event, (), state| state.session_event(event))
        .map_err(event_loop_error)?;
    Ok(Udev {
        session,
        libinput,
        keyboards: Vec::new(),
        primary,
        gpus,
        devices: Vec::new(),
        cache: None,
        dmabuf: None,
        capture_dmabuf: None,
        render_formats: None,
        initial,
    })
}

/// The render node of `LOCUS_DRM_DEVICE`, else of the seat's boot GPU,
/// else of the first GPU.
fn primary_gpu(seat: &str) -> Result<DrmNode, CompositorError> {
    let path = match std::env::var_os(DRM_DEVICE) {
        Some(path) => Some(PathBuf::from(path)),
        None => udev::primary_gpu(seat)
            .ok()
            .flatten()
            .or_else(|| udev::all_gpus(seat).ok()?.into_iter().next()),
    };
    let path = path.ok_or_else(|| backend_error(format!("no GPU found on seat {seat}")))?;
    let node = DrmNode::from_path(&path)
        .map_err(|err| backend_error(format!("{}: {err}", path.display())))?;
    Ok(node
        .node_with_type(NodeType::Render)
        .and_then(Result::ok)
        .unwrap_or(node))
}

impl Udev {
    /// The device and surface index showing `id`.
    fn locate(&self, id: OutputId) -> Option<(usize, usize)> {
        self.devices.iter().enumerate().find_map(|(d, device)| {
            let s = device.surfaces.iter().position(|s| s.id == id)?;
            Some((d, s))
        })
    }

    fn renderer_error(name: &str, err: impl std::fmt::Display) -> CompositorError {
        CompositorError::Renderer {
            output: name.to_owned(),
            message: err.to_string(),
        }
    }
}

impl Backend for Udev {
    fn kind(&self) -> &'static str {
        BACKEND
    }

    /// Composites on the primary GPU (copied to the output's GPU when
    /// that is another one) and queues the frame for the next vblank. A
    /// frame without damage queues nothing. Every surface drawn is sent
    /// the output's scan-out feedback when its element could reach a
    /// plane, the render feedback otherwise.
    fn render(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
    ) -> Result<Rendered, CompositorError> {
        let Some((d, s)) = self.locate(id) else {
            return Ok(Rendered::NOTHING);
        };
        if !self.session.is_active() {
            return Ok(Rendered::NOTHING);
        }
        let device = &mut self.devices[d];
        let render_node = device.render_node;
        let surface = &mut device.surfaces[s];
        let scale = output.current_scale().fractional_scale();
        let mut renderer: GbmMultiRenderer<'_, '_> = if render_node == self.primary {
            self.gpus.single_renderer(&render_node)
        } else {
            self.gpus
                .renderer(&self.primary, &render_node, surface.output.format())
        }
        .map_err(|err| Self::renderer_error(&surface.name, err))?;
        let started = Instant::now();
        let elements = elements::elements(&mut renderer, &mut surface.cache, frame, rect, scale);
        let built = started.elapsed();
        let result = surface
            .output
            .render_frame(
                &mut renderer,
                &elements,
                elements::color(background),
                FrameFlags::DEFAULT,
            )
            .map_err(|err| Self::renderer_error(&surface.name, err))?;
        let empty = result.is_empty;
        if let Some(feedback) = &surface.feedback {
            send_feedback(output, frame, &result.states, feedback);
        }
        surface.cache.sweep();
        if !empty {
            surface
                .output
                .queue_frame(())
                .map_err(|err| Self::renderer_error(&surface.name, err))?;
            surface.pacing.queued();
        }
        Ok(Rendered {
            damaged: !empty,
            damage: None,
            elements: built,
        })
    }

    fn hold(&mut self, id: OutputId, presented: Presented) -> Option<Presented> {
        let Some((d, s)) = self.locate(id) else {
            return Some(presented);
        };
        let surface = &mut self.devices[d].surfaces[s];
        if surface.pacing == Pacing::Paused {
            presented.drop_frame();
            return None;
        }
        if let Some(stale) = surface.held.hold(presented) {
            stale.drop_frame();
        }
        None
    }

    fn schedule_frame(&mut self, id: OutputId) -> bool {
        match self.locate(id) {
            Some((d, s)) => self.devices[d].surfaces[s].pacing.schedule(),
            None => true,
        }
    }

    fn output_removed(&mut self, id: OutputId) {
        if let Some((d, s)) = self.locate(id) {
            let mut surface = self.devices[d].surfaces.remove(s);
            if let Some(held) = surface.held.pause() {
                held.drop_frame();
            }
        }
    }

    fn switches_vt(&self) -> bool {
        true
    }

    /// Off: the CRTC is cleared (DPMS off) and nothing renders until on,
    /// which resets the CRTC state so the next frame lights it again.
    fn set_power(&mut self, id: OutputId, on: bool) {
        let Some((d, s)) = self.locate(id) else {
            return;
        };
        let surface = &mut self.devices[d].surfaces[s];
        if on {
            if let Err(err) = surface.output.with_compositor(DrmCompositor::reset_state) {
                warn!(output = surface.name, %err, "output not powered on");
            }
            surface.output.reset_buffers();
            surface.pacing.resume();
        } else {
            if let Some(held) = surface.held.pause() {
                held.drop_frame();
            }
            surface.pacing.pause();
            if let Err(err) = surface.output.with_compositor(DrmCompositor::clear) {
                warn!(output = surface.name, %err, "output not powered off");
            }
        }
    }

    fn change_vt(&mut self, vt: i32) {
        info!(vt, "switching VT");
        if let Err(err) = self.session.change_vt(vt) {
            warn!(%err, vt, "VT switch failed");
        }
    }

    fn set_leds(&mut self, leds: LedState) {
        for keyboard in &mut self.keyboards {
            keyboard.led_update(leds.into());
        }
    }

    fn take_dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        self.dmabuf.take()
    }

    /// Captures render offscreen on the primary GPU, whichever GPU shows
    /// the output.
    fn capture(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        let Some((d, s)) = self.locate(id) else {
            return Err(CaptureError::Unsupported);
        };
        if !self.session.is_active() {
            return Err(CaptureError::Unsupported);
        }
        let surface = &mut self.devices[d].surfaces[s];
        let mut renderer = self
            .gpus
            .single_renderer(&self.primary)
            .map_err(|err| CaptureError::Renderer(err.to_string()))?;
        elements::capture(
            &mut renderer,
            &mut surface.cache,
            frame,
            output,
            rect,
            background,
            capture,
        )
    }

    fn capture_window(
        &mut self,
        background: Color,
        picture: &WindowPicture,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        let mut renderer = self
            .gpus
            .single_renderer(&self.primary)
            .map_err(|err| CaptureError::Renderer(err.to_string()))?;
        elements::capture_window(&mut renderer, picture, background, capture)
    }

    fn capture_dmabuf_format(&self) -> Option<Fourcc> {
        Some(elements::CAPTURE_FORMAT)
    }

    fn capture_dmabuf(&self) -> Option<&CaptureDmabuf> {
        self.capture_dmabuf.as_ref()
    }

    fn can_capture(&self) -> bool {
        self.session.is_active()
    }

    fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self.gpus.single_renderer(&self.primary) {
            Ok(mut renderer) => renderer
                .import_dmabuf(dmabuf, None)
                .inspect_err(|err| debug!(%err, "dmabuf import"))
                .is_ok(),
            Err(err) => {
                debug!(%err, "no primary renderer for a dmabuf import");
                false
            }
        }
    }
}

/// Sends each surface the frame drew its dmabuf feedback: scan-out
/// preferred when its element went to (or failed for) a plane.
fn send_feedback(
    output: &Output,
    frame: &Frame,
    states: &RenderElementStates,
    feedback: &device::SurfaceFeedback,
) {
    let select = |surface: &WlSurface, _: &_| {
        select_dmabuf_feedback(surface, states, &feedback.render, &feedback.scanout)
    };
    for root in frame.roots() {
        send_dmabuf_feedback_surface_tree(&root, output, |_, _| Some(output.clone()), select);
    }
}

impl AnyBackend {
    pub(crate) fn udev(&mut self) -> Option<&mut Udev> {
        match self {
            Self::Udev(udev) => Some(udev),
            Self::Headless(_) => None,
            #[cfg(feature = "winit")]
            Self::Winit(_) => None,
        }
    }
}

impl LocusState {
    /// Adds the GPUs present at startup and advertises dmabuf once the
    /// primary one is up.
    pub(crate) fn udev_start(&mut self) {
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let primary = udev.primary;
        for (node, path) in std::mem::take(&mut udev.initial) {
            self.udev_device_added(node, &path);
        }
        if self.backend.udev().is_some_and(|udev| udev.cache.is_none()) {
            error!(
                code = "backend",
                gpu = ?primary.dev_path(),
                "the primary GPU did not come up; nothing can be drawn"
            );
        }
        self.advertise_dmabuf();
    }

    /// Exports this session to the D-Bus activation environment, so
    /// portals started by D-Bus find it.
    pub(crate) fn udev_activation_environment(&mut self) {
        if self.backend.udev().is_none() {
            return;
        }
        let session = crate::spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: self.x_display(),
            activation: None,
        };
        if let Some(child) = crate::spawn::update_activation_environment(session) {
            self.children.push(child);
        }
    }

    fn udev_event(&mut self, event: UdevEvent) {
        match event {
            UdevEvent::Added { device_id, path } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id) {
                    self.udev_device_added(node, &path);
                    self.advertise_dmabuf();
                }
            }
            UdevEvent::Changed { device_id } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id) {
                    self.udev_device_changed(node);
                }
            }
            UdevEvent::Removed { device_id } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id) {
                    self.udev_device_removed(node);
                }
            }
        }
    }

    fn session_event(&mut self, event: SessionEvent) {
        let Some(udev) = self.backend.udev() else {
            return;
        };
        match event {
            SessionEvent::PauseSession => {
                info!("session paused");
                udev.libinput.suspend();
                for device in &mut udev.devices {
                    device.drm.pause();
                    for surface in &mut device.surfaces {
                        surface.pacing.pause();
                        if let Some(held) = surface.held.pause() {
                            held.drop_frame();
                        }
                    }
                }
                self.release_held_keys();
            }
            SessionEvent::ActivateSession => {
                info!("session resumed");
                if udev.libinput.resume().is_err() {
                    warn!("libinput did not resume");
                }
                for device in &mut udev.devices {
                    if let Err(err) = device.drm.activate(false) {
                        warn!(%err, device = ?device.node.dev_path(), "DRM device not reactivated");
                    }
                    for surface in &mut device.surfaces {
                        surface.output.reset_buffers();
                        surface.pacing.resume();
                    }
                }
                let nodes: Vec<DrmNode> = udev.devices.iter().map(|d| d.node).collect();
                for node in nodes {
                    self.udev_device_changed(node);
                }
                self.image_copy.all_changed();
                self.schedule_all_frames();
            }
        }
    }
}
