//! Volume arithmetic shared by the `PipeWire` provider and its tests:
//! `PipeWire`'s linear channel volumes are shown as percent of their cube
//! root, as `pactl` and `wpctl` do.

use crate::engine::VolumeCommand;
use crate::model::VolumeState;

/// Shown percent of a linear volume.
#[must_use]
pub fn percent(linear: f32) -> u32 {
    if !linear.is_finite() || linear <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative percentage"
    )]
    let shown = (linear.cbrt() * 100.0).round().min(f32::from(u16::MAX)) as u32;
    shown
}

/// The linear volume shown as `percent`.
#[must_use]
pub fn linear(percent: u32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a percentage")]
    let fraction = percent as f32 / 100.0;
    fraction.powi(3)
}

/// The loudest channel's percent.
#[must_use]
pub fn shown(channels: &[f32]) -> u32 {
    channels.iter().copied().map(percent).max().unwrap_or(0)
}

/// `current + delta` percent within `0..=max`.
#[must_use]
pub fn adjust(current: u32, delta: i32, max: u32) -> u32 {
    let target = i64::from(current) + i64::from(delta);
    let clamped = target.clamp(0, i64::from(max));
    u32::try_from(clamped).unwrap_or(max)
}

/// `channels` rescaled so the loudest shows `target` percent, keeping
/// their balance; silent channels all take `target`.
#[must_use]
pub fn set(channels: &[f32], target: u32) -> Vec<f32> {
    let goal = linear(target);
    let loudest = channels.iter().copied().fold(0.0_f32, f32::max);
    if loudest <= 0.0 {
        return vec![goal; channels.len().max(1)];
    }
    channels.iter().map(|c| c / loudest * goal).collect()
}

/// What `command` makes of a sink with `channels` and `muted`: new
/// channel volumes and mute.
#[must_use]
pub fn apply(channels: &[f32], muted: bool, command: VolumeCommand) -> (Vec<f32>, bool) {
    match command {
        VolumeCommand::ToggleMute => (channels.to_vec(), !muted),
        VolumeCommand::Adjust { delta, max } => {
            let target = adjust(shown(channels), delta, max);
            (set(channels, target), muted)
        }
    }
}

#[must_use]
pub fn state(channels: &[f32], muted: bool) -> VolumeState {
    VolumeState {
        percent: shown(channels),
        muted,
    }
}
