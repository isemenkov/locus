#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::time::{Duration, Instant};

use calloop::EventLoop;
use locus_bar::model::SystemUpdate;
use locus_bar::providers::backoff::Backoff;
use locus_bar::providers::script::{LINE_CAP, LineSplitter, start};
use locus_bar::widgets::ScriptSpec;
use locus_core::Command;

#[test]
fn lines_split_across_reads() {
    let mut lines = LineSplitter::default();
    assert_eq!(lines.push(b"ab"), [] as [String; 0]);
    assert_eq!(lines.push(b"c\nde"), ["abc"]);
    assert_eq!(lines.push(b"f\r\n\ng\n"), ["def", "", "g"]);
    assert_eq!(lines.push(b"tail"), [] as [String; 0]);
    assert_eq!(lines.finish(), Some("tail".to_owned()));
    assert_eq!(lines.finish(), None);
    assert_eq!(lines.push(b"\xff ok\n"), ["\u{fffd} ok"]);
}

#[test]
fn long_lines_are_cut_at_the_cap() {
    let mut lines = LineSplitter::default();
    let long = vec![b'x'; LINE_CAP + 10];
    let out = lines.push(&long);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].len(), LINE_CAP);
    assert_eq!(lines.push(b"yyy\nnext\n"), ["next"]);
    lines.push(&long);
    assert_eq!(lines.finish(), None, "the cut line was already given");
}

#[test]
fn backoff_doubles_to_30_s_and_resets_after_a_healthy_run() {
    let mut backoff = Backoff::default();
    let short = Duration::from_secs(1);
    let delays: Vec<u64> = (0..7).map(|_| backoff.delay(short).as_secs()).collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    assert_eq!(backoff.delay(Duration::from_secs(60)).as_secs(), 1);
    assert_eq!(backoff.delay(short).as_secs(), 2);
    backoff.reset();
    assert_eq!(backoff.delay(short).as_secs(), 1);
}

fn sh(script: &str) -> Command {
    Command::new(["sh", "-c", script]).unwrap()
}

/// Runs a loop with one script until `done` holds for what it applied.
fn run(
    spec: ScriptSpec,
    limit: Duration,
    mut done: impl FnMut(&[SystemUpdate]) -> bool,
) -> Vec<SystemUpdate> {
    let mut event_loop: EventLoop<'static, Vec<SystemUpdate>> = EventLoop::try_new().unwrap();
    start(&event_loop.handle(), spec, |updates, update| {
        updates.push(update);
    });
    let mut updates = Vec::new();
    let deadline = Instant::now() + limit;
    while !done(&updates) {
        assert!(Instant::now() < deadline, "timed out: {updates:?}");
        event_loop
            .dispatch(Some(Duration::from_millis(20)), &mut updates)
            .unwrap();
    }
    updates
}

fn text(index: usize, text: &str) -> SystemUpdate {
    SystemUpdate::Script {
        index,
        text: Some(text.to_owned()),
    }
}

#[test]
fn a_continuous_script_shows_every_line_and_keeps_the_last() {
    let spec = ScriptSpec {
        index: 3,
        command: sh("printf 'a\\n'; sleep 0.05; printf 'b\\n'"),
        interval_ms: None,
    };
    let updates = run(spec, Duration::from_secs(5), |u| u.len() >= 2);
    assert_eq!(updates, [text(3, "a"), text(3, "b")]);
}

#[test]
fn lines_read_together_show_the_last() {
    let spec = ScriptSpec {
        index: 0,
        command: sh("printf 'a\\nb\\n'; sleep 0.2"),
        interval_ms: None,
    };
    let updates = run(spec, Duration::from_secs(5), |u| !u.is_empty());
    assert_eq!(updates, [text(0, "b")]);
}

#[test]
fn an_interval_script_runs_each_period() {
    let dir = tempfile::tempdir().unwrap();
    let counter = dir.path().join("n");
    let script = format!(
        "n=$(cat {0} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {0}; printf 'run\\n'; printf \"$n\\n\"",
        counter.display()
    );
    let spec = ScriptSpec {
        index: 0,
        command: sh(&script),
        interval_ms: Some(150),
    };
    let updates = run(spec, Duration::from_secs(5), |u| u.len() >= 2);
    assert_eq!(updates[..2], [text(0, "1"), text(0, "2")]);
}

#[test]
fn a_failing_continuous_script_is_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let counter = dir.path().join("n");
    let script = format!(
        "n=$(cat {0} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {0}; echo \"try $n\"; exit 1",
        counter.display()
    );
    let spec = ScriptSpec {
        index: 0,
        command: sh(&script),
        interval_ms: None,
    };
    let updates = run(spec, Duration::from_secs(5), |u| u.len() >= 2);
    assert_eq!(updates, [text(0, "try 1"), text(0, "try 2")]);
}

#[test]
fn a_missing_program_does_not_stop_the_loop() {
    let spec = ScriptSpec {
        index: 0,
        command: Command::new(["/nonexistent/locus-script"]).unwrap(),
        interval_ms: Some(50),
    };
    let mut event_loop: EventLoop<'static, Vec<SystemUpdate>> = EventLoop::try_new().unwrap();
    start(&event_loop.handle(), spec, |updates, update| {
        updates.push(update);
    });
    let mut updates = Vec::new();
    for _ in 0..5 {
        event_loop
            .dispatch(Some(Duration::from_millis(20)), &mut updates)
            .unwrap();
    }
    assert_eq!(updates, []);
}
