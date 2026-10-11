#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};

use common::{BTN_LEFT, Client, ClientData, Harness, OUTPUT, Toplevel, config, drawn};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
    zwp_primary_selection_device_v1::{self, ZwpPrimarySelectionDeviceV1},
    zwp_primary_selection_offer_v1::{self, ZwpPrimarySelectionOfferV1},
    zwp_primary_selection_source_v1::{self, ZwpPrimarySelectionSourceV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
};

/// What every source answers to `send`.
const PAYLOAD: &[u8] = b"hello";

fn harness() -> Harness {
    Harness::new(config().default_width(0.5).build())
}

fn window(h: &mut Harness, client: &mut Client, app: &str) -> Toplevel {
    let window = client.toplevel(&mut h.comp, app);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    window
}

fn centre(h: &Harness, app: &str) -> (f64, f64) {
    let id = h.id(app);
    let (_, rect) = drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == id)
        .expect("tile drawn");
    (rect.center().x, rect.center().y)
}

fn click(h: &mut Harness, (x, y): (f64, f64)) {
    h.comp.pointer_move(OUTPUT, x, y);
    h.comp.pointer_button(BTN_LEFT, true);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
}

fn has(client: &Client, entry: &str) -> bool {
    client.data.log.iter().any(|e| e == entry)
}

/// Reads what the other end writes until it closes.
fn read_all(
    h: &mut Harness,
    clients: &mut [&mut Client],
    mut reader: std::io::PipeReader,
) -> Vec<u8> {
    for client in clients.iter_mut() {
        client.roundtrip(&mut h.comp);
    }
    for client in clients.iter_mut() {
        client.roundtrip(&mut h.comp);
    }
    let mut out = Vec::new();
    reader.read_to_end(&mut out).unwrap();
    out
}

#[test]
fn primary_selection_reaches_the_next_focused_client() {
    let mut h = harness();
    let mut a = h.client();
    let mut b = h.client();
    window(&mut h, &mut a, "a");
    window(&mut h, &mut b, "b");
    let a_manager: ZwpPrimarySelectionDeviceManagerV1 = a.bind(1, ());
    let a_device = a_manager.get_device(a.seat(), a.qh(), ());
    let b_manager: ZwpPrimarySelectionDeviceManagerV1 = b.bind(1, ());
    let _b_device = b_manager.get_device(b.seat(), b.qh(), ());

    let at = centre(&h, "a");
    click(&mut h, at);
    a.roundtrip(&mut h.comp);
    let source = a_manager.create_source(a.qh(), ());
    source.offer("text/plain".into());
    a_device.set_selection(Some(&source), a.data.button_serial.unwrap());
    a.roundtrip(&mut h.comp);
    b.roundtrip(&mut h.comp);
    assert!(!has(&b, "primary text/plain"), "b is not focused yet");

    let at = centre(&h, "b");
    click(&mut h, at);
    b.roundtrip(&mut h.comp);
    assert!(has(&b, "primary text/plain"), "{:?}", b.data.log);
    let offer = b.data.primary_offer.clone().expect("primary offered");
    let (reader, writer) = std::io::pipe().unwrap();
    offer.receive("text/plain".into(), writer.as_fd());
    drop(writer);
    assert_eq!(read_all(&mut h, &mut [&mut b, &mut a], reader), PAYLOAD);
}

#[test]
fn ext_data_control_sees_and_sets_the_selections() {
    let mut h = harness();
    let mut a = h.client();
    window(&mut h, &mut a, "a");
    let mut manager = h.client();
    let control: ExtDataControlManagerV1 = manager.bind(1, ());
    let device = control.get_data_device(manager.seat(), manager.qh(), ());
    manager.roundtrip(&mut h.comp);

    let at = centre(&h, "a");
    click(&mut h, at);
    a.roundtrip(&mut h.comp);
    let serial = a.data.button_serial.unwrap();
    let data: WlDataDeviceManager = a.bind(3, ());
    let a_device = data.get_data_device(a.seat(), a.qh(), ());
    let source = data.create_data_source(a.qh(), ());
    source.offer("text/plain".into());
    a_device.set_selection(Some(&source), serial);
    let primary: ZwpPrimarySelectionDeviceManagerV1 = a.bind(1, ());
    let primary_device = primary.get_device(a.seat(), a.qh(), ());
    let primary_source = primary.create_source(a.qh(), ());
    primary_source.offer("text/x-primary".into());
    primary_device.set_selection(Some(&primary_source), serial);
    a.roundtrip(&mut h.comp);
    manager.roundtrip(&mut h.comp);
    assert!(
        has(&manager, "ext selection text/plain"),
        "{:?}",
        manager.data.log
    );
    assert!(
        has(&manager, "ext primary text/x-primary"),
        "{:?}",
        manager.data.log
    );

    let offer = manager.data.ext_offer.clone().unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    offer.receive("text/plain".into(), writer.as_fd());
    drop(writer);
    assert_eq!(
        read_all(&mut h, &mut [&mut manager, &mut a], reader),
        PAYLOAD
    );

    let own = control.create_data_source(manager.qh(), ());
    own.offer("text/x-manager".into());
    device.set_selection(Some(&own));
    manager.roundtrip(&mut h.comp);
    a.roundtrip(&mut h.comp);
    assert!(has(&a, "clipboard text/x-manager"), "{:?}", a.data.log);
}

#[test]
fn wlr_data_control_sees_the_clipboard() {
    let mut h = harness();
    let mut a = h.client();
    window(&mut h, &mut a, "a");
    let mut manager = h.client();
    let control: ZwlrDataControlManagerV1 = manager.bind(2, ());
    let _device = control.get_data_device(manager.seat(), manager.qh(), ());
    manager.roundtrip(&mut h.comp);

    let at = centre(&h, "a");
    click(&mut h, at);
    a.roundtrip(&mut h.comp);
    let data: WlDataDeviceManager = a.bind(3, ());
    let a_device = data.get_data_device(a.seat(), a.qh(), ());
    let source = data.create_data_source(a.qh(), ());
    source.offer("text/plain".into());
    a_device.set_selection(Some(&source), a.data.button_serial.unwrap());
    a.roundtrip(&mut h.comp);
    manager.roundtrip(&mut h.comp);
    assert!(
        has(&manager, "wlr selection text/plain"),
        "{:?}",
        manager.data.log
    );
}

/// Starts a drag of `text/plain` from `a`'s window with a 16×16 icon
/// offset by (-4, -6); the button stays down.
fn start_drag(h: &mut Harness, a: &mut Client, window: &Toplevel) -> (WlDataSource, WlSurface) {
    h.comp.pointer_move(OUTPUT, 100.0, 100.0);
    h.comp.pointer_button(BTN_LEFT, true);
    h.idle();
    a.roundtrip(&mut h.comp);
    let serial = a.data.button_serial.unwrap();
    let data: WlDataDeviceManager = a.bind(3, ());
    let device = data.get_data_device(a.seat(), a.qh(), ());
    let source = data.create_data_source(a.qh(), ());
    source.offer("text/plain".into());
    source.set_actions(DndAction::Copy | DndAction::Move);
    let icon = a.surface();
    device.start_drag(Some(&source), &window.surface, Some(&icon), serial);
    a.roundtrip(&mut h.comp);
    let buffer = a.buffer(16, 16);
    icon.offset(-4, -6);
    icon.attach(Some(&buffer), 0, 0);
    icon.commit();
    a.roundtrip(&mut h.comp);
    h.idle();
    (source, icon)
}

#[test]
fn drag_and_drop_between_clients() {
    let mut h = harness();
    let mut a = h.client();
    let mut b = h.client();
    let a_window = window(&mut h, &mut a, "a");
    window(&mut h, &mut b, "b");
    let b_data: WlDataDeviceManager = b.bind(3, ());
    let _b_device = b_data.get_data_device(b.seat(), b.qh(), ());
    b.roundtrip(&mut h.comp);
    let (_source, icon) = start_drag(&mut h, &mut a, &a_window);

    let (bx, by) = centre(&h, "b");
    h.comp.pointer_move(OUTPUT, bx, by);
    h.idle();
    b.roundtrip(&mut h.comp);
    assert!(has(&b, "dnd enter text/plain"), "{:?}", b.data.log);
    let (offer, serial) = b.data.dnd_offer.clone().unwrap();
    offer.accept(serial, Some("text/plain".into()));
    offer.set_actions(DndAction::Copy, DndAction::Copy);
    b.roundtrip(&mut h.comp);
    h.comp.pointer_move(OUTPUT, bx + 5.0, by + 5.0);
    h.idle();
    b.roundtrip(&mut h.comp);
    assert!(has(&b, "dnd motion"), "{:?}", b.data.log);
    assert_eq!(
        h.comp.dnd_icon(OUTPUT),
        Some((icon.id().protocol_id(), (bx + 5.0 - 4.0, by + 5.0 - 6.0))),
        "the icon follows the cursor at its offset"
    );

    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
    b.roundtrip(&mut h.comp);
    assert!(has(&b, "dnd drop"), "{:?}", b.data.log);
    let (reader, writer) = std::io::pipe().unwrap();
    offer.receive("text/plain".into(), writer.as_fd());
    drop(writer);
    assert_eq!(read_all(&mut h, &mut [&mut b, &mut a], reader), PAYLOAD);
    offer.finish();
    b.roundtrip(&mut h.comp);
    a.roundtrip(&mut h.comp);
    assert!(has(&a, "source drop performed"), "{:?}", a.data.log);
    assert!(has(&a, "source finished"), "{:?}", a.data.log);
    assert_eq!(h.comp.dnd_icon(OUTPUT), None, "the icon is gone");
}

#[test]
fn drag_released_without_a_target_is_cancelled() {
    let mut h = harness();
    let mut a = h.client();
    let mut b = h.client();
    let a_window = window(&mut h, &mut a, "a");
    window(&mut h, &mut b, "b");
    let (_source, _icon) = start_drag(&mut h, &mut a, &a_window);
    let (bx, by) = centre(&h, "b");
    h.comp.pointer_move(OUTPUT, bx, by);
    h.comp.pointer_button(BTN_LEFT, false);
    h.idle();
    a.roundtrip(&mut h.comp);
    assert!(has(&a, "source cancelled"), "{:?}", a.data.log);
    assert_eq!(h.comp.dnd_icon(OUTPUT), None);
}

fn send(fd: OwnedFd) {
    std::fs::File::from(fd).write_all(PAYLOAD).unwrap();
}

impl Dispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpPrimarySelectionDeviceManagerV1,
        _: <ZwpPrimarySelectionDeviceManagerV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_device_v1::Event::Selection { id: Some(offer) } = event {
            for mime in mimes(state, &offer.id()) {
                state.log.push(format!("primary {mime}"));
            }
            state.primary_offer = Some(offer);
        }
    }

    event_created_child!(ClientData, ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (ZwpPrimarySelectionOfferV1, ()),
    ]);
}

impl Dispatch<ZwpPrimarySelectionOfferV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        offer: &ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event else {
            return;
        };
        state.offered.push((offer.id(), mime_type));
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_source_v1::Event::Send { fd, .. } = event {
            send(fd);
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: <WlDataDeviceManager as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataDevice, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id: Some(offer) } => {
                for mime in mimes(state, &offer.id()) {
                    state.log.push(format!("clipboard {mime}"));
                }
            }
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                for mime in mimes(state, &offer.id()) {
                    state.log.push(format!("dnd enter {mime}"));
                }
                state.dnd_offer = Some((offer, serial));
            }
            wl_data_device::Event::Motion { .. } => state.log.push("dnd motion".into()),
            wl_data_device::Event::Drop => state.log.push("dnd drop".into()),
            wl_data_device::Event::Leave => state.log.push("dnd leave".into()),
            _ => {}
        }
    }

    event_created_child!(ClientData, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for ClientData {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.offered.push((offer.id(), mime_type));
        }
    }
}

impl Dispatch<WlDataSource, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => send(fd),
            wl_data_source::Event::Cancelled => state.log.push("source cancelled".into()),
            wl_data_source::Event::DndDropPerformed => {
                state.log.push("source drop performed".into());
            }
            wl_data_source::Event::DndFinished => state.log.push("source finished".into()),
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtDataControlManagerV1,
        _: <ExtDataControlManagerV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::Selection { id: Some(offer) } => {
                for mime in mimes(state, &offer.id()) {
                    state.log.push(format!("ext selection {mime}"));
                }
                state.ext_offer = Some(offer);
            }
            ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                for mime in mimes(state, &offer.id()) {
                    state.log.push(format!("ext primary {mime}"));
                }
            }
            _ => {}
        }
    }

    event_created_child!(ClientData, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offered.push((offer.id(), mime_type));
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_source_v1::Event::Send { fd, .. } = event {
            send(fd);
        }
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: <ZwlrDataControlManagerV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_device_v1::Event::Selection { id: Some(offer) } = event {
            for mime in mimes(state, &offer.id()) {
                state.log.push(format!("wlr selection {mime}"));
            }
        }
    }

    event_created_child!(ClientData, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offered.push((offer.id(), mime_type));
        }
    }
}

/// The mime types offered so far by the offer `id`.
fn mimes(state: &ClientData, id: &wayland_client::backend::ObjectId) -> Vec<String> {
    state
        .offered
        .iter()
        .filter(|(offer, _)| offer == id)
        .map(|(_, mime)| mime.clone())
        .collect()
}
