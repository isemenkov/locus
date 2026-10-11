//! `zwlr_output_power_management_v1` (for `wlopm` and `swayidle` setups
//! from sway), on the same per-output power switch as
//! `Action::PowerOutputs`. Smithay has no implementation; this one sits
//! on the generated server bindings.

use locus_core::OutputId;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use tracing::debug;
use wayland_protocols_wlr::output_power_management::v1::server::{
    zwlr_output_power_manager_v1::{self, ZwlrOutputPowerManagerV1},
    zwlr_output_power_v1::{self, Mode, ZwlrOutputPowerV1},
};

use crate::state::LocusState;

/// Every live `zwlr_output_power_v1` and the output it controls.
#[derive(Debug, Default)]
pub(crate) struct OutputPowerState {
    objects: Vec<(ZwlrOutputPowerV1, OutputId)>,
}

impl OutputPowerState {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<LocusState, ZwlrOutputPowerManagerV1, ()>(1, ());
        Self::default()
    }

    /// Tells every client watching `id` its new mode.
    pub(crate) fn changed(&self, id: OutputId, on: bool) {
        for (power, _) in self.objects.iter().filter(|(_, output)| *output == id) {
            power.mode(mode(on));
        }
    }

    /// `id` is gone: its objects fail and are forgotten.
    pub(crate) fn removed(&mut self, id: OutputId) {
        self.objects.retain(|(power, output)| {
            if *output == id {
                power.failed();
            }
            *output != id
        });
    }
}

fn mode(on: bool) -> Mode {
    if on { Mode::On } else { Mode::Off }
}

impl GlobalDispatch<ZwlrOutputPowerManagerV1, ()> for LocusState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputPowerManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwlrOutputPowerManagerV1, ()> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ZwlrOutputPowerManagerV1,
        request: zwlr_output_power_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } = request else {
            return;
        };
        let power = data_init.init(id, ());
        let entry = Output::from_resource(&output)
            .and_then(|output| state.outputs.iter().find(|e| e.output == output));
        match entry {
            Some(entry) => {
                power.mode(mode(entry.powered));
                state.output_power.objects.push((power, entry.id));
            }
            None => power.failed(),
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, ()> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        power: &ZwlrOutputPowerV1,
        request: zwlr_output_power_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let zwlr_output_power_v1::Request::SetMode { mode } = request else {
            return;
        };
        let Some(id) = state
            .output_power
            .objects
            .iter()
            .find(|(object, _)| object == power)
            .map(|(_, id)| *id)
        else {
            debug!("power mode for an output that is gone");
            return;
        };
        match mode {
            WEnum::Value(Mode::On) => state.set_output_power(id, true),
            WEnum::Value(Mode::Off) => state.set_output_power(id, false),
            _ => power.post_error(zwlr_output_power_v1::Error::InvalidMode, "unknown mode"),
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &ZwlrOutputPowerV1, _data: &()) {
        state
            .output_power
            .objects
            .retain(|(power, _)| power.id() != resource.id());
    }
}
