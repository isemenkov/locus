//! What a rendered frame owes its clients: `wp_presentation` feedback and
//! frame callbacks. Collected from the surfaces a frame drew; a frame with
//! no damage discards the feedback and sends the callbacks at once.
//! Backends without a vblank (headless, winit) present right after
//! rendering with no hardware flags; udev holds the frame until its vblank
//! and presents with the flip's timestamp.

use std::time::Duration;

use smithay::desktop::utils::{
    OutputPresentationFeedback, send_frames_surface_tree, take_presentation_feedback_surface_tree,
};
use smithay::desktop::{LayerSurface, PopupManager, Window};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Monotonic, Time};
use smithay::wayland::presentation::Refresh;

/// A frame's surfaces, their taken presentation feedback, and the output.
pub(crate) struct Presented {
    output: Output,
    windows: Vec<Window>,
    layers: Vec<LayerSurface>,
    /// Other surface trees drawn: layer popups, the cursor, a drag icon,
    /// a lock surface.
    surfaces: Vec<WlSurface>,
    feedback: OutputPresentationFeedback,
}

impl std::fmt::Debug for Presented {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presented")
            .field("output", &self.output.name())
            .field("windows", &self.windows.len())
            .field("layers", &self.layers.len())
            .field("surfaces", &self.surfaces.len())
            .finish_non_exhaustive()
    }
}

impl Presented {
    /// Takes the presentation feedback of everything drawn on `output`.
    pub(crate) fn collect(
        output: &Output,
        windows: Vec<Window>,
        layers: Vec<LayerSurface>,
        surfaces: Vec<WlSurface>,
    ) -> Self {
        let mut feedback = OutputPresentationFeedback::new(output);
        let on_output = |_: &WlSurface, _: &_| Some(output.clone());
        let flags = |_: &WlSurface, _: &_| Kind::empty();
        for window in &windows {
            window.take_presentation_feedback(&mut feedback, on_output, flags);
        }
        for layer in &layers {
            layer.take_presentation_feedback(&mut feedback, on_output, flags);
        }
        for surface in &surfaces {
            take_presentation_feedback_surface_tree(surface, &mut feedback, on_output, flags);
            for (popup, _) in PopupManager::popups_for_surface(surface) {
                take_presentation_feedback_surface_tree(
                    popup.wl_surface(),
                    &mut feedback,
                    on_output,
                    flags,
                );
            }
        }
        Self {
            output: output.clone(),
            windows,
            layers,
            surfaces,
            feedback,
        }
    }

    /// The frame is on screen since `time`: feedback presented, frame
    /// callbacks sent with `elapsed` (the compositor's clock).
    pub(crate) fn present(
        mut self,
        time: Time<Monotonic>,
        sequence: u64,
        flags: Kind,
        elapsed: Duration,
    ) {
        let refresh = refresh(&self.output);
        self.feedback.presented(time, refresh, sequence, flags);
        self.send_frames(elapsed);
    }

    /// Nothing changed on screen: feedback discarded, callbacks sent.
    pub(crate) fn discard(mut self, elapsed: Duration) {
        self.feedback.discarded();
        self.send_frames(elapsed);
    }

    /// The frame never reaches the screen (the session went away): the
    /// feedback is discarded and the callbacks stay with their surfaces
    /// for the next frame.
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only udev holds frames")
    )]
    pub(crate) fn drop_frame(mut self) {
        self.feedback.discarded();
    }

    fn send_frames(&self, elapsed: Duration) {
        let output = &self.output;
        let on_output = |_: &WlSurface, _: &_| Some(output.clone());
        for window in &self.windows {
            window.send_frame(output, elapsed, Some(Duration::ZERO), on_output);
        }
        for layer in &self.layers {
            layer.send_frame(output, elapsed, Some(Duration::ZERO), on_output);
        }
        for surface in &self.surfaces {
            send_frames_surface_tree(surface, output, elapsed, Some(Duration::ZERO), on_output);
        }
    }
}

/// The output's refresh interval from its mode; unknown (`0`) without one.
fn refresh(output: &Output) -> Refresh {
    output
        .current_mode()
        .and_then(|mode| u64::try_from(mode.refresh).ok())
        .filter(|&mhz| mhz > 0)
        .map_or(Refresh::Unknown, |mhz| {
            Refresh::fixed(Duration::from_nanos(1_000_000_000_000 / mhz))
        })
}
