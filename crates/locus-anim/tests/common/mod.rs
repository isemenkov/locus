#![allow(dead_code, reason = "each test binary uses a subset")]
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::time::Duration;

use locus_anim::{CubicBezier, Easing};
use locus_core::{Logical, Point, Rect, Size};
use proptest::prelude::*;

pub(crate) const EPS: f64 = 1e-9;

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

pub(crate) fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub(crate) fn rect_distance(a: Rect<Logical>, b: Rect<Logical>) -> f64 {
    [
        a.origin.x - b.origin.x,
        a.origin.y - b.origin.y,
        a.size.width - b.size.width,
        a.size.height - b.size.height,
    ]
    .into_iter()
    .map(f64::abs)
    .fold(0.0, f64::max)
}

pub(crate) fn rect_strategy() -> impl Strategy<Value = Rect<Logical>> {
    (
        -5000.0..=5000.0f64,
        -5000.0..=5000.0f64,
        0.0..=5000.0f64,
        0.0..=5000.0f64,
    )
        .prop_map(|(x, y, w, h)| rect(x, y, w, h))
}

pub(crate) fn duration_strategy() -> impl Strategy<Value = Duration> {
    (0..=2000u64).prop_map(Duration::from_millis)
}

pub(crate) fn bezier_strategy(
    y_range: std::ops::RangeInclusive<f64>,
) -> impl Strategy<Value = CubicBezier> {
    (0.0..=1.0f64, y_range.clone(), 0.0..=1.0f64, y_range)
        .prop_map(|(x1, y1, x2, y2)| CubicBezier::new(x1, y1, x2, y2).unwrap())
}

pub(crate) fn easing_strategy() -> impl Strategy<Value = Easing> {
    prop_oneof![
        Just(Easing::Linear),
        Just(Easing::EaseOutCubic),
        bezier_strategy(-1.0..=2.0).prop_map(Easing::CubicBezier),
    ]
}

/// Curves whose progress stays in `[0, 1]` and never decreases.
pub(crate) fn monotone_easing_strategy() -> impl Strategy<Value = Easing> {
    prop_oneof![
        Just(Easing::Linear),
        Just(Easing::EaseOutCubic),
        bezier_strategy(0.0..=1.0).prop_map(Easing::CubicBezier),
    ]
}
