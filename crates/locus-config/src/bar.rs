use locus_core::Command;
use serde::{Deserialize, Serialize};

use crate::{Appearance, Color, ScratchpadDef, ValidConfig, WorkspaceDef};

/// The bar's section of the config, handed to the `locus-bar` process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    pub enabled: bool,
    pub position: BarPosition,
    /// Logical pixels.
    pub height: u32,
    /// Font families in fallback order.
    pub font: Vec<String>,
    pub left: Vec<WidgetConfig>,
    pub center: Vec<WidgetConfig>,
    pub right: Vec<WidgetConfig>,
    pub style: BarStyle,
    pub widgets: WidgetOptions,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: BarPosition::Top,
            height: 28,
            font: vec!["monospace".to_owned()],
            left: vec![WidgetConfig::Workspaces, WidgetConfig::Title],
            center: vec![WidgetConfig::Clock],
            right: vec![
                WidgetConfig::Tray,
                WidgetConfig::Volume,
                WidgetConfig::Battery,
            ],
            style: BarStyle::default(),
            widgets: WidgetOptions::default(),
        }
    }
}

/// Colours, spacing and the default decoration of every widget.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarStyle {
    pub background: Color,
    pub foreground: Color,
    /// Empty workspaces and closed scratchpads.
    pub dim: Color,
    /// The active workspace, the minimap's focused column, open
    /// scratchpads. `None` takes the active border colour.
    pub accent: Option<Color>,
    /// `None` takes the urgent border colour.
    pub urgent: Option<Color>,
    /// Logical pixels inside each widget, left and right.
    pub padding: f32,
    /// Logical pixels between widgets of a group.
    pub spacing: f32,
    /// Logical pixels between the groups and the bar's edges.
    pub margin: f32,
    pub decoration: Decoration,
}

impl Default for BarStyle {
    fn default() -> Self {
        Self {
            background: Color::rgb(0x1a, 0x1b, 0x26),
            foreground: Color::rgb(0xc0, 0xca, 0xf5),
            dim: Color::rgb(0x56, 0x5f, 0x89),
            accent: None,
            urgent: None,
            padding: 6.0,
            spacing: 4.0,
            margin: 4.0,
            decoration: Decoration::None,
        }
    }
}

impl BarStyle {
    #[must_use]
    pub fn accent(&self, appearance: &Appearance) -> Color {
        self.accent.unwrap_or(appearance.border.active)
    }

    #[must_use]
    pub fn urgent(&self, appearance: &Appearance) -> Color {
        self.urgent.unwrap_or(appearance.border.urgent)
    }
}

/// The shape drawn behind a widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decoration {
    #[default]
    None,
    /// Rounded rectangle inset from the bar's edges; logical pixels.
    Pill { radius: f32 },
    /// Rounded rectangle the bar's full height; logical pixels.
    Box { radius: f32 },
    /// Arrow-ended segment pointing `direction`.
    Powerline { direction: PowerlineDirection },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerlineDirection {
    Left,
    #[default]
    Right,
}

/// Per-kind widget options; every field has a default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetOptions {
    pub workspaces: WorkspacesOptions,
    pub layout: LayoutOptions,
    pub title: TitleOptions,
    pub clock: ClockOptions,
    pub battery: BatteryOptions,
    pub volume: VolumeOptions,
    pub network: NetworkOptions,
    pub tray: TrayOptions,
    pub mpris: MprisOptions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacesOptions {
    /// The active workspace's track under its number.
    pub minimap: bool,
    /// The scratchpad zone after the workspaces.
    pub scratchpads: bool,
    /// Also show workspaces with no windows that are not active.
    pub show_empty: bool,
    pub style: WidgetStyle,
}

impl Default for WorkspacesOptions {
    fn default() -> Self {
        Self {
            minimap: true,
            scratchpads: true,
            show_empty: true,
            style: WidgetStyle::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutOptions {
    pub style: WidgetStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleOptions {
    /// Longer titles end in `…`; the bar may truncate further to fit.
    pub max_chars: u32,
    pub style: WidgetStyle,
}

impl Default for TitleOptions {
    fn default() -> Self {
        Self {
            max_chars: 80,
            style: WidgetStyle::default(),
        }
    }
}

/// Commands run through the compositor's `spawn` (on the clicked output)
/// instead of a widget's built-in action for that button.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickCommands {
    pub left: Option<Command>,
    pub middle: Option<Command>,
    pub right: Option<Command>,
    pub scroll_up: Option<Command>,
    pub scroll_down: Option<Command>,
}

impl ClickCommands {
    /// Each set command with its field name.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &Command)> {
        [
            ("left", &self.left),
            ("middle", &self.middle),
            ("right", &self.right),
            ("scroll_up", &self.scroll_up),
            ("scroll_down", &self.scroll_down),
        ]
        .into_iter()
        .filter_map(|(name, command)| command.as_ref().map(|c| (name, c)))
    }
}

/// `jiff` strftime formats; left click toggles `alt_format`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockOptions {
    pub format: String,
    pub alt_format: Option<String>,
    /// An IANA name or a fixed offset (`+05:30`); `None` is the system's.
    pub timezone: Option<String>,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl Default for ClockOptions {
    fn default() -> Self {
        Self {
            format: "%a %d %b  %H:%M".to_owned(),
            alt_format: None,
            timezone: None,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// Placeholders `{icon}`, `{percent}`, `{time}` (`H:MM` left to empty or
/// full, empty when unknown) and `{status}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatteryOptions {
    /// A `/sys/class/power_supply` name (`BAT1`); `None` combines every
    /// system battery.
    pub device: Option<String>,
    pub format: String,
    pub format_charging: String,
    pub format_full: String,
    /// Picked by charge, emptiest first, in equal bands.
    pub icons: Vec<String>,
    /// Percent at or below which the text takes the accent colour.
    pub warning: u8,
    /// Percent at or below which a discharging battery is urgent.
    pub critical: u8,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl BatteryOptions {
    pub const PLACEHOLDERS: [&'static str; 4] = ["icon", "percent", "time", "status"];
}

impl Default for BatteryOptions {
    fn default() -> Self {
        Self {
            device: None,
            format: "{icon} {percent}%".to_owned(),
            format_charging: "{icon} {percent}% +".to_owned(),
            format_full: "{icon} full".to_owned(),
            icons: vec!["BAT".to_owned()],
            warning: 20,
            critical: 10,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// The default sink. Placeholders `{icon}` and `{percent}`. Left click
/// mutes, the wheel moves the volume by `step` up to `max` percent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeOptions {
    pub format: String,
    pub format_muted: String,
    /// Picked by volume, quietest first, in equal bands over `0..=max`.
    pub icons: Vec<String>,
    /// Percent.
    pub step: u32,
    /// Percent.
    pub max: u32,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl VolumeOptions {
    pub const PLACEHOLDERS: [&'static str; 2] = ["icon", "percent"];
}

impl Default for VolumeOptions {
    fn default() -> Self {
        Self {
            format: "{icon} {percent}%".to_owned(),
            format_muted: "MUTE".to_owned(),
            icons: vec!["VOL".to_owned()],
            step: 5,
            max: 100,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// `NetworkManager`'s primary connection. Placeholders `{icon}`, `{ssid}`,
/// `{strength}` (percent) and `{name}` (the connection's name).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkOptions {
    pub format_wifi: String,
    pub format_ethernet: String,
    pub format_other: String,
    pub format_disconnected: String,
    /// Picked by wifi strength, weakest first.
    pub icons: Vec<String>,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl NetworkOptions {
    pub const PLACEHOLDERS: [&'static str; 4] = ["icon", "ssid", "strength", "name"];
}

impl Default for NetworkOptions {
    fn default() -> Self {
        Self {
            format_wifi: "{icon} {ssid}".to_owned(),
            format_ethernet: "ETH".to_owned(),
            format_other: "{name}".to_owned(),
            format_disconnected: "OFF".to_owned(),
            icons: vec!["WIFI".to_owned()],
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// `StatusNotifierItem` icons.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayOptions {
    /// Icon theme for items that name their icon.
    pub icon_theme: String,
    /// Also show items whose status is `Passive`.
    pub show_passive: bool,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl Default for TrayOptions {
    fn default() -> Self {
        Self {
            icon_theme: "hicolor".to_owned(),
            show_passive: false,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// The MPRIS player that last started playing. Placeholders `{status}`,
/// `{artist}`, `{title}` and `{player}`. Left click plays or pauses, the
/// wheel skips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MprisOptions {
    pub format: String,
    /// Longer text ends in `…`; the bar may truncate further to fit.
    pub max_chars: u32,
    /// Players not shown, by the bus name after `org.mpris.MediaPlayer2.`
    /// up to the first `.`: `firefox` drops
    /// `org.mpris.MediaPlayer2.firefox.instance_1_42`.
    pub ignore: Vec<String>,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl MprisOptions {
    pub const PLACEHOLDERS: [&'static str; 4] = ["status", "artist", "title", "player"];
}

impl Default for MprisOptions {
    fn default() -> Self {
        Self {
            format: "{status} {artist} - {title}".to_owned(),
            max_chars: 60,
            ignore: Vec::new(),
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// Overrides of the bar's style for one widget kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetStyle {
    /// Font families in fallback order, instead of the bar's.
    pub font: Option<Vec<String>>,
    pub foreground: Option<Color>,
    /// Fill of the decoration. `None` draws nothing behind a widget
    /// without a decoration, else a faint wash of its foreground.
    pub background: Option<Color>,
    pub decoration: Option<Decoration>,
}

/// What the compositor writes to `locus-bar`'s stdin: one JSON object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub bar: BarConfig,
    pub workspaces: Vec<WorkspaceDef>,
    pub appearance: Appearance,
    /// Which scratchpads are pinned to an output: the bar shows a pinned
    /// one only on that output.
    #[serde(default)]
    pub scratchpads: Vec<ScratchpadDef>,
}

impl BarHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            bar: config.bar().clone(),
            workspaces: config.workspaces().to_vec(),
            appearance: *config.appearance(),
            scratchpads: config.wm().scratchpads.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarPosition {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WidgetConfig {
    /// Workspace numbers or labels, the active track's minimap and the
    /// scratchpad zone.
    Workspaces,
    Layout,
    Title,
    Clock,
    Battery,
    Volume,
    Network,
    Tray,
    Mpris,
    /// Shows the last line `command` printed. With `interval_ms` it is
    /// re-run on that period, otherwise it runs once and every stdout line
    /// is an update.
    CustomScript {
        command: Command,
        #[serde(default)]
        interval_ms: Option<u32>,
        #[serde(default, skip_serializing_if = "is_default")]
        style: WidgetStyle,
        #[serde(default, skip_serializing_if = "is_default")]
        commands: ClickCommands,
    },
    /// Text set over IPC under `name` (`locusctl bar-text NAME TEXT`);
    /// hidden while unset. `name` is `[a-z0-9_-]{1,64}`.
    IpcText {
        name: String,
        #[serde(default, skip_serializing_if = "is_default")]
        style: WidgetStyle,
        #[serde(default, skip_serializing_if = "is_default")]
        commands: ClickCommands,
    },
}

impl WidgetConfig {
    /// A script widget with no style or click commands.
    #[must_use]
    pub fn script(command: Command, interval_ms: Option<u32>) -> Self {
        Self::CustomScript {
            command,
            interval_ms,
            style: WidgetStyle::default(),
            commands: ClickCommands::default(),
        }
    }

    /// An IPC text widget with no style or click commands.
    #[must_use]
    pub fn ipc_text(name: impl Into<String>) -> Self {
        Self::IpcText {
            name: name.into(),
            style: WidgetStyle::default(),
            commands: ClickCommands::default(),
        }
    }

    /// Its name on the wire.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Workspaces => "workspaces",
            Self::Layout => "layout",
            Self::Title => "title",
            Self::Clock => "clock",
            Self::Battery => "battery",
            Self::Volume => "volume",
            Self::Network => "network",
            Self::Tray => "tray",
            Self::Mpris => "mpris",
            Self::CustomScript { .. } => "custom_script",
            Self::IpcText { .. } => "ipc_text",
        }
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoration_wire_forms() {
        let decorations = vec![
            Decoration::None,
            Decoration::Pill { radius: 8.0 },
            Decoration::Box { radius: 0.0 },
            Decoration::Powerline {
                direction: PowerlineDirection::Left,
            },
        ];
        let json = serde_json::to_string(&decorations).unwrap();
        assert_eq!(
            json,
            r#"["none",{"pill":{"radius":8.0}},{"box":{"radius":0.0}},{"powerline":{"direction":"left"}}]"#
        );
        assert_eq!(
            serde_json::from_str::<Vec<Decoration>>(&json).unwrap(),
            decorations
        );
    }

    #[test]
    fn widget_wire_forms() {
        let widgets = vec![
            WidgetConfig::Clock,
            WidgetConfig::script(Command::new(["date"]).unwrap(), Some(1000)),
            WidgetConfig::ipc_text("mode"),
        ];
        let json = serde_json::to_string(&widgets).unwrap();
        assert_eq!(
            json,
            r#"["clock",{"custom_script":{"command":["date"],"interval_ms":1000}},{"ipc_text":{"name":"mode"}}]"#
        );
        assert_eq!(
            serde_json::from_str::<Vec<WidgetConfig>>(&json).unwrap(),
            widgets
        );
        let styled = WidgetConfig::IpcText {
            name: "mode".into(),
            style: WidgetStyle {
                foreground: Some(Color::rgb(1, 2, 3)),
                ..WidgetStyle::default()
            },
            commands: ClickCommands {
                left: Some(Command::new(["true"]).unwrap()),
                ..ClickCommands::default()
            },
        };
        let json = serde_json::to_string(&styled).unwrap();
        assert_eq!(serde_json::from_str::<WidgetConfig>(&json).unwrap(), styled);
    }
}
