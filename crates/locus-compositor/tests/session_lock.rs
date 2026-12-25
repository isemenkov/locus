#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{Client, ClientData, Harness, OUTPUT, Toplevel, config, key};
use locus_compositor::{Layer, OutputSpec};
use locus_config::{Key, KeyboardConfig, Modifiers, Wheel};
use locus_core::{Action, WorkspaceNumber, WorkspaceRef};
use locus_render::ShellLevel;
use serde_json::json;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{Mode, ZwlrOutputPowerV1},
};

const LEFTCTRL: u32 = 29;
const LEFTALT: u32 = 56;
const F2: u32 = 60;

fn harness(outputs: Vec<OutputSpec>) -> Harness {
    Harness::with_outputs(
        config()
            .bind(
                Modifiers::SUPER,
                Key::_2,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
        outputs,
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

fn has(client: &Client, entry: &str) -> bool {
    client.data.log.iter().any(|e| e == entry)
}

/// A locker: the lock object and one surface per output, in output order.
struct Locker {
    client: Client,
    lock: ExtSessionLockV1,
    surfaces: Vec<(WlSurface, ExtSessionLockSurfaceV1)>,
}

fn lock(h: &mut Harness) -> Locker {
    let mut client = h.client();
    let manager: ExtSessionLockManagerV1 = client.bind(1, ());
    let lock = manager.lock(client.qh(), ());
    client.roundtrip(&mut h.comp);
    Locker {
        client,
        lock,
        surfaces: Vec::new(),
    }
}

impl Locker {
    /// A lock surface on the output with `index` among those the client
    /// bound, configured, then drawn at the configured size.
    fn cover(&mut self, h: &mut Harness, output: &WlOutput) {
        let surface = self.client.tracked_surface();
        let role = self
            .lock
            .get_lock_surface(&surface, output, self.client.qh(), ());
        self.client.roundtrip(&mut h.comp);
        let (w, hh) = self
            .client
            .data
            .lock_size
            .take()
            .expect("lock surface configured");
        self.client.draw(&mut h.comp, &surface, w, hh);
        h.idle();
        self.client.roundtrip(&mut h.comp);
        self.surfaces.push((surface, role));
    }
}

fn only_lock(layers: &[Layer]) -> bool {
    layers.len() == 1
        && matches!(
            layers[0],
            Layer::Shell {
                level: ShellLevel::Lock,
                ..
            }
        )
}

#[test]
fn locked_frames_show_only_background_then_the_lock_surface() {
    let mut h = harness(vec![
        OutputSpec::new("A", 1920, 1080),
        OutputSpec::new("B", 1280, 720).at(1920, 0),
    ]);
    let mut apps = h.client();
    window(&mut h, &mut apps, "a");
    assert!(!h.frame("A").is_empty(), "the window is drawn");

    let mut locker = lock(&mut h);
    h.idle();
    locker.client.roundtrip(&mut h.comp);
    assert!(h.comp.is_locked());
    assert!(h.frame("A").is_empty(), "{:?}", h.frame("A"));
    assert!(h.frame("B").is_empty(), "background only");
    assert!(
        has(&locker.client, "locked"),
        "every output rendered a locked frame"
    );

    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    assert!(only_lock(&h.frame("A")), "{:?}", h.frame("A"));
    assert!(h.frame("B").is_empty(), "background until a lock surface");
    assert_eq!(
        locker.client.data.focus.last(),
        Some(&Some(locker.client.surface_index(&locker.surfaces[0].0))),
        "the keyboard is on the lock surface"
    );
}

#[test]
fn keys_reach_the_lock_surface_and_bindings_do_not_fire() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    h.comp.fake_session();
    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    h.press(&[key::LEFTMETA, key::N2]);
    h.press(&[key::A]);
    locker.client.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 1);
    assert!(locker.client.data.keys.contains(&(key::N2, true)));
    assert!(locker.client.data.keys.contains(&(key::A, true)));

    h.press(&[LEFTCTRL, LEFTALT, F2]);
    assert_eq!(h.comp.vt_switches(), [2], "VT switching still works");
}

#[test]
fn wheel_bindings_do_not_fire_while_locked() {
    let mut h = Harness::new(
        config()
            .bind_wheel(
                Modifiers::SUPER,
                Wheel::Down,
                Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap())),
            )
            .build(),
    );
    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    h.comp.pointer_move(OUTPUT, 100.0, 100.0);
    h.comp.key(key::LEFTMETA, true);
    h.comp.pointer_wheel(0, 120);
    h.comp.key(key::LEFTMETA, false);
    locker.client.roundtrip(&mut h.comp);
    assert_eq!(h.snapshot().outputs[0].active_workspace.get().get(), 1);
}

#[test]
fn ipc_actions_are_refused_while_locked() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    let mut locker = lock(&mut h);
    h.idle();
    locker.client.roundtrip(&mut h.comp);
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "focus_next"}}),
    );
    assert_eq!(reply["type"], "error", "{reply}");
    assert_eq!(reply["code"], "locked", "{reply}");
    let area = h.snapshot().outputs[0].area;
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {
            "type": "scale_output", "args": {"change": {"set": 2.0}}
        }}),
    );
    assert_eq!(reply["code"], "locked", "{reply}");
    assert_eq!(h.snapshot().outputs[0].area, area);
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(reply["type"], "state");
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "power_outputs", "args": false}}),
    );
    assert_eq!(
        reply["type"], "ok",
        "idle daemons still blank a locked screen"
    );
}

#[test]
fn lock_subscribers_hear_the_session_lock_and_unlock() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 800, 600)]);
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["lock"]}),
    );
    assert_eq!(reply["topics"], json!(["lock"]));
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(reply["locked"], json!(false));

    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    h.idle();
    assert_eq!(
        ipc.events(&mut h.comp),
        [json!({"type": "lock_changed", "locked": true})]
    );
    let reply = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(reply["locked"], json!(true));

    locker.lock.unlock_and_destroy();
    locker.client.roundtrip(&mut h.comp);
    h.idle();
    assert_eq!(
        ipc.events(&mut h.comp),
        [json!({"type": "lock_changed", "locked": false})]
    );
}

#[test]
fn a_dead_locker_leaves_the_session_locked_until_a_new_one_unlocks() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    let mut apps = h.client();
    window(&mut h, &mut apps, "a");
    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    assert!(only_lock(&h.frame(OUTPUT)));

    drop(locker);
    h.idle();
    h.comp.tick();
    h.idle();
    assert!(h.comp.is_locked());
    assert!(h.frame(OUTPUT).is_empty(), "{:?}", h.frame(OUTPUT));
    h.press(&[key::A]);
    apps.roundtrip(&mut h.comp);
    assert!(apps.data.keys.is_empty(), "nothing reaches the session");

    let mut again = lock(&mut h);
    h.idle();
    again.client.roundtrip(&mut h.comp);
    assert!(has(&again.client, "locked"), "{:?}", again.client.data.log);
    again.lock.unlock_and_destroy();
    again.client.roundtrip(&mut h.comp);
    h.idle();
    apps.roundtrip(&mut h.comp);
    assert!(!h.comp.is_locked());
    assert!(!h.frame(OUTPUT).is_empty(), "the session shows again");
}

#[test]
fn second_lock_while_locked_is_refused() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    let mut first = lock(&mut h);
    h.idle();
    first.client.roundtrip(&mut h.comp);
    let mut second = lock(&mut h);
    h.idle();
    second.client.roundtrip(&mut h.comp);
    assert!(
        has(&second.client, "finished"),
        "{:?}",
        second.client.data.log
    );
}

#[test]
fn unlock_refocuses_and_redraws_the_window() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    let mut apps = h.client();
    let a = window(&mut h, &mut apps, "a");
    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    apps.roundtrip(&mut h.comp);
    assert_eq!(apps.data.focus.last(), Some(&None));
    locker.lock.unlock_and_destroy();
    locker.client.roundtrip(&mut h.comp);
    h.idle();
    apps.roundtrip(&mut h.comp);
    assert_eq!(apps.data.focus.last(), Some(&Some(a.surface_index(&apps))));
    let id = h.id("a");
    assert!(
        common::drawn(&h.frame(OUTPUT))
            .iter()
            .any(|(w, _)| *w == id)
    );
}

#[test]
fn output_added_while_locked_shows_the_background() {
    let mut h = harness(vec![OutputSpec::new(OUTPUT, 1920, 1080)]);
    let mut apps = h.client();
    window(&mut h, &mut apps, "a");
    let mut locker = lock(&mut h);
    h.idle();
    locker.client.roundtrip(&mut h.comp);
    h.comp
        .add_output(&OutputSpec::new("DP-2", 1280, 720).at(1920, 0));
    h.idle();
    assert!(h.frame("DP-2").is_empty(), "{:?}", h.frame("DP-2"));
}

fn two_outputs() -> Harness {
    harness(vec![
        OutputSpec::new("A", 1920, 1080),
        OutputSpec::new("B", 1280, 720).at(1920, 0),
    ])
}

/// Turns the displays with these indexes off, as `wlopm` does.
fn power_off(h: &mut Harness, outputs: &[usize]) {
    let mut wlopm = h.client();
    let manager: ZwlrOutputPowerManagerV1 = wlopm.bind(1, ());
    let known = wlopm.outputs();
    for &index in outputs {
        manager
            .get_output_power(&known[index], wlopm.qh(), ())
            .set_mode(Mode::Off);
    }
    wlopm.roundtrip(&mut h.comp);
}

fn is_locked(h: &mut Harness, locker: &mut Locker) -> bool {
    h.idle();
    locker.client.roundtrip(&mut h.comp);
    has(&locker.client, "locked")
}

#[test]
fn outputs_that_are_off_do_not_hold_the_lock_back() {
    for off in [&[1][..], &[0, 1]] {
        let mut h = two_outputs();
        let mut apps = h.client();
        window(&mut h, &mut apps, "a");
        power_off(&mut h, off);
        let mut locker = lock(&mut h);
        assert!(is_locked(&mut h, &mut locker), "{off:?} off");

        h.press(&[key::A]);
        h.idle();
        assert_eq!(h.comp.output_power("B"), Some(true), "{off:?}");
        assert_eq!(
            h.frame("A"),
            [] as [locus_compositor::Layer; 0],
            "the lock is what comes back"
        );
        assert_eq!(h.frame("B"), [] as [locus_compositor::Layer; 0]);
    }
}

#[test]
fn an_output_turned_off_or_unplugged_while_locking_is_not_waited_for() {
    for unplug in [false, true] {
        let mut h = two_outputs();
        h.idle();
        h.comp.busy_outputs(true);
        let mut locker = lock(&mut h);
        assert!(h.comp.is_locked());
        assert!(!is_locked(&mut h, &mut locker), "nothing rendered yet");
        power_off(&mut h, &[0]);
        assert!(!is_locked(&mut h, &mut locker), "B still shows the desktop");
        if unplug {
            h.comp.remove_output("B");
        } else {
            power_off(&mut h, &[1]);
        }
        assert!(is_locked(&mut h, &mut locker), "unplug: {unplug}");
    }
}

#[test]
fn lock_changed_comes_after_the_last_outputs_frame() {
    let mut h = two_outputs();
    h.idle();
    let mut ipc = h.ipc();
    ipc.request(
        &mut h.comp,
        json!({"type": "subscribe", "topics": ["lock"]}),
    );
    h.comp.busy_outputs(true);
    let _locker = lock(&mut h);
    h.idle();
    assert_eq!(ipc.events(&mut h.comp), [json!(null); 0]);
    let state = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(state["locked"], json!(true), "the state does not wait");
    let action = json!({"type": "action", "action": {"type": "lock"}});
    let reply = ipc.request(&mut h.comp, action.clone());
    assert_eq!(reply["type"], "ok", "the event is still to come: {reply}");

    h.comp.busy_outputs(false);
    h.idle();
    assert_eq!(
        ipc.events(&mut h.comp),
        [json!({"type": "lock_changed", "locked": true})]
    );
    let reply = ipc.request(&mut h.comp, action);
    assert_eq!(reply["code"], "locked", "{reply}");
}

#[test]
fn keyboard_layout_bindings_run_while_locked() {
    let mut h = Harness::new(
        config()
            .keyboard(KeyboardConfig {
                layout: "us,ua".into(),
                ..KeyboardConfig::default()
            })
            .bind(Modifiers::SUPER, Key::_1, Action::NextKeyboardLayout)
            .bind(Modifiers::SUPER, Key::_2, Action::Quit)
            .build(),
    );
    let mut locker = lock(&mut h);
    let outputs = locker.client.outputs();
    locker.cover(&mut h, &outputs[0]);
    h.press(&[key::LEFTMETA, key::N1]);
    h.press(&[key::LEFTMETA, key::N2]);
    locker.client.roundtrip(&mut h.comp);
    assert!(!locker.client.data.keys.contains(&(key::N1, true)));
    assert!(locker.client.data.keys.contains(&(key::N2, true)));
    assert!(h.comp.is_running());
    let mut ipc = h.ipc();
    let state = ipc.request(&mut h.comp, json!({"type": "state"}));
    assert_eq!(state["keyboard"]["short"], "ua");
}

wayland_client::delegate_noop!(ClientData: ignore ZwlrOutputPowerManagerV1);
wayland_client::delegate_noop!(ClientData: ignore ZwlrOutputPowerV1);

impl Dispatch<ExtSessionLockManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockManagerV1,
        _: <ExtSessionLockManagerV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtSessionLockV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => state.log.push("locked".into()),
            ext_session_lock_v1::Event::Finished => state.log.push("finished".into()),
            _ => {}
        }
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
