use std::path::Path;

use locus_core::OutputId;
use locus_render::gles::RenderCache;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmEvent, DrmEventMetadata, DrmEventTime, DrmNode, NodeType, Planes,
};
use smithay::backend::renderer::ImportDma;
use smithay::backend::session::Session;
use smithay::output::Mode;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::drm::control::{self, Device as _, ModeTypeFlags, connector, crtc};
use smithay::reexports::rustix::fs::OFlags;
use smithay::utils::DeviceFd;
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::{Clock, Monotonic, Time};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};
use tracing::{error, info, info_span, warn};

use super::{BACKEND, edid};
use crate::OutputSpec;
use crate::outputs::{self, ModeInfo, Placement};
use crate::pacing::{Held, Pacing};
use crate::present::Presented;
use crate::state::LocusState;

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type Manager = DrmOutputManager<Allocator, Exporter, (), DrmDeviceFd>;
type Surface = DrmOutput<Allocator, Exporter, (), DrmDeviceFd>;

/// Scan-out formats tried in order; the renderer draws in the first the
/// primary plane takes.
const FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Xrgb8888];

/// One GPU with display connectors.
pub(super) struct Device {
    /// The primary (`cardN`) node udev named.
    pub(super) node: DrmNode,
    pub(super) render_node: DrmNode,
    pub(super) drm: Manager,
    token: RegistrationToken,
    /// Lit connectors, in connector order.
    pub(super) surfaces: Vec<OutputSurface>,
}

/// One lit connector.
pub(super) struct OutputSurface {
    pub(super) id: OutputId,
    pub(super) name: String,
    connector: connector::Handle,
    /// Index among the device's connectors.
    order: usize,
    crtc: crtc::Handle,
    pub(super) output: Surface,
    pub(super) pacing: Pacing,
    /// What the frame queued for the next vblank owes its clients.
    pub(super) held: Held<Presented>,
    /// Render and scan-out feedback for surfaces drawn here.
    pub(super) feedback: Option<SurfaceFeedback>,
    pub(super) cache: RenderCache,
    configured_position: Option<(i32, i32)>,
}

/// Per-surface `zwp_linux_dmabuf_v1` feedback of one output: formats the
/// renderer imports, and the same with the output's planes preferred for
/// surfaces that could be scanned out.
pub(super) struct SurfaceFeedback {
    pub(super) render: DmabufFeedback,
    pub(super) scanout: DmabufFeedback,
}

/// The feedback for surfaces on an output of `device` whose CRTC has
/// `planes`: the primary GPU's formats, plus a scan-out tranche of the
/// formats both the renderer and the primary or an overlay plane take.
fn surface_feedback(
    primary: DrmNode,
    render_formats: &FormatSet,
    device: DrmNode,
    planes: &Planes,
) -> Option<SurfaceFeedback> {
    let plane_formats: FormatSet = planes
        .primary
        .iter()
        .chain(&planes.overlay)
        .flat_map(|plane| plane.formats.iter().copied())
        .collect();
    let scanout_formats: Vec<_> = plane_formats
        .intersection(render_formats)
        .copied()
        .collect();
    let render = DmabufFeedbackBuilder::new(primary.dev_id(), render_formats.clone())
        .build()
        .inspect_err(|err| warn!(%err, "surface dmabuf feedback"))
        .ok()?;
    let scanout = DmabufFeedbackBuilder::new(primary.dev_id(), render_formats.clone())
        .add_preference_tranche(
            device.dev_id(),
            Some(TrancheFlags::Scanout),
            scanout_formats,
        )
        .build()
        .inspect_err(|err| warn!(%err, "scan-out dmabuf feedback"))
        .ok()?;
    Some(SurfaceFeedback { render, scanout })
}

/// How a plugged connector will be lit.
struct Lit {
    spec: OutputSpec,
    mode: control::Mode,
    crtc: crtc::Handle,
    configured_position: Option<(i32, i32)>,
}

/// A connector that has a monitor and is not lit yet.
struct Plugged {
    info: connector::Info,
    name: String,
    order: usize,
}

/// `eDP-1`, `DP-2`, `HDMI-A-1`: stable across boots, so configs and rules
/// can name them.
fn connector_name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

impl LocusState {
    /// Opens the GPU at `path` through the session and lights its
    /// connected connectors. Failures are logged; the GPU stays unused.
    pub(super) fn udev_device_added(&mut self, node: DrmNode, path: &Path) {
        let _span = info_span!("gpu", path = %path.display()).entered();
        let Some(udev) = self.backend.udev() else {
            return;
        };
        if udev.devices.iter().any(|d| d.node == node) {
            return;
        }
        let fd = match udev.session.open(
            path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        ) {
            Ok(fd) => DrmDeviceFd::new(DeviceFd::from(fd)),
            Err(err) => {
                error!(code = "backend", backend = BACKEND, %err, "cannot open the GPU");
                return;
            }
        };
        let (drm, notifier) = match DrmDevice::new(fd.clone(), true) {
            Ok(device) => device,
            Err(err) => {
                error!(code = "backend", backend = BACKEND, %err, "DRM device unusable");
                return;
            }
        };
        let gbm = match GbmDevice::new(fd) {
            Ok(gbm) => gbm,
            Err(err) => {
                error!(code = "backend", backend = BACKEND, %err, "GBM device unusable");
                return;
            }
        };
        let render_node = node
            .node_with_type(NodeType::Render)
            .and_then(Result::ok)
            .unwrap_or(node);
        if let Err(err) = udev.gpus.as_mut().add_node(render_node, gbm.clone()) {
            error!(code = "backend", backend = BACKEND, %err, "no EGL on the GPU");
            return;
        }
        let primary = render_node == udev.primary;
        let formats = match udev.gpus.single_renderer(&render_node) {
            Ok(mut renderer) => {
                if primary {
                    udev.render_formats = Some(renderer.dmabuf_formats());
                    match RenderCache::new(renderer.as_mut()) {
                        Ok(cache) => udev.cache = Some(cache),
                        Err(err) => error!(code = "shader", %err, "shaders on the primary GPU"),
                    }
                    udev.capture_dmabuf =
                        super::elements::capture_dmabuf(render_node.dev_id(), renderer.as_mut());
                    udev.dmabuf =
                        DmabufFeedbackBuilder::new(render_node.dev_id(), renderer.dmabuf_formats())
                            .build()
                            .inspect_err(|err| warn!(%err, "dmabuf feedback"))
                            .ok();
                }
                renderer
                    .as_mut()
                    .egl_context()
                    .dmabuf_render_formats()
                    .clone()
            }
            Err(err) => {
                error!(code = "backend", backend = BACKEND, %err, "no renderer on the GPU");
                udev.gpus.as_mut().remove_node(&render_node);
                return;
            }
        };
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
        );
        let exporter = GbmFramebufferExporter::new(gbm.clone(), Some(render_node));
        let drm = DrmOutputManager::new(drm, allocator, exporter, Some(gbm), FORMATS, formats);
        let token = match self
            .handle
            .insert_source(notifier, move |event, metadata, state| match event {
                DrmEvent::VBlank(crtc) => state.udev_vblank(node, crtc, metadata.take()),
                DrmEvent::Error(err) => warn!(%err, "DRM event"),
            }) {
            Ok(token) => token,
            Err(err) => {
                error!(code = "event_loop", %err, "DRM events not watched");
                if let Some(udev) = self.backend.udev() {
                    udev.gpus.as_mut().remove_node(&render_node);
                }
                return;
            }
        };
        info!(primary, render = ?render_node.dev_path(), "GPU added");
        if let Some(udev) = self.backend.udev() {
            udev.devices.push(Device {
                node,
                render_node,
                drm,
                token,
                surfaces: Vec::new(),
            });
        }
        self.udev_device_changed(node);
    }

    /// Rescans the connectors of `node`: unplugged ones go dark and their
    /// outputs are removed, plugged ones are lit.
    pub(super) fn udev_device_changed(&mut self, node: DrmNode) {
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let Some(device) = udev.devices.iter().find(|d| d.node == node) else {
            return;
        };
        let drm = device.drm.device();
        let resources = match drm.resource_handles() {
            Ok(resources) => resources,
            Err(err) => {
                warn!(%err, "connectors not readable");
                return;
            }
        };
        let mut connected = Vec::new();
        for (order, &handle) in resources.connectors().iter().enumerate() {
            match drm.get_connector(handle, true) {
                Ok(info) if info.state() == connector::State::Connected => {
                    connected.push((order, info));
                }
                Ok(_) => {}
                Err(err) => warn!(%err, "connector not readable"),
            }
        }
        let gone: Vec<OutputId> = device
            .surfaces
            .iter()
            .filter(|s| {
                !connected
                    .iter()
                    .any(|(_, info)| info.handle() == s.connector)
            })
            .map(|s| s.id)
            .collect();
        let plugged: Vec<Plugged> = connected
            .into_iter()
            .filter(|(_, info)| !device.surfaces.iter().any(|s| s.connector == info.handle()))
            .map(|(order, info)| Plugged {
                name: connector_name(&info),
                info,
                order,
            })
            .collect();
        for id in gone {
            self.remove_output(id);
        }
        for plugged in plugged {
            self.udev_connect(node, plugged);
        }
        self.udev_arrange();
    }

    /// Lights `plugged`: picks its CRTC and mode, adds the output, and
    /// hands it to a `DrmCompositor`.
    fn udev_connect(&mut self, node: DrmNode, plugged: Plugged) {
        let _span = info_span!("connector", name = plugged.name).entered();
        let Some(lit) = self.udev_plan(node, &plugged) else {
            return;
        };
        let Some(id) = self.add_output(&lit.spec) else {
            return;
        };
        let Some(output) = self
            .outputs
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.output.clone())
        else {
            return;
        };
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let Some(cache) = udev.cache.as_ref().map(RenderCache::fresh) else {
            warn!("the primary GPU is not up; the output stays dark");
            self.remove_output(id);
            return;
        };
        let Some(device) = udev.devices.iter_mut().find(|d| d.node == node) else {
            return;
        };
        let connector = plugged.info.handle();
        let render_formats = udev.render_formats.clone();
        let primary = udev.primary;
        let initialized = match udev.gpus.single_renderer(&device.render_node) {
            Ok(mut renderer) => device
                .drm
                .initialize_output::<_, super::elements::OutputElement<_>>(
                    lit.crtc,
                    lit.mode,
                    &[connector],
                    &output,
                    None,
                    &mut renderer,
                    &DrmOutputRenderElements::default(),
                )
                .map_err(|err| err.to_string()),
            Err(err) => Err(err.to_string()),
        };
        match initialized {
            Ok(surface) => {
                let planes = surface.with_compositor(|c| c.surface().planes().clone());
                let feedback = render_formats.as_ref().and_then(|formats| {
                    surface_feedback(primary, formats, device.render_node, &planes)
                });
                let at = device
                    .surfaces
                    .iter()
                    .position(|s| s.order > plugged.order)
                    .unwrap_or(device.surfaces.len());
                device.surfaces.insert(
                    at,
                    OutputSurface {
                        id,
                        name: plugged.name,
                        connector,
                        order: plugged.order,
                        crtc: lit.crtc,
                        output: surface,
                        pacing: Pacing::default(),
                        held: Held::default(),
                        feedback,
                        cache,
                        configured_position: lit.configured_position,
                    },
                );
                self.schedule_frame(id);
            }
            Err(err) => {
                error!(code = "backend", backend = BACKEND, err, "output not lit");
                self.remove_output(id);
            }
        }
    }

    /// The output `plugged` becomes: mode, CRTC, scale, place and what its
    /// EDID says. `None` when it stays dark.
    fn udev_plan(&mut self, node: DrmNode, plugged: &Plugged) -> Option<Lit> {
        let Plugged { info, name, .. } = plugged;
        let config = self.output_config(name).cloned();
        if config.as_ref().is_some_and(|c| !c.enabled) {
            info!("off by configuration");
            return None;
        }
        let device = self
            .backend
            .udev()?
            .devices
            .iter()
            .find(|d| d.node == node)?;
        let modes: Vec<ModeInfo> = info.modes().iter().map(mode_info).collect();
        let Some(index) =
            outputs::pick_mode(name, &modes, config.as_ref().and_then(|c| c.mode.as_ref()))
        else {
            warn!("connected but offers no modes");
            return None;
        };
        let mode = info.modes()[index];
        let Some(crtc) = free_crtc(device, info) else {
            warn!("no free CRTC for this connector; it stays dark");
            return None;
        };
        let mut physical = edid::physical(device.drm.device(), info);
        physical.refresh_mhz = Mode::from(mode).refresh;
        let pixels = (
            i32::try_from(modes[index].width).unwrap_or(i32::MAX),
            i32::try_from(modes[index].height).unwrap_or(i32::MAX),
        );
        physical.pixels = Some(pixels);
        let mut spec = OutputSpec {
            name: name.clone(),
            position: (0, 0),
            size: pixels,
            scale: 1.0,
            physical,
        };
        let OutputSpec { size, scale, .. } = self.resolved(&spec);
        let configured_position = config.as_ref().and_then(|c| c.position);
        let mut placements = self.udev_placements();
        placements.push(Placement {
            size,
            position: configured_position,
        });
        spec.position = outputs::arrange(&placements)
            .last()
            .copied()
            .unwrap_or((0, 0));
        info!(
            mode = format!(
                "{}x{}@{}",
                pixels.0,
                pixels.1,
                f64::from(spec.physical.refresh_mhz) / 1000.0
            ),
            scale,
            position = ?spec.position,
            make = spec.physical.make,
            model = spec.physical.model,
            serial = spec.physical.serial,
            "output connected"
        );
        Some(Lit {
            spec,
            mode,
            crtc,
            configured_position,
        })
    }

    /// Every lit output's placement, in device and connector order.
    fn udev_placements(&mut self) -> Vec<Placement> {
        self.udev_surfaces()
            .into_iter()
            .filter_map(|(id, position)| {
                let entry = self.outputs.iter().find(|entry| entry.id == id)?;
                Some(Placement {
                    size: self.resolved(&entry.spec).size,
                    position,
                })
            })
            .collect()
    }

    /// Every lit output with its configured position.
    fn udev_surfaces(&mut self) -> Vec<(OutputId, Option<(i32, i32)>)> {
        self.backend.udev().map_or_else(Vec::new, |udev| {
            udev.devices
                .iter()
                .flat_map(|d| &d.surfaces)
                .map(|s| (s.id, s.configured_position))
                .collect()
        })
    }

    /// Moves outputs whose place changed since a connector came or went, or
    /// an output got another scale.
    pub(crate) fn udev_arrange(&mut self) {
        let placements = self.udev_placements();
        let positions = outputs::arrange(&placements);
        let mut moved = Vec::new();
        for ((id, _), position) in self.udev_surfaces().into_iter().zip(positions) {
            if let Some(entry) = self.outputs.iter().find(|entry| entry.id == id)
                && entry.spec.position != position
            {
                let mut spec = entry.spec.clone();
                spec.position = position;
                moved.push((id, spec));
            }
        }
        for (id, spec) in moved {
            info!(output = spec.name, position = ?spec.position, "output moved");
            self.change_output(id, &spec);
        }
    }

    /// Removes every output of the GPU; losing the primary GPU quits.
    pub(super) fn udev_device_removed(&mut self, node: DrmNode) {
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let Some(index) = udev.devices.iter().position(|d| d.node == node) else {
            return;
        };
        let ids: Vec<OutputId> = udev.devices[index].surfaces.iter().map(|s| s.id).collect();
        for id in ids {
            self.remove_output(id);
        }
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let device = udev.devices.remove(index);
        udev.gpus.as_mut().remove_node(&device.render_node);
        let primary = device.render_node == udev.primary;
        self.handle.remove(device.token);
        if primary {
            error!(
                code = "backend",
                backend = BACKEND,
                "the primary GPU was removed; quitting"
            );
            self.running = false;
        } else {
            info!(device = ?node.dev_path(), "GPU removed");
        }
    }

    /// The flip queued on `crtc` is on screen: the frame's clients get
    /// their presentation feedback (with the flip's time, or now when the
    /// driver reports none), frame callbacks and cleared FIFO barriers,
    /// and a frame asked for meanwhile renders now.
    pub(super) fn udev_vblank(
        &mut self,
        node: DrmNode,
        crtc: crtc::Handle,
        metadata: Option<DrmEventMetadata>,
    ) {
        let elapsed = self.started.elapsed();
        let Some(udev) = self.backend.udev() else {
            return;
        };
        let Some(surface) = udev
            .devices
            .iter_mut()
            .filter(|d| d.node == node)
            .flat_map(|d| &mut d.surfaces)
            .find(|s| s.crtc == crtc)
        else {
            return;
        };
        if let Err(err) = surface.output.frame_submitted() {
            warn!(output = surface.name, %err, "frame submission");
        }
        let cleared = surface.held.vblank().map(|presented| {
            let (time, flags) = flip_time(metadata.as_ref());
            let sequence = metadata.map_or(0, |m| u64::from(m.sequence));
            presented.present(time, sequence, flags, elapsed)
        });
        let id = surface.id;
        if surface.pacing.vblank() {
            self.frame_ready(id);
        }
        self.blockers_cleared(cleared.unwrap_or_default());
    }
}

/// When a flip happened: the driver's monotonic timestamp with the
/// hardware flags, else now without `HW_CLOCK` (some drivers report zero
/// or realtime stamps).
fn flip_time(metadata: Option<&DrmEventMetadata>) -> (Time<Monotonic>, Kind) {
    match metadata.map(|m| m.time) {
        Some(DrmEventTime::Monotonic(time)) if !time.is_zero() => (
            Time::from(time),
            Kind::Vsync | Kind::HwClock | Kind::HwCompletion,
        ),
        _ => (
            Clock::<Monotonic>::new().now(),
            Kind::Vsync | Kind::HwCompletion,
        ),
    }
}

fn mode_info(mode: &control::Mode) -> ModeInfo {
    let (w, h) = mode.size();
    ModeInfo {
        width: u32::from(w),
        height: u32::from(h),
        refresh_mhz: u32::try_from(Mode::from(*mode).refresh).unwrap_or(0),
        preferred: mode.mode_type().contains(ModeTypeFlags::PREFERRED),
    }
}

/// The first CRTC an encoder of `info` can drive that no lit output of
/// `device` uses.
fn free_crtc(device: &Device, info: &connector::Info) -> Option<crtc::Handle> {
    let drm = device.drm.device();
    let resources = drm.resource_handles().ok()?;
    info.encoders()
        .iter()
        .filter_map(|&encoder| drm.get_encoder(encoder).ok())
        .flat_map(|encoder| resources.filter_crtcs(encoder.possible_crtcs()))
        .find(|crtc| !device.surfaces.iter().any(|s| s.crtc == *crtc))
}
