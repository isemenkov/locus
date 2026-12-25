//! Everything a config crate needs: `use locus::prelude::*;`.

pub use locus_config::anim::{AnimationConfig, CubicBezier, Easing};
pub use locus_config::rules::{Matcher, Pattern};
pub use locus_config::{
    AccelProfile, App, Appearance, Backdrop, BackdropMode, BarConfig, BarPosition, BarStyle,
    BatteryOptions, BluetoothOptions, Border, ClickCommands, ClickMethod, ClockOptions, Color,
    Config, ConfigBuilder, CpuOptions, CursorConfig, Decoration, Example, InputConfig, ItemStyle,
    Key, KeyboardConfig, KeyboardLayoutOptions, LayoutIcons, LayoutOptions, MemoryOptions,
    MinimapStyle, ModeConfig, Modifiers, MouseConfig, MprisOptions, NetSpeedOptions,
    NetworkOptions, Output, OutputConfig, PowerlineDirection, Preset, RuleBuilder as Rule,
    Scratchpad, ScratchpadStates, TemperatureOptions, TitleOptions, TouchpadConfig, TrayOptions,
    ValidConfig, VolumeOptions, Wallpaper, WallpaperMode, Wheel, WidgetConfig, WidgetStyle, Width,
    WorkspaceStates, WorkspacesOptions, cmd,
};
pub use locus_core::{
    Action, ColumnWidth, Command, Direction, LayoutKind, OutputName, OutputRef, PresetName,
    ScaleChange, ScratchpadName, TrackDirection, WidthDelta, WindowProps, WindowRole,
    WorkspaceNumber, WorkspaceRef,
};

pub const SUPER: Modifiers = Modifiers::SUPER;
pub const CTRL: Modifiers = Modifiers::CTRL;
pub const ALT: Modifiers = Modifiers::ALT;
pub const SHIFT: Modifiers = Modifiers::SHIFT;
