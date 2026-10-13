use locus_config::{AccelProfile, ClickMethod, InputConfig};
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, Event as _, InputEvent, KeyboardKeyEvent,
    PointerButtonEvent, PointerMotionEvent,
};
use smithay::backend::libinput::LibinputInputBackend;
use smithay::reexports::input::{self as libinput, DeviceCapability};
use tracing::{debug, info, trace};

use crate::pointer::{self, PointerInput};
use crate::state::LocusState;

impl LocusState {
    /// libinput events through the same entry points as winit's; touch,
    /// tablet, gesture and switch events are dropped. Keyboards are kept
    /// to light their LEDs; libinput removes and re-adds every device
    /// across a session pause, so a resumed keyboard gets its LEDs back.
    pub(super) fn libinput_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::DeviceAdded { mut device } => {
                info!(name = device.name(), "input device added");
                configure(&mut device, &self.shell.input);
                if device.has_capability(DeviceCapability::Keyboard) {
                    device.led_update(self.keyboard.led_state().into());
                    if let Some(udev) = self.backend.udev() {
                        udev.keyboards.push(device);
                    }
                }
            }
            InputEvent::DeviceRemoved { device } => {
                info!(name = device.name(), "input device removed");
                if let Some(udev) = self.backend.udev() {
                    udev.keyboards.retain(|keyboard| *keyboard != device);
                }
            }
            InputEvent::Keyboard { event } => {
                self.key(event.key_code(), event.state(), event.time_msec());
            }
            InputEvent::PointerMotion { event } => {
                let input = PointerInput::Relative {
                    dx: event.delta_x(),
                    dy: event.delta_y(),
                    dx_unaccel: event.delta_x_unaccel(),
                    dy_unaccel: event.delta_y_unaccel(),
                };
                self.pointer_input(input, event.time_msec());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let input = PointerInput::Normalized {
                    x: event.x_transformed(1),
                    y: event.y_transformed(1),
                };
                self.pointer_input(input, event.time_msec());
            }
            InputEvent::PointerButton { event } => {
                let input = PointerInput::Button {
                    code: event.button_code(),
                    pressed: event.state() == ButtonState::Pressed,
                };
                self.pointer_input(input, event.time_msec());
            }
            InputEvent::PointerAxis { event } => {
                self.pointer_input(pointer::axis(&event), event.time_msec());
            }
            other => trace!(?other, "input event dropped"),
        }
    }
}

/// Applies the touchpad settings to devices that tap, the mouse settings
/// to other pointers. A setting the device rejects is skipped.
fn configure(device: &mut libinput::Device, config: &InputConfig) {
    if !device.has_capability(DeviceCapability::Pointer) {
        return;
    }
    let name = device.name().to_owned();
    let report = |setting: &str, result: libinput::DeviceConfigResult| {
        if let Err(err) = result {
            debug!(device = name, setting, ?err, "input setting not applied");
        }
    };
    let profile = |profile: AccelProfile| match profile {
        AccelProfile::Flat => libinput::AccelProfile::Flat,
        AccelProfile::Adaptive => libinput::AccelProfile::Adaptive,
    };
    if device.config_tap_finger_count() > 0 {
        let touchpad = &config.touchpad;
        report("tap", device.config_tap_set_enabled(touchpad.tap));
        if device.config_scroll_has_natural_scroll() {
            report(
                "natural_scroll",
                device.config_scroll_set_natural_scroll_enabled(touchpad.natural_scroll),
            );
        }
        if device.config_dwt_is_available() {
            report(
                "disable_while_typing",
                device.config_dwt_set_enabled(touchpad.disable_while_typing),
            );
        }
        if device.config_middle_emulation_is_available() {
            report(
                "middle_emulation",
                device.config_middle_emulation_set_enabled(touchpad.middle_emulation),
            );
        }
        let method = match touchpad.click_method {
            ClickMethod::ButtonAreas => libinput::ClickMethod::ButtonAreas,
            ClickMethod::ClickFinger => libinput::ClickMethod::Clickfinger,
        };
        if device.config_click_methods().contains(&method) {
            report("click_method", device.config_click_set_method(method));
        }
        if device.config_accel_is_available() {
            report(
                "accel_speed",
                device.config_accel_set_speed(touchpad.accel_speed),
            );
            report(
                "accel_profile",
                device.config_accel_set_profile(profile(touchpad.accel_profile)),
            );
        }
    } else {
        let mouse = &config.mouse;
        if device.config_scroll_has_natural_scroll() {
            report(
                "natural_scroll",
                device.config_scroll_set_natural_scroll_enabled(mouse.natural_scroll),
            );
        }
        if device.config_accel_is_available() {
            report(
                "accel_speed",
                device.config_accel_set_speed(mouse.accel_speed),
            );
            report(
                "accel_profile",
                device.config_accel_set_profile(profile(mouse.accel_profile)),
            );
        }
    }
}
