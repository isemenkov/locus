//! What a rendered frame owes its clients: `wp_presentation` feedback,
//! frame callbacks, FIFO barriers and due commit timers. Collected from the
//! surfaces a frame drew; a frame with no damage discards the feedback and
//! sends the callbacks and clears the barriers at once.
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
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Clock, Monotonic, Time};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::presentation::Refresh;
use smithay::wayland::seat::WaylandFocus;

use crate::handlers::fifo::Barriers;

/// A frame's surfaces, their taken presentation feedback, and the output.
pub(crate) struct Presented {
    output: Output,
    windows: Vec<Window>,
    layers: Vec<LayerSurface>,
    /// Other surface trees drawn: layer popups, the cursor, a drag icon,
    /// a lock surface.
    surfaces: Vec<WlSurface>,
    feedback: OutputPresentationFeedback,
    /// Every surface the frame drew, subsurfaces and popups included.
    drawn: Vec<WlSurface>,
    barriers: Barriers,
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
        let mut roots: Vec<WlSurface> = windows
            .iter()
            .filter_map(|window| window.wl_surface().map(std::borrow::Cow::into_owned))
            .collect();
        roots.extend(layers.iter().map(|layer| layer.wl_surface().clone()));
        roots.extend(surfaces.iter().cloned());
        Self {
            output: output.clone(),
            windows,
            layers,
            surfaces,
            feedback,
            drawn: trees(&roots),
            barriers: Barriers::default(),
        }
    }

    /// Every surface the frame drew.
    pub(crate) fn drawn(&self) -> &[WlSurface] {
        &self.drawn
    }

    /// Takes the FIFO barriers of the surfaces drawn and of `dropped`, the
    /// ones the output's last frame drew and this one does not.
    pub(crate) fn take_barriers(&mut self, dropped: Vec<WlSurface>) {
        let mut surfaces = self.drawn.clone();
        surfaces.extend(dropped);
        self.barriers = Barriers::take(surfaces);
    }

    /// The frame is on screen since `time`: feedback presented, frame
    /// callbacks sent with `elapsed` (the compositor's clock), barriers
    /// signalled. Returns the clients whose held commits may apply.
    ///
    /// Commit timers clear up to the next presentation: one refresh after
    /// `time` on a vblank, `time` itself on backends without one, whose
    /// next frame can follow at once.
    #[must_use]
    pub(crate) fn present(
        mut self,
        time: Time<Monotonic>,
        sequence: u64,
        flags: Kind,
        elapsed: Duration,
    ) -> Vec<Client> {
        let interval = refresh_interval(&self.output);
        let refresh = interval.map_or(Refresh::Unknown, Refresh::fixed);
        self.feedback.presented(time, refresh, sequence, flags);
        self.send_frames(elapsed);
        let deadline = match interval {
            Some(interval) if flags.contains(Kind::Vsync) => time + interval,
            _ => time,
        };
        self.barriers.release(deadline)
    }

    /// Nothing changed on screen: feedback discarded, callbacks sent,
    /// barriers signalled.
    #[must_use]
    pub(crate) fn discard(mut self, elapsed: Duration) -> Vec<Client> {
        self.feedback.discarded();
        self.send_frames(elapsed);
        self.barriers.release(Clock::<Monotonic>::new().now())
    }

    /// The frame never reaches the screen (the session went away): the
    /// feedback is discarded and the callbacks and barriers stay with
    /// their surfaces for the next frame.
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only udev holds frames")
    )]
    pub(crate) fn drop_frame(mut self) {
        self.feedback.discarded();
        self.barriers.restore();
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

/// The output's refresh interval from its mode; `None` without one.
pub(crate) fn refresh_interval(output: &Output) -> Option<Duration> {
    output
        .current_mode()
        .and_then(|mode| u64::try_from(mode.refresh).ok())
        .filter(|&mhz| mhz > 0)
        .map(|mhz| Duration::from_nanos(1_000_000_000_000 / mhz))
}

/// Every surface in the trees of `roots` and of their popups.
fn trees(roots: &[WlSurface]) -> Vec<WlSurface> {
    let mut surfaces = Vec::new();
    let mut walk = |root: &WlSurface| {
        with_surface_tree_downward(
            root,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, _, ()| surfaces.push(surface.clone()),
            |_, _, ()| true,
        );
    };
    for root in roots {
        walk(root);
        for (popup, _) in PopupManager::popups_for_surface(root) {
            walk(popup.wl_surface());
        }
    }
    surfaces
}
