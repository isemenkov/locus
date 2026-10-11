#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use std::time::Duration;

use common::{
    EPS, duration_strategy, easing_strategy, monotone_easing_strategy, rect_distance, rect_strategy,
};
use locus_anim::{Animation, CubicBezier};
use locus_core::{Clock, ManualClock};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "proptest-regressions/invariants.txt",
        ))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn endpoints_are_exact(
        from in rect_strategy(),
        to in rect_strategy(),
        duration in duration_strategy(),
        curve in easing_strategy(),
        after in 0..=1000u64,
    ) {
        let clock = ManualClock::new();
        let start = clock.now();
        let anim = Animation::new(from, to, start, duration, curve);
        if !duration.is_zero() {
            prop_assert_eq!(anim.current(start), from);
        }
        prop_assert_eq!(anim.current(start + duration), to);
        prop_assert_eq!(anim.current(start + duration + Duration::from_millis(after)), to);
        prop_assert!(anim.is_finished(start + duration));
    }

    #[test]
    fn sizes_never_negative(
        from in rect_strategy(),
        to in rect_strategy(),
        duration in duration_strategy(),
        curve in easing_strategy(),
        at in 0.0..=1.2f64,
    ) {
        let clock = ManualClock::new();
        let start = clock.now();
        let anim = Animation::new(from, to, start, duration, curve);
        let r = anim.current(start + duration.mul_f64(at));
        prop_assert!(r.size.width >= 0.0 && r.size.height >= 0.0, "{:?}", r);
    }

    #[test]
    fn non_overshooting_progress_is_monotone_and_bounded(
        duration in duration_strategy(),
        curve in monotone_easing_strategy(),
        mut samples in proptest::collection::vec(0.0..=1.2f64, 2..20),
    ) {
        let clock = ManualClock::new();
        let start = clock.now();
        let anim = Animation::new(common::rect(0.0, 0.0, 0.0, 0.0), common::rect(1.0, 0.0, 0.0, 0.0), start, duration, curve);
        samples.sort_by(f64::total_cmp);
        let mut last = 0.0;
        for at in samples {
            let p = anim.progress(start + duration.mul_f64(at));
            prop_assert!((0.0..=1.0).contains(&p), "{}", p);
            prop_assert!(p >= last - 1e-12, "{} after {}", p, last);
            last = p;
        }
    }

    #[test]
    fn retarget_is_continuous(
        from in rect_strategy(),
        to in rect_strategy(),
        new_to in rect_strategy(),
        duration in (1..=2000u64).prop_map(Duration::from_millis),
        curve in easing_strategy(),
        at in 0.0..=1.5f64,
    ) {
        let clock = ManualClock::new();
        let start = clock.now();
        let mut anim = Animation::new(from, to, start, duration, curve);
        let now = start + duration.mul_f64(at);
        let before = anim.current(now);
        anim.retarget(new_to, now);
        prop_assert!(rect_distance(before, anim.current(now)) < EPS);
        prop_assert_eq!(anim.current(now + duration), new_to);
    }

    #[test]
    fn bezier_serde_round_trips(curve in common::bezier_strategy(-1.0..=2.0)) {
        let json = serde_json::to_string(&curve).unwrap();
        let back: CubicBezier = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(back.points(), curve.points());
    }
}
