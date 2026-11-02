use serde::{Deserialize, Serialize};

/// libinput settings, applied to each device by its capabilities when it
/// is added. A setting the device does not support is skipped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    pub touchpad: TouchpadConfig,
    pub mouse: MouseConfig,
    pub cursor: CursorConfig,
    /// Moving the pointer onto another window focuses it, as sway's
    /// `focus_follows_mouse yes`. A window that moves under a still
    /// cursor is not focused.
    pub focus_follows_mouse: bool,
    /// Input methods such as fcitx5: offers `zwp_text_input_manager_v3`,
    /// `zwp_input_method_manager_v2` and `zwp_virtual_keyboard_manager_v1`
    /// to every client. The input method reads what is typed into every
    /// text field and a virtual keyboard types into the focused window, so
    /// it is off unless asked for.
    pub input_method: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CursorConfig {
    /// Hide the cursor after this long without pointer input; `0` never
    /// hides it.
    pub hide_after_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per libinput switch"
)]
pub struct TouchpadConfig {
    pub tap: bool,
    pub natural_scroll: bool,
    pub disable_while_typing: bool,
    /// `-1..=1`; `0` is the device default.
    pub accel_speed: f64,
    pub accel_profile: AccelProfile,
    pub middle_emulation: bool,
    pub click_method: ClickMethod,
}

impl Default for TouchpadConfig {
    fn default() -> Self {
        Self {
            tap: true,
            natural_scroll: true,
            disable_while_typing: true,
            accel_speed: 0.0,
            accel_profile: AccelProfile::Adaptive,
            middle_emulation: false,
            click_method: ClickMethod::ClickFinger,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseConfig {
    pub natural_scroll: bool,
    /// `-1..=1`; `0` is the device default.
    pub accel_speed: f64,
    pub accel_profile: AccelProfile,
}

impl Default for MouseConfig {
    fn default() -> Self {
        Self {
            natural_scroll: false,
            accel_speed: 0.0,
            accel_profile: AccelProfile::Adaptive,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelProfile {
    Flat,
    Adaptive,
}

/// How a physical click on a touchpad picks its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickMethod {
    /// By where the click is: the bottom right area is the right button.
    ButtonAreas,
    /// By how many fingers are down: two is the right button.
    ClickFinger,
}
