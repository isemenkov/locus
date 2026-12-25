#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::io::{Read, Seek};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{Client, ClientData, Harness, OUTPUT, PopupParent, Toplevel, ToplevelState, config};
use locus_compositor::OutputSpec;
use locus_config::{Scratchpad, cmd};
use serde_json::json;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_cursor_session_v1::ExtImageCopyCaptureCursorSessionV1,
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1;

const READY: [&str; 4] = [
    "frame transform Normal",
    "frame damage 0,0 64x32",
    "frame presentation_time",
    "frame ready",
];

fn constraints(width: u32, height: u32) -> [String; 4] {
    [
        format!("session size {width}x{height}"),
        "session shm Xrgb8888".into(),
        "session shm Argb8888".into(),
        "session done".into(),
    ]
}

fn small() -> Harness {
    outputs(vec![OutputSpec::new(OUTPUT, 64, 32)])
}

fn outputs(outputs: Vec<OutputSpec>) -> Harness {
    Harness::with_outputs(config().background("#112233").build(), outputs)
}

/// What the client heard since the last call.
fn heard(h: &mut Harness, client: &mut Client) -> Vec<String> {
    h.idle();
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.log)
}

/// A client with one session and the buffer it captures into.
struct Portal {
    client: Client,
    manager: ExtImageCopyCaptureManagerV1,
    session: ExtImageCopyCaptureSessionV1,
    buffer: WlBuffer,
    file: std::fs::File,
}

impl Portal {
    fn heard(&mut self, h: &mut Harness) -> Vec<String> {
        heard(h, &mut self.client)
    }

    fn resize(&mut self, width: i32, height: i32) {
        (self.buffer, self.file) = self.client.shm_buffer(width, height, Format::Xrgb8888);
    }

    /// A frame with the buffer attached and captured.
    fn capture(&mut self, h: &mut Harness) -> ExtImageCopyCaptureFrameV1 {
        let frame = self.session.create_frame(self.client.qh(), ());
        frame.attach_buffer(&self.buffer);
        frame.damage_buffer(0, 0, i32::MAX, i32::MAX);
        frame.capture();
        self.client.roundtrip(&mut h.comp);
        frame
    }

    /// Captures and expects the picture at once.
    #[track_caller]
    fn captured(&mut self, h: &mut Harness) {
        let frame = self.capture(h);
        let heard = self.heard(h);
        assert_eq!(
            heard.last().map(String::as_str),
            Some("frame ready"),
            "{heard:?}"
        );
        frame.destroy();
    }

    fn pixels(&mut self) -> Vec<[u8; 4]> {
        let mut bytes = Vec::new();
        self.file.rewind().unwrap();
        self.file.read_to_end(&mut bytes).unwrap();
        bytes.as_chunks::<4>().0.to_vec()
    }
}

fn output_source(client: &mut Client, index: usize) -> ExtImageCaptureSourceV1 {
    let sources: ExtOutputImageCaptureSourceManagerV1 = client.bind(1, ());
    let output = client.outputs()[index].clone();
    sources.create_source(&output, client.qh(), ())
}

/// A session on the output of `index`, its constraints still unread, with
/// a 64×32 buffer.
fn portal(h: &mut Harness, index: usize) -> Portal {
    let mut client = h.client();
    let source = output_source(&mut client, index);
    session(client, &source, Options::empty())
}

fn session(mut client: Client, source: &ExtImageCaptureSourceV1, options: Options) -> Portal {
    let manager: ExtImageCopyCaptureManagerV1 = client.bind(1, ());
    let session = manager.create_session(source, options, client.qh(), ());
    let (buffer, file) = client.shm_buffer(64, 32, Format::Xrgb8888);
    Portal {
        client,
        manager,
        session,
        buffer,
        file,
    }
}

/// A drawn window to change the output with.
fn app(h: &mut Harness) -> (Client, Toplevel) {
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "app");
    h.idle();
    (client, window)
}

fn redraw(h: &mut Harness, app: &mut (Client, Toplevel)) {
    let (width, height) = app.0.last_configure(&app.1).size;
    let surface = app.1.surface.clone();
    app.0
        .draw(&mut h.comp, &surface, width.max(1), height.max(1));
    h.idle();
}

fn lock(h: &mut Harness) -> (Client, ExtSessionLockV1) {
    let mut locker = h.client();
    let manager: ExtSessionLockManagerV1 = locker.bind(1, ());
    let lock = manager.lock(locker.qh(), ());
    locker.roundtrip(&mut h.comp);
    h.idle();
    assert!(h.comp.is_locked());
    (locker, lock)
}

fn unlock(h: &mut Harness, (mut locker, lock): (Client, ExtSessionLockV1)) {
    lock.unlock_and_destroy();
    locker.roundtrip(&mut h.comp);
    h.idle();
    assert!(!h.comp.is_locked());
}

fn power(h: &mut Harness, on: bool) {
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "power_outputs", "args": on}}),
    );
    assert_eq!(reply["type"], "ok", "{reply}");
}

#[test]
fn constraints_come_with_the_session_and_the_first_frame_at_once() {
    let mut h = small();
    h.idle();
    let mut portal = portal(&mut h, 0);
    portal.client.roundtrip(&mut h.comp);
    assert_eq!(
        std::mem::take(&mut portal.client.data.log),
        constraints(64, 32),
        "one roundtrip"
    );
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), READY);
    let pixels = portal.pixels();
    assert_eq!(pixels.len(), 64 * 32);
    assert!(pixels.iter().all(|p| p[..3] == [0x33, 0x22, 0x11]));
}

#[test]
fn a_second_capture_waits_for_a_change() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "nothing changed");
    redraw(&mut h, &mut app);
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn a_change_between_captures_is_not_lost() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    redraw(&mut h, &mut app);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), READY);
    frame.destroy();
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "that change was captured");
}

#[test]
fn ten_captures_follow_ten_changes() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    for n in 0..10 {
        let frame = portal.capture(&mut h);
        assert_eq!(portal.heard(&mut h), [""; 0], "capture {n} waits");
        redraw(&mut h, &mut app);
        assert_eq!(portal.heard(&mut h), READY, "capture {n}");
        frame.destroy();
    }
}

#[test]
fn a_buffer_of_the_wrong_size_fails() {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.resize(32, 32);
    portal.heard(&mut h);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), ["frame failed BufferConstraints"]);
    frame.destroy();
    portal.resize(64, 32);
    portal.captured(&mut h);
}

#[test]
fn a_mode_or_scale_change_sends_constraints_before_the_failure() {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    for (spec, width, height) in [
        (OutputSpec::new(OUTPUT, 80, 40), 80, 40),
        (OutputSpec::new(OUTPUT, 80, 40).scale(2.0), 160, 80),
    ] {
        let frame = portal.capture(&mut h);
        assert_eq!(portal.heard(&mut h), [""; 0]);
        h.comp.change_output(OUTPUT, &spec);
        let mut expected = constraints(width, height).to_vec();
        expected.push("frame failed BufferConstraints".into());
        assert_eq!(portal.heard(&mut h), expected);
        frame.destroy();
        portal.resize(
            i32::try_from(width).unwrap(),
            i32::try_from(height).unwrap(),
        );
        portal.captured(&mut h);
    }
}

#[test]
fn a_capture_goes_on_through_the_scale_action() {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    let _frame = portal.capture(&mut h);
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {
            "type": "scale_output", "args": {"change": {"set": 2.0}}
        }}),
    );
    assert_eq!(reply["type"], "ok", "{reply}");
    let mut heard = portal.heard(&mut h);
    let mut app = app(&mut h);
    redraw(&mut h, &mut app);
    heard.extend(portal.heard(&mut h));
    assert_eq!(heard, READY, "the pixel size did not change");
}

#[test]
fn a_capture_waits_while_the_session_is_locked() {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    let waiting = portal.capture(&mut h);
    let locker = lock(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "locked");
    unlock(&mut h, locker);
    assert_eq!(portal.heard(&mut h), READY);
    waiting.destroy();

    let locker = lock(&mut h);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "asked for while locked");
    unlock(&mut h, locker);
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn a_capture_waits_while_the_output_is_off() {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    power(&mut h, false);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "off");
    power(&mut h, true);
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn removing_the_output_stops_its_session() {
    let mut h = outputs(vec![
        OutputSpec::new(OUTPUT, 64, 32),
        OutputSpec::new("B", 64, 32).at(64, 0),
    ]);
    let mut portal = portal(&mut h, 1);
    portal.captured(&mut h);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    h.comp.remove_output("B");
    assert_eq!(
        portal.heard(&mut h),
        ["session stopped", "frame failed Stopped"]
    );
    frame.destroy();
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), ["frame failed Stopped"]);
}

#[test]
fn ready_waits_for_the_fence_and_comes_once() {
    let mut h = small();
    h.comp.capture_fences(Some(false));
    let mut portal = portal(&mut h, 0);
    portal.heard(&mut h);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "the GPU is not done");
    h.comp.signal_capture_fences();
    assert_eq!(portal.heard(&mut h), READY);
    assert_eq!(portal.heard(&mut h), [""; 0]);
}

#[test]
fn a_frame_destroyed_while_its_fence_waits_gets_nothing_and_is_not_lost() {
    let mut h = small();
    h.comp.capture_fences(Some(false));
    let mut portal = portal(&mut h, 0);
    portal.heard(&mut h);
    portal.capture(&mut h).destroy();
    assert_eq!(portal.heard(&mut h), [""; 0]);
    h.comp.signal_capture_fences();
    assert_eq!(portal.heard(&mut h), [""; 0]);
    h.comp.capture_fences(None);
    let _frame = portal.capture(&mut h);
    assert_eq!(
        portal.heard(&mut h),
        READY,
        "the client never saw that picture"
    );
}

#[test]
fn a_frame_outlives_its_session() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = portal(&mut h, 0);
    portal.captured(&mut h);
    let frame = portal.capture(&mut h);
    portal.session.destroy();
    assert_eq!(portal.heard(&mut h), [""; 0]);
    redraw(&mut h, &mut app);
    assert_eq!(portal.heard(&mut h), READY);
    frame.destroy();
    portal.heard(&mut h);
}

#[test]
fn locking_lets_a_picture_made_before_it_through() {
    let mut h = small();
    h.comp.capture_fences(Some(false));
    let mut portal = portal(&mut h, 0);
    portal.heard(&mut h);
    let _frame = portal.capture(&mut h);
    let _locker = lock(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    h.comp.signal_capture_fences();
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn cursor_sessions_are_stopped() {
    let mut h = small();
    let mut client = h.client();
    let source = output_source(&mut client, 0);
    let manager: ExtImageCopyCaptureManagerV1 = client.bind(1, ());
    let pointer = client.pointer().clone();
    let cursor = manager.create_pointer_cursor_session(&source, &pointer, client.qh(), ());
    let session = cursor.get_capture_session(client.qh(), ());
    assert_eq!(heard(&mut h, &mut client), ["session stopped"]);
    let frame = session.create_frame(client.qh(), ());
    let (buffer, _file) = client.shm_buffer(64, 32, Format::Xrgb8888);
    frame.attach_buffer(&buffer);
    frame.capture();
    assert_eq!(heard(&mut h, &mut client), ["frame failed Stopped"]);
}

/// A session on the listed window with app id `app`.
fn window_portal(h: &mut Harness, app: &str, options: Options) -> Portal {
    let mut client = h.client();
    let source = window_source(h, &mut client, app);
    session(client, &source, options)
}

fn window_source(h: &mut Harness, client: &mut Client, app: &str) -> ExtImageCaptureSourceV1 {
    let handle = listed(h, client, app);
    let sources: ExtForeignToplevelImageCaptureSourceManagerV1 = client.bind(1, ());
    sources.create_source(&handle, client.qh(), ())
}

fn listed(h: &mut Harness, client: &mut Client, app: &str) -> ExtForeignToplevelHandleV1 {
    let found = Handles::default();
    let list: ExtForeignToplevelListV1 = client.bind(1, Arc::clone(&found));
    list.stop();
    client.roundtrip(&mut h.comp);
    let id = client
        .data
        .log
        .iter()
        .find_map(|e| e.strip_prefix("app ")?.strip_suffix(&format!(" {app}")))
        .unwrap_or_else(|| panic!("{app} is not listed"))
        .to_owned();
    client.data.log.retain(|e| !e.starts_with("app "));
    let handles = found.lock().unwrap();
    handles
        .iter()
        .find(|h| h.id().to_string() == id)
        .unwrap()
        .clone()
}

fn action(h: &mut Harness, action: &serde_json::Value) {
    let mut ipc = h.ipc();
    let reply = ipc.request(&mut h.comp, json!({"type": "action", "action": action}));
    assert_eq!(reply["type"], "ok", "{reply}");
    h.idle();
}

fn workspace(h: &mut Harness, number: u32) {
    action(
        h,
        &json!({"type": "focus_workspace", "args": {"number": number}}),
    );
}

/// Whether a frame callback asked for now has fired after `then`.
fn frame_callback(
    h: &mut Harness,
    (client, window): &mut (Client, Toplevel),
    then: impl FnOnce(&mut Harness),
) -> bool {
    let done = Arc::new(AtomicBool::new(false));
    window.surface.frame(client.qh(), Arc::clone(&done));
    window.surface.commit();
    client.roundtrip(&mut h.comp);
    then(h);
    h.idle();
    client.roundtrip(&mut h.comp);
    done.load(Ordering::SeqCst)
}

fn suspended(h: &mut Harness, (client, window): &mut (Client, Toplevel)) -> bool {
    h.idle();
    client.roundtrip(&mut h.comp);
    client
        .last_configure(window)
        .states
        .contains(&ToplevelState::Suspended)
}

#[test]
fn a_window_is_captured_at_its_geometry_times_the_scale() {
    let mut h = outputs(vec![OutputSpec::new(OUTPUT, 640, 360).scale(1.5)]);
    let mut client = h.client();
    let window = client.shadowed_toplevel(&mut h.comp, "shadow", 10);
    h.idle();
    let (width, height) = client.last_configure(&window).size;
    assert_eq!((width, height), (640, 360));
    let mut portal = window_portal(&mut h, "shadow", Options::empty());
    assert_eq!(portal.heard(&mut h), constraints(960, 540));
    portal.resize(960, 540);
    portal.captured(&mut h);
    let captures = h.comp.window_captures();
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].window, h.id("shadow"));
    assert_eq!(captures[0].size, (960, 540));
    assert_eq!(captures[0].cursor, None);
}

#[test]
fn a_window_on_a_hidden_workspace_keeps_drawing_while_captured() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.captured(&mut h);
    let waiting = portal.capture(&mut h);
    workspace(&mut h, 2);
    assert!(!suspended(&mut h, &mut app), "captured");
    assert_eq!(portal.heard(&mut h), [""; 0], "its content is the same");
    redraw(&mut h, &mut app);
    assert_eq!(portal.heard(&mut h), READY);
    waiting.destroy();

    assert!(frame_callback(&mut h, &mut app, |h| portal.captured(h)));
    assert!(!frame_callback(&mut h, &mut app, |_| ()), "not captured");

    portal.session.destroy();
    portal.heard(&mut h);
    assert!(suspended(&mut h, &mut app), "no longer captured");
    assert!(!frame_callback(&mut h, &mut app, |_| ()));
}

/// The last capture before the window hides is made while the output still
/// shows it, so the output owes the callback but never draws the window
/// again.
#[test]
fn a_window_hidden_before_its_frame_callback_keeps_drawing() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.captured(&mut h);
    h.comp.busy_outputs(true);
    assert!(frame_callback(&mut h, &mut app, |h| {
        portal.captured(h);
        workspace(h, 2);
        h.comp.busy_outputs(false);
        let _frame = portal.capture(h);
        assert_eq!(portal.heard(h), [""; 0]);
    }));
}

#[test]
fn a_session_on_a_suspended_window_wakes_it() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut other = h.client();
    workspace(&mut h, 2);
    assert!(suspended(&mut h, &mut app));
    let source = window_source(&mut h, &mut other, "app");
    let mut first = session(other, &source, Options::empty());
    first.captured(&mut h);
    assert!(!suspended(&mut h, &mut app));

    let mut second = window_portal(&mut h, "app", Options::empty());
    second.captured(&mut h);
    first.session.destroy();
    first.heard(&mut h);
    assert!(!suspended(&mut h, &mut app), "one session is left");
    drop(second);
    h.idle();
    assert!(suspended(&mut h, &mut app), "its client is gone");
}

#[test]
fn a_window_session_follows_the_window_only() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.captured(&mut h);
    let _frame = portal.capture(&mut h);
    h.comp.pointer_move(OUTPUT, 5.0, 5.0);
    let mut other = h.client();
    other.toplevel(&mut h.comp, "other");
    workspace(&mut h, 2);
    workspace(&mut h, 1);
    let heard = portal.heard(&mut h);
    assert_eq!(heard, [""; 0], "cursor, neighbour and workspace");
    redraw(&mut h, &mut app);
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn a_window_resize_sends_constraints_before_the_failure() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.captured(&mut h);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    let surface = app.1.surface.clone();
    app.0.draw(&mut h.comp, &surface, 40, 20);
    let mut expected = constraints(40, 20).to_vec();
    expected.push("frame failed BufferConstraints".into());
    assert_eq!(portal.heard(&mut h), expected);
    frame.destroy();
    portal.resize(40, 20);
    portal.captured(&mut h);
}

#[test]
fn unmapping_the_window_stops_its_session() {
    let mut h = small();
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    let source = window_source(&mut h, &mut portal.client, "app");
    portal.captured(&mut h);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    let surface = app.1.surface.clone();
    app.0.unmap(&mut h.comp, &surface);
    let heard = portal.heard(&mut h);
    assert!(heard.contains(&"session stopped".into()), "{heard:?}");
    assert!(heard.contains(&"frame failed Stopped".into()), "{heard:?}");

    portal
        .manager
        .create_session(&source, Options::empty(), portal.client.qh(), ());
    assert_eq!(portal.heard(&mut h), ["session stopped"], "a closed handle");
}

#[test]
fn a_window_capture_draws_its_popups_and_waits_for_them() {
    let mut h = outputs(vec![OutputSpec::new(OUTPUT, 640, 360)]);
    let mut app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.resize(640, 360);
    portal.captured(&mut h);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    let popup = app.0.popup_on(
        &mut h.comp,
        PopupParent::Window(&app.1),
        (100, 50),
        (20, 30, 1, 1),
        |_| {},
        None,
    );
    let surface = popup.surface.clone();
    app.0.draw(&mut h.comp, &surface, 100, 50);
    portal.heard(&mut h);
    frame.destroy();
    portal.captured(&mut h);
    let (x, y, ..) = app.0.data.popups[popup.index].configures[0];
    let drawn = h.comp.window_captures().last().unwrap().popups.clone();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].1, (f64::from(x), f64::from(y)));

    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0]);
    popup.role.destroy();
    popup.xdg.destroy();
    app.0.roundtrip(&mut h.comp);
    let heard = portal.heard(&mut h);
    assert_eq!(heard.last().map(String::as_str), Some("frame ready"));
    assert_eq!(h.comp.window_captures().last().unwrap().popups, []);
    frame.destroy();
}

#[test]
fn the_cursor_is_drawn_on_the_captured_window_when_asked() {
    let mut h = outputs(vec![OutputSpec::new(OUTPUT, 640, 360)]);
    let _app = app(&mut h);
    h.comp.pointer_move(OUTPUT, 30.0, 40.0);
    let mut portal = window_portal(&mut h, "app", Options::PaintCursors);
    portal.resize(640, 360);
    portal.captured(&mut h);
    let cursor = |h: &Harness| h.comp.window_captures().last().unwrap().cursor;
    assert_eq!(cursor(&h), Some((30.0, 40.0)));
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "the cursor is still");
    h.comp.pointer_move(OUTPUT, 31.0, 40.0);
    let heard = portal.heard(&mut h);
    assert_eq!(heard.last().map(String::as_str), Some("frame ready"));
    assert_eq!(cursor(&h), Some((31.0, 40.0)));
    frame.destroy();

    workspace(&mut h, 2);
    portal.captured(&mut h);
    assert_eq!(cursor(&h), None, "the pointer is elsewhere");
}

#[test]
fn window_captures_wait_while_locked_or_in_the_background() {
    let mut h = small();
    let _app = app(&mut h);
    let mut portal = window_portal(&mut h, "app", Options::empty());
    portal.captured(&mut h);
    let locker = lock(&mut h);
    let frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "locked");
    unlock(&mut h, locker);
    assert_eq!(portal.heard(&mut h), READY);
    frame.destroy();

    let mut output = self::portal(&mut h, 0);
    output.captured(&mut h);
    h.comp.background_session(true);
    let frames = [portal.capture(&mut h), output.capture(&mut h)];
    assert_eq!(portal.heard(&mut h), [""; 0]);
    assert_eq!(output.heard(&mut h), [""; 0]);
    h.comp.background_session(false);
    assert_eq!(portal.heard(&mut h), READY);
    assert_eq!(output.heard(&mut h), READY);
    for frame in frames {
        frame.destroy();
    }

    power(&mut h, false);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "off");
    power(&mut h, true);
    assert_eq!(portal.heard(&mut h), READY);
}

#[test]
fn a_hidden_scratchpad_is_captured_at_the_scale_it_had() {
    let mut h = Harness::with_outputs(
        config()
            .scratchpad(Scratchpad::new("pad", cmd(["true"])).app_id("pad"))
            .build(),
        vec![OutputSpec::new(OUTPUT, 640, 360).scale(2.0)],
    );
    let toggle = json!({"type": "toggle_scratchpad", "args": "pad"});
    action(&mut h, &toggle);
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "pad");
    h.idle();
    let (width, height) = client.last_configure(&window).size;
    let mut portal = window_portal(&mut h, "pad", Options::empty());
    portal.resize(width * 2, height * 2);
    portal.captured(&mut h);
    action(&mut h, &toggle);
    let mut app = (client, window);
    let _frame = portal.capture(&mut h);
    assert_eq!(portal.heard(&mut h), [""; 0], "hidden, not changed");
    redraw(&mut h, &mut app);
    let heard = portal.heard(&mut h);
    assert_eq!(heard.last().map(String::as_str), Some("frame ready"));
    let size = h.comp.window_captures().last().unwrap().size;
    assert_eq!(size, (width * 2, height * 2));
    assert!(!suspended(&mut h, &mut app));
}

/// `misuse` must end the connection with `code` on `interface`.
fn expect_error(interface: &str, code: u32, misuse: impl FnOnce(&mut Portal)) {
    let mut h = small();
    let mut portal = portal(&mut h, 0);
    portal.heard(&mut h);
    misuse(&mut portal);
    portal
        .client
        .try_roundtrip(&mut h.comp)
        .expect_err("no protocol error");
    let error = portal.client.protocol_error().expect("no protocol error");
    assert_eq!(
        (error.object_interface.as_str(), error.code),
        (interface, code)
    );
    h.idle();
    h.client();
}

#[test]
fn an_unknown_option_is_an_error() {
    expect_error("ext_image_copy_capture_manager_v1", 1, |portal| {
        let source = output_source(&mut portal.client, 0);
        portal.manager.create_session(
            &source,
            Options::from_bits_retain(0x80),
            portal.client.qh(),
            (),
        );
    });
}

#[test]
fn a_second_frame_is_an_error() {
    expect_error("ext_image_copy_capture_session_v1", 1, |portal| {
        portal.session.create_frame(portal.client.qh(), ());
        portal.session.create_frame(portal.client.qh(), ());
    });
}

#[test]
fn capture_without_a_buffer_is_an_error() {
    expect_error("ext_image_copy_capture_frame_v1", 1, |portal| {
        portal
            .session
            .create_frame(portal.client.qh(), ())
            .capture();
    });
}

#[test]
fn invalid_damage_is_an_error() {
    for (x, y, w, h) in [(-1, 0, 1, 1), (0, -1, 1, 1), (0, 0, 0, 1), (0, 0, 1, -1)] {
        expect_error("ext_image_copy_capture_frame_v1", 2, |portal| {
            portal
                .session
                .create_frame(portal.client.qh(), ())
                .damage_buffer(x, y, w, h);
        });
    }
}

#[test]
fn requests_after_capture_are_errors() {
    let requests: [fn(&ExtImageCopyCaptureFrameV1, &WlBuffer); 3] = [
        |frame, buffer| frame.attach_buffer(buffer),
        |frame, _| frame.damage_buffer(0, 0, 1, 1),
        |frame, _| frame.capture(),
    ];
    for request in requests {
        expect_error("ext_image_copy_capture_frame_v1", 3, |portal| {
            let frame = portal.session.create_frame(portal.client.qh(), ());
            frame.attach_buffer(&portal.buffer);
            frame.capture();
            request(&frame, &portal.buffer);
        });
    }
}

#[test]
fn a_second_cursor_capture_session_is_an_error() {
    expect_error("ext_image_copy_capture_cursor_session_v1", 1, |portal| {
        let source = output_source(&mut portal.client, 0);
        let pointer = portal.client.pointer().clone();
        let cursor =
            portal
                .manager
                .create_pointer_cursor_session(&source, &pointer, portal.client.qh(), ());
        cursor.get_capture_session(portal.client.qh(), ());
        cursor.get_capture_session(portal.client.qh(), ());
    });
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        state.log.push(match event {
            Event::BufferSize { width, height } => format!("session size {width}x{height}"),
            Event::ShmFormat {
                format: WEnum::Value(format),
            } => format!("session shm {format:?}"),
            Event::Done => "session done".into(),
            Event::Stopped => "session stopped".into(),
            other => format!("session {other:?}"),
        });
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        state.log.push(match event {
            Event::Transform {
                transform: WEnum::Value(transform),
            } => format!("frame transform {transform:?}"),
            Event::Damage {
                x,
                y,
                width,
                height,
            } => format!("frame damage {x},{y} {width}x{height}"),
            Event::PresentationTime { .. } => "frame presentation_time".into(),
            Event::Ready => "frame ready".into(),
            Event::Failed {
                reason: WEnum::Value(reason),
            } => format!("frame failed {reason:?}"),
            other => format!("frame {other:?}"),
        });
    }
}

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

impl Dispatch<ExtForeignToplevelHandleV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Event::AppId { app_id } = event {
            state.log.push(format!("app {} {app_id}", handle.id()));
        }
    }
}

delegate_noop!(ClientData: ExtImageCaptureSourceV1);
delegate_noop!(ClientData: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(ClientData: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(ClientData: ExtImageCopyCaptureManagerV1);
delegate_noop!(ClientData: ignore ExtImageCopyCaptureCursorSessionV1);
delegate_noop!(ClientData: ignore ExtSessionLockManagerV1);
delegate_noop!(ClientData: ignore ExtSessionLockV1);
