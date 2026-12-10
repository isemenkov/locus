#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

//! What Locus survives: children that die, stop or misbehave, and clients
//! that break protocol, vanish mid-operation or stop reading. Every test
//! ends with the loop still dispatching, `wm`'s invariants holding and a
//! new client still configured.
//!
//! Pinned elsewhere: an IPC subscriber that never reads
//! (`ipc.rs`), a satellite that exits and is restarted by the next X client
//! (`xwayland.rs`), a session locker that dies (`session_lock.rs`).

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{
    Anchor, BTN_LEFT, Client, ClientData, Harness, OUTPUT, PopupParent, Toplevel, config, drawn,
};
use locus_compositor::{ClientSpec, HeadlessSpec, Layer, OutputSpec};
use locus_config::{Config, Scratchpad, cmd};
use locus_core::Command;
use serde_json::json;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::WlDataSource;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

delegate_noop!(ClientData: ignore WlDataDeviceManager);
delegate_noop!(ClientData: ignore WlDataSource);
delegate_noop!(ClientData: ignore WlDataOffer);
delegate_noop!(ClientData: ignore ZwlrScreencopyManagerV1);
delegate_noop!(ClientData: ignore ZwlrScreencopyFrameV1);
delegate_noop!(ClientData: ExtImageCaptureSourceV1);
delegate_noop!(ClientData: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(ClientData: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(ClientData: ExtImageCopyCaptureManagerV1);
delegate_noop!(ClientData: ignore ExtImageCopyCaptureSessionV1);
delegate_noop!(ClientData: ignore ExtImageCopyCaptureFrameV1);
delegate_noop!(ClientData: ignore ExtForeignToplevelHandleV1);

type Handles = Arc<Mutex<Vec<ExtForeignToplevelHandleV1>>>;

impl Dispatch<ExtForeignToplevelListV1, Handles> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        handles: &Handles,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            handles.lock().unwrap().push(toplevel);
        }
    }

    event_created_child!(ClientData, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<WlDataDevice, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &WlDataDevice,
        _: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(ClientData, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

/// The loop still dispatches, `wm` is consistent and a new client still
/// gets its window configured and drawn.
fn still_serving(h: &mut Harness) {
    h.idle();
    assert!(h.comp.is_running());
    h.comp.wm().check_invariants();
    let mut probe = h.client();
    let window = probe.toplevel(&mut h.comp, "probe");
    let (w, hh) = probe.last_configure(&window).size;
    probe.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    let id = h.id("probe");
    assert!(
        drawn(&h.frame(OUTPUT)).iter().any(|(w, _)| *w == id),
        "the probe is drawn"
    );
    probe.destroy(&mut h.comp, &window);
    h.comp.wm().check_invariants();
}

/// A drawn window `app` of `client`.
fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    window
}

/// Clicks the centre of `app`'s tile; returns the button serial `client`
/// got.
fn click(h: &mut Harness, client: &mut Client, app: &str) -> u32 {
    let id = h.id(app);
    let (_, rect) = drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == id)
        .expect("tile drawn");
    h.comp
        .pointer_move(OUTPUT, rect.center().x, rect.center().y);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
    client.roundtrip(&mut h.comp);
    client
        .data
        .button_serial
        .unwrap_or_else(|| panic!("click on {app} not delivered"))
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn with_bar(config: Config, bar: &Path) -> Harness {
    Harness::try_new(
        config,
        HeadlessSpec {
            outputs: vec![OutputSpec::new(OUTPUT, 1920, 1080)],
            bar: ClientSpec::Command(Command::new([bar.to_str().unwrap()]).unwrap()),
            ..HeadlessSpec::default()
        },
    )
    .unwrap()
}

fn signal(pid: u32, signal: &str) {
    let status = std::process::Command::new("kill")
        .args([format!("-{signal}"), pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// The process state letter from `/proc/<pid>/stat` (`T`: stopped).
fn process_state(pid: u32) -> Option<char> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(") ")?.1.chars().next()
}

/// A config whose bar hand-off is larger than a pipe buffer (64 KiB).
fn large_handoff() -> Config {
    let big = "x".repeat(128 * 1024);
    config()
        .scratchpad(Scratchpad::new("big", cmd(["echo", big.as_str()])).app_id("big"))
        .build()
}

#[test]
fn a_killed_bar_releases_its_zone_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let bar = script(dir.path(), "bar", "exec sleep 30");
    let mut h = with_bar(config().build(), &bar);
    let mut bar_client = h.client();
    bar_client.bar(&mut h.comp, Some(OUTPUT), Anchor::Top, 30);
    h.idle();
    assert_eq!(h.comp.usable_area(OUTPUT).unwrap().size.height, 1050.0);

    signal(h.comp.bar_pid().unwrap(), "KILL");
    drop(bar_client);
    h.idle();
    assert_eq!(h.comp.usable_area(OUTPUT).unwrap().size.height, 1080.0);
    assert_eq!(h.snapshot().outputs[0].area.size.height, 1080.0);
    h.wait_for("the bar to be reaped", |h| {
        h.comp.tick();
        h.comp.bar_restart_in().is_some()
    });
    h.clock.advance(Duration::from_secs(1));
    h.comp.tick();
    assert_eq!(h.comp.bar_spawns(), 2);

    let mut bar_client = h.client();
    bar_client.bar(&mut h.comp, Some(OUTPUT), Anchor::Top, 30);
    h.idle();
    assert_eq!(h.comp.usable_area(OUTPUT).unwrap().size.height, 1050.0);
    still_serving(&mut h);
    signal(h.comp.bar_pid().unwrap(), "KILL");
}

#[test]
fn a_stopped_bar_with_a_large_handoff_does_not_stop_the_loop() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("handoff.json");
    let bar = script(
        dir.path(),
        "bar",
        &format!(
            "kill -STOP $$\ncat > '{0}.part' && mv '{0}.part' '{0}'\nexec sleep 30",
            out.display()
        ),
    );
    let mut h = with_bar(large_handoff(), &bar);
    let pid = h.comp.bar_pid().unwrap();
    h.wait_for("the bar to stop", |_| process_state(pid) == Some('T'));
    let until = Instant::now() + Duration::from_secs(1);
    let mut client = h.client();
    while Instant::now() < until {
        let window = client.toplevel(&mut h.comp, "busy");
        client.destroy(&mut h.comp, &window);
    }
    still_serving(&mut h);

    signal(pid, "CONT");
    h.wait_for("the bar to read its hand-off", |_| out.exists());
    let handoff: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(
        handoff["scratchpads"][0]["command"][1]
            .as_str()
            .unwrap()
            .len(),
        128 * 1024
    );
    signal(pid, "KILL");
}

#[test]
fn a_bar_exiting_during_its_handoff_is_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let bar = script(dir.path(), "bar", "head -c 100 > /dev/null\nexit 1");
    let mut h = with_bar(large_handoff(), &bar);
    h.wait_for("the bar to exit", |h| {
        h.comp.tick();
        h.comp.bar_restart_in().is_some()
    });
    still_serving(&mut h);
}

#[test]
fn a_child_ignoring_sigterm_does_not_hold_up_quit() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    let line = format!(
        "trap '' TERM; echo $$ > '{0}.part' && mv '{0}.part' '{0}'; exec sleep 30",
        pidfile.display()
    );
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "spawn", "args": ["sh", "-c", line]}}),
    );
    assert_eq!(reply["type"], "ok", "{reply}");
    h.wait_for("the child", |_| pidfile.exists());
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "quit"}}),
    );
    assert_eq!(reply["type"], "ok");
    assert!(!h.comp.is_running());
    assert!(process_state(pid).is_some(), "the child is left running");
    signal(pid, "KILL");
}

#[test]
fn a_client_vanishing_with_a_popup_grab() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut gtk = h.client();
    let mut other = h.client();
    let a = window(&mut h, &mut gtk, "a");
    window(&mut h, &mut other, "b");
    let serial = click(&mut h, &mut gtk, "a");
    let menu = gtk.popup_on(
        &mut h.comp,
        PopupParent::Window(&a),
        (100, 100),
        (10, 10, 1, 1),
        |_| {},
        Some(serial),
    );
    gtk.draw(&mut h.comp, &menu.surface.clone(), 100, 100);
    h.idle();
    drop(gtk);
    h.idle();
    assert_eq!(h.snapshot().focused_window, Some(h.id("b")));
    click(&mut h, &mut other, "b");
    still_serving(&mut h);
}

#[test]
fn a_client_vanishing_before_acking_its_first_configure() {
    let mut h = Harness::new(config().build());
    let client = h.client();
    let surface = client.compositor().create_surface(client.qh(), ());
    let xdg = client
        .data
        .wm_base
        .as_ref()
        .unwrap()
        .get_xdg_surface(&surface, client.qh(), 0);
    let toplevel = xdg.get_toplevel(client.qh(), 0);
    toplevel.set_app_id("unacked".into());
    surface.commit();
    client.flush();
    h.idle();
    assert!(h.comp.window("unacked").is_some(), "pending");
    drop(client);
    h.idle();
    assert_eq!(h.comp.window("unacked"), None);
    assert_eq!(h.snapshot().workspaces[0].columns.len(), 0);
    still_serving(&mut h);
}

#[test]
fn a_client_vanishing_mid_capture() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    window(&mut h, &mut client, "a");
    let manager: ZwlrScreencopyManagerV1 = client.bind(3, ());
    let output = client.outputs()[0].clone();
    let frame = manager.capture_output(0, &output, client.qh(), ());
    client.roundtrip(&mut h.comp);
    let (buffer, _file) = client.shm_buffer(
        1920,
        1080,
        wayland_client::protocol::wl_shm::Format::Xrgb8888,
    );
    frame.copy_with_damage(&buffer);
    client.flush();
    h.comp.dispatch(Duration::ZERO).unwrap();
    drop(client);
    h.idle();
    still_serving(&mut h);
}

/// Sessions on the first output and on every listed window.
fn capture_sessions(h: &mut Harness, client: &mut Client) -> Vec<ExtImageCopyCaptureSessionV1> {
    let handles = Handles::default();
    let _list: ExtForeignToplevelListV1 = client.bind(1, Arc::clone(&handles));
    client.roundtrip(&mut h.comp);
    let outputs: ExtOutputImageCaptureSourceManagerV1 = client.bind(1, ());
    let windows: ExtForeignToplevelImageCaptureSourceManagerV1 = client.bind(1, ());
    let output = client.outputs()[0].clone();
    let mut sources = vec![outputs.create_source(&output, client.qh(), ())];
    for handle in handles.lock().unwrap().iter() {
        sources.push(windows.create_source(handle, client.qh(), ()));
    }
    let manager: ExtImageCopyCaptureManagerV1 = client.bind(1, ());
    sources
        .iter()
        .map(|source| manager.create_session(source, Options::PaintCursors, client.qh(), ()))
        .collect()
}

#[test]
fn a_client_vanishing_mid_image_copy_capture() {
    for fence in [None, Some(false)] {
        let mut h = Harness::new(config().build());
        h.comp.capture_fences(fence);
        let mut app = h.client();
        window(&mut h, &mut app, "a");
        let mut client = h.client();
        let sessions = capture_sessions(&mut h, &mut client);
        assert_eq!(sessions.len(), 2);
        let (buffer, _file) = client.shm_buffer(
            1920,
            1080,
            wayland_client::protocol::wl_shm::Format::Xrgb8888,
        );
        for session in &sessions {
            for _ in 0..2 {
                let frame = session.create_frame(client.qh(), ());
                frame.attach_buffer(&buffer);
                frame.capture();
                client.roundtrip(&mut h.comp);
                frame.destroy();
            }
            let frame = session.create_frame(client.qh(), ());
            frame.attach_buffer(&buffer);
            frame.capture();
        }
        client.flush();
        h.comp.dispatch(Duration::ZERO).unwrap();
        drop(client);
        h.idle();
        h.comp.signal_capture_fences();
        still_serving(&mut h);
    }
}

#[test]
fn a_client_vanishing_with_the_clipboard() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut owner = h.client();
    let mut other = h.client();
    window(&mut h, &mut owner, "a");
    window(&mut h, &mut other, "b");
    let other_manager: WlDataDeviceManager = other.bind(3, ());
    let _other_device = other_manager.get_data_device(other.seat(), other.qh(), ());
    let serial = click(&mut h, &mut owner, "a");
    let manager: WlDataDeviceManager = owner.bind(3, ());
    let device = manager.get_data_device(owner.seat(), owner.qh(), ());
    let source = manager.create_data_source(owner.qh(), ());
    source.offer("text/plain".into());
    device.set_selection(Some(&source), serial);
    owner.roundtrip(&mut h.comp);
    drop(owner);
    h.idle();
    click(&mut h, &mut other, "b");
    other.roundtrip(&mut h.comp);
    still_serving(&mut h);
}

#[test]
fn acking_a_configure_never_sent_fails_that_client_only() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut bad = h.client();
    let mut good = h.client();
    let window = window(&mut h, &mut bad, "bad");
    let kept = self::window(&mut h, &mut good, "good");
    window.xdg.ack_configure(0xdead_beef);
    assert!(bad.try_roundtrip(&mut h.comp).is_err());
    h.idle();
    assert_eq!(h.comp.window("bad"), None, "the client is disconnected");
    good.roundtrip(&mut h.comp);
    assert_ne!(good.window(&kept).configures.len(), 0);
    still_serving(&mut h);
}

#[test]
fn a_buffer_larger_than_its_tile_is_drawn_at_the_tile() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "big");
    client.draw(&mut h.comp, &window.surface.clone(), 3000, 2000);
    h.idle();
    let id = h.id("big");
    let content = h.frame(OUTPUT).iter().find_map(|layer| match *layer {
        Layer::Surface {
            window, content, ..
        } if window == id => Some(content),
        _ => None,
    });
    assert_eq!(
        content.map(|c| (c.size.width, c.size.height)),
        Some((1920.0, 1080.0))
    );
    still_serving(&mut h);
}

#[test]
fn a_long_title_and_app_id() {
    let mut h = Harness::new(config().build());
    let mut ipc = h.ipc();
    let mut client = h.client();
    let long = "t".repeat(3000);
    let window = client.toplevel_with(&mut h.comp, &long, |t| t.set_title(long.clone()));
    h.idle();
    let snapshot = h.snapshot();
    let column = &snapshot.workspaces[0].columns[0];
    assert_eq!(column.title.as_deref().map(str::len), Some(3000));
    assert_eq!(column.app_id.as_deref().map(str::len), Some(3000));
    let reply = ipc.request(&mut h.comp, json!({"type": "windows"}));
    assert_eq!(reply["windows"][0]["title"].as_str().unwrap().len(), 3000);
    client.destroy(&mut h.comp, &window);
    still_serving(&mut h);
}

#[test]
fn a_thousand_map_unmap_cycles() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    for n in 0..1000 {
        let window = client.pending_toplevel(&mut h.comp, &format!("cycle-{}", n % 7));
        if n % 3 == 0 {
            client.draw(&mut h.comp, &window.surface.clone(), 640, 480);
            client.unmap(&mut h.comp, &window.surface.clone());
        }
        client.destroy(&mut h.comp, &window);
    }
    assert!(h.snapshot().workspaces.iter().all(|w| w.columns.is_empty()));
    still_serving(&mut h);
}

#[test]
fn a_client_that_stops_reading() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut stuck = h.client();
    window(&mut h, &mut stuck, "stuck");
    let mut good = h.client();
    let kept = window(&mut h, &mut good, "good");
    let before = good.window(&kept).configures.len();
    for n in 0..3000 {
        let width = if n % 2 == 0 { 1920 } else { 1600 };
        h.comp
            .change_output(OUTPUT, &OutputSpec::new(OUTPUT, width, 1080));
        good.roundtrip(&mut h.comp);
        if h.comp.window("stuck").is_none() {
            break;
        }
    }
    assert_eq!(
        h.comp.window("stuck"),
        None,
        "a full socket buffer disconnects the client"
    );
    assert!(good.window(&kept).configures.len() > before);
    still_serving(&mut h);
    drop(stuck);
}

mod randomised {
    use proptest::prelude::*;

    use super::*;

    /// One step of a client script. Indices pick among the client's
    /// windows modulo their number.
    #[derive(Clone, Debug)]
    enum Op {
        Toplevel(usize),
        Destroy(usize, usize),
        SetParent(usize, usize, usize),
        SetTitle(usize, usize, String),
        FixedSize(usize, usize, i32),
        Commit(usize, usize, Option<(i32, i32)>),
        AckStale(usize, usize),
        Popup(usize, usize),
        /// Sessions on the output and every window, for the other ops to
        /// capture.
        Sessions(usize),
        /// Captures into a buffer of that size.
        Capture(usize, usize, (i32, i32)),
        EndFrame(usize, usize),
        EndSession(usize, usize),
        Disconnect(usize),
        Action(usize),
    }

    fn op() -> impl Strategy<Value = Op> {
        let c = 0..3usize;
        let w = 0..8usize;
        prop_oneof![
            4 => c.clone().prop_map(Op::Toplevel),
            2 => (c.clone(), w.clone()).prop_map(|(c, w)| Op::Destroy(c, w)),
            2 => (c.clone(), w.clone(), w.clone()).prop_map(|(c, a, b)| Op::SetParent(c, a, b)),
            2 => (c.clone(), w.clone(), "[a-z ]{0,12}").prop_map(|(c, w, t)| Op::SetTitle(c, w, t)),
            1 => (c.clone(), w.clone(), 50..800i32).prop_map(|(c, w, s)| Op::FixedSize(c, w, s)),
            4 => (c.clone(), w.clone(), proptest::option::of((1..2500i32, 1..1500i32)))
                .prop_map(|(c, w, s)| Op::Commit(c, w, s)),
            1 => (c.clone(), w.clone()).prop_map(|(c, w)| Op::AckStale(c, w)),
            2 => (c.clone(), w.clone()).prop_map(|(c, w)| Op::Popup(c, w)),
            1 => c.clone().prop_map(Op::Sessions),
            3 => (c.clone(), w.clone(), prop_oneof![
                Just((1920, 1080)),
                Just((960, 1080)),
                (1..2500i32, 1..1500i32),
            ])
                .prop_map(|(c, w, s)| Op::Capture(c, w, s)),
            2 => (c.clone(), w.clone()).prop_map(|(c, w)| Op::EndFrame(c, w)),
            1 => (c.clone(), w.clone()).prop_map(|(c, w)| Op::EndSession(c, w)),
            1 => c.clone().prop_map(Op::Disconnect),
            3 => (0..8usize).prop_map(Op::Action),
        ]
    }

    impl Op {
        fn client(&self) -> Option<usize> {
            match self {
                Op::Toplevel(c)
                | Op::Destroy(c, _)
                | Op::SetParent(c, _, _)
                | Op::SetTitle(c, _, _)
                | Op::FixedSize(c, _, _)
                | Op::Commit(c, _, _)
                | Op::AckStale(c, _)
                | Op::Popup(c, _)
                | Op::Sessions(c)
                | Op::Capture(c, _, _)
                | Op::EndFrame(c, _)
                | Op::EndSession(c, _)
                | Op::Disconnect(c) => Some(*c),
                Op::Action(_) => None,
            }
        }
    }

    fn pick(index: usize, len: usize) -> Option<usize> {
        index.checked_rem(len)
    }

    struct Slot {
        client: Option<Client>,
        windows: Vec<Toplevel>,
        sessions: Vec<(
            ExtImageCopyCaptureSessionV1,
            Option<ExtImageCopyCaptureFrameV1>,
        )>,
    }

    impl Slot {
        fn gone(&mut self) {
            self.client = None;
            self.windows.clear();
            self.sessions.clear();
        }

        fn capture(&mut self, h: &mut Harness, op: &Op) {
            let Some(client) = self.client.as_mut() else {
                return;
            };
            match op {
                Op::Sessions(_) => {
                    let sessions = capture_sessions(h, client);
                    self.sessions
                        .extend(sessions.into_iter().map(|session| (session, None)));
                }
                Op::Capture(_, s, (width, height)) => {
                    if let Some(i) = pick(*s, self.sessions.len()) {
                        let (session, frame) = &mut self.sessions[i];
                        if let Some(frame) = frame.take() {
                            frame.destroy();
                        }
                        let buffer = client.buffer(*width, *height);
                        let next = session.create_frame(client.qh(), ());
                        next.attach_buffer(&buffer);
                        next.capture();
                        *frame = Some(next);
                    }
                }
                Op::EndFrame(_, s) => {
                    if let Some(i) = pick(*s, self.sessions.len())
                        && let Some(frame) = self.sessions[i].1.take()
                    {
                        frame.destroy();
                    }
                }
                Op::EndSession(_, s) => {
                    if let Some(i) = pick(*s, self.sessions.len()) {
                        self.sessions.remove(i).0.destroy();
                    }
                }
                _ => {}
            }
        }
    }

    const ACTIONS: [&str; 8] = [
        r#"{"type":"focus_next"}"#,
        r#"{"type":"focus_prev"}"#,
        r#"{"type":"move_column","args":"left"}"#,
        r#"{"type":"cycle_layout"}"#,
        r#"{"type":"close"}"#,
        r#"{"type":"focus_workspace","args":{"number":2}}"#,
        r#"{"type":"send_to_workspace","args":{"target":{"number":1},"follow":true}}"#,
        r#"{"type":"resize_column","args":{"pixels":-100}}"#,
    ];

    fn toplevel(client: &mut Client, app: &str) -> Toplevel {
        let index = client.data.windows.len();
        client.data.windows.push(common::Window::default());
        let surface = client.compositor().create_surface(client.qh(), ());
        let xdg =
            client
                .data
                .wm_base
                .as_ref()
                .unwrap()
                .get_xdg_surface(&surface, client.qh(), index);
        let role = xdg.get_toplevel(client.qh(), index);
        role.set_app_id(app.into());
        surface.commit();
        Toplevel {
            index,
            surface,
            xdg,
            role,
        }
    }

    /// A buffer of `size`, else of the last configured size, committed.
    fn commit(client: &Client, window: &Toplevel, size: Option<(i32, i32)>) {
        let configured = client
            .data
            .windows
            .get(window.index)
            .and_then(|w| w.configures.last())
            .map_or((640, 480), |c| c.size);
        let (width, height) = size.unwrap_or(configured);
        let buffer = client.buffer(width.max(1), height.max(1));
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.commit();
    }

    /// A popup on `parent`, destroyed right away when `close`.
    fn popup(client: &mut Client, parent: &Toplevel, close: bool) {
        let wm_base = client.data.wm_base.clone().unwrap();
        let positioner = wm_base.create_positioner(client.qh(), ());
        positioner.set_size(100, 60);
        positioner.set_anchor_rect(5, 5, 1, 1);
        let surface = client.compositor().create_surface(client.qh(), ());
        let xdg = wm_base.get_xdg_surface(&surface, client.qh(), usize::MAX);
        let index = client.data.popups.len();
        client.data.popups.push(common::PopupData::default());
        let popup = xdg.get_popup(Some(&parent.xdg), &positioner, client.qh(), index);
        surface.commit();
        if close {
            popup.destroy();
            xdg.destroy();
            surface.destroy();
        }
    }

    fn run(ops: &[Op]) {
        let mut h = Harness::new(config().default_width(0.5).build());
        let mut ipc = h.ipc();
        let mut slots: Vec<Slot> = (0..3)
            .map(|_| Slot {
                client: Some(h.client()),
                windows: Vec::new(),
                sessions: Vec::new(),
            })
            .collect();
        for (step, op) in ops.iter().enumerate() {
            if let Op::Action(a) = op {
                let line = format!(r#"{{"v":1,"type":"action","action":{}}}"#, ACTIONS[*a]);
                ipc.send_raw(&mut h.comp, line.as_bytes());
                h.idle();
                ipc.drain(&mut h.comp);
                h.comp.wm().check_invariants();
            }
            let Some(c) = op.client() else {
                continue;
            };
            let slot = &mut slots[c];
            let Some(client) = slot.client.as_mut() else {
                continue;
            };
            match op {
                Op::Toplevel(_) => {
                    let window = toplevel(client, &format!("app-{c}-{step}"));
                    slot.windows.push(window);
                }
                Op::Destroy(_, w) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        let window = slot.windows.remove(i);
                        window.role.destroy();
                        window.xdg.destroy();
                        window.surface.destroy();
                    }
                }
                Op::SetParent(_, a, b) => {
                    if let (Some(a), Some(b)) =
                        (pick(*a, slot.windows.len()), pick(*b, slot.windows.len()))
                    {
                        let parent = (a != b).then(|| slot.windows[b].role.clone());
                        slot.windows[a].role.set_parent(parent.as_ref());
                    }
                }
                Op::SetTitle(_, w, title) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        slot.windows[i].role.set_title(title.clone());
                        slot.windows[i].surface.commit();
                    }
                }
                Op::FixedSize(_, w, size) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        slot.windows[i].role.set_min_size(*size, *size);
                        slot.windows[i].role.set_max_size(*size, *size);
                        slot.windows[i].surface.commit();
                    }
                }
                Op::Commit(_, w, size) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        commit(client, &slot.windows[i], *size);
                    }
                }
                Op::AckStale(_, w) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        slot.windows[i].xdg.ack_configure(1);
                    }
                }
                Op::Popup(_, w) => {
                    if let Some(i) = pick(*w, slot.windows.len()) {
                        popup(client, &slot.windows[i], step % 2 == 0);
                    }
                }
                Op::Sessions(_) | Op::Capture(..) | Op::EndFrame(..) | Op::EndSession(..) => {
                    slot.capture(&mut h, op);
                }
                Op::Disconnect(_) => slot.gone(),
                Op::Action(_) => unreachable!(),
            }
            if let Some(client) = slot.client.as_mut()
                && client.try_roundtrip(&mut h.comp).is_err()
            {
                slot.gone();
            }
            h.idle();
            h.comp.wm().check_invariants();
        }
        assert!(h.comp.is_running());
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn random_client_scripts_never_break_the_compositor(
            ops in proptest::collection::vec(op(), 50)
        ) {
            run(&ops);
        }
    }
}

/// The neighbour's exit starts a slide that the frozen clock never ends:
/// the click lands where the window is drawn, not where it is going.
#[test]
fn a_click_after_a_neighbour_vanishes_reaches_the_window_where_it_is_drawn() {
    let mut h = Harness::new(config().default_width(0.5).build());
    let mut owner = h.client();
    let mut other = h.client();
    window(&mut h, &mut owner, "a");
    window(&mut h, &mut other, "b");
    click(&mut h, &mut owner, "a");
    drop(owner);
    h.idle();
    click(&mut h, &mut other, "b");
    still_serving(&mut h);
}
