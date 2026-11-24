#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::io::{Read, Seek};

use common::{Client, ClientData, Harness, OUTPUT, config};
use locus_compositor::OutputSpec;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

fn harness(outputs: Vec<OutputSpec>) -> Harness {
    Harness::with_outputs(config().background("#112233").build(), outputs)
}

fn output(client: &Client, index: usize) -> WlOutput {
    client.outputs()[index].clone()
}

fn events(client: &Client) -> Vec<&str> {
    client
        .data
        .log
        .iter()
        .filter(|e| e.starts_with("frame "))
        .map(String::as_str)
        .collect()
}

/// Pixels of a 4-byte-per-pixel shm file, as `[b, g, r, x]`.
fn pixels(file: &mut std::fs::File) -> Vec<[u8; 4]> {
    let mut bytes = Vec::new();
    file.rewind().unwrap();
    file.read_to_end(&mut bytes).unwrap();
    bytes.as_chunks::<4>().0.to_vec()
}

fn capture(h: &mut Harness, client: &mut Client, output: &WlOutput) -> ZwlrScreencopyFrameV1 {
    let manager: ZwlrScreencopyManagerV1 = client.bind(3, ());
    let frame = manager.capture_output(0, output, client.qh(), ());
    client.roundtrip(&mut h.comp);
    frame
}

fn copy(h: &mut Harness, client: &mut Client, frame: &ZwlrScreencopyFrameV1, buffer: &WlBuffer) {
    frame.copy(buffer);
    client.roundtrip(&mut h.comp);
    h.idle();
    client.roundtrip(&mut h.comp);
}

#[test]
fn shm_capture_offers_the_output_size_and_fills_the_buffer() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    let mut grim = h.client();
    let out = output(&grim, 0);
    let frame = capture(&mut h, &mut grim, &out);
    assert_eq!(
        events(&grim),
        [
            "frame buffer Xrgb8888 64x32 stride 256",
            "frame buffer_done",
        ]
    );
    let (buffer, mut file) = grim.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut grim, &frame, &buffer);
    let events = events(&grim);
    assert_eq!(events[events.len() - 2..], ["frame flags 0", "frame ready"]);
    let pixels = pixels(&mut file);
    assert_eq!(pixels.len(), 64 * 32);
    assert!(
        pixels.iter().all(|p| p[..3] == [0x33, 0x22, 0x11]),
        "{:?}",
        pixels[0]
    );
}

#[test]
fn region_capture_is_sized_by_scale() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 800, 600).scale(2.0)]);
    let mut grim = h.client();
    let out = output(&grim, 0);
    let manager: ZwlrScreencopyManagerV1 = grim.bind(3, ());
    let _frame = manager.capture_output_region(0, &out, 10, 20, 30, 40, grim.qh(), ());
    grim.roundtrip(&mut h.comp);
    assert_eq!(events(&grim)[0], "frame buffer Xrgb8888 60x80 stride 240");
}

#[test]
fn wrong_buffer_size_fails() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    let mut grim = h.client();
    let out = output(&grim, 0);
    let frame = capture(&mut h, &mut grim, &out);
    let (buffer, _file) = grim.shm_buffer(32, 32, Format::Xrgb8888);
    copy(&mut h, &mut grim, &frame, &buffer);
    assert_eq!(events(&grim).last(), Some(&"frame failed"));
}

#[test]
fn copy_with_damage_waits_for_a_change() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    let (w, hh) = apps.last_configure(&window).size;
    apps.draw(&mut h.comp, &window.surface.clone(), w, hh);
    h.idle();
    let mut recorder = h.client();
    let out = output(&recorder, 0);
    let frame = capture(&mut h, &mut recorder, &out);
    let (buffer, _file) = recorder.shm_buffer(64, 32, Format::Xrgb8888);
    frame.copy_with_damage(&buffer);
    recorder.roundtrip(&mut h.comp);
    h.idle();
    recorder.roundtrip(&mut h.comp);
    assert_eq!(
        events(&recorder).last(),
        Some(&"frame buffer_done"),
        "waiting"
    );

    apps.draw(&mut h.comp, &window.surface.clone(), w, hh);
    h.idle();
    recorder.roundtrip(&mut h.comp);
    let events = events(&recorder);
    assert_eq!(
        events[events.len() - 3..],
        ["frame flags 0", "frame damage 0,0 64x32", "frame ready"]
    );
}

#[test]
fn capture_while_locked_fails() {
    use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
    use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1;
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    let mut locker = h.client();
    let manager: ExtSessionLockManagerV1 = locker.bind(1, ());
    let _lock: ExtSessionLockV1 = manager.lock(locker.qh(), ());
    locker.roundtrip(&mut h.comp);
    h.idle();
    let mut grim = h.client();
    let out = output(&grim, 0);
    let frame = capture(&mut h, &mut grim, &out);
    let (buffer, _file) = grim.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut grim, &frame, &buffer);
    assert_eq!(events(&grim).last(), Some(&"frame failed"));
}

#[test]
fn capture_of_a_removed_output_fails() {
    let mut h = harness(vec![
        OutputSpec::new(OUTPUT, 64, 32),
        OutputSpec::new("B", 64, 32).at(64, 0),
    ]);
    let mut grim = h.client();
    let out = output(&grim, 1);
    let frame = capture(&mut h, &mut grim, &out);
    h.comp.remove_output("B");
    grim.roundtrip(&mut h.comp);
    let (buffer, _file) = grim.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut grim, &frame, &buffer);
    assert_eq!(events(&grim).last(), Some(&"frame failed"));
}

fn ready_count(client: &Client) -> usize {
    events(client)
        .iter()
        .filter(|e| **e == "frame ready")
        .count()
}

#[test]
fn ready_waits_for_the_capture_fence() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    h.comp.capture_fences(Some(false));
    let mut portal = h.client();
    let out = output(&portal, 0);
    let frame = capture(&mut h, &mut portal, &out);
    let (buffer, mut file) = portal.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut portal, &frame, &buffer);
    h.idle();
    portal.roundtrip(&mut h.comp);
    assert_eq!(
        events(&portal).last(),
        Some(&"frame buffer_done"),
        "waiting"
    );

    h.comp.signal_capture_fences();
    h.idle();
    portal.roundtrip(&mut h.comp);
    h.idle();
    portal.roundtrip(&mut h.comp);
    let events = events(&portal);
    assert_eq!(events[events.len() - 2..], ["frame flags 0", "frame ready"]);
    assert_eq!(ready_count(&portal), 1);
    assert!(
        pixels(&mut file)
            .iter()
            .all(|p| p[..3] == [0x33, 0x22, 0x11])
    );
}

#[test]
fn a_signalled_fence_is_ready_at_once() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    h.comp.capture_fences(Some(true));
    let mut portal = h.client();
    let out = output(&portal, 0);
    let frame = capture(&mut h, &mut portal, &out);
    let (buffer, _file) = portal.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut portal, &frame, &buffer);
    let events = events(&portal);
    assert_eq!(events[events.len() - 2..], ["frame flags 0", "frame ready"]);
}

#[test]
fn a_frame_destroyed_while_its_fence_waits_gets_nothing() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    h.comp.capture_fences(Some(false));
    let mut portal = h.client();
    let out = output(&portal, 0);
    let frame = capture(&mut h, &mut portal, &out);
    let (buffer, _file) = portal.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut portal, &frame, &buffer);
    frame.destroy();
    portal.roundtrip(&mut h.comp);
    h.comp.signal_capture_fences();
    h.idle();
    portal.roundtrip(&mut h.comp);
    assert_eq!(ready_count(&portal), 0);

    h.comp.capture_fences(None);
    let second = capture(&mut h, &mut portal, &out);
    copy(&mut h, &mut portal, &second, &buffer);
    assert_eq!(ready_count(&portal), 1);
}

#[test]
fn locking_fails_a_frame_waiting_for_its_fence() {
    use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
    use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1;
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 64, 32)]);
    h.comp.capture_fences(Some(false));
    let mut portal = h.client();
    let out = output(&portal, 0);
    let frame = capture(&mut h, &mut portal, &out);
    let (buffer, _file) = portal.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut portal, &frame, &buffer);
    let mut locker = h.client();
    let manager: ExtSessionLockManagerV1 = locker.bind(1, ());
    let _lock: ExtSessionLockV1 = manager.lock(locker.qh(), ());
    locker.roundtrip(&mut h.comp);
    h.idle();
    portal.roundtrip(&mut h.comp);
    assert_eq!(events(&portal).last(), Some(&"frame failed"));

    h.comp.signal_capture_fences();
    h.idle();
    portal.roundtrip(&mut h.comp);
    assert_eq!(ready_count(&portal), 0);
}

#[test]
fn removing_the_output_fails_a_frame_waiting_for_its_fence() {
    let mut h = harness(vec![
        OutputSpec::new(OUTPUT, 64, 32),
        OutputSpec::new("B", 64, 32).at(64, 0),
    ]);
    h.comp.capture_fences(Some(false));
    let mut portal = h.client();
    let out = output(&portal, 1);
    let frame = capture(&mut h, &mut portal, &out);
    let (buffer, _file) = portal.shm_buffer(64, 32, Format::Xrgb8888);
    copy(&mut h, &mut portal, &frame, &buffer);
    assert_eq!(events(&portal).last(), Some(&"frame buffer_done"));
    h.comp.remove_output("B");
    portal.roundtrip(&mut h.comp);
    assert_eq!(events(&portal).last(), Some(&"frame failed"));

    h.comp.signal_capture_fences();
    h.idle();
    portal.roundtrip(&mut h.comp);
    assert_eq!(ready_count(&portal), 0);
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwlrScreencopyManagerV1,
        _: <ZwlrScreencopyManagerV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        let entry = match event {
            Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => format!("frame buffer {format:?} {width}x{height} stride {stride}"),
            Event::LinuxDmabuf { .. } => "frame linux_dmabuf".into(),
            Event::BufferDone => "frame buffer_done".into(),
            Event::Flags { flags } => format!(
                "frame flags {}",
                match flags {
                    WEnum::Value(flags) => flags.bits(),
                    WEnum::Unknown(raw) => raw,
                }
            ),
            Event::Damage {
                x,
                y,
                width,
                height,
            } => format!("frame damage {x},{y} {width}x{height}"),
            Event::Ready { .. } => "frame ready".into(),
            Event::Failed => "frame failed".into(),
            _ => return,
        };
        state.log.push(entry);
    }
}

wayland_client::delegate_noop!(ClientData: ignore wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1);
wayland_client::delegate_noop!(ClientData: ignore wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1);
