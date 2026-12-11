//! The last frames of each output, for `locusctl debug frames`.

use std::time::Duration;

use locus_core::OutputName;
use locus_ipc::{OutputFrameStats, Spread};
use smithay::reexports::rustix::time::{ClockId, clock_gettime};

/// Frames kept per output: ten seconds at 60 Hz.
pub(crate) const FRAMES: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    /// Wall time from frame start to submission.
    pub(crate) cpu: Duration,
    /// The part of `cpu` that planned the frame and built its elements.
    pub(crate) build: Duration,
    /// CPU time the loop thread used during `cpu`.
    pub(crate) busy: Duration,
    /// Damaged area over output area; `None` when the backend does not say.
    pub(crate) damage: Option<f64>,
    pub(crate) elements: usize,
}

/// CPU time the calling thread has used since it started.
pub(crate) fn thread_cpu() -> Duration {
    Duration::try_from(clock_gettime(ClockId::ThreadCPUTime)).unwrap_or_default()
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
        let mut damage: Vec<f64> = self.samples.iter().filter_map(|s| s.damage).collect();
        #[allow(clippy::cast_precision_loss, reason = "element counts are small")]
        let mut elements: Vec<f64> = self.samples.iter().map(|s| s.elements as f64).collect();
        OutputFrameStats {
            output,
            frames: u32::try_from(self.samples.len()).unwrap_or(u32::MAX),
            cpu_us: self.micros(|s| s.cpu),
            build_us: Some(self.micros(|s| s.build)),
            render_us: Some(self.micros(|s| s.cpu.saturating_sub(s.build))),
            busy_us: Some(self.micros(|s| s.busy)),
            damage: (!damage.is_empty()).then(|| Spread::of(&mut damage)),
            elements: Spread::of(&mut elements),
        }
    }

    fn micros(&self, part: impl Fn(&Sample) -> Duration) -> Spread {
        let mut values: Vec<f64> = self
            .samples
            .iter()
            .map(|s| part(s).as_secs_f64() * 1e6)
            .collect();
        Spread::of(&mut values)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp, reason = "tests")]

    use super::*;

    fn sample(us: u64, damage: Option<f64>) -> Sample {
        Sample {
            cpu: Duration::from_micros(us),
            build: Duration::from_micros(us / 2),
            busy: Duration::from_micros(us / 4),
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

    #[test]
    fn each_part_is_ranked_on_its_own() {
        let parts = |cpu, build, busy| Sample {
            cpu: Duration::from_micros(cpu),
            build: Duration::from_micros(build),
            busy: Duration::from_micros(busy),
            damage: None,
            elements: 1,
        };
        let name = || OutputName::new("DP-1").unwrap();
        let mut stats = FrameStats::default();
        stats.push(parts(100, 90, 20));
        stats.push(parts(80, 10, 75));
        let summary = stats.summary(name());
        let (build, render, busy) = (
            summary.build_us.unwrap(),
            summary.render_us.unwrap(),
            summary.busy_us.unwrap(),
        );
        assert_eq!((summary.cpu_us.p50, summary.cpu_us.max), (80.0, 100.0));
        assert_eq!((build.p50, build.max), (10.0, 90.0));
        assert_eq!((render.p50, render.max), (10.0, 70.0));
        assert_eq!((busy.p50, busy.max), (20.0, 75.0));

        for _ in 0..FRAMES {
            stats.push(parts(8, 6, 4));
        }
        let summary = stats.summary(name());
        assert_eq!(summary.build_us.unwrap().max, 6.0);
        assert_eq!(summary.render_us.unwrap().max, 2.0);
        assert_eq!(summary.busy_us.unwrap().max, 4.0);

        stats.reset();
        let summary = stats.summary(name());
        assert_eq!(summary.build_us, Some(Spread::default()));
        assert_eq!(summary.render_us, Some(Spread::default()));
        assert_eq!(summary.busy_us, Some(Spread::default()));
    }
}
