use locus_core::{Logical, Point, Rect, Size};
use smithay::utils;

#[expect(
    clippy::cast_possible_truncation,
    reason = "layout values are finite and far inside i32"
)]
pub(crate) fn round(v: f64) -> i32 {
    v.round() as i32
}

pub(crate) fn size(size: Size<Logical>) -> utils::Size<i32, utils::Logical> {
    (round(size.width), round(size.height)).into()
}

pub(crate) fn point(point: Point<Logical>) -> utils::Point<i32, utils::Logical> {
    (round(point.x), round(point.y)).into()
}

pub(crate) fn rect(rect: Rect<Logical>) -> utils::Rectangle<i32, utils::Logical> {
    utils::Rectangle::new(point(rect.origin), size(rect.size))
}

pub(crate) fn from_rect(rect: utils::Rectangle<i32, utils::Logical>) -> Rect<Logical> {
    Rect::new(
        Point::new(f64::from(rect.loc.x), f64::from(rect.loc.y)),
        Size::new(f64::from(rect.size.w), f64::from(rect.size.h)),
    )
}

/// Wayland event time: milliseconds that wrap around.
#[expect(clippy::cast_possible_truncation, reason = "wl time wraps by design")]
pub(crate) fn millis(elapsed: std::time::Duration) -> u32 {
    elapsed.as_millis() as u32
}
