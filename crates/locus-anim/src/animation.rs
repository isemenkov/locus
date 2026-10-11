use std::time::{Duration, Instant};

use locus_core::{Logical, Rect, Size};

use crate::{AnimationConfig, Easing};

/// A rect moving from `from` to `to` over `duration`, starting at `start`.
///
/// Endpoints are exact: [`current`](Self::current) returns `from`
/// bit-for-bit at or before `start` and `to` bit-for-bit once `duration`
/// has elapsed. A zero duration (a disabled [`AnimationConfig`]) is at `to`
/// for every `now`. Origin and size are interpolated independently; size is
/// clamped to `≥ 0`, which matters only for overshooting curves.
///
/// `from == to` is valid and finishes only after its duration.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    from: Rect<Logical>,
    to: Rect<Logical>,
    start: Instant,
    duration: Duration,
    curve: Easing,
}

impl Animation {
    #[must_use]
    pub fn new(
        from: Rect<Logical>,
        to: Rect<Logical>,
        start: Instant,
        duration: Duration,
        curve: Easing,
    ) -> Self {
        Self {
            from,
            to,
            start,
            duration,
            curve,
        }
    }

    /// Starts at `now` with the config's
    /// [`effective_duration`](AnimationConfig::effective_duration) and curve.
    #[must_use]
    pub fn start(
        config: &AnimationConfig,
        from: Rect<Logical>,
        to: Rect<Logical>,
        now: Instant,
    ) -> Self {
        Self::new(from, to, now, config.effective_duration(), config.curve)
    }

    /// The rect to draw at `now`.
    #[must_use]
    pub fn current(&self, now: Instant) -> Rect<Logical> {
        let t = self.linear(now);
        if t >= 1.0 {
            return self.to;
        }
        if t <= 0.0 {
            return self.from;
        }
        let rect = self.from.lerp(self.to, self.curve.apply(t));
        Rect::new(
            rect.origin,
            Size::new(rect.size.width.max(0.0), rect.size.height.max(0.0)),
        )
    }

    /// Eased progress at `now`: `0` at or before `start`, `1` once finished.
    /// For callers animating something other than the rect (scrim alpha,
    /// scratchpad slide progress). May leave `[0, 1]` mid-flight for an
    /// overshooting curve.
    #[must_use]
    pub fn progress(&self, now: Instant) -> f64 {
        self.curve.apply(self.linear(now))
    }

    #[must_use]
    pub fn is_finished(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }

    /// Redirects the animation to `to` without a jump: the new `from` is the
    /// rect drawn at `now`, the clock restarts at `now` and runs the full
    /// duration again with the same curve. Retargeting to the current `to`
    /// is a no-op, so a repeated request does not restart the motion.
    pub fn retarget(&mut self, to: Rect<Logical>, now: Instant) {
        if to == self.to {
            return;
        }
        self.from = self.current(now);
        self.start = now;
        self.to = to;
    }

    #[must_use]
    pub fn from(&self) -> Rect<Logical> {
        self.from
    }

    #[must_use]
    pub fn to(&self) -> Rect<Logical> {
        self.to
    }

    #[must_use]
    pub fn start_time(&self) -> Instant {
        self.start
    }

    #[must_use]
    pub fn duration(&self) -> Duration {
        self.duration
    }

    #[must_use]
    pub fn curve(&self) -> Easing {
        self.curve
    }

    fn linear(&self, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            1.0
        } else {
            elapsed.as_secs_f64() / self.duration.as_secs_f64()
        }
    }
}
