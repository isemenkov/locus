//! The last frames of each output, for `locusctl debug frames`.

use std::time::Duration;

use locus_core::OutputName;
use locus_ipc::{OutputFrameStats, Spread};

/// Frames kept per output: ten seconds at 60 Hz.
pub(crate) const FRAMES: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    /// Frame start to submission, on the loop thread.
    pub(crate) cpu: Duration,
    /// Damaged area over output area; `None` when the backend does not say.
    pub(crate) damage: Option<f64>,
    pub(crate) elements: usize,
}

/// A ring of the last [`FRAMES`] samples: allocated once, then
/// overwritten oldest first.
#[derive(Debug)]
pub(crate) struct FrameStats {
    samples: Vec<Sample>,
    next: usize,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            samples: Vec::with_capacity(FRAMES),
            next: 0,
        }
    }
}

impl FrameStats {
    pub(crate) fn push(&mut self, sample: Sample) {
        if self.samples.len() < FRAMES {
            self.samples.push(sample);
        } else {
            self.samples[self.next] = sample;
        }
        self.next = (self.next + 1) % FRAMES;
    }

    pub(crate) fn reset(&mut self) {
        self.samples.clear();
        self.next = 0;
    }

    pub(crate) fn summary(&self, output: OutputName) -> OutputFrameStats {
        let mut cpu: Vec<f64> = self
            .samples
            .iter()
            .map(|s| s.cpu.as_secs_f64() * 1e6)
            .collect();
        let mut damage: Vec<f64> = self.samples.iter().filter_map(|s| s.damage).collect();
        #[allow(clippy::cast_precision_loss, reason = "element counts are small")]
        let mut elements: Vec<f64> = self.samples.iter().map(|s| s.elements as f64).collect();
        OutputFrameStats {
            output,
            frames: u32::try_from(self.samples.len()).unwrap_or(u32::MAX),
            cpu_us: Spread::of(&mut cpu),
            damage: (!damage.is_empty()).then(|| Spread::of(&mut damage)),
            elements: Spread::of(&mut elements),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp, reason = "tests")]

    use super::*;

    fn sample(us: u64, damage: Option<f64>) -> Sample {
        Sample {
            cpu: Duration::from_micros(us),
            damage,
            elements: 3,
        }
    }

    #[test]
    fn the_ring_keeps_the_newest_frames() {
        let mut stats = FrameStats::default();
        for us in 1..=700 {
            stats.push(sample(us, None));
        }
        assert_eq!(stats.samples.len(), FRAMES);
        assert_eq!(stats.samples.capacity(), FRAMES);
        let summary = stats.summary(OutputName::new("DP-1").unwrap());
        assert_eq!(summary.frames, 600);
        assert_eq!(summary.cpu_us.max, 700.0);
        assert_eq!(summary.cpu_us.p50, 400.0);
        assert_eq!(summary.damage, None);
        assert_eq!(summary.elements.p99, 3.0);
        stats.reset();
        assert_eq!(stats.samples.len(), 0);
        stats.push(sample(5, Some(0.25)));
        let summary = stats.summary(OutputName::new("DP-1").unwrap());
        assert_eq!(summary.cpu_us.max, 5.0);
        assert_eq!(summary.damage.unwrap().p50, 0.25);
    }
}
