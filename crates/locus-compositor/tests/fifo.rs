#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{Client, ClientData, Harness, Toplevel, config, key};
use locus_compositor::Compositor;
use locus_config::{Key, Modifiers};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};
use wayland_client::delegate_noop;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::commit_timing::v1::client::{
    wp_commit_timer_v1::WpCommitTimerV1, wp_commit_timing_manager_v1::WpCommitTimingManagerV1,
};
use wayland_protocols::wp::fifo::v1::client::{
    wp_fifo_manager_v1::WpFifoManagerV1, wp_fifo_v1::WpFifoV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

fn harness() -> Harness {
    Harness::new(
        config()
            .bind(
                Modifiers::SUPER,
                Key::_1,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(1).unwrap())),
            )
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
    )
}

fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    client.roundtrip(&mut h.comp);
    window
}

fn fifo(client: &mut Client, surface: &WlSurface) -> WpFifoV1 {
    let manager: WpFifoManagerV1 = client.bind(1, ());
    manager.get_fifo(surface, client.qh(), ())
}

fn viewport(client: &mut Client, surface: &WlSurface) -> WpViewport {
    let viewporter: WpViewporter = client.bind(1, ());
    viewporter.get_viewport(surface, client.qh(), ())
}

/// A commit that sets a barrier, then one that waits on it, resizes the
/// viewport to `width` and asks for a frame callback; sent, not handled.
fn barrier_then_wait(
    client: &mut Client,
    surface: &WlSurface,
    fifo: &WpFifoV1,
    viewport: &WpViewport,
    width: i32,
) -> Arc<AtomicBool> {
    fifo.set_barrier();
    surface.commit();
    fifo.wait_barrier();
    viewport.set_destination(width, 50);
    let done = Arc::new(AtomicBool::new(false));
    surface.frame(client.qh(), Arc::clone(&done));
    surface.commit();
    client.flush();
    done
}

fn width(h: &Harness, app: &str) -> Option<i32> {
    h.comp
        .viewport(app)
        .and_then(|(_, dst)| dst)
        .map(|(w, _)| w)
}

#[test]
fn both_globals_are_advertised() {
    let mut h = harness();
    let client = h.client();
    for global in ["wp_fifo_manager_v1", "wp_commit_timing_manager_v1"] {
        assert!(
            client.data.globals.iter().any(|g| g == global),
            "{global} missing"
        );
    }
}

#[test]
fn a_waiting_commit_applies_once_a_frame_presented_the_barrier() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let fifo = fifo(&mut client, &a.surface);
    let viewport = viewport(&mut client, &a.surface);
    let renders = h.comp.renders();
    let (w, hh) = client.last_configure(&a).size;
    fifo.set_barrier();
    let buffer = client.buffer(w, hh);
    a.surface.attach(Some(&buffer), 0, 0);
    a.surface.damage_buffer(0, 0, w, hh);
    a.surface.commit();
    fifo.wait_barrier();
    viewport.set_destination(120, 50);
    a.surface.commit();
    client.flush();
    h.comp.dispatch(Duration::ZERO).unwrap();
    assert_eq!(width(&h, "a"), Some(120));
    assert!(h.comp.renders() > renders, "applied without a frame");
}

#[test]
fn a_discarded_frame_still_clears_the_barrier() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let fifo = fifo(&mut client, &a.surface);
    let viewport = viewport(&mut client, &a.surface);
    barrier_then_wait(&mut client, &a.surface, &fifo, &viewport, 130);
    h.idle();
    assert_eq!(width(&h, "a"), Some(130));
}

#[test]
fn a_hidden_window_clears_on_its_outputs_refresh_without_a_frame_callback() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let fifo = fifo(&mut client, &a.surface);
    let viewport = viewport(&mut client, &a.surface);
    h.press(&[key::LEFTMETA, key::N2]);
    h.idle();
    let done = barrier_then_wait(&mut client, &a.surface, &fifo, &viewport, 140);
    h.comp.dispatch(Duration::ZERO).unwrap();
    assert_ne!(width(&h, "a"), Some(140), "applied before the refresh");
    h.wait_for("the barrier to clear", |h| width(h, "a") == Some(140));
    client.roundtrip(&mut h.comp);
    assert!(!done.load(Ordering::SeqCst), "a hidden window got a frame");
}

#[test]
fn a_surface_never_shown_clears_after_the_fallback_tick() {
    let mut h = harness();
    let mut client = h.client();
    let a = client.pending_toplevel(&mut h.comp, "a");
    let fifo = fifo(&mut client, &a.surface);
    let viewport = viewport(&mut client, &a.surface);
    let sent = Instant::now();
    barrier_then_wait(&mut client, &a.surface, &fifo, &viewport, 170);
    h.comp.dispatch(Duration::ZERO).unwrap();
    assert_ne!(width(&h, "a"), Some(170), "applied before the tick");
    h.wait_for("the fallback tick", |h| width(h, "a") == Some(170));
    assert!(sent.elapsed() >= Duration::from_millis(900));
}

fn commit_at(client: &mut Client, surface: &WlSurface, viewport: &WpViewport, target: Duration) {
    let manager: WpCommitTimingManagerV1 = client.bind(1, ());
    let timer = manager.get_timer(surface, client.qh(), ());
    let secs = target.as_secs();
    timer.set_timestamp(
        u32::try_from(secs >> 32).unwrap(),
        u32::try_from(secs & 0xffff_ffff).unwrap(),
        target.subsec_nanos(),
    );
    viewport.set_destination(150, 50);
    surface.commit();
    client.flush();
}

#[test]
fn a_timed_commit_applies_no_earlier_than_its_target() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let viewport = viewport(&mut client, &a.surface);
    let target = Compositor::monotonic() + Duration::from_millis(100);
    commit_at(&mut client, &a.surface, &viewport, target);
    h.comp.dispatch(Duration::ZERO).unwrap();
    assert_ne!(width(&h, "a"), Some(150), "applied before the target");
    h.wait_for("the target", |h| width(h, "a") == Some(150));
    assert!(Compositor::monotonic() >= target);
}

#[test]
fn a_timed_commit_with_a_past_target_applies_at_once() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let viewport = viewport(&mut client, &a.surface);
    let target = Compositor::monotonic().saturating_sub(Duration::from_secs(1));
    commit_at(&mut client, &a.surface, &viewport, target);
    h.idle();
    assert_eq!(width(&h, "a"), Some(150));
}

#[test]
fn destroying_a_surface_with_a_held_commit_is_harmless() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let _b = window(&mut h, &mut client, "b");
    let fifo = fifo(&mut client, &a.surface);
    let viewport = viewport(&mut client, &a.surface);
    h.press(&[key::LEFTMETA, key::N2]);
    h.idle();
    barrier_then_wait(&mut client, &a.surface, &fifo, &viewport, 160);
    h.comp.dispatch(Duration::ZERO).unwrap();
    viewport.destroy();
    fifo.destroy();
    client.destroy(&mut h.comp, &a);
    let deadline = Instant::now() + Duration::from_millis(100);
    while Instant::now() < deadline {
        h.comp.dispatch(Duration::from_millis(10)).unwrap();
    }
    client.roundtrip(&mut h.comp);
    assert!(h.comp.window("a").is_none());
    assert!(h.comp.window("b").is_some());
}

delegate_noop!(ClientData: ignore WpFifoManagerV1);
delegate_noop!(ClientData: ignore WpFifoV1);
delegate_noop!(ClientData: ignore WpCommitTimingManagerV1);
delegate_noop!(ClientData: ignore WpCommitTimerV1);
delegate_noop!(ClientData: ignore WpViewporter);
delegate_noop!(ClientData: ignore WpViewport);
