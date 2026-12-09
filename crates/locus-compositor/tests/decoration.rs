#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{ClientData, Harness, config};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
};
use wayland_protocols_misc::server_decoration::client::{
    org_kde_kwin_server_decoration::{self, OrgKdeKwinServerDecoration},
    org_kde_kwin_server_decoration_manager::{self, OrgKdeKwinServerDecorationManager},
};

#[test]
fn client_side_requests_are_answered_server_side() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    let manager: ZxdgDecorationManagerV1 = client.bind(1, ());
    let decoration = manager.get_toplevel_decoration(&window.role, client.qh(), ());
    client.roundtrip(&mut h.comp);
    decoration.set_mode(Mode::ClientSide);
    client.roundtrip(&mut h.comp);
    decoration.unset_mode();
    client.roundtrip(&mut h.comp);
    let modes: Vec<&String> = client
        .data
        .log
        .iter()
        .filter(|e| e.starts_with("xdg "))
        .collect();
    assert!(!modes.is_empty(), "configured at least once");
    assert!(modes.iter().all(|m| *m == "xdg ServerSide"), "{modes:?}");
}

#[test]
fn kde_manager_defaults_to_server() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    let manager: OrgKdeKwinServerDecorationManager = client.bind(1, ());
    client.roundtrip(&mut h.comp);
    assert!(
        client
            .data
            .log
            .contains(&"kde default Some(Server)".to_owned()),
        "{:?}",
        client.data.log
    );
    let decoration = manager.create(&window.surface, client.qh(), ());
    decoration.request_mode(org_kde_kwin_server_decoration::Mode::Client);
    client.roundtrip(&mut h.comp);
    assert_eq!(
        client.data.log.last().map(String::as_str),
        Some("kde mode Some(Client)")
    );
    decoration.request_mode(org_kde_kwin_server_decoration::Mode::Server);
    client.roundtrip(&mut h.comp);
    assert_eq!(
        client.data.log.last().map(String::as_str),
        Some("kde mode Some(Server)")
    );
}

#[test]
fn kde_request_loop_settles() {
    let mut h = Harness::new(config().build());
    let mut client = h.client();
    let window = client.toplevel(&mut h.comp, "a");
    let manager: OrgKdeKwinServerDecorationManager = client.bind(1, ());
    client.roundtrip(&mut h.comp);
    let decoration = manager.create(&window.surface, client.qh(), ());
    decoration.request_mode(org_kde_kwin_server_decoration::Mode::Client);
    let mut answered = 0;
    for _ in 0..5 {
        client.roundtrip(&mut h.comp);
        let modes: Vec<String> = client
            .data
            .log
            .iter()
            .filter(|e| e.starts_with("kde mode "))
            .cloned()
            .collect();
        for mode in &modes[answered..] {
            if mode != "kde mode Some(Client)" {
                decoration.request_mode(org_kde_kwin_server_decoration::Mode::Client);
            }
        }
        answered = modes.len();
    }
    let modes: Vec<&String> = client
        .data
        .log
        .iter()
        .filter(|e| e.starts_with("kde mode "))
        .collect();
    assert_eq!(modes, ["kde mode Some(Client)"]);
}

impl Dispatch<ZxdgDecorationManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZxdgDecorationManagerV1,
        _: <ZxdgDecorationManagerV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure {
            mode: WEnum::Value(mode),
        } = event
        {
            state.log.push(format!("xdg {mode:?}"));
        }
    }
}

impl Dispatch<OrgKdeKwinServerDecorationManager, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinServerDecorationManager,
        event: org_kde_kwin_server_decoration_manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let org_kde_kwin_server_decoration_manager::Event::DefaultMode { mode } = event {
            state
                .log
                .push(format!("kde default {:?}", mode.into_result().ok()));
        }
    }
}

impl Dispatch<OrgKdeKwinServerDecoration, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinServerDecoration,
        event: org_kde_kwin_server_decoration::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let org_kde_kwin_server_decoration::Event::Mode { mode } = event {
            state
                .log
                .push(format!("kde mode {:?}", mode.into_result().ok()));
        }
    }
}
