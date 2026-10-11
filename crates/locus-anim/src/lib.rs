#![forbid(unsafe_code)]
//! Time-based interpolation of logical rects.
//!
//! Pure: no I/O, and time enters only as an [`Instant`](std::time::Instant)
//! passed in by the caller, who reads its [`Clock`](locus_core::Clock) once
//! per frame so every animation is sampled at the same instant.
//!
//! An [`Animation`] moves a [`Rect`](locus_core::Rect) from `from` to `to`
//! along an [`Easing`] curve. Retargeting starts from the rect currently
//! drawn, so motion never jumps. A disabled [`AnimationConfig`] means
//! duration zero, which takes the same code path and lands on `to` at once.
//! [`AnimationSet`] is the keyed collection the compositor queries per
//! frame.

mod animation;
mod config;
mod easing;
mod error;
mod set;

pub use animation::Animation;
pub use config::AnimationConfig;
pub use easing::{CubicBezier, Easing};
pub use error::AnimError;
pub use set::AnimationSet;
