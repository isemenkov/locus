#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex};

use common::{Client, ClientData, Harness, OUTPUT, Toplevel, config, drawn, key};
use locus_config::{InputConfig, Key, Modifiers};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_keyboard_grab_v2::{self, ZwpInputMethodKeyboardGrabV2},
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
    zwp_input_popup_surface_v2::{self, ZwpInputPopupSurfaceV2},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};

const GLOBALS: [&str; 3] = [
    "zwp_text_input_manager_v3",
    "zwp_input_method_manager_v2",
    "zwp_virtual_keyboard_manager_v1",
];

/// The keymap the input method's keyboard grab received.
type Keymap = Arc<Mutex<Option<(OwnedFd, u32)>>>;

fn harness(input_method: bool) -> Harness {
    Harness::new(
        config()
            .input(InputConfig {
                input_method,
                ..InputConfig::default()
            })
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
    )
}

/// A client with a text field: its text input is created before its
/// window so it hears `enter` once the window is focused.
struct App {
    client: Client,
    text_input: ZwpTextInputV3,
    _window: Toplevel,
}

fn app(h: &mut Harness, app_id: &str) -> App {
    let mut client = h.client();
    let manager: ZwpTextInputManagerV3 = client.bind(1, ());
    let text_input = manager.get_text_input(client.seat(), client.qh(), ());
    client.roundtrip(&mut h.comp);
    let window = client.toplevel(&mut h.comp, app_id);
    let (w, hh) = client.last_configure(&window).size;
    client.draw(&mut h.comp, &window.surface.clone(), w.max(1), hh.max(1));
    h.idle();
    client.roundtrip(&mut h.comp);
    App {
        client,
        text_input,
        _window: window,
    }
}

impl App {
    /// `enable` with a text cursor at `cursor` (surface-local), committed.
    fn enable(&mut self, h: &mut Harness, cursor: (i32, i32, i32, i32)) {
        self.text_input.enable();
        self.text_input
            .set_cursor_rectangle(cursor.0, cursor.1, cursor.2, cursor.3);
        self.text_input.commit();
        self.client.roundtrip(&mut h.comp);
        h.idle();
    }

    fn has(&self, entry: &str) -> bool {
        self.client.data.log.iter().any(|e| e == entry)
    }
}

/// An input method client that grabs the keyboard when activated and
/// releases it when deactivated, as fcitx5 does.
struct Ime {
    client: Client,
    im: ZwpInputMethodV2,
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    keymap: Keymap,
    /// `done` events seen so far: the serial `commit` must name.
    serial: u32,
}

fn ime(h: &mut Harness) -> Ime {
    let mut client = h.client();
    let manager: ZwpInputMethodManagerV2 = client.bind(1, ());
    let im = manager.get_input_method(client.seat(), client.qh(), ());
    client.roundtrip(&mut h.comp);
    Ime {
        client,
        im,
        grab: None,
        keymap: Arc::default(),
        serial: 0,
    }
}

impl Ime {
    /// Reads events and grabs or releases the keyboard as the last
    /// activate or deactivate says.
    fn sync(&mut self, h: &mut Harness) {
        self.client.roundtrip(&mut h.comp);
        self.serial = self.count("done");
        let active = self
            .client
            .data
            .log
            .iter()
            .rev()
            .find(|e| *e == "activate" || *e == "deactivate")
            .is_some_and(|e| e == "activate");
        match (active, self.grab.is_some()) {
            (true, false) => {
                let grab = self
                    .im
                    .grab_keyboard(self.client.qh(), Arc::clone(&self.keymap));
                self.grab = Some(grab);
                self.client.roundtrip(&mut h.comp);
            }
            (false, true) => {
                self.grab.take().unwrap().release();
                self.client.roundtrip(&mut h.comp);
            }
            _ => {}
        }
    }

    fn count(&self, entry: &str) -> u32 {
        let n = self.client.data.log.iter().filter(|e| *e == entry).count();
        u32::try_from(n).unwrap()
    }

    fn has(&self, entry: &str) -> bool {
        self.count(entry) > 0
    }

    fn grabbed_keys(&self) -> Vec<String> {
        self.client
            .data
            .log
            .iter()
            .filter(|e| e.starts_with("key "))
            .cloned()
            .collect()
    }

    /// A virtual keyboard with the seat's keymap.
    fn virtual_keyboard(&mut self, h: &mut Harness) -> ZwpVirtualKeyboardV1 {
        let manager: ZwpVirtualKeyboardManagerV1 = self.client.bind(1, ());
        let keyboard = manager.create_virtual_keyboard(self.client.seat(), self.client.qh(), ());
        let keymap = self.keymap.lock().unwrap();
        let (fd, size) = keymap.as_ref().expect("keymap from the grab");
        keyboard.keymap(1, fd.as_fd(), *size);
        drop(keymap);
        self.client.roundtrip(&mut h.comp);
        keyboard
    }
}

fn tap(h: &mut Harness, ime: &mut Ime, keyboard: &ZwpVirtualKeyboardV1, key: u32) {
    keyboard.key(0, key, 1);
    keyboard.key(0, key, 0);
    ime.client.roundtrip(&mut h.comp);
}

#[test]
fn the_globals_exist_only_when_enabled() {
    let mut h = harness(false);
    let client = h.client();
    for global in GLOBALS {
        assert!(
            !client.data.globals.iter().any(|g| g == global),
            "{global} offered while off"
        );
    }
    let mut h = harness(true);
    let client = h.client();
    for global in GLOBALS {
        assert!(
            client.data.globals.iter().any(|g| g == global),
            "{global} missing while on"
        );
    }
}

#[test]
fn a_committed_string_reaches_the_focused_text_field() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    assert!(a.has("enter"));
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.has("activate"));

    ime.im.commit_string("你好".into());
    ime.im.commit(ime.serial);
    ime.client.roundtrip(&mut h.comp);
    a.client.roundtrip(&mut h.comp);
    let log = &a.client.data.log;
    let commit = log
        .iter()
        .position(|e| e == "commit_string 你好")
        .unwrap_or_else(|| panic!("{log:?}"));
    assert!(
        log[commit..].iter().any(|e| e.starts_with("done")),
        "{log:?}"
    );
}

#[test]
fn text_input_focus_follows_the_keyboard() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.has("activate"));

    let mut b = app(&mut h, "b");
    a.client.roundtrip(&mut h.comp);
    ime.sync(&mut h);
    assert_eq!(h.snapshot().focused_window, Some(h.id("b")));
    assert!(a.has("leave"), "{:?}", a.client.data.log);
    assert!(ime.has("deactivate"));
    assert!(b.has("enter"), "{:?}", b.client.data.log);
    b.client.roundtrip(&mut h.comp);
}

#[test]
fn a_grabbing_input_method_gets_keys_and_forwards_them_through_a_virtual_keyboard() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.grab.is_some());

    h.press(&[key::A]);
    ime.client.roundtrip(&mut h.comp);
    a.client.roundtrip(&mut h.comp);
    assert_eq!(ime.grabbed_keys(), ["key 30 true", "key 30 false"]);
    assert!(a.client.data.keys.is_empty(), "{:?}", a.client.data.keys);

    let keyboard = ime.virtual_keyboard(&mut h);
    tap(&mut h, &mut ime, &keyboard, key::E);
    a.client.roundtrip(&mut h.comp);
    assert_eq!(a.client.data.keys, [(key::E, true), (key::E, false)]);
}

#[test]
fn bindings_fire_while_the_input_method_holds_the_keyboard() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.grab.is_some());

    h.press(&[key::LEFTMETA, key::N2]);
    ime.client.roundtrip(&mut h.comp);
    a.client.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 2);
    let pressed = format!("key {} true", key::N2);
    assert!(
        !ime.grabbed_keys().contains(&pressed),
        "{:?}",
        ime.grabbed_keys()
    );
    assert!(!a.client.data.keys.iter().any(|(k, _)| *k == key::N2));
}

#[test]
fn a_destroyed_input_method_gives_the_keyboard_back() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.grab.is_some());

    drop(ime);
    h.idle();
    h.press(&[key::A]);
    a.client.roundtrip(&mut h.comp);
    assert_eq!(a.client.data.keys, [(key::A, true), (key::A, false)]);
}

#[test]
fn a_second_input_method_is_unavailable_and_the_first_keeps_working() {
    let mut h = harness(true);
    let mut first = ime(&mut h);
    let mut a = app(&mut h, "a");
    let mut second = ime(&mut h);
    second.client.roundtrip(&mut h.comp);
    first.client.roundtrip(&mut h.comp);
    assert!(second.has("unavailable"));
    assert!(!first.has("unavailable"));

    second.im.destroy();
    second.client.roundtrip(&mut h.comp);
    drop(second);
    h.idle();
    a.enable(&mut h, (10, 10, 2, 16));
    first.sync(&mut h);
    assert!(first.has("activate"));
    first.im.commit_string("x".into());
    first.im.commit(first.serial);
    first.client.roundtrip(&mut h.comp);
    a.client.roundtrip(&mut h.comp);
    assert!(a.has("commit_string x"), "{:?}", a.client.data.log);
}

#[test]
fn a_new_input_method_binds_once_the_old_one_is_gone() {
    let mut h = harness(true);
    let first = ime(&mut h);
    drop(first);
    h.idle();
    let mut second = ime(&mut h);
    second.client.roundtrip(&mut h.comp);
    assert!(!second.has("unavailable"));
}

/// The input method's popup, `size` large and drawn.
fn popup(h: &mut Harness, ime: &mut Ime, size: (i32, i32)) -> (WlSurface, ZwpInputPopupSurfaceV2) {
    let surface = ime.client.surface();
    let role = ime
        .im
        .get_input_popup_surface(&surface, ime.client.qh(), ());
    ime.client.roundtrip(&mut h.comp);
    ime.client.draw(&mut h.comp, &surface, size.0, size.1);
    h.idle();
    (surface, role)
}

fn popup_at(h: &Harness, surface: &WlSurface) -> (f64, f64) {
    let id = surface.id().protocol_id();
    h.comp
        .window_popups(OUTPUT)
        .into_iter()
        .find(|(popup, _)| *popup == id)
        .map_or_else(
            || panic!("popup not drawn: {:?}", h.comp.window_popups(OUTPUT)),
            |(_, at)| at,
        )
}

#[test]
fn the_popup_sits_under_the_text_cursor_and_stays_on_the_output() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    let (_, content) = drawn(&h.frame(OUTPUT))
        .into_iter()
        .find(|(w, _)| *w == h.id("a"))
        .expect("window drawn");
    let (x, y) = (content.origin.x, content.origin.y);
    a.enable(&mut h, (40, 50, 2, 16));
    ime.sync(&mut h);
    let (surface, _role) = popup(&mut h, &mut ime, (200, 100));
    assert_eq!(popup_at(&h, &surface), (x + 40.0, y + 66.0));

    let corner = (round(1910.0 - x), round(1060.0 - y));
    a.text_input.set_cursor_rectangle(corner.0, corner.1, 2, 16);
    a.text_input.commit();
    a.client.roundtrip(&mut h.comp);
    h.idle();
    ime.client.roundtrip(&mut h.comp);
    let moved = format!("text_input_rectangle {} {} 2 16", corner.0, corner.1);
    assert!(ime.has(&moved), "{:?}", ime.client.data.log);
    assert_eq!(popup_at(&h, &surface), (1720.0, 960.0));
}

#[expect(clippy::cast_possible_truncation, reason = "small layout values")]
fn round(v: f64) -> i32 {
    v.round() as i32
}

struct Locker {
    client: Client,
    lock: ExtSessionLockV1,
}

fn lock(h: &mut Harness) -> Locker {
    let mut client = h.client();
    let manager: ExtSessionLockManagerV1 = client.bind(1, ());
    let lock = manager.lock(client.qh(), ());
    client.roundtrip(&mut h.comp);
    let surface = client.tracked_surface();
    let output = client.outputs()[0].clone();
    lock.get_lock_surface(&surface, &output, client.qh(), ());
    client.roundtrip(&mut h.comp);
    let (w, hh) = client
        .data
        .lock_size
        .take()
        .expect("lock surface configured");
    client.draw(&mut h.comp, &surface, w, hh);
    h.idle();
    client.roundtrip(&mut h.comp);
    Locker { client, lock }
}

#[test]
fn no_input_method_or_virtual_keyboard_input_while_locked() {
    let mut h = harness(true);
    let mut ime = ime(&mut h);
    let mut a = app(&mut h, "a");
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    h.press(&[key::A]);
    ime.client.roundtrip(&mut h.comp);
    let keyboard = ime.virtual_keyboard(&mut h);
    let before = ime.grabbed_keys().len();

    let mut locker = lock(&mut h);
    assert!(h.comp.is_locked());
    ime.sync(&mut h);
    h.press(&[key::H]);
    locker.client.roundtrip(&mut h.comp);
    ime.client.roundtrip(&mut h.comp);
    assert!(locker.client.data.keys.contains(&(key::H, true)));
    assert_eq!(ime.grabbed_keys().len(), before, "{:?}", ime.grabbed_keys());

    tap(&mut h, &mut ime, &keyboard, key::L);
    locker.client.roundtrip(&mut h.comp);
    a.client.roundtrip(&mut h.comp);
    assert!(!locker.client.data.keys.iter().any(|(k, _)| *k == key::L));
    assert!(!a.client.data.keys.iter().any(|(k, _)| *k == key::L));

    let grab = ime
        .im
        .grab_keyboard(ime.client.qh(), Arc::clone(&ime.keymap));
    ime.client.roundtrip(&mut h.comp);
    h.press(&[key::Q]);
    locker.client.roundtrip(&mut h.comp);
    ime.client.roundtrip(&mut h.comp);
    assert!(
        locker.client.data.keys.contains(&(key::Q, true)),
        "a grab taken while locked does not hold"
    );
    assert_eq!(ime.grabbed_keys().len(), before);
    grab.release();

    locker.lock.unlock_and_destroy();
    locker.client.roundtrip(&mut h.comp);
    h.idle();
    assert!(!h.comp.is_locked());
    a.client.roundtrip(&mut h.comp);
    a.enable(&mut h, (10, 10, 2, 16));
    ime.sync(&mut h);
    assert!(ime.grab.is_some());
    h.press(&[key::A]);
    ime.client.roundtrip(&mut h.comp);
    assert_eq!(
        ime.grabbed_keys().len(),
        before + 2,
        "{:?}",
        ime.grabbed_keys()
    );
}

impl Dispatch<ZwpTextInputManagerV3, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpTextInputManagerV3,
        _: <ZwpTextInputManagerV3 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_text_input_v3::Event;
        let entry = match event {
            Event::Enter { .. } => "enter".into(),
            Event::Leave { .. } => "leave".into(),
            Event::CommitString { text } => format!("commit_string {}", text.unwrap_or_default()),
            Event::Done { serial } => format!("done {serial}"),
            _ => return,
        };
        state.log.push(entry);
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodManagerV2,
        _: <ZwpInputMethodManagerV2 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        let entry = match event {
            Event::Activate => "activate",
            Event::Deactivate => "deactivate",
            Event::Done => "done",
            Event::Unavailable => "unavailable",
            _ => return,
        };
        state.log.push(entry.into());
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, Keymap> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        keymap: &Keymap,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_keyboard_grab_v2::Event;
        match event {
            Event::Keymap { fd, size, .. } => *keymap.lock().unwrap() = Some((fd, size)),
            Event::Key {
                key,
                state: pressed,
                ..
            } => {
                let pressed = pressed
                    == WEnum::Value(wayland_client::protocol::wl_keyboard::KeyState::Pressed);
                state.log.push(format!("key {key} {pressed}"));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputPopupSurfaceV2, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwpInputPopupSurfaceV2,
        event: zwp_input_popup_surface_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_input_popup_surface_v2::Event::TextInputRectangle {
            x,
            y,
            width,
            height,
        } = event
        {
            state
                .log
                .push(format!("text_input_rectangle {x} {y} {width} {height}"));
        }
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtSessionLockManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockManagerV1,
        _: <ExtSessionLockManagerV1 as Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtSessionLockV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockV1,
        _: ext_session_lock_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        surface: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            surface.ack_configure(serial);
            state.lock_size = Some((
                i32::try_from(width).unwrap(),
                i32::try_from(height).unwrap(),
            ));
        }
    }
}
