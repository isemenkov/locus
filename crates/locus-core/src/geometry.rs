//! Unit-typed geometry. Logical and physical values cannot be mixed; the only
//! conversion is multiplying by an output's [`Scale`].
//!
//! ```compile_fail
//! use locus_core::{Logical, Physical, Size};
//! let _ = Size::<Logical>::new(1.0, 1.0) + Size::<Physical>::new(1.0, 1.0);
//! ```

/// Device-independent pixels, the unit of all layout and window-management
/// geometry.
#[derive(Debug)]
pub enum Logical {}

/// Device pixels; appears only in rendering and the compositor.
#[derive(Debug)]
pub enum Physical {}

pub type Point<U> = euclid::Point2D<f64, U>;
pub type Size<U> = euclid::Size2D<f64, U>;
pub type Rect<U> = euclid::Rect<f64, U>;
pub type Vector<U> = euclid::Vector2D<f64, U>;
pub type Scale = euclid::Scale<f64, Logical, Physical>;

/// The scales a display can have.
pub const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.25..=8.0;

/// `wp_fractional_scale_v1` denominator: scales are multiples of 1/120.
pub const SCALE_DENOMINATOR: f64 = 120.0;

/// The nearest multiple of 1/120 in [`SCALE_RANGE`].
#[must_use]
pub fn round_scale(scale: f64) -> f64 {
    ((scale * SCALE_DENOMINATOR).round() / SCALE_DENOMINATOR)
        .clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_rect_scales_to_physical() {
        let logical = Rect::<Logical>::new(Point::new(10.0, 20.0), Size::new(100.0, 50.0));
        let physical: Rect<Physical> = logical * Scale::new(1.5);
        assert_eq!(
            physical,
            Rect::new(Point::new(15.0, 30.0), Size::new(150.0, 75.0))
        );
    }
}
