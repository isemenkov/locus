#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{Harness, Ipc, OUTPUT, SharedLog, config};
use locus_compositor::OutputSpec;
use locus_config::{RuleBuilder, Scratchpad, cmd};
use locus_wm::log::{Log, LogLine};
use serde_json::{Value, json};

/// Where the replay suite of `locus-wm` reads its logs.
fn logs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../locus-wm/tests/logs")
}

fn action(h: &mut Harness, ipc: &mut Ipc, action: &Value) {
    let body = json!({"type": "action", "action": action});
    let reply = ipc.request(&mut h.comp, body.clone());
    assert_eq!(reply["type"], "ok", "{body}: {reply}");
}

fn step(h: &mut Harness, by: Duration) {
    h.clock.advance(by);
    h.comp.tick();
    h.idle();
}

/// Replays what `log` recorded, checks every checkpoint and writes the log
/// to `locus-wm/tests/logs/<name>.jsonl` when `LOCUS_WRITE_LOGS=1`.
fn check(mut h: Harness, log: &SharedLog, name: &str) {
    h.comp.finish_recording();
    let bytes = log.contents();
    let parsed = Log::parse(bytes.as_slice()).unwrap();
    let checkpoints = parsed
        .lines
        .iter()
        .filter(|line| matches!(line, LogLine::Checkpoint { .. }))
        .count();
    let replay = parsed
        .replay()
        .unwrap_or_else(|err| panic!("{name}: {err}"));
    assert!(replay.events > 100, "{name}: only {} events", replay.events);
    assert_eq!(replay.checkpoints, checkpoints as u64);
    assert!(replay.checkpoints >= 2, "{name}");
    assert_eq!(replay.state.snapshot(), h.snapshot(), "{name}");
    if std::env::var_os("LOCUS_WRITE_LOGS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(logs_dir()).unwrap();
        std::fs::write(logs_dir().join(format!("{name}.jsonl")), bytes).unwrap();
    }
}

#[test]
fn window_churn_on_one_output_replays() {
    let log = SharedLog::default();
    let mut h = Harness::recording(
        config().build(),
        vec![OutputSpec::new(OUTPUT, 1920, 1080)],
        Box::new(log.clone()),
    );
    let mut ipc = h.ipc();
    let mut client = h.client();
    let mut open = Vec::new();
    for round in 0..12 {
        for n in 0..3 {
            let window = client.toplevel(&mut h.comp, &format!("app-{round}-{n}"));
            window.role.set_title(format!("title {round} {n}"));
            client.draw(&mut h.comp, &window.surface, 640, 480);
            open.push(window);
        }
        action(&mut h, &mut ipc, &json!({"type": "focus_prev"}));
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "move_column", "args": "left"}),
        );
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "resize_column", "args": {"pixels": -120}}),
        );
        if round % 3 == 2 {
            action(
                &mut h,
                &mut ipc,
                &json!({"type": "send_to_workspace", "args": {"target": {"number": 2}, "follow": false}}),
            );
        }
        let closing = open.remove(0);
        client.destroy(&mut h.comp, &closing);
        step(&mut h, Duration::from_millis(300));
    }
    check(h, &log, "window-churn");
}

#[test]
fn two_outputs_with_hotplug_scratchpads_and_dialogs_replay() {
    let log = SharedLog::default();
    let mut h = Harness::recording(
        config()
            .scratchpad(Scratchpad::new("term", cmd(["true"])).app_id("scratch-term"))
            .rule(
                RuleBuilder::app_id("editor-3")
                    .workspace(3)
                    .example_match("editor-3"),
            )
            .build(),
        vec![
            OutputSpec::new("DP-1", 1920, 1080),
            OutputSpec::new("DP-2", 1280, 1024).at(1920, 0),
        ],
        Box::new(log.clone()),
    );
    let mut ipc = h.ipc();
    let mut client = h.client();
    for round in 0..8 {
        let parent = client.toplevel(&mut h.comp, &format!("editor-{round}"));
        client.draw(&mut h.comp, &parent.surface, 800, 600);
        let dialog = client.toplevel_with(&mut h.comp, &format!("dialog-{round}"), |t| {
            t.set_parent(Some(&parent.role));
        });
        client.draw(&mut h.comp, &dialog.surface, 400, 300);
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "toggle_scratchpad", "args": "term"}),
        );
        let pad = client.toplevel(&mut h.comp, "scratch-term");
        client.draw(&mut h.comp, &pad.surface, 640, 480);
        step(&mut h, Duration::from_millis(250));
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "toggle_scratchpad", "args": "term"}),
        );
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "focus_output", "args": "next"}),
        );
        client.destroy(&mut h.comp, &dialog);
        if round % 2 == 1 {
            h.comp.remove_output("DP-2");
            step(&mut h, Duration::from_millis(100));
            h.comp
                .add_output(&OutputSpec::new("DP-2", 1280, 1024).at(1920, 0));
        } else {
            h.comp.change_output(
                "DP-2",
                &OutputSpec::new("DP-2", 1280, 1024).at(1920, 0).scale(1.25),
            );
        }
        client.destroy(&mut h.comp, &pad);
        step(&mut h, Duration::from_millis(250));
    }
    check(h, &log, "outputs-scratchpads-dialogs");
}

#[test]
fn layout_switching_under_animation_replays() {
    let log = SharedLog::default();
    let mut h = Harness::recording(
        config()
            .border(2.0, "#7aa2f7", "#3b4261", "#f7768e")
            .gaps(4.0, 8.0)
            .build(),
        vec![OutputSpec::new(OUTPUT, 1920, 1080)],
        Box::new(log.clone()),
    );
    let mut ipc = h.ipc();
    let mut client = h.client();
    let mut windows = Vec::new();
    for n in 0..5 {
        let window = client.toplevel(&mut h.comp, &format!("w{n}"));
        client.draw(&mut h.comp, &window.surface, 600, 400);
        windows.push(window);
    }
    for round in 0..20 {
        let layout = ["scroll", "stack", "grid"][round % 3];
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "set_layout", "args": layout}),
        );
        step(&mut h, Duration::from_millis(40));
        action(&mut h, &mut ipc, &json!({"type": "focus_next"}));
        action(&mut h, &mut ipc, &json!({"type": "cycle_layout"}));
        step(&mut h, Duration::from_millis(40));
        action(
            &mut h,
            &mut ipc,
            &json!({"type": "move_column", "args": "right"}),
        );
        step(&mut h, Duration::from_millis(40));
    }
    check(h, &log, "layout-animation");
}

#[test]
fn windows_drawing_late_replay() {
    let log = SharedLog::default();
    let mut h = Harness::recording(
        config()
            .scratchpad(Scratchpad::new("term", cmd(["true"])).app_id("scratch-term"))
            .rule(
                RuleBuilder::app_id("mail")
                    .workspace(2)
                    .example_match("mail"),
            )
            .build(),
        vec![OutputSpec::new(OUTPUT, 1920, 1080)],
        Box::new(log.clone()),
    );
    let mut ipc = h.ipc();
    let mut client = h.client();
    let mut open = Vec::new();
    for round in 0..10 {
        let late = client.pending_toplevel(&mut h.comp, &format!("late-{round}"));
        let quick = client.toplevel(&mut h.comp, &format!("quick-{round}"));
        late.role.set_title(format!("late {round}"));
        if round % 2 == 0 {
            late.role.set_app_id("mail".to_owned());
        }
        late.surface.commit();
        client.flush();
        h.idle();
        let gone = client.pending_toplevel(&mut h.comp, &format!("gone-{round}"));
        action(&mut h, &mut ipc, &json!({"type": "focus_prev"}));
        client.destroy(&mut h.comp, &gone);
        if round % 3 == 0 {
            action(
                &mut h,
                &mut ipc,
                &json!({"type": "toggle_scratchpad", "args": "term"}),
            );
            let pad = client.pending_toplevel(&mut h.comp, "scratch-term");
            step(&mut h, Duration::from_secs(11));
            let (w, hh) = client.last_configure(&pad).size;
            client.draw(&mut h.comp, &pad.surface, w, hh);
            step(&mut h, Duration::from_millis(250));
            client.destroy(&mut h.comp, &pad);
        }
        let (w, hh) = client.last_configure(&late).size;
        client.draw(&mut h.comp, &late.surface, w.max(1), hh.max(1));
        step(&mut h, Duration::from_millis(300));
        open.push(late);
        open.push(quick);
        if open.len() > 6 {
            let closing = open.remove(0);
            client.destroy(&mut h.comp, &closing);
        }
    }
    check(h, &log, "pending-windows");
}

#[test]
fn a_full_disk_stops_recording_and_not_the_session() {
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut h = Harness::recording(
        config().build(),
        vec![OutputSpec::new(OUTPUT, 1920, 1080)],
        Box::new(full),
    );
    assert!(!h.comp.is_recording());
    let mut client = h.client();
    client.toplevel(&mut h.comp, "a");
    assert_eq!(h.snapshot().workspaces[0].columns.len(), 1);
    assert!(h.comp.is_running());
}
