#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, config};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
};

/// What the list said since the last call, identifiers left out.
fn heard(h: &mut Harness, client: &mut Client) -> Vec<String> {
    h.idle();
    client.roundtrip(&mut h.comp);
    std::mem::take(&mut client.data.log)
}

fn listing(h: &mut Harness) -> (Client, ExtForeignToplevelListV1) {
    let mut client = h.client();
    let list = client.bind(1, ());
    client.roundtrip(&mut h.comp);
    (client, list)
}

#[test]
fn windows_there_on_bind_are_listed() {
    let mut h = Harness::new(config().build());
    let mut apps = h.client();
    apps.toplevel_with(&mut h.comp, "a", |t| t.set_title("one".into()));
    let (mut taskbar, _list) = listing(&mut h);
    assert_eq!(
        heard(&mut h, &mut taskbar),
        ["new", "identifier", "title one", "app_id a", "done"]
    );
}

#[test]
fn a_window_is_listed_from_its_first_buffer_until_it_unmaps() {
    let mut h = Harness::new(config().build());
    let (mut taskbar, _list) = listing(&mut h);
    let mut apps = h.client();
    let window = apps.pending_toplevel(&mut h.comp, "a");
    assert_eq!(heard(&mut h, &mut taskbar), [""; 0], "pending");
    let surface = window.surface.clone();
    apps.draw(&mut h.comp, &surface, 100, 100);
    assert_eq!(
        heard(&mut h, &mut taskbar),
        ["new", "identifier", "title ", "app_id a", "done"]
    );
    apps.draw(&mut h.comp, &surface, 100, 100);
    assert_eq!(heard(&mut h, &mut taskbar), [""; 0], "the same window");
    apps.unmap(&mut h.comp, &surface);
    assert_eq!(heard(&mut h, &mut taskbar), ["closed"]);

    let (mut late, _list) = listing(&mut h);
    assert_eq!(heard(&mut h, &mut late), [""; 0]);
}

#[test]
fn title_and_app_id_changes_are_sent() {
    let mut h = Harness::new(config().build());
    let (mut taskbar, _list) = listing(&mut h);
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    heard(&mut h, &mut taskbar);
    window.role.set_title("two".into());
    apps.roundtrip(&mut h.comp);
    assert_eq!(heard(&mut h, &mut taskbar), ["title two", "done"]);
    window.role.set_app_id("b".into());
    apps.roundtrip(&mut h.comp);
    assert_eq!(heard(&mut h, &mut taskbar), ["app_id b", "done"]);
    window.role.set_min_size(10, 10);
    window.surface.commit();
    apps.roundtrip(&mut h.comp);
    assert_eq!(heard(&mut h, &mut taskbar), [""; 0], "neither changed");
    let (mut late, _list) = listing(&mut h);
    assert_eq!(
        heard(&mut h, &mut late),
        ["new", "identifier", "title two", "app_id b", "done"]
    );
}

#[test]
fn destroyed_windows_and_vanished_clients_are_closed() {
    let mut h = Harness::new(config().build());
    let (mut taskbar, _list) = listing(&mut h);
    let mut apps = h.client();
    let window = apps.toplevel(&mut h.comp, "a");
    apps.toplevel(&mut h.comp, "b");
    heard(&mut h, &mut taskbar);
    apps.destroy(&mut h.comp, &window);
    assert_eq!(heard(&mut h, &mut taskbar), ["closed"]);
    drop(apps);
    assert_eq!(heard(&mut h, &mut taskbar), ["closed"]);
}

impl Dispatch<ExtForeignToplevelListV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            assert!(toplevel.is_alive());
            state.log.push("new".into());
        }
    }

    event_created_child!(ClientData, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_foreign_toplevel_handle_v1::Event;
        state.log.push(match event {
            Event::Closed => "closed".into(),
            Event::Done => "done".into(),
            Event::Title { title } => format!("title {title}"),
            Event::AppId { app_id } => format!("app_id {app_id}"),
            Event::Identifier { identifier } => {
                assert_ne!(identifier, "");
                "identifier".into()
            }
            _ => return,
        });
    }
}
