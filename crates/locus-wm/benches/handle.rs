#![allow(clippy::unwrap_used, missing_docs, reason = "benchmark fixtures")]

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::Duration;

use locus_core::{Clock, ManualClock};
use locus_wm::log::{Log, Recorder};

fn main() {
    divan::main();
}

fn log(name: &str) -> Log {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/logs")
        .join(format!("{name}.jsonl"));
    Log::parse(BufReader::new(File::open(path).unwrap())).unwrap()
}

/// Every event of a seed log through a fresh state; divan reports the time
/// per event.
#[divan::bench(args = ["window-churn", "outputs-scratchpads-dialogs", "layout-animation"])]
fn seed_log(bencher: divan::Bencher, name: &str) {
    let log = log(name);
    let events: Vec<(Duration, locus_wm::Event)> =
        log.events().map(|(t, e)| (t, e.clone())).collect();
    bencher
        .counter(divan::counter::ItemsCount::new(events.len()))
        .with_inputs(|| (log.state().unwrap(), events.clone()))
        .bench_local_values(|(mut state, events)| {
            let clock = ManualClock::new();
            for (t, event) in events {
                clock.set(t);
                divan::black_box(state.handle(event, &clock));
            }
            state
        });
}

/// [`seed_log`] with every event recorded as `LOCUS_RECORD` does: one
/// flushed line per event to a file, a checkpoint every 100.
#[divan::bench(args = ["window-churn", "outputs-scratchpads-dialogs", "layout-animation"])]
fn seed_log_recorded(bencher: divan::Bencher, name: &str) {
    let log = log(name);
    let events: Vec<(Duration, locus_wm::Event)> =
        log.events().map(|(t, e)| (t, e.clone())).collect();
    bencher
        .counter(divan::counter::ItemsCount::new(events.len()))
        .with_inputs(|| (log.state().unwrap(), events.clone()))
        .bench_local_values(|(mut state, events)| {
            let clock = ManualClock::new();
            let out = std::io::BufWriter::new(File::create("/dev/null").unwrap());
            let mut recorder = Recorder::new(out, clock.now(), &state).unwrap();
            for (t, event) in events {
                clock.set(t);
                recorder.event(clock.now(), &event).unwrap();
                divan::black_box(state.handle(event, &clock));
                recorder.handled(&state).unwrap();
            }
            state
        });
}
