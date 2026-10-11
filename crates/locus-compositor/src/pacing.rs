#![cfg_attr(
    not(feature = "udev"),
    allow(dead_code, reason = "only the udev backend paces frames by vblank")
)]

/// One output's frames on a display that flips at vblank: at most one
/// frame in flight, a redraw asked for meanwhile waits for its vblank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pacing {
    /// Nothing queued: a frame can render now.
    #[default]
    Idle,
    /// A frame waits for its vblank; `redraw` once another was asked for.
    Pending { redraw: bool },
    /// The session is away: nothing renders, nothing waits.
    Paused,
}

impl Pacing {
    /// Asks for a frame; `true` when it can render now.
    pub(crate) fn schedule(&mut self) -> bool {
        match self {
            Self::Idle => true,
            Self::Pending { redraw } => {
                *redraw = true;
                false
            }
            Self::Paused => false,
        }
    }

    /// A rendered frame was queued for the next vblank.
    pub(crate) fn queued(&mut self) {
        if *self != Self::Paused {
            *self = Self::Pending { redraw: false };
        }
    }

    /// The queued frame is on screen; `true` when a redraw waited for it.
    pub(crate) fn vblank(&mut self) -> bool {
        match *self {
            Self::Pending { redraw } => {
                *self = Self::Idle;
                redraw
            }
            Self::Idle | Self::Paused => false,
        }
    }

    /// The session went away: a pending flip never completes.
    pub(crate) fn pause(&mut self) {
        *self = Self::Paused;
    }

    /// The session is back; the caller schedules a frame.
    pub(crate) fn resume(&mut self) {
        *self = Self::Idle;
    }
}

/// The frame queued for the next vblank, with what it owes its clients
/// (presentation feedback, frame callbacks) until the flip completes.
#[derive(Debug)]
pub(crate) struct Held<T>(Option<T>);

impl<T> Default for Held<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Held<T> {
    /// Holds `frame` until its vblank; a frame still held is handed back.
    pub(crate) fn hold(&mut self, frame: T) -> Option<T> {
        self.0.replace(frame)
    }

    /// The flip completed: the held frame, once.
    pub(crate) fn vblank(&mut self) -> Option<T> {
        self.0.take()
    }

    /// The session went away: the held frame never reaches the screen.
    pub(crate) fn pause(&mut self) -> Option<T> {
        self.0.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_frames_wait_for_their_vblank() {
        let mut held = Held::default();
        assert_eq!(held.vblank(), None::<u32>);
        assert_eq!(held.hold(1), None);
        assert_eq!(held.vblank(), Some(1), "released at the vblank");
        assert_eq!(held.vblank(), None, "once");
        held.hold(2);
        assert_eq!(held.pause(), Some(2), "dropped on pause");
        assert_eq!(held.vblank(), None);
    }

    #[test]
    fn idle_renders_at_once() {
        let mut pacing = Pacing::default();
        assert!(pacing.schedule());
        assert!(pacing.schedule(), "nothing queued yet");
    }

    #[test]
    fn a_frame_in_flight_defers_the_next() {
        let mut pacing = Pacing::default();
        pacing.queued();
        assert!(!pacing.schedule());
        assert!(!pacing.schedule());
        assert!(pacing.vblank(), "the deferred frame renders at vblank");
        assert_eq!(pacing, Pacing::Idle);
    }

    #[test]
    fn a_vblank_without_a_request_goes_idle() {
        let mut pacing = Pacing::default();
        pacing.queued();
        assert!(!pacing.vblank());
        assert_eq!(pacing, Pacing::Idle);
        assert!(!pacing.vblank(), "a stray vblank does nothing");
    }

    #[test]
    fn pause_drops_the_pending_flip_and_resume_renders() {
        let mut pacing = Pacing::default();
        pacing.queued();
        pacing.schedule();
        pacing.pause();
        assert!(!pacing.schedule());
        pacing.queued();
        assert!(!pacing.vblank());
        assert_eq!(pacing, Pacing::Paused);
        pacing.resume();
        assert!(pacing.schedule());
    }
}
