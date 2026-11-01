//! The pure bar: widgets placed, painted into a `Pixmap`, clicks and wheel
//! steps turned into [`Click`]s. No Wayland, no event loop.

pub mod decor;
pub mod format;
pub mod layout;
pub mod menu;
pub mod paint;
pub mod text;

pub use paint::{
    Button, Click, Engine, HoverKey, MprisAction, MprisCommand, ScrollAccumulator, TrayAction,
    TrayCommand, TrayMenuClick, VolumeCommand,
};
