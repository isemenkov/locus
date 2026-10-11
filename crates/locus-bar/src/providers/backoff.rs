//! Restart delays: 1 s doubling to 30 s, back to 1 s after a run that
//! lasted 60 s.

use std::time::Duration;

pub const FIRST: Duration = Duration::from_secs(1);
pub const LAST: Duration = Duration::from_secs(30);
/// A run this long counts as healthy and resets the delay.
pub const HEALTHY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    next: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self { next: FIRST }
    }
}

impl Backoff {
    /// The delay before restarting something that ran for `alive`.
    pub fn delay(&mut self, alive: Duration) -> Duration {
        if alive >= HEALTHY {
            self.next = FIRST;
        }
        let delay = self.next;
        self.next = (self.next * 2).min(LAST);
        delay
    }

    /// Forgets past failures.
    pub fn reset(&mut self) {
        self.next = FIRST;
    }
}
