use std::time::Instant;

use locus_config::Color;
use locus_core::{Action, Logical, OutputId, Rect};
use locus_render::gles::RenderCache;
use locus_wm::Event;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::DrmNode;
use smithay::backend::egl::EGLDevice;
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, Event as _, InputEvent, KeyboardKeyEvent,
    PointerButtonEvent,
};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{DebugFlags, ImportDma, Renderer};
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::utils::Transform;
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};
use tracing::{debug, info, warn};

use super::{AnyBackend, Backend, Rendered, elements};
use crate::capture::{Capture, CaptureDmabuf, CaptureError};
use crate::frame::{Frame, WindowPicture};
use crate::pointer::{self, PointerInput};
use crate::state::LocusState;
use crate::{CompositorError, OutputSpec, convert};

const OUTPUT: &str = "winit";

/// Set to `1` to tint every damaged region, so redraws become visible.
const DEBUG_DAMAGE: &str = "LOCUS_DEBUG_DAMAGE";

/// A nested session in one window of the host compositor, drawn with GLES.
pub(crate) struct Winit {
    backend: WinitGraphicsBackend<GlesRenderer>,
    damage: Option<OutputDamageTracker>,
    cache: RenderCache,
    dmabuf: Option<DmabufFeedback>,
    capture_dmabuf: Option<CaptureDmabuf>,
}

fn backend_error(err: impl std::fmt::Display) -> CompositorError {
    CompositorError::Backend {
        backend: "winit",
        message: err.to_string(),
    }
}

fn renderer_error(err: impl std::fmt::Display) -> CompositorError {
    CompositorError::Renderer {
        output: OUTPUT.into(),
        message: err.to_string(),
    }
}

/// Opens the window and registers its event source; returns the backend
/// and the one output it shows.
pub(crate) fn init(
    handle: &LoopHandle<'static, LocusState>,
) -> Result<(Winit, OutputSpec), CompositorError> {
    let (mut backend, source) = winit::init::<GlesRenderer>().map_err(backend_error)?;
    let cache = RenderCache::new(backend.renderer())?;
    if std::env::var_os(DEBUG_DAMAGE).is_some_and(|v| v == "1") {
        info!("{DEBUG_DAMAGE}=1: damaged regions are tinted");
        backend.renderer().set_debug_flags(DebugFlags::TINT);
    }
    backend.window().set_cursor_visible(false);
    handle
        .insert_source(source, |event, (), state| state.winit_event(&event))
        .map_err(backend_error)?;
    let spec = spec(&backend);
    let node = render_node(&mut backend);
    let dmabuf = node.and_then(|node| dmabuf_feedback(node, backend.renderer()));
    let capture_dmabuf =
        node.and_then(|node| elements::capture_dmabuf(node.dev_id(), backend.renderer()));
    Ok((
        Winit {
            backend,
            damage: None,
            cache,
            dmabuf,
            capture_dmabuf,
        },
        spec,
    ))
}

/// The host GPU's render node, when EGL can name it.
fn render_node(backend: &mut WinitGraphicsBackend<GlesRenderer>) -> Option<DrmNode> {
    EGLDevice::device_for_display(backend.renderer().egl_context().display())
        .and_then(|device| device.try_get_render_node())
        .inspect_err(|err| info!(%err, "no render node for the host GPU; no dmabuf"))
        .ok()
        .flatten()
}

/// `node` and the formats our context imports.
fn dmabuf_feedback(node: DrmNode, renderer: &GlesRenderer) -> Option<DmabufFeedback> {
    DmabufFeedbackBuilder::new(node.dev_id(), renderer.dmabuf_formats())
        .build()
        .inspect_err(|err| warn!(%err, "dmabuf feedback"))
        .ok()
}

/// The window's size in logical pixels, with winit's scale factor rounded
/// to 1/120 as `wp_fractional_scale` would.
fn spec(backend: &WinitGraphicsBackend<GlesRenderer>) -> OutputSpec {
    let scale = (backend.scale_factor() * 120.0).round().max(1.0) / 120.0;
    let size = backend.window_size();
    OutputSpec {
        name: OUTPUT.into(),
        position: (0, 0),
        size: (
            convert::round(f64::from(size.w) / scale),
            convert::round(f64::from(size.h) / scale),
        ),
        scale,
        physical: crate::Physical::virtual_output(OUTPUT),
    }
}

impl LocusState {
    fn winit_event(&mut self, event: &WinitEvent) {
        match event {
            WinitEvent::Resized { .. } => {
                let AnyBackend::Winit(winit) = &self.backend else {
                    return;
                };
                let spec = spec(&winit.backend);
                if let Some(id) = self.output_named(OUTPUT).map(|o| o.id) {
                    self.change_output(id, &spec);
                }
            }
            WinitEvent::Input(InputEvent::Keyboard { event }) => {
                self.key(event.key_code(), event.state(), event.time_msec());
            }
            WinitEvent::Input(InputEvent::PointerMotionAbsolute { event }) => {
                let Some(entry) = self.output_named(OUTPUT) else {
                    return;
                };
                let size = entry.rect.size;
                let position = event.position_transformed(
                    (convert::round(size.width), convert::round(size.height)).into(),
                );
                let input = PointerInput::Motion {
                    output: entry.id,
                    position: locus_core::Point::new(position.x, position.y),
                };
                self.pointer_input(input, event.time_msec());
            }
            WinitEvent::Input(InputEvent::PointerButton { event }) => {
                let input = PointerInput::Button {
                    code: event.button_code(),
                    pressed: event.state() == ButtonState::Pressed,
                };
                self.pointer_input(input, event.time_msec());
            }
            WinitEvent::Input(InputEvent::PointerAxis { event }) => {
                self.pointer_input(pointer::axis(event), event.time_msec());
            }
            WinitEvent::Input(_) | WinitEvent::Focus(_) => {}
            WinitEvent::Redraw => self.frames_ready(),
            WinitEvent::CloseRequested => self.handle(Event::Action(Action::Quit)),
        }
    }
}

impl Backend for Winit {
    fn kind(&self) -> &'static str {
        OUTPUT
    }

    fn render(
        &mut self,
        _id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
    ) -> Result<Rendered, CompositorError> {
        let scale = output.current_scale().fractional_scale();
        let Some(mode) = output.current_mode() else {
            return Ok(Rendered::NOTHING);
        };
        // GL's framebuffer origin is bottom-left; flip here rather than
        // advertise a flipped `wl_output` transform to clients.
        let damage = self.damage.get_or_insert_with(|| {
            OutputDamageTracker::new(mode.size, scale, Transform::Flipped180)
        });
        let age = self.backend.buffer_age().unwrap_or(0);
        let (renderer, mut framebuffer) = self.backend.bind().map_err(renderer_error)?;
        let started = Instant::now();
        let drawn = elements::elements(renderer, &mut self.cache, frame, rect, scale);
        let built = started.elapsed();
        let result = damage
            .render_output(
                renderer,
                &mut framebuffer,
                age,
                &drawn,
                elements::color(background),
            )
            .map_err(|err| renderer_error(format!("{err:?}")))?;
        let damage = result.damage.cloned();
        drop(framebuffer);
        self.cache.sweep();
        self.backend
            .submit(damage.as_deref())
            .map_err(renderer_error)?;
        let area: i64 = damage
            .iter()
            .flatten()
            .map(|r| i64::from(r.size.w) * i64::from(r.size.h))
            .sum();
        #[allow(clippy::cast_precision_loss, reason = "pixel counts fit in f64")]
        Ok(Rendered {
            elements: built,
            ..Rendered::from_area(
                damage.is_some_and(|damage| !damage.is_empty()),
                area as f64,
                f64::from(mode.size.w),
                f64::from(mode.size.h),
            )
        })
    }

    /// The damage tracker is made for one size and scale.
    fn output_changed(&mut self, _id: OutputId) {
        self.damage = None;
    }

    fn schedule_frame(&mut self, _id: OutputId) -> bool {
        self.backend.window().request_redraw();
        false
    }

    fn take_dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        self.dmabuf.take()
    }

    fn capture(
        &mut self,
        _id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        let renderer = self.backend.renderer();
        elements::capture(
            renderer,
            &mut self.cache,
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
        elements::capture_window(self.backend.renderer(), picture, background, capture)
    }

    fn capture_dmabuf_format(&self) -> Option<Fourcc> {
        Some(elements::CAPTURE_FORMAT)
    }

    fn capture_dmabuf(&self) -> Option<&CaptureDmabuf> {
        self.capture_dmabuf.as_ref()
    }

    fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.backend
            .renderer()
            .import_dmabuf(dmabuf, None)
            .inspect_err(|err| debug!(%err, "dmabuf import"))
            .is_ok()
    }
}
