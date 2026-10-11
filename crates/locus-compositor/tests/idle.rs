#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, Toplevel, config, key};
use locus_config::{Key, Modifiers};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};

fn harness() -> Harness {
    Harness::new(
        config()
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::SendToWorkspace {
                    target: WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap()),
                    follow: false,
                },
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

fn last(client: &Client) -> Option<&str> {
    client
        .data
        .log
        .iter()
        .rev()
        .find(|e| *e == "idled" || *e == "resumed")
        .map(String::as_str)
}

#[test]
fn idle_fires_after_the_timeout_and_resumes_on_a_key() {
    let mut h = harness();
    let mut daemon = h.client();
    let notifier: ExtIdleNotifierV1 = daemon.bind(1, ());
    let _notification = notifier.get_idle_notification(50, daemon.seat(), daemon.qh(), ());
    daemon.roundtrip(&mut h.comp);
    h.wait_for("idle", |h| {
        daemon.roundtrip(&mut h.comp);
        last(&daemon) == Some("idled")
    });
    h.press(&[key::A]);
    daemon.roundtrip(&mut h.comp);
    assert_eq!(last(&daemon), Some("resumed"));
}

#[test]
fn inhibitor_counts_only_while_its_window_is_drawn() {
    let mut h = harness();
    let mut player = h.client();
    let video = window(&mut h, &mut player, "mpv");
    let manager: ZwpIdleInhibitManagerV1 = player.bind(1, ());
    let _inhibitor = manager.create_inhibitor(&video.surface, player.qh(), ());
    player.roundtrip(&mut h.comp);
    h.idle();
    assert!(h.comp.idle_inhibited());

    h.press(&[key::LEFTMETA, key::N2]);
    for _ in 0..20 {
        h.clock.advance(std::time::Duration::from_millis(50));
        h.idle();
    }
    assert!(!h.comp.idle_inhibited(), "hidden on another workspace");
}

impl Dispatch<ExtIdleNotifierV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.log.push("idled".into()),
            ext_idle_notification_v1::Event::Resumed => state.log.push("resumed".into()),
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(ClientData: ignore ZwpIdleInhibitManagerV1);
wayland_client::delegate_noop!(ClientData: ignore ZwpIdleInhibitorV1);
