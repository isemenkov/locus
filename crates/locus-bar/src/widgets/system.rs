//! The text widgets fed by providers: battery, volume, network, MPRIS,
//! scripts and IPC text.

use locus_config::{BarHandoff, ClickCommands, Color, WidgetStyle};

use super::{Cx, Label};
use crate::engine::format::{clip, duration, icon, render};
use crate::engine::{Button, Click, MprisAction, MprisCommand, VolumeCommand};
use crate::model::{BatteryStatus, NetworkKind, PlaybackStatus, View};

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

/// The default sink's volume; hidden without a sound server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Volume;

impl Label for Volume {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let state = view.system.volume?;
        let options = &cx.handoff.bar.widgets.volume;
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

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.volume.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.volume.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        if button == Button::Left && view.system.volume.is_some() {
            vec![Click::Volume(VolumeCommand::ToggleMute)]
        } else {
            Vec::new()
        }
    }

    fn wheel(&self, view: View<'_>, cx: &Cx<'_>, steps: i32) -> Vec<Click> {
        if view.system.volume.is_none() {
            return Vec::new();
        }
        let options = &cx.handoff.bar.widgets.volume;
        let step = i32::try_from(options.step).unwrap_or(i32::MAX);
        vec![Click::Volume(VolumeCommand::Adjust {
            delta: step.saturating_mul(steps).saturating_neg(),
            max: options.max,
        })]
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
