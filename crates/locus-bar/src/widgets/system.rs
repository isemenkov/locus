//! The text widgets fed by providers: battery, volume, microphone,
//! network, network speed, Bluetooth, temperature, CPU, memory, MPRIS,
//! scripts and IPC text.

use locus_config::{BarHandoff, ClickCommands, Color, VolumeOptions, WidgetStyle};

use super::{Cx, Label};
use crate::engine::format::{clip, duration, icon, rate, render};
use crate::engine::{Button, Click, MprisAction, MprisCommand, VolumeCommand};
use crate::model::{BatteryStatus, NetworkKind, PlaybackStatus, View, VolumeState};

/// `value` rounded to a whole icon level.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to u32"
)]
fn level(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// Charge from sysfs; hidden without a battery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery;

impl Label for Battery {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.battery?;
        let options = &cx.handoff.bar.widgets.battery;
        let template = match state.status {
            BatteryStatus::Full => &options.format_full,
            BatteryStatus::Charging => &options.format_charging,
            _ => &options.format,
        };
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, u32::from(state.percent), 100).to_owned(),
            "percent" => state.percent.to_string(),
            "time" => state.minutes.map(duration).unwrap_or_default(),
            "status" => state.status.as_str().to_owned(),
            _ => String::new(),
        });
        let color =
            if state.status == BatteryStatus::Discharging && state.percent <= options.critical {
                cx.urgent()
            } else if state.percent <= options.warning {
                cx.accent()
            } else {
                cx.resolve(&options.style).foreground
            };
        Some((text, color))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.battery.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.battery.commands
    }
}

fn volume_label(
    state: Option<VolumeState>,
    options: &VolumeOptions,
    cx: &Cx<'_>,
) -> Option<(String, Color)> {
    let state = state?;
    let template = if state.muted {
        &options.format_muted
    } else {
        &options.format
    };
    let text = render(template, |name| match name {
        "icon" => icon(&options.icons, state.percent, options.max).to_owned(),
        "percent" => state.percent.to_string(),
        _ => String::new(),
    });
    let color = if state.muted {
        cx.dim()
    } else {
        cx.resolve(&options.style).foreground
    };
    Some((text, color))
}

fn volume_click(shown: bool, button: Button, click: fn(VolumeCommand) -> Click) -> Vec<Click> {
    if button == Button::Left && shown {
        vec![click(VolumeCommand::ToggleMute)]
    } else {
        Vec::new()
    }
}

fn volume_wheel(
    shown: bool,
    options: &VolumeOptions,
    steps: i32,
    click: fn(VolumeCommand) -> Click,
) -> Vec<Click> {
    if !shown {
        return Vec::new();
    }
    let step = i32::try_from(options.step).unwrap_or(i32::MAX);
    vec![click(VolumeCommand::Adjust {
        delta: step.saturating_mul(steps).saturating_neg(),
        max: options.max,
    })]
}

/// The default sink's volume; hidden without a sound server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Volume;

impl Label for Volume {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        volume_label(view.system.volume, &cx.handoff.bar.widgets.volume, cx)
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.volume.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.volume.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        volume_click(view.system.volume.is_some(), button, Click::Volume)
    }

    fn wheel(&self, view: View<'_>, cx: &Cx<'_>, steps: i32) -> Vec<Click> {
        let options = &cx.handoff.bar.widgets.volume;
        volume_wheel(view.system.volume.is_some(), options, steps, Click::Volume)
    }
}

/// The default source's volume; hidden without a sound server or source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Microphone;

impl Label for Microphone {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        volume_label(
            view.system.microphone,
            &cx.handoff.bar.widgets.microphone,
            cx,
        )
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.microphone.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.microphone.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        volume_click(view.system.microphone.is_some(), button, Click::Microphone)
    }

    fn wheel(&self, view: View<'_>, cx: &Cx<'_>, steps: i32) -> Vec<Click> {
        let options = &cx.handoff.bar.widgets.microphone;
        volume_wheel(
            view.system.microphone.is_some(),
            options,
            steps,
            Click::Microphone,
        )
    }
}

/// `NetworkManager`'s primary connection; hidden without it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network;

impl Label for Network {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.network.as_ref()?;
        let options = &cx.handoff.bar.widgets.network;
        let template = match state.kind {
            NetworkKind::Wifi => &options.format_wifi,
            NetworkKind::Ethernet => &options.format_ethernet,
            NetworkKind::Other => &options.format_other,
            NetworkKind::Disconnected => &options.format_disconnected,
        };
        let strength = state.strength.map_or(100, u32::from);
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, strength, 100).to_owned(),
            "ssid" => state.ssid.clone().unwrap_or_default(),
            "strength" => state.strength.map(|s| s.to_string()).unwrap_or_default(),
            "name" => state.name.clone(),
            _ => String::new(),
        });
        let color = if state.kind == NetworkKind::Disconnected {
            cx.dim()
        } else {
            cx.resolve(&options.style).foreground
        };
        Some((text, color))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.network.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.network.commands
    }
}

/// Bytes per second through the watched interface; hidden until two
/// samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetSpeedWidget;

impl Label for NetSpeedWidget {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let speed = view.system.net_speed?;
        let options = &cx.handoff.bar.widgets.net_speed;
        let text = render(&options.format, |name| match name {
            "down" => rate(speed.down),
            "up" => rate(speed.up),
            _ => String::new(),
        });
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.net_speed.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.net_speed.commands
    }
}

/// Connected `BlueZ` devices; hidden without an adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bluetooth;

impl Label for Bluetooth {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.bluetooth.as_ref()?;
        let options = &cx.handoff.bar.widgets.bluetooth;
        let template = if !state.powered {
            &options.format_off
        } else if state.devices.is_empty() {
            &options.format_none
        } else {
            &options.format
        };
        let count = u32::try_from(state.devices.len()).unwrap_or(u32::MAX);
        let last = u32::try_from(options.icons.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, count.min(last), last).to_owned(),
            "devices" => state.devices.join(&options.separator),
            "count" => count.to_string(),
            _ => String::new(),
        });
        let color = if state.powered {
            cx.resolve(&options.style).foreground
        } else {
            cx.dim()
        };
        Some((text, color))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.bluetooth.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.bluetooth.commands
    }
}

/// The picked hwmon sensors; hidden when none is found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Temperature;

impl Label for Temperature {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let temps = view.system.temperature.as_ref()?;
        let hottest = temps.iter().copied().reduce(f64::max)?;
        let options = &cx.handoff.bar.widgets.temperature;
        let celsius = |t: f64| format!("{t:.0}°C");
        let text = render(&options.format, |name| match name {
            "icon" => icon(&options.icons, level(hottest), options.critical).to_owned(),
            "temp" => celsius(hottest),
            "temps" => temps
                .iter()
                .map(|&t| celsius(t))
                .collect::<Vec<_>>()
                .join(&options.separator),
            _ => String::new(),
        });
        let color = if hottest >= f64::from(options.critical) {
            cx.urgent()
        } else if hottest >= f64::from(options.warning) {
            cx.accent()
        } else {
            cx.resolve(&options.style).foreground
        };
        Some((text, color))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.temperature.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.temperature.commands
    }
}

/// CPU usage; hidden until two samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu;

impl Label for Cpu {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let usage = view.system.cpu?;
        let options = &cx.handoff.bar.widgets.cpu;
        let text = render(&options.format, |name| match name {
            "icon" => icon(&options.icons, level(usage), 100).to_owned(),
            "usage" => format!("{usage:.1}"),
            _ => String::new(),
        });
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.cpu.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.cpu.commands
    }
}

/// Memory and swap in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory;

impl Label for Memory {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.memory?;
        let options = &cx.handoff.bar.widgets.memory;
        #[expect(clippy::cast_precision_loss, reason = "GiB with one decimal")]
        let gib = |bytes: u64| format!("{:.1}", bytes as f64 / f64::from(1u32 << 30));
        let text = render(&options.format, |name| match name {
            "icon" => icon(&options.icons, level(state.used_percent()), 100).to_owned(),
            "used" => format!("{:.1}", state.used_percent()),
            "swap" => format!("{:.1}", state.swap_percent()),
            "used_gib" => gib(state.used),
            "total_gib" => gib(state.total),
            _ => String::new(),
        });
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.memory.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.memory.commands
    }
}

/// What the current MPRIS player plays; hidden without a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mpris;

impl Label for Mpris {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.mpris.as_ref()?;
        let options = &cx.handoff.bar.widgets.mpris;
        let text = render(&options.format, |name| match name {
            "status" => state.status.as_str().to_owned(),
            "artist" => state.artist.clone().unwrap_or_default(),
            "title" => state.title.clone().unwrap_or_default(),
            "player" => state.name.clone(),
            _ => String::new(),
        });
        let color = if state.status == PlaybackStatus::Playing {
            cx.resolve(&options.style).foreground
        } else {
            cx.dim()
        };
        Some((clip(text.trim(), options.max_chars), color))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.mpris.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.mpris.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        match (&view.system.mpris, button) {
            (Some(state), Button::Left) => vec![Click::Mpris(MprisCommand {
                player: state.player.clone(),
                action: MprisAction::PlayPause,
            })],
            _ => Vec::new(),
        }
    }

    fn wheel(&self, view: View<'_>, _: &Cx<'_>, steps: i32) -> Vec<Click> {
        let Some(state) = &view.system.mpris else {
            return Vec::new();
        };
        let action = if steps > 0 {
            MprisAction::Next
        } else {
            MprisAction::Previous
        };
        let command = Click::Mpris(MprisCommand {
            player: state.player.clone(),
            action,
        });
        vec![command; usize::try_from(steps.unsigned_abs()).unwrap_or(0)]
    }

    fn shrinkable(&self) -> bool {
        true
    }
}

/// The last line a `custom_script` printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    /// Among the bar's scripts.
    pub index: usize,
    pub style: WidgetStyle,
    pub commands: ClickCommands,
}

impl Label for Script {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let text = view.system.scripts.get(&self.index)?;
        Some((text.clone(), cx.resolve(&self.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.commands
    }
}

/// Text set with `locusctl bar-text NAME TEXT`.
#[derive(Clone, Debug, PartialEq)]
pub struct IpcText {
    pub name: String,
    pub style: WidgetStyle,
    pub commands: ClickCommands,
}

impl Label for IpcText {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let text = view.system.texts.get(&self.name)?;
        Some((text.clone(), cx.resolve(&self.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.commands
    }
}
