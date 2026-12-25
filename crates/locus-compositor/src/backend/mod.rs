use std::time::Duration;

use locus_config::Color;
use locus_core::{Logical, OutputId, Rect};
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::input::keyboard::LedState;
use smithay::output::Output;
use smithay::wayland::dmabuf::DmabufFeedback;

use crate::CompositorError;
use crate::capture::{Capture, CaptureDmabuf, CaptureError};
use crate::frame::{Frame, WindowPicture};
use crate::present::Presented;

#[cfg(any(feature = "winit", feature = "udev"))]
pub(crate) mod elements;
pub(crate) mod headless;
#[cfg(feature = "udev")]
pub(crate) mod udev;
#[cfg(feature = "winit")]
pub(crate) mod winit;

/// What a render did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rendered {
    /// The frame differs from the one on screen.
    pub(crate) damaged: bool,
    /// Damaged area over output area, when the backend knows it.
    pub(crate) damage: Option<f64>,
    /// Time spent building render elements; zero when the backend has none.
    pub(crate) elements: Duration,
}

impl Rendered {
    pub(crate) const NOTHING: Self = Self {
        damaged: false,
        damage: Some(0.0),
        elements: Duration::ZERO,
    };

    /// From damage rectangles in an output of `width`×`height` pixels.
    #[cfg_attr(
        not(any(feature = "winit", feature = "test-support", test)),
        allow(dead_code, reason = "udev does not report damage")
    )]
    pub(crate) fn from_area(damaged: bool, area: f64, width: f64, height: f64) -> Self {
        let output = width * height;
        Self {
            damaged,
            damage: Some(if output > 0.0 {
                (area / output).clamp(0.0, 1.0)
            } else {
                0.0
            }),
            elements: Duration::ZERO,
        }
    }
}

/// What frame building and startup need from a backend. Input and output
/// changes reach [`LocusState`](crate::state::LocusState) through calloop
/// sources, not through this trait.
pub(crate) trait Backend {
    fn kind(&self) -> &'static str;

    /// `rect` is the output in global logical coordinates; `background`
    /// fills what no layer covers.
    fn render(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
    ) -> Result<Rendered, CompositorError>;

    /// A damaged frame was rendered on `id`: hands back what it owes its
    /// clients to be presented now, or keeps it until the frame is on
    /// screen (udev's vblank).
    fn hold(&mut self, _id: OutputId, presented: Presented) -> Option<Presented> {
        Some(presented)
    }

    /// Asks for a frame on `id`. `true`: render it at the end of this loop
    /// turn; `false`: the backend reports when it is ready.
    fn schedule_frame(&mut self, id: OutputId) -> bool;

    /// Whether VT switch keys go to [`Backend::change_vt`] instead of the
    /// client.
    fn switches_vt(&self) -> bool {
        false
    }

    fn change_vt(&mut self, _vt: i32) {}

    /// Lights the lock LEDs of the keyboards the backend owns.
    fn set_leds(&mut self, _leds: LedState) {}

    /// The `zwp_linux_dmabuf_v1` feedback to advertise, once the backend
    /// knows its GPU; handed out once.
    fn take_dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        None
    }

    /// Imports a client's dmabuf on the renderer; `false` when it cannot
    /// be drawn.
    fn import_dmabuf(&mut self, _dmabuf: &Dmabuf) -> bool {
        false
    }

    #[cfg_attr(
        not(any(feature = "udev", feature = "test-support")),
        allow(dead_code, reason = "only udev unplugs outputs")
    )]
    fn output_removed(&mut self, _id: OutputId) {}

    /// The mode, scale or place of `id` changed.
    fn output_changed(&mut self, _id: OutputId) {}

    /// Turns the display of `id` on or off.
    fn set_power(&mut self, _id: OutputId, _on: bool) {}

    /// Draws `frame` (what output `id` just showed) into a capture's
    /// buffer; the buffer holds it once the returned point is reached.
    fn capture(
        &mut self,
        _id: OutputId,
        _output: &Output,
        _rect: Rect<Logical>,
        _background: Color,
        _frame: &Frame,
        _capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        Err(CaptureError::Unsupported)
    }

    /// Draws `picture` over `background` into a capture's buffer, as
    /// [`Backend::capture`].
    fn capture_window(
        &mut self,
        _background: Color,
        _picture: &WindowPicture,
        _capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        Err(CaptureError::Unsupported)
    }

    /// The dmabuf format captures can be rendered into, with a GPU.
    fn capture_dmabuf_format(&self) -> Option<Fourcc> {
        None
    }

    /// The device and modifiers of that format, when the backend knows its
    /// render node.
    fn capture_dmabuf(&self) -> Option<&CaptureDmabuf> {
        None
    }

    /// Whether captures can be made now: not while the session's VT is in
    /// the background.
    fn can_capture(&self) -> bool {
        true
    }
}

pub(crate) enum AnyBackend {
    Headless(Box<headless::Headless>),
    #[cfg(feature = "winit")]
    Winit(Box<winit::Winit>),
    #[cfg(feature = "udev")]
    Udev(Box<udev::Udev>),
}

impl AnyBackend {
    fn inner(&mut self) -> &mut dyn Backend {
        match self {
            Self::Headless(backend) => backend.as_mut(),
            #[cfg(feature = "winit")]
            Self::Winit(backend) => backend.as_mut(),
            #[cfg(feature = "udev")]
            Self::Udev(backend) => backend.as_mut(),
        }
    }

    fn inner_ref(&self) -> &dyn Backend {
        match self {
            Self::Headless(backend) => backend.as_ref(),
            #[cfg(feature = "winit")]
            Self::Winit(backend) => backend.as_ref(),
            #[cfg(feature = "udev")]
            Self::Udev(backend) => backend.as_ref(),
        }
    }

    pub(crate) fn kind(&mut self) -> &'static str {
        self.inner().kind()
    }

    pub(crate) fn render(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
    ) -> Result<Rendered, CompositorError> {
        self.inner().render(id, output, rect, background, frame)
    }

    pub(crate) fn hold(&mut self, id: OutputId, presented: Presented) -> Option<Presented> {
        self.inner().hold(id, presented)
    }

    pub(crate) fn output_changed(&mut self, id: OutputId) {
        self.inner().output_changed(id);
    }

    pub(crate) fn set_power(&mut self, id: OutputId, on: bool) {
        self.inner().set_power(id, on);
    }

    pub(crate) fn capture(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        background: Color,
        frame: &Frame,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        self.inner()
            .capture(id, output, rect, background, frame, capture)
    }

    pub(crate) fn capture_window(
        &mut self,
        background: Color,
        picture: &WindowPicture,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        self.inner().capture_window(background, picture, capture)
    }

    pub(crate) fn capture_dmabuf_format(&mut self) -> Option<Fourcc> {
        self.inner().capture_dmabuf_format()
    }

    pub(crate) fn capture_dmabuf(&self) -> Option<&CaptureDmabuf> {
        self.inner_ref().capture_dmabuf()
    }

    pub(crate) fn can_capture(&self) -> bool {
        self.inner_ref().can_capture()
    }

    pub(crate) fn schedule_frame(&mut self, id: OutputId) -> bool {
        self.inner().schedule_frame(id)
    }

    pub(crate) fn switches_vt(&mut self) -> bool {
        self.inner().switches_vt()
    }

    pub(crate) fn change_vt(&mut self, vt: i32) {
        self.inner().change_vt(vt);
    }

    pub(crate) fn set_leds(&mut self, leds: LedState) {
        self.inner().set_leds(leds);
    }

    pub(crate) fn take_dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        self.inner().take_dmabuf_feedback()
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.inner().import_dmabuf(dmabuf)
    }

    #[cfg_attr(
        not(any(feature = "udev", feature = "test-support")),
        allow(dead_code, reason = "only udev unplugs outputs")
    )]
    pub(crate) fn output_removed(&mut self, id: OutputId) {
        self.inner().output_removed(id);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn headless_mut(&mut self) -> Option<&mut headless::Headless> {
        match self {
            Self::Headless(backend) => Some(backend.as_mut()),
            #[cfg(feature = "winit")]
            Self::Winit(_) => None,
            #[cfg(feature = "udev")]
            Self::Udev(_) => None,
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn headless(&self) -> Option<&headless::Headless> {
        match self {
            Self::Headless(backend) => Some(backend.as_ref()),
            #[cfg(feature = "winit")]
            Self::Winit(_) => None,
            #[cfg(feature = "udev")]
            Self::Udev(_) => None,
        }
    }
}
