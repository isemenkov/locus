//! Everything a config crate needs: `use locus::prelude::*;`.

pub use locus_config::anim::{AnimationConfig, CubicBezier, Easing};
pub use locus_config::rules::{Matcher, Pattern};
pub use locus_config::{
    AccelProfile, Appearance, BarConfig, BarPosition, BarStyle, BatteryOptions, Border,
    ClickCommands, ClickMethod, ClockOptions, Color, Config, ConfigBuilder, Decoration, Example,
    InputConfig, Key, KeyboardConfig, ModeConfig, Modifiers, MouseConfig, MprisOptions,
    NetworkOptions, Output, OutputConfig, PowerlineDirection, RuleBuilder as Rule, Scratchpad,
    TouchpadConfig, TrayOptions, ValidConfig, VolumeOptions, Wallpaper, WallpaperMode,
    WidgetConfig, WidgetOptions, WidgetStyle, Width, cmd,
};
pub use locus_core::{
    Action, ColumnWidth, Command, Direction, LayoutKind, OutputName, OutputRef, ScratchpadName,
    TrackDirection, WidthDelta, WindowProps, WindowRole, WorkspaceNumber, WorkspaceRef,
};

pub const SUPER: Modifiers = Modifiers::SUPER;
pub const CTRL: Modifiers = Modifiers::CTRL;
pub const ALT: Modifiers = Modifiers::ALT;
pub const SHIFT: Modifiers = Modifiers::SHIFT;
