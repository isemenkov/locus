#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "tests")]

mod common;

use std::collections::HashSet;

use common::{EPS, ms, rect, rect_distance};
use locus_anim::{Animation, AnimationConfig, AnimationSet, Easing};
use locus_core::{Clock, ManualClock};

fn linear(duration_ms: u64) -> AnimationConfig {
    AnimationConfig {
        enabled: true,
        duration: ms(duration_ms),
        curve: Easing::Linear,
    }
}

fn disabled() -> AnimationConfig {
    AnimationConfig {
        enabled: false,
        ..AnimationConfig::default()
    }
}

#[test]
fn linear_start_mid_end() {
    let clock = ManualClock::new();
    let from = rect(0.0, 0.0, 100.0, 50.0);
    let to = rect(200.0, 100.0, 300.0, 150.0);
    let anim = Animation::start(&linear(100), from, to, clock.now());

    assert_eq!(anim.current(clock.now()), from);
    assert_eq!(anim.progress(clock.now()), 0.0);
    assert!(!anim.is_finished(clock.now()));

    clock.advance(ms(50));
    let mid = anim.current(clock.now());
    assert!(
        rect_distance(mid, rect(100.0, 50.0, 200.0, 100.0)) < EPS,
        "{mid:?}"
    );
    assert!((anim.progress(clock.now()) - 0.5).abs() < EPS);

    clock.advance(ms(50));
    assert_eq!(anim.current(clock.now()), to);
    assert_eq!(anim.progress(clock.now()), 1.0);
    assert!(anim.is_finished(clock.now()));

    clock.advance(ms(1000));
    assert_eq!(anim.current(clock.now()), to);
}

#[test]
fn before_start_is_from() {
    let clock = ManualClock::new();
    clock.set(ms(100));
    let from = rect(0.0, 0.0, 10.0, 10.0);
    let anim = Animation::start(&linear(100), from, rect(50.0, 0.0, 10.0, 10.0), clock.now());
    clock.set(ms(0));
    assert_eq!(anim.current(clock.now()), from);
    assert_eq!(anim.progress(clock.now()), 0.0);
    assert!(!anim.is_finished(clock.now()));
}

#[test]
fn zero_duration_and_disabled_land_on_target() {
    let clock = ManualClock::new();
    let earlier = clock.now();
    clock.set(ms(10));
    let from = rect(0.0, 0.0, 10.0, 10.0);
    let to = rect(500.0, 0.0, 10.0, 10.0);
    for config in [linear(0), disabled()] {
        let anim = Animation::start(&config, from, to, clock.now());
        assert_eq!(anim.duration(), ms(0));
        assert_eq!(anim.current(clock.now()), to);
        assert_eq!(anim.progress(clock.now()), 1.0);
        assert!(anim.is_finished(clock.now()));
        assert_eq!(anim.current(earlier), to);
    }
}

#[test]
fn same_from_and_to_finishes_after_duration() {
    let clock = ManualClock::new();
    let r = rect(1.0, 2.0, 3.0, 4.0);
    let anim = Animation::start(&linear(100), r, r, clock.now());
    assert!(!anim.is_finished(clock.now()));
    clock.advance(ms(50));
    assert_eq!(anim.current(clock.now()), r);
    clock.advance(ms(50));
    assert!(anim.is_finished(clock.now()));
}

#[test]
fn retarget_mid_flight_is_continuous_and_restarts() {
    let clock = ManualClock::new();
    let from = rect(0.0, 0.0, 100.0, 100.0);
    let mut anim = Animation::start(
        &AnimationConfig::default(),
        from,
        rect(1000.0, 0.0, 100.0, 100.0),
        clock.now(),
    );

    clock.advance(ms(75));
    let before = anim.current(clock.now());
    let new_to = rect(-500.0, 200.0, 300.0, 100.0);
    anim.retarget(new_to, clock.now());
    assert_eq!(anim.current(clock.now()), before);
    assert_eq!(anim.from(), before);
    assert_eq!(anim.to(), new_to);
    assert_eq!(anim.start_time(), clock.now());

    clock.advance(ms(149));
    assert!(!anim.is_finished(clock.now()));
    assert_ne!(anim.current(clock.now()), new_to);
    clock.advance(ms(1));
    assert_eq!(anim.current(clock.now()), new_to);
}

#[test]
fn retarget_to_same_target_keeps_start() {
    let clock = ManualClock::new();
    let to = rect(100.0, 0.0, 10.0, 10.0);
    let mut anim = Animation::start(&linear(100), rect(0.0, 0.0, 10.0, 10.0), to, clock.now());
    let original = anim.clone();
    clock.advance(ms(60));
    anim.retarget(to, clock.now());
    assert_eq!(anim, original);
}

#[test]
fn rapid_retarget_chain_never_jumps() {
    let clock = ManualClock::new();
    let config = AnimationConfig::default();
    let frame = ms(16);
    let mut anim = Animation::start(
        &config,
        rect(0.0, 0.0, 100.0, 100.0),
        rect(1000.0, 0.0, 100.0, 100.0),
        clock.now(),
    );
    // EaseOutCubic's steepest slope is 3 at t = 0; targets are at most 1000 px apart.
    let max_step = 3.0 * frame.as_secs_f64() / config.duration.as_secs_f64() * 1000.0 + EPS;

    let mut last = anim.current(clock.now());
    for i in 0..10 {
        clock.advance(frame);
        let target_x = if i % 2 == 0 { 0.0 } else { 1000.0 };
        anim.retarget(rect(target_x, 0.0, 100.0, 100.0), clock.now());
        let now = anim.current(clock.now());
        assert!(
            rect_distance(last, now) <= max_step,
            "frame {i}: {last:?} -> {now:?}"
        );
        last = now;
    }
}

#[test]
fn set_retargets_existing_key_and_ignores_from() {
    let clock = ManualClock::new();
    let config = linear(100);
    let mut set = AnimationSet::new();
    set.animate(
        1,
        rect(0.0, 0.0, 10.0, 10.0),
        rect(100.0, 0.0, 10.0, 10.0),
        clock.now(),
        &config,
    );
    clock.advance(ms(50));
    let mid = set.current(&1, clock.now()).unwrap();

    set.animate(
        1,
        rect(9999.0, 0.0, 10.0, 10.0),
        rect(0.0, 0.0, 10.0, 10.0),
        clock.now(),
        &config,
    );
    assert_eq!(set.current(&1, clock.now()), Some(mid));
    assert_eq!(set.len(), 1);
    assert_eq!(set.get(&1).unwrap().from(), mid);
}

#[test]
fn set_existing_key_keeps_original_config() {
    let clock = ManualClock::new();
    let mut set = AnimationSet::new();
    set.animate(
        "a",
        rect(0.0, 0.0, 1.0, 1.0),
        rect(10.0, 0.0, 1.0, 1.0),
        clock.now(),
        &linear(100),
    );
    set.animate(
        "a",
        rect(0.0, 0.0, 1.0, 1.0),
        rect(20.0, 0.0, 1.0, 1.0),
        clock.now(),
        &disabled(),
    );
    let anim = set.get(&"a").unwrap();
    assert_eq!(anim.duration(), ms(100));
    assert_eq!(anim.curve(), Easing::Linear);
}

#[test]
fn set_activity_and_prune() {
    let clock = ManualClock::new();
    let mut set = AnimationSet::new();
    assert!(!set.is_active(clock.now()));
    set.animate(
        1,
        rect(0.0, 0.0, 1.0, 1.0),
        rect(1.0, 0.0, 1.0, 1.0),
        clock.now(),
        &linear(50),
    );
    set.animate(
        2,
        rect(0.0, 0.0, 1.0, 1.0),
        rect(1.0, 0.0, 1.0, 1.0),
        clock.now(),
        &linear(100),
    );
    set.animate(
        3,
        rect(0.0, 0.0, 1.0, 1.0),
        rect(1.0, 0.0, 1.0, 1.0),
        clock.now(),
        &linear(200),
    );
    assert!(set.is_active(clock.now()));

    clock.advance(ms(100));
    let active: HashSet<_> = set.active_keys(clock.now()).copied().collect();
    assert_eq!(active, HashSet::from([3]));
    let pruned: HashSet<_> = set.prune(clock.now()).into_iter().collect();
    assert_eq!(pruned, HashSet::from([1, 2]));
    assert_eq!(set.len(), 1);
    assert!(set.current(&1, clock.now()).is_none());

    clock.advance(ms(100));
    assert!(!set.is_active(clock.now()));
    assert_eq!(set.prune(clock.now()), vec![3]);
    assert!(set.is_empty());
}

#[test]
fn set_disabled_entry_lands_at_once_and_prunes_next_frame() {
    let clock = ManualClock::new();
    let mut set = AnimationSet::new();
    let to = rect(300.0, 0.0, 10.0, 10.0);
    set.animate(
        7u32,
        rect(0.0, 0.0, 10.0, 10.0),
        to,
        clock.now(),
        &disabled(),
    );
    assert_eq!(set.current(&7, clock.now()), Some(to));
    assert!(!set.is_active(clock.now()));
    clock.advance(ms(16));
    assert_eq!(set.prune(clock.now()), vec![7]);
}

#[test]
fn set_remove_and_clear() {
    let clock = ManualClock::new();
    let mut set = AnimationSet::default();
    for key in 0..3 {
        set.animate(
            key,
            rect(0.0, 0.0, 1.0, 1.0),
            rect(1.0, 1.0, 1.0, 1.0),
            clock.now(),
            &linear(100),
        );
    }
    assert!(set.remove(&0).is_some());
    assert!(set.remove(&0).is_none());
    assert_eq!(set.len(), 2);
    assert!(!set.is_empty());
    set.clear();
    assert!(set.is_empty());
}

#[test]
fn set_keys_include_finished_entries() {
    let clock = ManualClock::new();
    let mut set = AnimationSet::new();
    for (key, duration) in [(1, 50), (2, 200)] {
        set.animate(
            key,
            rect(0.0, 0.0, 1.0, 1.0),
            rect(1.0, 0.0, 1.0, 1.0),
            clock.now(),
            &linear(duration),
        );
    }
    clock.advance(ms(100));
    let keys: HashSet<_> = set.keys().copied().collect();
    assert_eq!(keys, HashSet::from([1, 2]));
}
