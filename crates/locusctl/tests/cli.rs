#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};

use serde_json::{Value, json};

/// A server thread that accepts one connection; for each step it reads one
/// request and writes the step's replies with `"id"` set to the request's,
/// then closes the connection. Returns the requests it read.
fn serve(dir: &Path, script: Vec<Vec<Value>>) -> (PathBuf, JoinHandle<Vec<Value>>) {
    let path = dir.join("locus.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut seen = Vec::new();
        for replies in script {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let request: Value = serde_json::from_str(&line).unwrap();
            for mut reply in replies {
                reply["v"] = json!(1);
                if reply.get("id").is_none() {
                    reply["id"] = request["id"].clone();
                }
                writeln!(writer, "{reply}").unwrap();
            }
            seen.push(request);
        }
        seen
    });
    (path, handle)
}

fn locusctl(socket: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_locusctl"));
    command
        .env_remove("LOCUS_SOCKET")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("WAYLAND_DISPLAY");
    if let Some(socket) = socket {
        command.env("LOCUS_SOCKET", socket);
    }
    command.args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn snapshot() -> Value {
    json!({
        "outputs": [],
        "workspaces": [{
            "output": 1, "number": 1, "active": true, "layout": "scroll", "scroll": 0.0,
            "focus": 5, "urgent": false,
            "columns": [{"window": 5, "width": {"proportion": 1.0}, "app_id": "foot", "title": "~"}],
            "track": {"columns": [{"window": 5, "width": 1920.0}], "scroll": 0.0,
                      "viewport_width": 1920.0, "focused": 5}
        }],
        "overlays": [],
        "scratchpads": [],
        "focused_output": 1,
        "focused_window": 5
    })
}

#[test]
fn state_prints_the_snapshot_as_json() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({"type": "state", "state": snapshot()})]],
    );
    let output = locusctl(Some(&path), &["state"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed: Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(printed, snapshot());
    assert_eq!(stdout(&output).lines().count(), 1);
    assert_eq!(server.join().unwrap()[0]["type"], "state");
}

#[test]
fn debug_state_is_pretty() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({"type": "state", "state": snapshot()})]],
    );
    let output = locusctl(Some(&path), &["debug", "state", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed: Value = serde_json::from_str(&stdout(&output)).unwrap();
    let mut expected = snapshot();
    expected["xwayland"] = Value::Null;
    expected["keyboard"] = Value::Null;
    expected["toplevels"] = json!([]);
    assert_eq!(printed, expected);
    assert!(stdout(&output).lines().count() > 10);
    server.join().unwrap();
}

#[test]
fn debug_state_shows_the_x_display_keyboard_layout_and_toplevels() {
    let dir = tempfile::tempdir().unwrap();
    let xwayland = json!({"display": ":1", "running": true, "client_windows": 2});
    let keyboard = json!({"index": 1, "short": "ua", "name": "Ukrainian"});
    let toplevels = json!([{
        "window": null,
        "app_id": "flameshot",
        "title": null,
        "pid": 77,
        "status": "unannounced",
        "configured": true,
        "buffer": true,
    }]);
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({
            "type": "state",
            "state": snapshot(),
            "xwayland": xwayland,
            "keyboard": keyboard,
            "toplevels": toplevels,
        })]],
    );
    let output = locusctl(Some(&path), &["debug", "state"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed: Value = serde_json::from_str(&stdout(&output)).unwrap();
    let mut expected = snapshot();
    expected["xwayland"] = xwayland;
    expected["keyboard"] = keyboard;
    expected["toplevels"] = toplevels;
    assert_eq!(printed, expected);
    server.join().unwrap();
}

#[test]
fn action_sends_the_action_and_prints_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = locusctl(
        Some(&path),
        &["action", "send-to-workspace", "3", "--follow"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let seen = server.join().unwrap();
    assert_eq!(seen[0]["v"], 1);
    assert_eq!(seen[0]["type"], "action");
    assert_eq!(
        seen[0]["action"],
        json!({"type": "send_to_workspace", "args": {"target": {"number": 3}, "follow": true}})
    );
}

#[test]
fn bar_text_sets_joined_text_or_clears() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = locusctl(Some(&path), &["bar-text", "mode", "resize", "-x"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let seen = server.join().unwrap();
    assert_eq!(seen[0]["type"], "set_bar_text");
    assert_eq!(seen[0]["name"], "mode");
    assert_eq!(seen[0]["text"], "resize -x");

    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = locusctl(Some(&path), &["bar-text", "mode"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let seen = server.join().unwrap();
    assert_eq!(
        seen[0],
        json!({"v": 1, "id": 1, "type": "set_bar_text", "name": "mode", "text": null})
    );
}

#[test]
fn bar_texts_prints_one_line_each() {
    let reply = json!({"type": "bar_texts", "texts": {"mode": "resize", "vpn": "on air"}});
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![reply.clone()]]);
    let output = locusctl(Some(&path), &["bar-texts"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "mode resize\nvpn on air\n");
    assert_eq!(server.join().unwrap()[0]["type"], "bar_texts");

    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![reply]]);
    let output = locusctl(Some(&path), &["bar-texts", "--json"]);
    let printed: Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(printed["texts"]["vpn"], "on air");
    server.join().unwrap();
}

#[test]
fn json_flag_prints_the_reply_message() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = locusctl(Some(&path), &["--json", "action", "focus-next"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "{\"type\":\"ok\"}\n");
    server.join().unwrap();
}

#[test]
fn windows_and_workspaces_print_one_line_each() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({"type": "windows", "windows": [
            {"id": 5, "app_id": "foot", "title": "~", "kind": "tile", "output": 1,
             "workspace": 1, "focused": true},
            {"id": 6, "app_id": null, "title": null, "kind": "scratchpad", "output": null,
             "workspace": null, "focused": false}
        ]})]],
    );
    let output = locusctl(Some(&path), &["windows"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "5 tile output=1 workspace=1 app_id=foot title=\"~\" focused\n6 scratchpad\n"
    );
    server.join().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![
            json!({"type": "workspaces", "workspaces": snapshot()["workspaces"]}),
        ]],
    );
    let output = locusctl(Some(&path), &["workspaces"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "1/1 scroll 1 window active\n");
    server.join().unwrap();
}

#[test]
fn version_prints_both_versions() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![
            json!({"type": "version", "protocol": 1, "compositor": "0.1.0"}),
        ]],
    );
    let output = locusctl(Some(&path), &["version"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "locus 0.1.0 (protocol 1)\n");
    server.join().unwrap();
}

#[test]
fn subscribe_prints_events_until_the_server_closes() {
    let dir = tempfile::tempdir().unwrap();
    let focus = json!({"type": "focus_changed", "window": 3});
    let urgent = json!({"type": "urgent", "window": 4});
    let (path, server) = serve(
        dir.path(),
        vec![vec![
            json!({"type": "subscribed", "topics": ["focus", "urgent"]}),
            json!({"type": "event", "event": focus, "id": null}),
            json!({"type": "event", "event": urgent, "id": null}),
        ]],
    );
    let output = locusctl(Some(&path), &["subscribe", "focus", "urgent"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let lines: Vec<Value> = stdout(&output)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines, [focus, urgent]);
    let seen = server.join().unwrap();
    assert_eq!(seen[0]["topics"], json!(["focus", "urgent"]));
}

#[test]
fn a_remote_error_exits_1_with_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({
            "type": "error",
            "code": "unsupported_version",
            "message": "protocol version 1 is not supported; this server speaks 2"
        })]],
    );
    let output = locusctl(Some(&path), &["state"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "error[unsupported_version]: protocol version 1 is not supported; this server speaks 2\n"
    );
    server.join().unwrap();
}

#[test]
fn an_unexpected_reply_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = locusctl(Some(&path), &["state"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error[unexpected_reply]"),
        "{}",
        stderr(&output)
    );
    server.join().unwrap();
}

#[test]
fn no_socket_exits_1() {
    let output = locusctl(None, &["version"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error[socket_not_found]: "),
        "{}",
        stderr(&output)
    );
}

#[test]
fn nothing_listening_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    let output = locusctl(Some(&dir.path().join("none.sock")), &["version"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error[connect]: "),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_socket_flag_wins_over_the_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![json!({"type": "ok"})]]);
    let output = Command::new(env!("CARGO_BIN_EXE_locusctl"))
        .env("LOCUS_SOCKET", dir.path().join("elsewhere.sock"))
        .args(["action", "--socket", path.to_str().unwrap(), "close"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    server.join().unwrap();
}

#[test]
fn usage_errors_exit_2() {
    let output = locusctl(None, &["action", "set-layout", "diagonal"]);
    assert_eq!(output.status.code(), Some(2));
    let output = locusctl(None, &["action", "json", "{\"type\":\"warp\"}"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn debug_frames_prints_each_output_and_can_reset() {
    let spread = |p50: f64, max: f64| json!({"p50": p50, "p95": max, "p99": max, "max": max});
    let reply = json!({"type": "frame_stats", "outputs": [
        {"output": "DP-1", "frames": 600, "cpu_us": spread(210.0, 1250.5),
         "build_us": spread(120.0, 700.0), "render_us": spread(90.0, 550.5),
         "busy_us": spread(180.0, 900.0),
         "damage": spread(0.02, 1.0), "elements": spread(12.0, 15.0)},
        {"output": "HDMI-A-1", "frames": 0, "cpu_us": spread(0.0, 0.0),
         "damage": null, "elements": spread(0.0, 0.0)},
    ]});
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(dir.path(), vec![vec![reply]]);
    let output = locusctl(Some(&path), &["debug", "frames", "--reset"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "DP-1: 600 frames\n\
         \x20 cpu_us    p50 210.0    p95 1250.5   p99 1250.5   max 1250.5\n\
         \x20 build_us  p50 120.0    p95 700.0    p99 700.0    max 700.0\n\
         \x20 render_us p50 90.0     p95 550.5    p99 550.5    max 550.5\n\
         \x20 busy_us   p50 180.0    p95 900.0    p99 900.0    max 900.0\n\
         \x20 damage_%  p50 2.0      p95 100.0    p99 100.0    max 100.0\n\
         \x20 elements  p50 12.0     p95 15.0     p99 15.0     max 15.0\n\
         HDMI-A-1: 0 frames\n\
         \x20 cpu_us    p50 0.0      p95 0.0      p99 0.0      max 0.0\n\
         \x20 damage_%  not reported by this backend\n\
         \x20 elements  p50 0.0      p95 0.0      p99 0.0      max 0.0\n"
    );
    let sent = server.join().unwrap();
    assert_eq!(sent[0]["type"], "frame_stats");
    assert_eq!(sent[0]["reset"], true);
}

#[test]
fn debug_log_reads_and_sets_the_filter() {
    for (args, filter, printed) in [
        (&["debug", "log"][..], Value::Null, "locus=info"),
        (
            &["debug", "log", "locus=debug"][..],
            json!("locus=debug"),
            "locus=debug",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (path, server) = serve(
            dir.path(),
            vec![vec![json!({"type": "log_filter", "filter": printed})]],
        );
        let output = locusctl(Some(&path), args);
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(stdout(&output), format!("{printed}\n"));
        let requests = server.join().unwrap();
        assert_eq!(requests[0]["type"], "log_filter");
        assert_eq!(requests[0].get("filter"), Some(&filter));
    }
}

#[test]
fn debug_log_reports_an_invalid_filter() {
    let dir = tempfile::tempdir().unwrap();
    let (path, server) = serve(
        dir.path(),
        vec![vec![json!({
            "type": "error",
            "code": "invalid_request",
            "message": "log filter \"locus=[\" not valid: bad",
        })]],
    );
    let output = locusctl(Some(&path), &["debug", "log", "locus=["]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error[invalid_request]: "),
        "{}",
        stderr(&output)
    );
    assert_eq!(stdout(&output), "");
    server.join().unwrap();
}

#[test]
fn lock_waits_until_the_screen_is_locked() {
    let dir = tempfile::tempdir().unwrap();
    let event = |locked: bool| json!({"type": "event", "id": null, "event": {"type": "lock_changed", "locked": locked}});
    let (path, server) = serve(
        dir.path(),
        vec![
            vec![json!({"type": "subscribed", "topics": ["lock"]})],
            vec![event(false), json!({"type": "ok"}), event(true)],
        ],
    );
    let output = locusctl(Some(&path), &["lock"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    let seen = server.join().unwrap();
    assert_eq!(seen[0]["topics"], json!(["lock"]));
    assert_eq!(seen[1]["action"], json!({"type": "lock"}));
}

#[test]
fn lock_reports_a_locked_screen_as_done_and_a_failure_as_one() {
    for (code, status, printed) in [("locked", 0, ""), ("internal", 1, "error[internal]: no\n")] {
        let dir = tempfile::tempdir().unwrap();
        let (path, server) = serve(
            dir.path(),
            vec![
                vec![json!({"type": "subscribed", "topics": ["lock"]})],
                vec![json!({"type": "error", "code": code, "message": "no"})],
            ],
        );
        let output = locusctl(Some(&path), &["lock"]);
        assert_eq!(output.status.code(), Some(status), "{code}");
        assert_eq!(stderr(&output), printed);
        server.join().unwrap();
    }
}
