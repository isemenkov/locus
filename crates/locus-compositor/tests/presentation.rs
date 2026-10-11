#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, Toplevel, config, key};
use locus_config::{Key, Modifiers};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::presentation_time::client::{
    wp_presentation::{self, WpPresentation},
    wp_presentation_feedback::{self, WpPresentationFeedback},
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

/// Asks for feedback on `window`'s next commit, then commits, with a new
/// buffer when `draw`.
fn commit_with_feedback(h: &mut Harness, client: &mut Client, window: &Toplevel, draw: bool) {
    let presentation: WpPresentation = client.bind(1, ());
    presentation.feedback(&window.surface, client.qh(), ());
    if draw {
        let (w, hh) = client.last_configure(window).size;
        client.draw(&mut h.comp, &window.surface.clone(), w, hh);
    } else {
        window.surface.commit();
        client.roundtrip(&mut h.comp);
    }
    h.idle();
    client.roundtrip(&mut h.comp);
}

fn feedback(client: &Client) -> Vec<&str> {
    client
        .data
        .log
        .iter()
        .filter(|e| e.starts_with("presented") || e.starts_with("discarded"))
        .map(String::as_str)
        .collect()
}

#[test]
fn new_content_is_presented_with_the_mode_refresh_and_no_hardware_flags() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    commit_with_feedback(&mut h, &mut client, &a, true);
    assert_eq!(feedback(&client), ["presented refresh=16666666 flags=0"]);
    assert!(client.data.log.contains(&"clock 1".to_owned()));
}

#[test]
fn commit_without_damage_is_discarded() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    commit_with_feedback(&mut h, &mut client, &a, false);
    assert_eq!(feedback(&client), ["discarded"]);
}

#[test]
fn hidden_window_gets_feedback_only_once_shown() {
    let mut h = harness();
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    h.press(&[key::LEFTMETA, key::N2]);
    h.idle();
    commit_with_feedback(&mut h, &mut client, &a, true);
    assert!(feedback(&client).is_empty(), "{:?}", client.data.log);
    h.press(&[key::LEFTMETA, key::N1]);
    for _ in 0..20 {
        h.clock.advance(std::time::Duration::from_millis(50));
        h.idle();
    }
    client.roundtrip(&mut h.comp);
    assert_eq!(feedback(&client).len(), 1, "{:?}", client.data.log);
}

impl Dispatch<WpPresentation, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.log.push(format!("clock {clk_id}"));
        }
    }
}

impl Dispatch<WpPresentationFeedback, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wp_presentation_feedback::Event::Presented { refresh, flags, .. } => {
                let flags = match flags {
                    WEnum::Value(flags) => flags.bits(),
                    WEnum::Unknown(raw) => raw,
                };
                state
                    .log
                    .push(format!("presented refresh={refresh} flags={flags}"));
            }
            wp_presentation_feedback::Event::Discarded => state.log.push("discarded".into()),
            _ => {}
        }
    }
}
