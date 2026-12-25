#![forbid(unsafe_code)]
//! The user-facing configuration: schema, builder and validation.
//!
//! A [`Config`] is plain, serializable data. [`Config::builder`] is the
//! ergonomic way to write one; [`Config::validate`] turns it into a
//! [`ValidConfig`], the only form the compositor accepts.
//!
//! **Builder errors.** Builder methods take plain inputs (`&str`, `u8`,
//! `f32`) and never fail or panic. An input that cannot become config data
//! (a scratchpad name with a space, workspace `0`, a proportion of `1.5`,
//! a malformed colour, an invalid rule name) is recorded with the source
//! location of the builder call and reported first by `validate`, so a bad
//! line in a forty-call chain reads like a compiler error pointing at it.
//!
//! **Validation** collects every problem rather than stopping at the first;
//! [`Config::validate`] lists the checks in the order they run. Errors
//! render as `error[code]: message`, followed by `  --> file:line:col` when
//! the builder call is known.
//!
//! **Bindings** are matched on [`Binding::chord`]: `SHIFT` is part of the
//! modifiers, so the keysym is folded to lower case and `SUPER+SHIFT+a`
//! and `SUPER+SHIFT+A` are the same binding. [`WheelBinding`]s are a
//! separate list, matched on modifiers and wheel direction.

mod appearance;
mod backdrop;
mod bar;
mod builder;
mod config;
mod error;
pub mod format;
mod greeter;
mod input;
mod keys;
mod lock;
mod output;
mod polkit;
mod secrets;
mod validate;
mod wallpaper;

pub use locus_wm::{ScratchpadDef, WmConfig, anim, layout, rules};

pub use appearance::{Appearance, Border, Color, ColorError};
pub use backdrop::{Backdrop, BackdropConfig, BackdropHandoff, BackdropMode};
pub use bar::{
    BarConfig, BarHandoff, BarPosition, BarStyle, BatteryOptions, BluetoothOptions, ClickCommands,
    ClockOptions, CpuOptions, Decoration, ItemStyle, KeyboardLayoutOptions, LayoutIconSizes,
    LayoutIcons, LayoutOptions, MemoryOptions, MinimapStyle, MprisOptions, NetSpeedOptions,
    NetworkOptions, PowerlineDirection, ScratchpadStates, TemperatureOptions, TitleOptions,
    TrayOptions, VolumeOptions, WidgetConfig, WidgetStyle, WorkspaceStates, WorkspacesOptions,
};
pub use builder::{App, ConfigBuilder, Example, Preset, RuleBuilder, Scratchpad, Width, cmd};
pub use config::{Config, KeyboardConfig, WorkspaceDef, XwaylandConfig};
pub use error::{ConfigError, ConfigErrorKind, ConfigErrors};
pub use greeter::GreeterHandoff;
pub use input::{
    AccelProfile, ClickMethod, CursorConfig, InputConfig, MouseConfig, TouchpadConfig,
};
pub use keys::{Binding, Key, Modifiers, Wheel, WheelBinding, key_to_lower};
pub use lock::LockHandoff;
pub use output::{ModeConfig, Output, OutputConfig};
pub use polkit::{Polkit, PolkitConfig, PolkitHandoff, PromptStyle};
pub use secrets::{Secrets, SecretsConfig, SecretsHandoff, SecretsMode};
pub use validate::{ShellConfig, ValidConfig, is_bar_text_name};
pub use wallpaper::{Wallpaper, WallpaperConfig, WallpaperHandoff, WallpaperImage, WallpaperMode};
