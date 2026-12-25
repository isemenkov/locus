use std::collections::BTreeMap;
use std::panic::Location;

use locus_core::{Command, WorkspaceNumber};
use locus_wm::WmConfig;
use serde::{Deserialize, Serialize};

use crate::builder::BuildError;
use crate::rules::Rule;
use crate::{
    Appearance, BackdropConfig, BarConfig, Binding, InputConfig, OutputConfig, PolkitConfig,
    SecretsConfig, WallpaperConfig, WheelBinding,
};

pub(crate) type Loc = &'static Location<'static>;

/// The whole user-facing configuration. Plain data: build it with
/// [`Config::builder`] or by hand, then [`validate`](Config::validate) it.
///
/// Scratchpads are defined in [`WmConfig::scratchpads`]; their keys are
/// ordinary [`ToggleScratchpad`](locus_core::Action::ToggleScratchpad)
/// bindings.
///
/// Equality compares the data only, not builder diagnostics.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub wm: WmConfig,
    /// Applied in declaration order; a later rule's effect overrides an
    /// earlier one.
    pub rules: Vec<Rule>,
    pub bindings: Vec<Binding>,
    /// One action per wheel step while the modifiers are held.
    pub wheel_bindings: Vec<WheelBinding>,
    /// Labels and icons, the same on every output. A workspace without one
    /// shows its number.
    pub workspaces: Vec<WorkspaceDef>,
    pub appearance: Appearance,
    pub keyboard: KeyboardConfig,
    /// Spawned once at startup, in order.
    pub autostart: Vec<Command>,
    pub bar: BarConfig,
    /// Per-connector settings; connectors not listed use their defaults.
    pub outputs: Vec<OutputConfig>,
    pub input: InputConfig,
    pub xwayland: XwaylandConfig,
    pub wallpaper: WallpaperConfig,
    pub polkit: PolkitConfig,
    pub secrets: SecretsConfig,
    pub backdrop: BackdropConfig,
    #[serde(skip)]
    pub(crate) pending: Vec<(BuildError, Loc)>,
    #[serde(skip)]
    pub(crate) origins: Origins,
}

impl PartialEq for Config {
    fn eq(&self, other: &Self) -> bool {
        self.wm == other.wm
            && self.rules == other.rules
            && self.bindings == other.bindings
            && self.wheel_bindings == other.wheel_bindings
            && self.workspaces == other.workspaces
            && self.appearance == other.appearance
            && self.keyboard == other.keyboard
            && self.autostart == other.autostart
            && self.bar == other.bar
            && self.outputs == other.outputs
            && self.input == other.input
            && self.xwayland == other.xwayland
            && self.wallpaper == other.wallpaper
            && self.polkit == other.polkit
            && self.secrets == other.secrets
            && self.backdrop == other.backdrop
    }
}

/// Builder call sites, index-aligned with the config's vectors. Used only
/// while a vector's length still matches, so a config edited by hand after
/// `build` reports errors without locations rather than wrong ones.
#[derive(Clone, Debug, Default)]
pub(crate) struct Origins {
    pub(crate) bindings: Vec<Loc>,
    pub(crate) wheel_bindings: Vec<Loc>,
    pub(crate) rules: Vec<Loc>,
    pub(crate) scratchpads: Vec<Loc>,
    pub(crate) presets: Vec<Loc>,
    /// Per preset, the `App::new` call of each app that has a matcher.
    pub(crate) preset_apps: Vec<Vec<Loc>>,
    pub(crate) workspaces: Vec<Loc>,
    pub(crate) autostart: Vec<Loc>,
    pub(crate) outputs: Vec<Loc>,
    /// Keyed like the wallpaper map, not index-aligned.
    pub(crate) wallpaper_default: Option<Loc>,
    pub(crate) wallpaper_workspaces: BTreeMap<WorkspaceNumber, Loc>,
    pub(crate) polkit: Option<Loc>,
    pub(crate) backdrop: Option<Loc>,
}

pub(crate) fn origin(origins: &[Loc], len: usize, index: usize) -> Option<Loc> {
    if origins.len() == len {
        origins.get(index).copied()
    } else {
        None
    }
}

pub(crate) fn origin_list(origins: &[Vec<Loc>], len: usize, index: usize) -> Option<&[Loc]> {
    if origins.len() == len {
        origins.get(index).map(Vec::as_slice)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDef {
    pub number: WorkspaceNumber,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

/// X11 apps through `xwayland-satellite`, started on the first X client.
/// The binary is `LOCUS_XWAYLAND_SATELLITE`, else `xwayland-satellite` on
/// `PATH`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct XwaylandConfig {
    /// Off: no X display and no `DISPLAY` for children.
    pub enabled: bool,
}

impl Default for XwaylandConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// xkb keymap names (RMLVO) and key repeat. Empty names take the xkb
/// defaults; the names are checked when the compositor builds the keymap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardConfig {
    pub layout: String,
    pub variant: String,
    pub options: String,
    pub model: String,
    /// Repeats per second; `0` disables repeat.
    pub repeat_rate: u32,
    pub repeat_delay_ms: u32,
    /// Num Lock is on when the compositor starts.
    pub numlock: bool,
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            layout: String::new(),
            variant: String::new(),
            options: String::new(),
            model: String::new(),
            repeat_rate: 25,
            repeat_delay_ms: 600,
            numlock: false,
        }
    }
}
