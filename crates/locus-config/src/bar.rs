use std::collections::BTreeMap;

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
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: BarPosition::Top,
            height: 28,
            font: vec!["monospace".to_owned()],
            left: vec![
                WidgetConfig::Workspaces(WorkspacesOptions::default()),
                WidgetConfig::Title(TitleOptions::default()),
            ],
            center: vec![WidgetConfig::Clock(ClockOptions::default())],
            right: vec![
                WidgetConfig::Tray(TrayOptions::default()),
                WidgetConfig::Volume(VolumeOptions::default()),
                WidgetConfig::Battery(BatteryOptions::default()),
            ],
            style: BarStyle::default(),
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
    /// Logical pixels of icons: `{icon}` values, workspace icons, Nerd
    /// Font and emoji characters, tray icons. `None` draws glyphs at the
    /// text size and tray icons the bar's height less padding.
    pub icon_size: Option<f32>,
    /// Logical pixels between an icon and the text next to it, on top
    /// of any space the format puts there.
    pub icon_gap: f32,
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
            icon_size: None,
            icon_gap: 0.0,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacesOptions {
    /// The active workspace's track under its number, drawn with
    /// `minimap_style`.
    pub minimap: bool,
    /// The scratchpad zone after the workspaces.
    pub scratchpads: bool,
    /// Also show workspaces with no windows that are not active.
    pub show_empty: bool,
    /// Logical pixels left and right inside each workspace and scratchpad
    /// item. `None` takes the bar's `padding`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_padding: Option<f32>,
    /// Logical pixels of an item's bottom line.
    #[serde(skip_serializing_if = "is_default_underline_width")]
    pub underline_width: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub workspace: WorkspaceStates,
    #[serde(skip_serializing_if = "is_default")]
    pub scratchpad: ScratchpadStates,
    #[serde(skip_serializing_if = "is_default")]
    pub minimap_style: MinimapStyle,
    pub style: WidgetStyle,
}

impl WorkspacesOptions {
    pub const DEFAULT_UNDERLINE_WIDTH: f32 = 2.0;
}

impl Default for WorkspacesOptions {
    fn default() -> Self {
        Self {
            minimap: true,
            scratchpads: true,
            show_empty: true,
            item_padding: None,
            underline_width: Self::DEFAULT_UNDERLINE_WIDTH,
            workspace: WorkspaceStates::default(),
            scratchpad: ScratchpadStates::default(),
            minimap_style: MinimapStyle::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// The minimap's colours and geometry; unset colours keep the built-in
/// ones.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MinimapStyle {
    /// Fills the strip's area behind the columns. `None` draws none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// Unfocused columns. `None` takes the bar's `dim`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<Color>,
    /// The focused column. `None` takes the accent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused: Option<Color>,
    /// The visible part's outline. `None` takes the widget's text colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Color>,
    /// Logical pixels of the strip's thickness.
    pub height: f32,
    /// Logical pixels between the strip and the item's bottom line (or
    /// bottom edge without one).
    pub bottom: f32,
    /// Logical pixels between the active item's text and the strip: the
    /// text is centred in the room above the strip less this. `None`
    /// centres it on the bar like the other items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_gap: Option<f32>,
}

impl Default for MinimapStyle {
    fn default() -> Self {
        Self {
            background: None,
            column: None,
            focused: None,
            viewport: None,
            height: 3.0,
            bottom: 2.0,
            label_gap: None,
        }
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_default_underline_width(width: &f32) -> bool {
    width.to_bits() == WorkspacesOptions::DEFAULT_UNDERLINE_WIDTH.to_bits()
}

/// How one state draws an item; `None` fields take the state below or
/// the built-in look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<Color>,
    /// Fills the item's full rectangle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// A line along the item's bottom edge, `underline_width` thick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<Color>,
}

impl ItemStyle {
    /// `self`'s set fields over `below`.
    #[must_use]
    pub fn over(self, below: Self) -> Self {
        Self {
            foreground: self.foreground.or(below.foreground),
            background: self.background.or(below.background),
            underline: self.underline.or(below.underline),
        }
    }
}

/// Workspace item looks. A workspace is `occupied` or `empty`; `active`
/// goes over that, `urgent` over both and `hover` over everything, field
/// by field. Unset text colours keep the built-in ones: the widget's
/// foreground, `dim`, `accent` and `urgent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceStates {
    #[serde(skip_serializing_if = "is_default")]
    pub occupied: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub empty: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub active: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub urgent: ItemStyle,
    /// The item under the pointer.
    #[serde(skip_serializing_if = "is_default")]
    pub hover: ItemStyle,
}

/// Scratchpad item looks, one per status; `pending` takes `open`'s unset
/// fields and `hover` goes over every status, field by field. Unset text
/// colours keep the built-in ones: `dim` closed, `accent` pending and
/// open, `urgent` urgent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScratchpadStates {
    #[serde(skip_serializing_if = "is_default")]
    pub closed: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub pending: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub open: ItemStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub urgent: ItemStyle,
    /// The item under the pointer.
    #[serde(skip_serializing_if = "is_default")]
    pub hover: ItemStyle,
}

/// The active workspace's layout. Placeholders `{name}` and `{icon}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutOptions {
    pub format: String,
    pub icons: LayoutIcons,
    #[serde(skip_serializing_if = "is_default")]
    pub icon_sizes: LayoutIconSizes,
    pub style: WidgetStyle,
}

impl LayoutOptions {
    pub const PLACEHOLDERS: [&'static str; 2] = ["name", "icon"];
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            format: "{name}".to_owned(),
            icons: LayoutIcons::default(),
            icon_sizes: LayoutIconSizes::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// The `{icon}` of each layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutIcons {
    pub scroll: String,
    pub stack: String,
    pub grid: String,
}

impl Default for LayoutIcons {
    fn default() -> Self {
        Self {
            scroll: "\u{f056c}".to_owned(),
            stack: "\u{f17f1}".to_owned(),
            grid: "\u{f0570}".to_owned(),
        }
    }
}

/// Logical pixels of each layout's icon line, instead of
/// `style.icon_size`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutIconSizes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<f32>,
}

/// The active keyboard layout. Placeholders `{short}` (its entry in
/// `keyboard.layout`, e.g. `us`), `{name}` (xkb's, e.g. `English (US)`)
/// and `{icon}` (`icons[short]`, else `{short}`). Left click and the
/// wheel switch layouts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardLayoutOptions {
    pub format: String,
    /// By short name.
    pub icons: BTreeMap<String, String>,
    /// Logical pixels of the line's icons by short name, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub icon_sizes: BTreeMap<String, f32>,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl KeyboardLayoutOptions {
    pub const PLACEHOLDERS: [&'static str; 3] = ["short", "name", "icon"];
}

impl Default for KeyboardLayoutOptions {
    fn default() -> Self {
        Self {
            format: "{short}".to_owned(),
            icons: BTreeMap::new(),
            icon_sizes: BTreeMap::new(),
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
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

impl ClockOptions {
    /// A date instead of the time.
    #[must_use]
    pub fn date() -> Self {
        Self {
            format: "%a, %d %b %y".to_owned(),
            ..Self::default()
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
    /// Logical pixels of the icons of `format_charging`, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_charging: Option<f32>,
    /// Logical pixels of the icons of `format_full`, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_full: Option<f32>,
    /// Picked by charge, emptiest first, in equal bands.
    pub icons: Vec<String>,
    /// Percent at or below which the text takes the accent colour.
    pub warning: u8,
    /// Percent at or below which a discharging battery is urgent.
    pub critical: u8,
    /// Hide while full or plugged in and not charging.
    pub hide_full: bool,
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
            icon_size_charging: None,
            icon_size_full: None,
            icons: vec!["BAT".to_owned()],
            warning: 20,
            critical: 10,
            hide_full: false,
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
    /// Logical pixels of the icons of `format_muted`, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_muted: Option<f32>,
    /// Picked by volume, quietest first, in equal bands over `0..=max`.
    pub icons: Vec<String>,
    /// `{icon}` while muted, picked like `icons`; empty takes `icons`.
    pub icons_muted: Vec<String>,
    /// Percent.
    pub step: u32,
    /// Percent.
    pub max: u32,
    /// Hide while muted.
    pub hide_muted: bool,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl VolumeOptions {
    pub const PLACEHOLDERS: [&'static str; 2] = ["icon", "percent"];

    /// The defaults of the `microphone` widget.
    #[must_use]
    pub fn microphone() -> Self {
        Self {
            format_muted: "MIC OFF".to_owned(),
            icons: vec!["MIC".to_owned()],
            ..Self::default()
        }
    }
}

impl Default for VolumeOptions {
    fn default() -> Self {
        Self {
            format: "{icon} {percent}%".to_owned(),
            format_muted: "MUTE".to_owned(),
            icon_size_muted: None,
            icons: vec!["VOL".to_owned()],
            icons_muted: Vec::new(),
            step: 5,
            max: 100,
            hide_muted: false,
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
    /// Logical pixels of the icons of each format, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_wifi: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_ethernet: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_other: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_disconnected: Option<f32>,
    /// Picked by wifi strength, weakest first.
    pub icons: Vec<String>,
    /// Hide instead of showing `format_disconnected`.
    pub hide_disconnected: bool,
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
            icon_size_wifi: None,
            icon_size_ethernet: None,
            icon_size_other: None,
            icon_size_disconnected: None,
            icons: vec!["WIFI".to_owned()],
            hide_disconnected: false,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// Bytes per second through one interface. Placeholders `{down}` and
/// `{up}`, in `kB/s`, `MB/s` or `GB/s`. Hidden until the second sample.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetSpeedOptions {
    /// A `/sys/class/net` name; `None` follows the default route.
    pub interface: Option<String>,
    pub format: String,
    pub interval_ms: u32,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl NetSpeedOptions {
    pub const PLACEHOLDERS: [&'static str; 2] = ["down", "up"];
}

impl Default for NetSpeedOptions {
    fn default() -> Self {
        Self {
            interface: None,
            format: "{down} ↓↑ {up}".to_owned(),
            interval_ms: 1000,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// `BlueZ` devices. Placeholders `{icon}`, `{devices}` (connected
/// devices' names joined by `separator`) and `{count}`. Hidden without
/// an adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothOptions {
    pub format: String,
    /// Powered, nothing connected.
    pub format_none: String,
    /// No adapter powered.
    pub format_off: String,
    /// Logical pixels of the icons of `format_none`, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_none: Option<f32>,
    /// Logical pixels of the icons of `format_off`, instead of
    /// `style.icon_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size_off: Option<f32>,
    pub separator: String,
    /// Picked by connected devices, none first; the last covers the rest.
    pub icons: Vec<String>,
    /// Hide instead of showing `format_none`.
    pub hide_disconnected: bool,
    /// Hide instead of showing `format_off`.
    pub hide_off: bool,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl BluetoothOptions {
    pub const PLACEHOLDERS: [&'static str; 3] = ["icon", "devices", "count"];
}

impl Default for BluetoothOptions {
    fn default() -> Self {
        Self {
            format: "{icon} {devices}".to_owned(),
            format_none: "{icon}".to_owned(),
            format_off: "BT OFF".to_owned(),
            icon_size_none: None,
            icon_size_off: None,
            separator: ", ".to_owned(),
            icons: vec!["BT".to_owned()],
            hide_disconnected: false,
            hide_off: false,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// hwmon sensors in °C. Placeholders `{icon}`, `{temp}` (the hottest)
/// and `{temps}` (each sensor, joined by `separator`), each like `52°C`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemperatureOptions {
    /// Sensor labels (`Package id 0`) or hwmon chip names (`nvme`), in
    /// the order shown. Empty takes the first sensor found.
    pub sensors: Vec<String>,
    pub format: String,
    pub separator: String,
    /// Picked by the hottest, coolest first, in equal bands up to
    /// `critical`.
    pub icons: Vec<String>,
    /// °C at or above which the text takes the accent colour.
    pub warning: u32,
    /// °C at or above which the widget is urgent.
    pub critical: u32,
    pub interval_ms: u32,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl TemperatureOptions {
    pub const PLACEHOLDERS: [&'static str; 3] = ["icon", "temp", "temps"];
}

impl Default for TemperatureOptions {
    fn default() -> Self {
        Self {
            sensors: Vec::new(),
            format: "{icon} {temp}".to_owned(),
            separator: " / ".to_owned(),
            icons: vec!["TEMP".to_owned()],
            warning: 80,
            critical: 95,
            interval_ms: 2000,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// Busy share of every CPU since the last sample. Placeholders `{icon}`
/// and `{usage}` (percent, one decimal). Hidden until the second sample.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CpuOptions {
    pub format: String,
    /// Picked by usage, idlest first.
    pub icons: Vec<String>,
    pub interval_ms: u32,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl CpuOptions {
    pub const PLACEHOLDERS: [&'static str; 2] = ["icon", "usage"];
}

impl Default for CpuOptions {
    fn default() -> Self {
        Self {
            format: "{icon} {usage}%".to_owned(),
            icons: vec!["CPU".to_owned()],
            interval_ms: 2000,
            commands: ClickCommands::default(),
            style: WidgetStyle::default(),
        }
    }
}

/// Memory not available to new programs, and swap in use. Placeholders
/// `{icon}`, `{used}` and `{swap}` (percent, one decimal), `{used_gib}`
/// and `{total_gib}` (GiB, one decimal).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryOptions {
    pub format: String,
    /// Picked by `{used}`, emptiest first.
    pub icons: Vec<String>,
    pub interval_ms: u32,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

impl MemoryOptions {
    pub const PLACEHOLDERS: [&'static str; 5] = ["icon", "used", "swap", "used_gib", "total_gib"];
}

impl Default for MemoryOptions {
    fn default() -> Self {
        Self {
            format: "{icon} {used}%".to_owned(),
            icons: vec!["MEM".to_owned()],
            interval_ms: 2000,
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
    /// Hide while paused or stopped.
    pub hide_paused: bool,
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
            hide_paused: false,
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
    /// Instead of the bar's; also sizes `tray` icons.
    pub icon_size: Option<f32>,
    /// Instead of the bar's.
    pub icon_gap: Option<f32>,
    /// Logical px left and right inside this widget, instead of the
    /// bar's `padding`.
    pub padding: Option<f32>,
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

/// One widget of a bar group, with its options. On the wire a bare kind
/// name (`"clock"`) also reads as that kind with default options.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "snake_case")]
#[non_exhaustive]
pub enum WidgetConfig {
    /// Workspace numbers or labels, the active track's minimap and the
    /// scratchpad zone.
    Workspaces(WorkspacesOptions),
    Layout(LayoutOptions),
    Title(TitleOptions),
    Clock(ClockOptions),
    Battery(BatteryOptions),
    Volume(VolumeOptions),
    /// The default source, with the options of `volume`.
    Microphone(#[serde(deserialize_with = "MicrophoneOptions::deserialize")] VolumeOptions),
    Network(NetworkOptions),
    NetSpeed(NetSpeedOptions),
    Bluetooth(BluetoothOptions),
    Temperature(TemperatureOptions),
    Cpu(CpuOptions),
    Memory(MemoryOptions),
    /// At most one per bar.
    Tray(TrayOptions),
    /// At most one per bar.
    Mpris(MprisOptions),
    KeyboardLayout(KeyboardLayoutOptions),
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

/// `VolumeOptions` read with the microphone's defaults.
#[derive(Deserialize)]
#[serde(remote = "VolumeOptions", default = "VolumeOptions::microphone")]
struct MicrophoneOptions {
    format: String,
    format_muted: String,
    icon_size_muted: Option<f32>,
    icons: Vec<String>,
    icons_muted: Vec<String>,
    step: u32,
    max: u32,
    hide_muted: bool,
    commands: ClickCommands,
    style: WidgetStyle,
}

impl Serialize for WidgetConfig {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for WidgetConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(WidgetVisitor)
    }
}

struct WidgetVisitor;

impl<'de> serde::de::Visitor<'de> for WidgetVisitor {
    type Value = WidgetConfig;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a widget kind or a map of one kind to its options")
    }

    fn visit_str<E: serde::de::Error>(self, kind: &str) -> Result<Self::Value, E> {
        WidgetConfig::with_defaults(kind).ok_or_else(|| E::unknown_variant(kind, WIDGET_KINDS))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        WidgetConfig::deserialize(serde::de::value::MapAccessDeserializer::new(map))
    }
}

const WIDGET_KINDS: &[&str] = &[
    "workspaces",
    "layout",
    "title",
    "clock",
    "battery",
    "volume",
    "microphone",
    "network",
    "net_speed",
    "bluetooth",
    "temperature",
    "cpu",
    "memory",
    "tray",
    "mpris",
    "keyboard_layout",
    "custom_script",
    "ipc_text",
];

impl WidgetConfig {
    /// `kind` with its default options; `None` for an unknown kind and for
    /// `custom_script` and `ipc_text`, which have required fields.
    #[must_use]
    pub fn with_defaults(kind: &str) -> Option<Self> {
        Some(match kind {
            "workspaces" => Self::Workspaces(WorkspacesOptions::default()),
            "layout" => Self::Layout(LayoutOptions::default()),
            "title" => Self::Title(TitleOptions::default()),
            "clock" => Self::Clock(ClockOptions::default()),
            "battery" => Self::Battery(BatteryOptions::default()),
            "volume" => Self::Volume(VolumeOptions::default()),
            "microphone" => Self::Microphone(VolumeOptions::microphone()),
            "network" => Self::Network(NetworkOptions::default()),
            "net_speed" => Self::NetSpeed(NetSpeedOptions::default()),
            "bluetooth" => Self::Bluetooth(BluetoothOptions::default()),
            "temperature" => Self::Temperature(TemperatureOptions::default()),
            "cpu" => Self::Cpu(CpuOptions::default()),
            "memory" => Self::Memory(MemoryOptions::default()),
            "tray" => Self::Tray(TrayOptions::default()),
            "mpris" => Self::Mpris(MprisOptions::default()),
            "keyboard_layout" => Self::KeyboardLayout(KeyboardLayoutOptions::default()),
            _ => return None,
        })
    }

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
            Self::Workspaces(_) => "workspaces",
            Self::Layout(_) => "layout",
            Self::Title(_) => "title",
            Self::Clock(_) => "clock",
            Self::Battery(_) => "battery",
            Self::Volume(_) => "volume",
            Self::Microphone(_) => "microphone",
            Self::Network(_) => "network",
            Self::NetSpeed(_) => "net_speed",
            Self::Bluetooth(_) => "bluetooth",
            Self::Temperature(_) => "temperature",
            Self::Cpu(_) => "cpu",
            Self::Memory(_) => "memory",
            Self::Tray(_) => "tray",
            Self::Mpris(_) => "mpris",
            Self::KeyboardLayout(_) => "keyboard_layout",
            Self::CustomScript { .. } => "custom_script",
            Self::IpcText { .. } => "ipc_text",
        }
    }

    /// Its style overrides.
    #[must_use]
    pub fn style(&self) -> &WidgetStyle {
        match self {
            Self::Workspaces(o) => &o.style,
            Self::Layout(o) => &o.style,
            Self::Title(o) => &o.style,
            Self::Clock(o) => &o.style,
            Self::Battery(o) => &o.style,
            Self::Volume(o) | Self::Microphone(o) => &o.style,
            Self::Network(o) => &o.style,
            Self::NetSpeed(o) => &o.style,
            Self::Bluetooth(o) => &o.style,
            Self::Temperature(o) => &o.style,
            Self::Cpu(o) => &o.style,
            Self::Memory(o) => &o.style,
            Self::Tray(o) => &o.style,
            Self::Mpris(o) => &o.style,
            Self::KeyboardLayout(o) => &o.style,
            Self::CustomScript { style, .. } | Self::IpcText { style, .. } => style,
        }
    }

    /// Its set icon sizes besides `style.icon_size`, by field path.
    #[must_use]
    pub fn state_icon_sizes(&self) -> Vec<(String, f32)> {
        fn set(sizes: &[(&str, Option<f32>)]) -> Vec<(String, f32)> {
            sizes
                .iter()
                .filter_map(|(field, size)| size.map(|size| ((*field).to_owned(), size)))
                .collect()
        }
        match self {
            Self::Layout(o) => set(&[
                ("icon_sizes.scroll", o.icon_sizes.scroll),
                ("icon_sizes.stack", o.icon_sizes.stack),
                ("icon_sizes.grid", o.icon_sizes.grid),
            ]),
            Self::KeyboardLayout(o) => o
                .icon_sizes
                .iter()
                .map(|(short, size)| (format!("icon_sizes.{short}"), *size))
                .collect(),
            Self::Battery(o) => set(&[
                ("icon_size_charging", o.icon_size_charging),
                ("icon_size_full", o.icon_size_full),
            ]),
            Self::Volume(o) | Self::Microphone(o) => set(&[("icon_size_muted", o.icon_size_muted)]),
            Self::Network(o) => set(&[
                ("icon_size_wifi", o.icon_size_wifi),
                ("icon_size_ethernet", o.icon_size_ethernet),
                ("icon_size_other", o.icon_size_other),
                ("icon_size_disconnected", o.icon_size_disconnected),
            ]),
            Self::Bluetooth(o) => set(&[
                ("icon_size_none", o.icon_size_none),
                ("icon_size_off", o.icon_size_off),
            ]),
            _ => Vec::new(),
        }
    }

    /// Its click commands; `None` for kinds without them.
    #[must_use]
    pub fn commands(&self) -> Option<&ClickCommands> {
        match self {
            Self::Workspaces(_) | Self::Layout(_) | Self::Title(_) => None,
            Self::Clock(o) => Some(&o.commands),
            Self::Battery(o) => Some(&o.commands),
            Self::Volume(o) | Self::Microphone(o) => Some(&o.commands),
            Self::Network(o) => Some(&o.commands),
            Self::NetSpeed(o) => Some(&o.commands),
            Self::Bluetooth(o) => Some(&o.commands),
            Self::Temperature(o) => Some(&o.commands),
            Self::Cpu(o) => Some(&o.commands),
            Self::Memory(o) => Some(&o.commands),
            Self::Tray(o) => Some(&o.commands),
            Self::Mpris(o) => Some(&o.commands),
            Self::KeyboardLayout(o) => Some(&o.commands),
            Self::CustomScript { commands, .. } | Self::IpcText { commands, .. } => Some(commands),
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
    fn item_style_over_keeps_set_fields() {
        let top = ItemStyle {
            foreground: Some(Color::rgb(1, 1, 1)),
            background: None,
            underline: Some(Color::rgb(3, 3, 3)),
        };
        let below = ItemStyle {
            foreground: Some(Color::rgb(9, 9, 9)),
            background: Some(Color::rgb(2, 2, 2)),
            underline: None,
        };
        assert_eq!(
            top.over(below),
            ItemStyle {
                foreground: Some(Color::rgb(1, 1, 1)),
                background: Some(Color::rgb(2, 2, 2)),
                underline: Some(Color::rgb(3, 3, 3)),
            }
        );
    }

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
            WidgetConfig::Cpu(CpuOptions {
                interval_ms: 500,
                ..CpuOptions::default()
            }),
            WidgetConfig::script(Command::new(["date"]).unwrap(), Some(1000)),
            WidgetConfig::ipc_text("mode"),
        ];
        let json = serde_json::to_string(&widgets).unwrap();
        assert!(json.starts_with(r#"[{"cpu":{"#), "{json}");
        assert!(json.ends_with(
            r#"{"custom_script":{"command":["date"],"interval_ms":1000}},{"ipc_text":{"name":"mode"}}]"#
        ));
        assert_eq!(
            serde_json::from_str::<Vec<WidgetConfig>>(&json).unwrap(),
            widgets
        );
    }

    #[test]
    fn bare_kinds_take_default_options() {
        let widgets: Vec<WidgetConfig> = serde_json::from_str(
            r#"["clock", "net_speed", "microphone", {"microphone": {"step": 2}}]"#,
        )
        .unwrap();
        assert_eq!(
            widgets,
            vec![
                WidgetConfig::Clock(ClockOptions::default()),
                WidgetConfig::NetSpeed(NetSpeedOptions::default()),
                WidgetConfig::Microphone(VolumeOptions::microphone()),
                WidgetConfig::Microphone(VolumeOptions {
                    step: 2,
                    ..VolumeOptions::microphone()
                }),
            ]
        );
        for kind in WIDGET_KINDS {
            if let Some(widget) = WidgetConfig::with_defaults(kind) {
                assert_eq!(widget.kind(), *kind);
            }
        }
    }

    #[test]
    fn unknown_or_removed_kinds_are_rejected() {
        for json in [r#""date""#, r#"{"date": {}}"#, r#""custom_script""#] {
            assert!(
                serde_json::from_str::<WidgetConfig>(json).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn styled_widgets_round_trip() {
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
