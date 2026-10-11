#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

mod common;

use common::{ClientData, Harness, OUTPUT, config, key};
use locus_compositor::OutputSpec;
use serde_json::json;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{self, Mode, ZwlrOutputPowerV1},
};

fn power(h: &mut Harness, on: bool) {
    let mut ipc = h.ipc();
    let reply = ipc.request(
        &mut h.comp,
        json!({"type": "action", "action": {"type": "power_outputs", "args": on}}),
    );
    assert_eq!(reply["type"], "ok", "{reply}");
}

#[test]
fn power_off_stops_rendering_and_a_key_turns_outputs_on() {
    let mut h = Harness::with_outputs(
        config().build(),
        vec![
            OutputSpec::new("A", 1920, 1080),
            OutputSpec::new("B", 1280, 720).at(1920, 0),
        ],
    );
    let mut client = h.client();
    let a = client.toplevel(&mut h.comp, "a");
    let (w, hh) = client.last_configure(&a).size;
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    h.idle();

    power(&mut h, false);
    h.idle();
    assert_eq!(h.comp.output_power("A"), Some(false));
    assert_eq!(h.comp.output_power("B"), Some(false));
    let renders = h.comp.renders();
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    h.comp.pointer_move("A", 10.0, 10.0);
    h.idle();
    assert_eq!(h.comp.output_power("A"), Some(true), "motion wakes");
    power(&mut h, false);
    h.idle();
    let renders_off = h.comp.renders();
    client.draw(&mut h.comp, &a.surface.clone(), w, hh);
    h.idle();
    assert_eq!(h.comp.renders(), renders_off, "nothing renders while off");
    assert!(renders_off >= renders);

    h.press(&[key::A]);
    h.idle();
    client.roundtrip(&mut h.comp);
    assert_eq!(h.comp.output_power("A"), Some(true));
    assert_eq!(h.comp.output_power("B"), Some(true));
    assert!(h.comp.renders() > renders_off, "outputs redraw once on");
    assert_eq!(
        client.data.keys,
        [(key::A, true), (key::A, false)],
        "the waking key is delivered"
    );
}

#[test]
fn wlr_power_turns_one_output_off() {
    let mut h = Harness::with_outputs(
        config().build(),
        vec![
            OutputSpec::new(OUTPUT, 1920, 1080),
            OutputSpec::new("B", 1280, 720).at(1920, 0),
        ],
    );
    let mut wlopm = h.client();
    let manager: ZwlrOutputPowerManagerV1 = wlopm.bind(1, ());
    let outputs = wlopm.outputs();
    let control = manager.get_output_power(&outputs[0], wlopm.qh(), ());
    wlopm.roundtrip(&mut h.comp);
    assert_eq!(wlopm.data.log.last().map(String::as_str), Some("mode On"));
    control.set_mode(Mode::Off);
    wlopm.roundtrip(&mut h.comp);
    h.idle();
    wlopm.roundtrip(&mut h.comp);
    assert_eq!(h.comp.output_power(OUTPUT), Some(false));
    assert_eq!(h.comp.output_power("B"), None, "the other output untouched");
    assert_eq!(wlopm.data.log.last().map(String::as_str), Some("mode Off"));

    h.comp.remove_output(OUTPUT);
    wlopm.roundtrip(&mut h.comp);
    assert_eq!(wlopm.data.log.last().map(String::as_str), Some("failed"));
}

impl Dispatch<ZwlrOutputPowerManagerV1, ()> for ClientData {
    fn event(
        _: &mut Self,
        _: &ZwlrOutputPowerManagerV1,
        _: <ZwlrOutputPowerManagerV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputPowerV1, ()> for ClientData {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_power_v1::Event::Mode {
                mode: WEnum::Value(mode),
            } => state.log.push(format!("mode {mode:?}")),
            zwlr_output_power_v1::Event::Failed => state.log.push("failed".into()),
            _ => {}
        }
    }
}
