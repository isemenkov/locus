use locus_core::{ColumnWidth, Logical, Point, Rect, Size};
use serde::{Deserialize, Serialize};

use crate::LayoutError;

/// Gaps in logical pixels: `inner_gap` between tiles, `outer_gap` between
/// tiles and the edge of the area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawLayoutStyle")]
pub struct LayoutStyle {
    inner_gap: f64,
    outer_gap: f64,
}

impl LayoutStyle {
    /// # Errors
    ///
    /// [`LayoutError::InvalidGap`] unless both gaps are finite and `>= 0`.
    pub fn new(inner_gap: f64, outer_gap: f64) -> Result<Self, LayoutError> {
        for gap in [inner_gap, outer_gap] {
            if !(gap.is_finite() && gap >= 0.0) {
                return Err(LayoutError::InvalidGap(gap));
            }
        }
        Ok(Self {
            inner_gap,
            outer_gap,
        })
    }

    #[must_use]
    pub const fn inner_gap(&self) -> f64 {
        self.inner_gap
    }

    #[must_use]
    pub const fn outer_gap(&self) -> f64 {
        self.outer_gap
    }
}

#[derive(Deserialize)]
struct RawLayoutStyle {
    inner_gap: f64,
    outer_gap: f64,
}

impl TryFrom<RawLayoutStyle> for LayoutStyle {
    type Error = LayoutError;

    fn try_from(raw: RawLayoutStyle) -> Result<Self, LayoutError> {
        Self::new(raw.inner_gap, raw.outer_gap)
    }
}

/// Resolves a column width to logical pixels for a viewport of `area`.
///
/// With `usable = area.width − 2·outer_gap`, `Proportion(p)` becomes
/// `p·(usable + inner_gap) − inner_gap`, so `k` columns of `1/k` plus their
/// gaps fill the viewport exactly. Every width is clamped to `[1, usable]`,
/// so any single column fits fully in view. Returns `0` when `usable < 1`.
#[must_use]
pub fn resolve_width(width: ColumnWidth, area: Rect<Logical>, style: &LayoutStyle) -> f64 {
    let (_, usable) = inset_axis(area.origin.x, area.size.width, style.outer_gap);
    if usable < 1.0 {
        return 0.0;
    }
    let raw = match width {
        ColumnWidth::Proportion(p) => {
            f64::from(p.get()) * (usable + style.inner_gap) - style.inner_gap
        }
        ColumnWidth::Fixed(px) => f64::from(px.get()),
    };
    raw.clamp(1.0, usable)
}

/// `area` shrunk by `gap` on every side. An axis left with less than 1 px
/// collapses to size 0 at the area's origin.
pub(crate) fn inset(area: Rect<Logical>, gap: f64) -> Rect<Logical> {
    let (x, width) = inset_axis(area.origin.x, area.size.width, gap);
    let (y, height) = inset_axis(area.origin.y, area.size.height, gap);
    Rect::new(Point::new(x, y), Size::new(width, height))
}

fn inset_axis(origin: f64, len: f64, gap: f64) -> (f64, f64) {
    let inner = len - 2.0 * gap;
    if inner >= 1.0 {
        (origin + gap, inner)
    } else {
        (origin, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_gaps() {
        assert!(LayoutStyle::new(0.0, 8.0).is_ok());
        for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                matches!(LayoutStyle::new(bad, 0.0), Err(LayoutError::InvalidGap(_))),
                "{bad}"
            );
            assert!(LayoutStyle::new(0.0, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn deserialization_validates() {
        let style: LayoutStyle =
            serde_json::from_str(r#"{"inner_gap":4.0,"outer_gap":8.0}"#).unwrap();
        assert_eq!(style, LayoutStyle::new(4.0, 8.0).unwrap());
        assert!(
            serde_json::from_str::<LayoutStyle>(r#"{"inner_gap":-1.0,"outer_gap":0.0}"#).is_err()
        );
        assert!(
            serde_json::from_str::<LayoutStyle>(r#"{"inner_gap":0.0,"outer_gap":-0.5}"#).is_err()
        );
    }

    #[test]
    fn serialization_round_trips() {
        let style = LayoutStyle::new(4.0, 8.0).unwrap();
        let json = serde_json::to_string(&style).unwrap();
        assert_eq!(serde_json::from_str::<LayoutStyle>(&json).unwrap(), style);
    }

    #[test]
    fn one_usable_pixel_resolves_to_one() {
        let area = Rect::new(Point::new(0.0, 0.0), Size::new(1.0, 100.0));
        let style = LayoutStyle::new(0.0, 0.0).unwrap();
        assert_eq!(resolve_width(ColumnWidth::FULL, area, &style), 1.0);
    }

    #[test]
    fn degenerate_inset_collapses_to_origin() {
        let area = Rect::new(Point::new(10.0, 20.0), Size::new(10.0, 100.0));
        let r = inset(area, 5.0);
        assert_eq!(r, Rect::new(Point::new(10.0, 25.0), Size::new(0.0, 90.0)));
    }
}
