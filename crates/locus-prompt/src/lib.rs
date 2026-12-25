#![forbid(unsafe_code)]
//! `locus-prompt`: the full-screen password card shared by Locus's
//! first-party prompts, the polkit agent, the Secret Service, the login
//! screen and the lock screen.
//!
//! A prompt process runs [`ui::run`] with a [`Controller`]: while the
//! controller shows a [`Card`], every output is dimmed by an `overlay`
//! layer and the card sits on the focused output with the keyboard. Keys
//! reach the controller as [`Key`]s; the typed password lives in a
//! [`secret::Secret`] that never shows. [`ipc`] follows the compositor
//! for the focused output, the keyboard layout and, when asked, the
//! session lock.
//!
//! The lock screen's controller also has a [`LockView`]: instead of the
//! dimmed layer, `ext-session-lock-v1` surfaces show the clock on every
//! output, with the card's field under it on the focused one.
//!
//! Both screens can run a [`backdrop`], a maze that never comes near the
//! content.

pub mod backdrop;
pub mod card;
pub mod ipc;
mod logo;
pub mod secret;
pub mod ui;

pub use card::{Card, Field, LockView};
pub use logo::Logo;
pub use ui::keys::Key;
pub use ui::paint::Theme;
pub use ui::{Controller, Overlay, Role, Settings, run};

/// What ends a prompt's Wayland side with an error.
#[derive(Debug, thiserror::Error)]
#[error("wayland: {0}")]
pub struct WaylandError(pub String);

impl WaylandError {
    pub(crate) fn new(err: impl std::fmt::Display) -> Self {
        Self(err.to_string())
    }
}
