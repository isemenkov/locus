use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    #[default]
    Scroll,
    Stack,
    Grid,
}

impl LayoutKind {
    /// Cycle order used by [`LayoutKind::next`].
    pub const ALL: [Self; 3] = [Self::Scroll, Self::Stack, Self::Grid];

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Scroll => Self::Stack,
            Self::Stack => Self::Grid,
            Self::Grid => Self::Scroll,
        }
    }
}

/// Fraction of the output's usable width: finite and in `(0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f32", into = "f32")]
pub struct Proportion(f32);

impl Proportion {
    pub const FULL: Self = Self(1.0);

    /// # Errors
    ///
    /// [`CoreError::InvalidProportion`] unless `value` is finite and in
    /// `(0, 1]`.
    pub fn new(value: f32) -> Result<Self, CoreError> {
        if value.is_finite() && value > 0.0 && value <= 1.0 {
            Ok(Self(value))
        } else {
            Err(CoreError::InvalidProportion(value))
        }
    }

    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for Proportion {
    type Error = CoreError;

    fn try_from(value: f32) -> Result<Self, CoreError> {
        Self::new(value)
    }
}

impl From<Proportion> for f32 {
    fn from(p: Proportion) -> Self {
        p.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnWidth {
    Proportion(Proportion),
    /// Logical pixels.
    Fixed(NonZeroU32),
}

impl ColumnWidth {
    /// The scroll layout's default: one column fills the viewport.
    pub const FULL: Self = Self::Proportion(Proportion::FULL);
}

impl Default for ColumnWidth {
    fn default() -> Self {
        Self::FULL
    }
}

/// Relative width change. Unvalidated: `wm` clamps the resulting width.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidthDelta {
    Proportion(f32),
    /// Logical pixels.
    Pixels(i32),
}

/// Horizontal track scroll in logical pixels. Clamped by `layout`, which
/// knows the track extent.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScrollOffset(pub f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_cycle_follows_all_and_wraps() {
        for (i, kind) in LayoutKind::ALL.iter().enumerate() {
            assert_eq!(
                kind.next(),
                LayoutKind::ALL[(i + 1) % LayoutKind::ALL.len()]
            );
        }
    }

    #[test]
    fn proportion_bounds() {
        assert_eq!(Proportion::new(1.0).unwrap().get(), 1.0);
        assert_eq!(Proportion::new(0.5).unwrap().get(), 0.5);
        assert!(Proportion::new(f32::MIN_POSITIVE).is_ok());
        for bad in [0.0, -0.1, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(Proportion::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn invalid_proportion_fails_deserialization() {
        assert!(serde_json::from_str::<Proportion>("0.5").is_ok());
        for bad in ["0.0", "-0.1", "1.01"] {
            assert!(serde_json::from_str::<Proportion>(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<ColumnWidth>(r#"{"fixed":0}"#).is_err());
    }
}
