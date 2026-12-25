#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, OUTPUT, Toplevel, config, key};
use locus_compositor::OutputSpec;
use locus_config::{Key, Modifiers};
use locus_core::{Action, OutputRef, ScaleChange};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    client.roundtrip(&mut h.comp);
    window
}

fn scales(client: &Client) -> Vec<u32> {
    client
        .data
        .log
        .iter()
        .filter_map(|e| e.strip_prefix("scale ")?.parse().ok())
        .collect()
}

fn follow(client: &mut Client, surface: &WlSurface) -> WpFractionalScaleV1 {
    let manager: WpFractionalScaleManagerV1 = client.bind(1, ());
    manager.get_fractional_scale(surface, client.qh(), ())
}

#[test]
fn preferred_scale_on_enter_and_on_change() {
    let mut h = Harness::with_outputs(
        config().build(),
        vec![OutputSpec::new(OUTPUT, 1280, 720).scale(1.5)],
    );
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let _scale = follow(&mut client, &a.surface);
    let (w, hh) = client.last_configure(&a).size;
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(scales(&client).last(), Some(&180));

    h.comp
        .change_output(OUTPUT, &OutputSpec::new(OUTPUT, 960, 540).scale(2.0));
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(scales(&client).last(), Some(&240));
}

#[test]
fn the_scale_action_reaches_clients() {
    let scale = |change| Action::ScaleOutput {
        output: None,
        change,
    };
    let mut h = Harness::new(
        config()
            .bind(Modifiers::SUPER, Key::minus, scale(ScaleChange::By(0.25)))
            .bind(Modifiers::SUPER, Key::l, scale(ScaleChange::Reset))
            .build(),
    );
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let _scale = follow(&mut client, &a.surface);
    for (key, expected) in [(key::MINUS, 150), (key::MINUS, 180), (key::L, 120)] {
        h.press(&[key::LEFTMETA, key]);
        h.idle();
        client.roundtrip(&mut h.comp);
        assert_eq!(scales(&client).last(), Some(&expected));
    }
}

#[test]
fn a_window_knows_its_output_and_scale_before_its_first_buffer() {
    let mut h = Harness::with_outputs(
        config().build(),
        vec![OutputSpec::new(OUTPUT, 1280, 720).scale(1.5)],
    );
    let mut client = h.client();
    let a = client.pending_toplevel(&mut h.comp, "a");
    let _scale = follow(&mut client, &a.surface);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.on_output, [a.surface.id()], "entered");
    assert_eq!(scales(&client).last(), Some(&180));

    let (w, hh) = client.last_configure(&a).size;
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(client.data.on_output, [a.surface.id()], "still there");
    assert_eq!(scales(&client).last(), Some(&180));
}

#[test]
fn scale_follows_the_window_to_another_output() {
    let mut h = Harness::with_outputs(
        config()
            .bind(
                Modifiers::SUPER,
                Key::l,
                Action::SendToOutput {
                    target: OutputRef::Next,
                    follow: true,
                },
            )
            .build(),
        vec![
            OutputSpec::new("A", 1920, 1080),
            OutputSpec::new("B", 1280, 720).at(1920, 0).scale(1.25),
        ],
    );
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let _scale = follow(&mut client, &a.surface);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(scales(&client).last(), Some(&120));

    h.press(&[key::LEFTMETA, key::L]);
    for _ in 0..40 {
        h.clock.advance(std::time::Duration::from_millis(50));
        h.idle();
    }
    client.roundtrip(&mut h.comp);
    assert_eq!(scales(&client).last(), Some(&150));
}

#[test]
fn viewport_reaches_the_surface_state() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let a = window(&mut h, &mut client, "a");
    let viewporter: WpViewporter = client.bind(1, ());
    let viewport = viewporter.get_viewport(&a.surface, client.qh(), ());
    viewport.set_source(10.0, 20.0, 100.0, 50.0);
    viewport.set_destination(200, 100);
    let (w, hh) = client.last_configure(&a).size;
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    assert_eq!(
        h.comp.viewport("a"),
        Some((Some((10.0, 20.0, 100.0, 50.0)), Some((200, 100))))
    );
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = event else {
            return;
        };
        state.log.push(format!("scale {scale}"));
    }
}

wayland_client::delegate_noop!(ClientData: ignore WpViewporter);
wayland_client::delegate_noop!(ClientData: ignore WpViewport);
