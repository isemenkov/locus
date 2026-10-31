use std::fmt;

use serde::{Deserialize, Serialize};

use crate::AnimError;

const NEWTON_ITERATIONS: usize = 8;
const BISECTION_STEPS: usize = 32;
const SOLVE_EPSILON: f64 = 1e-7;
const MIN_SLOPE: f64 = 1e-6;

/// Maps linear time progress `t ∈ [0, 1]` to eased progress.
///
/// [`Easing::apply`] returns exactly `0` at `t ≤ 0` and exactly `1` at
/// `t ≥ 1` for every curve, so an animation's last frame lands on its
/// target bit-for-bit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    /// `1 − (1 − t)³`.
    EaseOutCubic,
    CubicBezier(CubicBezier),
}

impl Easing {
    /// Eased progress at linear progress `t`. `t` is clamped to `[0, 1]`;
    /// NaN counts as `0`. Interior values of an overshooting
    /// [`CubicBezier`] may leave `[0, 1]`.
    #[must_use]
    pub fn apply(self, t: f64) -> f64 {
        if t.is_nan() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        match self {
            Self::Linear => t,
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::CubicBezier(curve) => curve.sample_y(curve.solve_t(t)),
        }
    }
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` with implicit end points `(0, 0)` and
/// `(1, 1)`. The x axis is time, the y axis progress.
///
/// `x1` and `x2` must lie in `[0, 1]`, which keeps `x(t)` monotone so each
/// time has exactly one progress value (the CSS rule). `y1` and `y2` may be
/// any finite value: outside `[0, 1]` the curve overshoots.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "[f64; 4]", into = "[f64; 4]")]
pub struct CubicBezier {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    ax: f64,
    bx: f64,
    cx: f64,
    ay: f64,
    by: f64,
    cy: f64,
}

impl CubicBezier {
    /// CSS `ease`.
    pub const EASE: Self = Self::from_points(0.25, 0.1, 0.25, 1.0);

    /// # Errors
    ///
    /// [`AnimError::InvalidBezier`] unless all four values are finite and
    /// `x1`, `x2` are in `[0, 1]`.
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Result<Self, AnimError> {
        let finite = [x1, y1, x2, y2].iter().all(|v| v.is_finite());
        if finite && (0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2) {
            Ok(Self::from_points(x1, y1, x2, y2))
        } else {
            Err(AnimError::InvalidBezier { x1, y1, x2, y2 })
        }
    }

    const fn from_points(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        let cx = 3.0 * x1;
        let bx = 3.0 * (x2 - x1) - cx;
        let ax = 1.0 - cx - bx;
        let cy = 3.0 * y1;
        let by = 3.0 * (y2 - y1) - cy;
        let ay = 1.0 - cy - by;
        Self {
            x1,
            y1,
            x2,
            y2,
            ax,
            bx,
            cx,
            ay,
            by,
            cy,
        }
    }

    /// `[x1, y1, x2, y2]`.
    #[must_use]
    pub const fn points(self) -> [f64; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }

    fn sample_x(self, t: f64) -> f64 {
        ((self.ax * t + self.bx) * t + self.cx) * t
    }

    fn sample_y(self, t: f64) -> f64 {
        ((self.ay * t + self.by) * t + self.cy) * t
    }

    fn sample_dx(self, t: f64) -> f64 {
        (3.0 * self.ax * t + 2.0 * self.bx) * t + self.cx
    }

    /// Curve parameter `t` with `x(t) = u`, for `u ∈ [0, 1]`: Newton–Raphson,
    /// then bisection when the slope is too flat to converge (`WebKit`'s
    /// `UnitBezier`).
    fn solve_t(self, u: f64) -> f64 {
        self.newton(u).unwrap_or_else(|| self.bisect(u))
    }

    fn newton(self, u: f64) -> Option<f64> {
        let mut t = u;
        for _ in 0..NEWTON_ITERATIONS {
            let err = self.sample_x(t) - u;
            if err.abs() < SOLVE_EPSILON && (0.0..=1.0).contains(&t) {
                return Some(t);
            }
            t -= err / self.steep_slope(t)?;
        }
        None
    }

    fn steep_slope(self, t: f64) -> Option<f64> {
        let slope = self.sample_dx(t);
        if slope.abs() < MIN_SLOPE {
            None
        } else {
            Some(slope)
        }
    }

    fn bisect(self, u: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, 1.0);
        let mut t = u;
        for _ in 0..BISECTION_STEPS {
            let x = self.sample_x(t);
            if (x - u).abs() < SOLVE_EPSILON {
                break;
            }
            if x < u {
                lo = t;
            } else {
                hi = t;
            }
            t = f64::midpoint(lo, hi);
        }
        t
    }
}

impl PartialEq for CubicBezier {
    fn eq(&self, other: &Self) -> bool {
        self.points() == other.points()
    }
}

impl fmt::Debug for CubicBezier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x1, y1, x2, y2] = self.points();
        write!(f, "CubicBezier({x1}, {y1}, {x2}, {y2})")
    }
}

impl TryFrom<[f64; 4]> for CubicBezier {
    type Error = AnimError;

    fn try_from([x1, y1, x2, y2]: [f64; 4]) -> Result<Self, AnimError> {
        Self::new(x1, y1, x2, y2)
    }
}

impl From<CubicBezier> for [f64; 4] {
    fn from(curve: CubicBezier) -> Self {
        curve.points()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp, reason = "tests")]

    use proptest::prelude::*;
    use proptest::test_runner::FileFailurePersistence;

    use super::*;

    fn bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> CubicBezier {
        CubicBezier::new(x1, y1, x2, y2).unwrap()
    }

    fn all_curves() -> [Easing; 5] {
        [
            Easing::Linear,
            Easing::EaseOutCubic,
            Easing::CubicBezier(CubicBezier::EASE),
            Easing::CubicBezier(bezier(0.0, 0.0, 0.0, 1.0)),
            Easing::CubicBezier(bezier(0.3, -0.5, 0.7, 1.5)),
        ]
    }

    #[test]
    fn apply_clamps_and_hits_ends_exactly() {
        for curve in all_curves() {
            assert_eq!(curve.apply(0.0), 0.0, "{curve:?}");
            assert_eq!(curve.apply(1.0), 1.0, "{curve:?}");
            assert_eq!(curve.apply(-1.0), 0.0, "{curve:?}");
            assert_eq!(curve.apply(2.0), 1.0, "{curve:?}");
            assert_eq!(curve.apply(f64::NAN), 0.0, "{curve:?}");
            assert_eq!(curve.apply(f64::INFINITY), 1.0, "{curve:?}");
            assert_eq!(curve.apply(f64::NEG_INFINITY), 0.0, "{curve:?}");
        }
    }

    #[test]
    fn ease_out_cubic_midpoint() {
        assert_eq!(Easing::EaseOutCubic.apply(0.5), 0.875);
    }

    #[test]
    fn rejects_invalid_points() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for slot in 0..4 {
                let mut p = [0.5; 4];
                p[slot] = bad;
                let err = CubicBezier::try_from(p).unwrap_err();
                assert_eq!(err.code(), "invalid_bezier");
            }
        }
        assert!(CubicBezier::new(-0.01, 0.0, 0.5, 1.0).is_err());
        assert!(CubicBezier::new(0.5, 0.0, 1.01, 1.0).is_err());
        assert!(CubicBezier::new(0.0, -0.5, 1.0, 1.5).is_ok());
    }

    #[test]
    fn serde_validates_and_round_trips() {
        let curve: CubicBezier = serde_json::from_str("[0.3, -0.5, 0.7, 1.5]").unwrap();
        assert_eq!(curve.points(), [0.3, -0.5, 0.7, 1.5]);
        assert_eq!(serde_json::to_string(&curve).unwrap(), "[0.3,-0.5,0.7,1.5]");
        assert!(serde_json::from_str::<CubicBezier>("[1.5, 0, 0.5, 1]").is_err());

        let easing: Easing =
            serde_json::from_str(r#"{"cubic_bezier":[0.25,0.1,0.25,1.0]}"#).unwrap();
        assert_eq!(easing, Easing::CubicBezier(CubicBezier::EASE));
        assert_eq!(
            serde_json::from_str::<Easing>(r#""ease_out_cubic""#).unwrap(),
            Easing::EaseOutCubic
        );
        assert!(serde_json::from_str::<Easing>(r#"{"cubic_bezier":[2,0,0,1]}"#).is_err());
    }

    #[test]
    fn equality_compares_points() {
        assert_eq!(bezier(0.25, 0.1, 0.25, 1.0), CubicBezier::EASE);
        assert_ne!(bezier(0.25, 0.1, 0.25, 0.9), CubicBezier::EASE);
    }

    #[test]
    fn linear_bezier_matches_linear() {
        let curve = Easing::CubicBezier(bezier(0.0, 0.0, 1.0, 1.0));
        for i in 0..=100 {
            let t = f64::from(i) / 100.0;
            assert!((curve.apply(t) - t).abs() < 1e-6, "t = {t}");
        }
    }

    #[test]
    fn css_ease_reference_values() {
        let ease = Easing::CubicBezier(CubicBezier::EASE);
        for (x, y) in [(0.25, 0.4085), (0.5, 0.8024), (0.75, 0.9604)] {
            assert!(
                (ease.apply(x) - y).abs() < 1e-4,
                "x = {x}: {}",
                ease.apply(x)
            );
        }
    }

    #[test]
    fn flat_and_steep_curves_converge() {
        for curve in [bezier(0.0, 0.0, 0.0, 1.0), bezier(1.0, 0.0, 1.0, 1.0)] {
            for i in 0..=1000 {
                let u = f64::from(i) / 1000.0;
                let t = curve.solve_t(u);
                assert!(
                    t.is_finite() && (0.0..=1.0).contains(&t),
                    "{curve:?} u = {u}"
                );
                assert!((curve.sample_x(t) - u).abs() < 1e-6, "{curve:?} u = {u}");
                assert!(!Easing::CubicBezier(curve).apply(u).is_nan());
            }
        }
    }

    fn css_curves() -> [CubicBezier; 4] {
        [
            CubicBezier::EASE,
            bezier(0.42, 0.0, 1.0, 1.0),
            bezier(0.0, 0.0, 0.58, 1.0),
            bezier(0.42, 0.0, 0.58, 1.0),
        ]
    }

    #[test]
    fn slope_matches_finite_difference() {
        let h = 1e-6;
        for curve in [
            CubicBezier::EASE,
            bezier(0.3, -0.5, 0.7, 1.5),
            bezier(0.9, 0.1, 0.1, 0.9),
        ] {
            for i in 1..10 {
                let t = f64::from(i) / 10.0;
                let numeric = (curve.sample_x(t + h) - curve.sample_x(t - h)) / (2.0 * h);
                assert!(
                    (curve.sample_dx(t) - numeric).abs() < 1e-6,
                    "{curve:?} t = {t}"
                );
            }
        }
    }

    #[test]
    fn newton_converges_for_css_curves() {
        for curve in css_curves() {
            for i in 1..1000 {
                let u = f64::from(i) / 1000.0;
                let t = curve
                    .newton(u)
                    .unwrap_or_else(|| panic!("{curve:?} u = {u}"));
                assert!((0.0..=1.0).contains(&t), "{curve:?} u = {u}");
                assert!(
                    (curve.sample_x(t) - u).abs() < SOLVE_EPSILON,
                    "{curve:?} u = {u}"
                );
            }
        }
    }

    #[test]
    fn newton_gives_up_on_a_flat_slope() {
        let curve = bezier(0.0, 0.0, 0.0, 1.0);
        assert_eq!(curve.steep_slope(0.0), None);
        assert_eq!(curve.newton(1e-4), None);
    }

    #[test]
    fn bisect_inverts_x_alone() {
        let curves = css_curves().into_iter().chain([
            bezier(0.0, 0.0, 0.0, 1.0),
            bezier(1.0, 0.0, 1.0, 1.0),
            bezier(1.0, 0.0, 0.0, 1.0),
        ]);
        for curve in curves {
            for i in 0..=1000 {
                let u = f64::from(i) / 1000.0;
                let t = curve.bisect(u);
                assert!((0.0..=1.0).contains(&t), "{curve:?} u = {u}");
                assert!(
                    (curve.sample_x(t) - u).abs() < SOLVE_EPSILON,
                    "{curve:?} u = {u}"
                );
            }
        }
    }

    #[test]
    fn bisect_keeps_a_start_that_already_solves_x() {
        let curve = bezier(0.42, 0.0, 0.58, 1.0);
        assert!((curve.sample_x(0.5) - 0.5).abs() < SOLVE_EPSILON);
        assert_eq!(curve.bisect(0.5), 0.5);
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/easing.txt",
            ))),
            ..ProptestConfig::default()
        })]

        #[test]
        fn solver_inverts_x(
            x1 in 0.0..=1.0f64,
            y1 in -1.0..=2.0f64,
            x2 in 0.0..=1.0f64,
            y2 in -1.0..=2.0f64,
            u in 0.0..=1.0f64,
        ) {
            let curve = bezier(x1, y1, x2, y2);
            let t = curve.solve_t(u);
            prop_assert!((0.0..=1.0).contains(&t));
            prop_assert!((curve.sample_x(t) - u).abs() < 1e-6);
        }
    }
}
