//! The text widgets fed by providers: battery, volume, microphone,
//! network, network speed, Bluetooth, temperature, CPU, memory, MPRIS,
//! scripts and IPC text.

use locus_config::{
    BarHandoff, BatteryOptions, BluetoothOptions, ClickCommands, Color, CpuOptions, MemoryOptions,
    MprisOptions, NetSpeedOptions, NetworkOptions, TemperatureOptions, VolumeOptions, WidgetStyle,
};

use super::{Cx, Label};
use crate::engine::format::{clip, duration, icon, rate, render};
use crate::engine::text::Line;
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
#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    /// Among the bar's battery widgets.
    pub index: usize,
    pub options: BatteryOptions,
}

impl Label for Battery {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let state = view.system.battery.get(&self.index).copied()?;
        let options = &self.options;
        if options.hide_full
            && matches!(
                state.status,
                BatteryStatus::Full | BatteryStatus::NotCharging
            )
        {
            return None;
        }
        let (template, icon_size) = match state.status {
            BatteryStatus::Full => (&options.format_full, options.icon_size_full),
            BatteryStatus::Charging => (&options.format_charging, options.icon_size_charging),
            _ => (&options.format, None),
        };
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, u32::from(state.percent), 100).to_owned(),
            "percent" => state.percent.to_string(),
            "time" => state.minutes.map(duration).unwrap_or_default(),
            "status" => state.status.as_str().to_owned(),
            _ => String::new(),
        })
        .with_icon_size(icon_size);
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

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

fn volume_label(
    state: Option<VolumeState>,
    options: &VolumeOptions,
    cx: &Cx<'_>,
) -> Option<(Line, Color)> {
    let state = state.filter(|s| !(s.muted && options.hide_muted))?;
    let (template, icons, icon_size) = if !state.muted {
        (&options.format, &options.icons, None)
    } else if options.icons_muted.is_empty() {
        (
            &options.format_muted,
            &options.icons,
            options.icon_size_muted,
        )
    } else {
        (
            &options.format_muted,
            &options.icons_muted,
            options.icon_size_muted,
        )
    };
    let text = render(template, |name| match name {
        "icon" => icon(icons, state.percent, options.max).to_owned(),
        "percent" => state.percent.to_string(),
        _ => String::new(),
    })
    .with_icon_size(icon_size);
    Some((text, cx.resolve(&options.style).foreground))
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
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub options: VolumeOptions,
}

impl Label for Volume {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        volume_label(view.system.volume, &self.options, cx)
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        volume_click(view.system.volume.is_some(), button, Click::Volume)
    }

    fn wheel(&self, view: View<'_>, _: &Cx<'_>, steps: i32) -> Vec<Click> {
        let options = &self.options;
        volume_wheel(view.system.volume.is_some(), options, steps, Click::Volume)
    }
}

/// The default source's volume; hidden without a sound server or source.
#[derive(Clone, Debug, PartialEq)]
pub struct Microphone {
    pub options: VolumeOptions,
}

impl Label for Microphone {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        volume_label(view.system.microphone, &self.options, cx)
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        volume_click(view.system.microphone.is_some(), button, Click::Microphone)
    }

    fn wheel(&self, view: View<'_>, _: &Cx<'_>, steps: i32) -> Vec<Click> {
        let options = &self.options;
        volume_wheel(
            view.system.microphone.is_some(),
            options,
            steps,
            Click::Microphone,
        )
    }
}

/// `NetworkManager`'s primary connection; hidden without it.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub options: NetworkOptions,
}

impl Label for Network {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let options = &self.options;
        let state = view
            .system
            .network
            .as_ref()
            .filter(|s| !(s.kind == NetworkKind::Disconnected && options.hide_disconnected))?;
        let (template, icon_size) = match state.kind {
            NetworkKind::Wifi => (&options.format_wifi, options.icon_size_wifi),
            NetworkKind::Ethernet => (&options.format_ethernet, options.icon_size_ethernet),
            NetworkKind::Other => (&options.format_other, options.icon_size_other),
            NetworkKind::Disconnected => {
                (&options.format_disconnected, options.icon_size_disconnected)
            }
        };
        let strength = state.strength.map_or(100, u32::from);
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, strength, 100).to_owned(),
            "ssid" => state.ssid.clone().unwrap_or_default(),
            "strength" => state.strength.map(|s| s.to_string()).unwrap_or_default(),
            "name" => state.name.clone(),
            _ => String::new(),
        })
        .with_icon_size(icon_size);
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// Bytes per second through the watched interface; hidden until two
/// samples.
#[derive(Clone, Debug, PartialEq)]
pub struct NetSpeedWidget {
    /// Among the bar's `net_speed` widgets.
    pub index: usize,
    pub options: NetSpeedOptions,
}

impl Label for NetSpeedWidget {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let speed = view.system.net_speed.get(&self.index).copied()?;
        let options = &self.options;
        let text = render(&options.format, |name| match name {
            "down" => rate(speed.down),
            "up" => rate(speed.up),
            _ => String::new(),
        });
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// Connected `BlueZ` devices; hidden without an adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct Bluetooth {
    pub options: BluetoothOptions,
}

impl Label for Bluetooth {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let state = view.system.bluetooth.as_ref()?;
        let options = &self.options;
        let (template, icon_size) = if !state.powered {
            if options.hide_off {
                return None;
            }
            (&options.format_off, options.icon_size_off)
        } else if state.devices.is_empty() {
            if options.hide_disconnected {
                return None;
            }
            (&options.format_none, options.icon_size_none)
        } else {
            (&options.format, None)
        };
        let count = u32::try_from(state.devices.len()).unwrap_or(u32::MAX);
        let last = u32::try_from(options.icons.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let text = render(template, |name| match name {
            "icon" => icon(&options.icons, count.min(last), last).to_owned(),
            "devices" => state.devices.join(&options.separator),
            "count" => count.to_string(),
            _ => String::new(),
        })
        .with_icon_size(icon_size);
        let color = if state.powered {
            cx.resolve(&options.style).foreground
        } else {
            cx.dim()
        };
        Some((text, color))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// The picked hwmon sensors; hidden when none is found.
#[derive(Clone, Debug, PartialEq)]
pub struct Temperature {
    /// Among the bar's temperature widgets.
    pub index: usize,
    pub options: TemperatureOptions,
}

impl Label for Temperature {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let temps = view.system.temperature.get(&self.index)?;
        let hottest = temps.iter().copied().reduce(f64::max)?;
        let options = &self.options;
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

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// CPU usage; hidden until two samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Cpu {
    /// Among the bar's cpu widgets.
    pub index: usize,
    pub options: CpuOptions,
}

impl Label for Cpu {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let usage = view.system.cpu.get(&self.index).copied()?;
        let options = &self.options;
        let text = render(&options.format, |name| match name {
            "icon" => icon(&options.icons, level(usage), 100).to_owned(),
            "usage" => format!("{usage:.1}"),
            _ => String::new(),
        });
        Some((text, cx.resolve(&options.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// Memory and swap in use.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    /// Among the bar's memory widgets.
    pub index: usize,
    pub options: MemoryOptions,
}

impl Label for Memory {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let state = view.system.memory.get(&self.index).copied()?;
        let options = &self.options;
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

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }
}

/// What the current MPRIS player plays; hidden without a player.
#[derive(Clone, Debug, PartialEq)]
pub struct Mpris {
    pub options: MprisOptions,
}

impl Label for Mpris {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let options = &self.options;
        let state = view
            .system
            .mpris
            .as_ref()
            .filter(|s| !(s.status != PlaybackStatus::Playing && options.hide_paused))?;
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
        let text = clip(text.to_string().trim(), options.max_chars);
        Some((Line::from(text), color))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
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
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let text = view.system.scripts.get(&self.index)?;
        Some((
            Line::from(text.as_str()),
            cx.resolve(&self.style).foreground,
        ))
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
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let text = view.system.texts.get(&self.name)?;
        Some((
            Line::from(text.as_str()),
            cx.resolve(&self.style).foreground,
        ))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.commands
    }
}
