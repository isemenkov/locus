//! The lock icon's pulse on each key and the field's shake on a failed
//! attempt, as functions of time.

use std::time::{Duration, Instant};

pub const PULSE: Duration = Duration::from_millis(160);
pub const SHAKE: Duration = Duration::from_millis(300);

/// Logical pixels the field moves at most while shaking.
const SHAKE_AMPLITUDE: f32 = 10.0;
/// Half swings in one shake.
const SHAKE_SWINGS: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Anim {
    pulse: Option<Instant>,
    shake: Option<Instant>,
}

impl Anim {
    pub fn pulse(&mut self, now: Instant) {
        self.pulse = Some(now);
    }

    pub fn shake(&mut self, now: Instant) {
        self.shake = Some(now);
    }

    /// `0` at rest, rising to `1` halfway through a pulse and back.
    #[must_use]
    pub fn pulse_at(&self, now: Instant) -> f32 {
        progress(self.pulse, PULSE, now).map_or(0.0, |t| (t * std::f32::consts::PI).sin())
    }

    /// The field's horizontal offset, logical pixels, fading out.
    #[must_use]
    pub fn shake_at(&self, now: Instant) -> f32 {
        progress(self.shake, SHAKE, now).map_or(0.0, |t| {
            SHAKE_AMPLITUDE * (1.0 - t) * (t * SHAKE_SWINGS * std::f32::consts::PI).sin()
        })
    }

    /// Whether something still moves at `now`.
    #[must_use]
    pub fn running(&self, now: Instant) -> bool {
        progress(self.pulse, PULSE, now).is_some() || progress(self.shake, SHAKE, now).is_some()
    }
}

/// `0..1` through an animation started at `start`; `None` outside it.
fn progress(start: Option<Instant>, length: Duration, now: Instant) -> Option<f32> {
    let elapsed = now.checked_duration_since(start?)?;
    (elapsed < length).then(|| elapsed.as_secs_f32() / length.as_secs_f32())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_and_shake_run_for_their_length_then_rest() {
        let t0 = Instant::now();
        let mut anim = Anim::default();
        assert!(!anim.running(t0));
        assert!(anim.pulse_at(t0).abs() < f32::EPSILON);
        anim.pulse(t0);
        assert!(anim.running(t0));
        assert!(anim.pulse_at(t0 + PULSE / 2) > 0.99);
        assert!(!anim.running(t0 + PULSE));
        assert!(anim.pulse_at(t0 + PULSE).abs() < f32::EPSILON);
        anim.shake(t0);
        assert!(anim.shake_at(t0 + SHAKE / 12).abs() > 1.0);
        assert!(anim.running(t0 + SHAKE / 2));
        assert!(anim.shake_at(t0 + SHAKE).abs() < f32::EPSILON);
        assert!(!anim.running(t0 + SHAKE));
    }
}
