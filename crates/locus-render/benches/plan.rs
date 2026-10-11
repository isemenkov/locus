#![allow(clippy::unwrap_used, missing_docs, reason = "benchmark fixtures")]

use std::num::{NonZeroU32, NonZeroU64};
use std::time::Instant;

use locus_config::Appearance;
use locus_core::{
    Logical, ManualClock, OutputId, OutputName, Point, Rect, Scale, Size, WindowId, WindowProps,
};
use locus_render::{Live, Planner};
use locus_wm::anim::AnimationSet;
use locus_wm::rules::RuleSet;
use locus_wm::{Event, State, WmConfig};

fn main() {
    divan::main();
}

const OUTPUT: OutputId = OutputId::from_raw(NonZeroU32::MIN);

/// `n` tiles in a grid (all drawn) and a dialog over the focused one.
fn state(n: u64) -> State {
    let config = WmConfig {
        default_layout: locus_core::LayoutKind::Grid,
        border_width: 2.0,
        ..WmConfig::default()
    };
    let mut state = State::new(&config, RuleSet::default());
    let clock = ManualClock::new();
    state.handle(
        Event::OutputAdded {
            id: OUTPUT,
            name: OutputName::new("DP-1").unwrap(),
            area: Rect::<Logical>::new(Point::origin(), Size::new(2560.0, 1440.0)),
            scale: Scale::new(1.0),
        },
        &clock,
    );
    let window = |i| WindowId::from_raw(NonZeroU64::new(i).unwrap());
    for i in 1..=n {
        state.handle(
            Event::WindowMapped {
                id: window(i),
                props: WindowProps::toplevel("foot"),
            },
            &clock,
        );
    }
    let mut dialog = WindowProps::toplevel("picker");
    dialog.parent = Some(window(n));
    state.handle(
        Event::WindowMapped {
            id: window(n + 1),
            props: dialog,
        },
        &clock,
    );
    state.handle(
        Event::WindowSizeChanged {
            id: window(n + 1),
            size: Size::new(600.0, 400.0),
        },
        &clock,
    );
    state
}

#[divan::bench(args = [10, 100])]
fn build(bencher: divan::Bencher, n: u64) {
    let state = state(n);
    let scene = state.scene(OUTPUT).unwrap();
    let appearance = Appearance::default();
    let animations = AnimationSet::new();
    let buffered = |_| true;
    let mut planner = Planner::new();
    bencher.bench_local(|| {
        let live = Live {
            now: Instant::now(),
            animations: &animations,
            buffered: &buffered,
        };
        planner.build(divan::black_box(&scene), &[], &appearance, &live)
    });
}
