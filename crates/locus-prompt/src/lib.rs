#![forbid(unsafe_code)]
//! `locus-prompt`: the full-screen password card shared by Locus's
//! first-party prompts, the polkit agent, the Secret Service and the login
//! screen.
//!
//! A prompt process runs [`ui::run`] with a [`Controller`]: while the
//! controller shows a [`Card`], every output is dimmed by an `overlay`
//! layer and the card sits on the focused output with the keyboard. Keys
//! reach the controller as [`Key`]s; the typed password lives in a
//! [`secret::Secret`] that never shows. [`ipc`] follows the compositor
//! for the focused output, the keyboard layout and, when asked, the
//! session lock.

pub mod card;
pub mod ipc;
mod logo;
pub mod secret;
pub mod ui;

pub use card::{Card, Field};
pub use logo::Logo;
pub use ui::keys::Key;
pub use ui::paint::Theme;
pub use ui::{Controller, Overlay, Settings, run};

/// What ends a prompt's Wayland side with an error.
#[derive(Debug, thiserror::Error)]
#[error("wayland: {0}")]
pub struct WaylandError(pub String);

impl WaylandError {
    pub(crate) fn new(err: impl std::fmt::Display) -> Self {
        Self(err.to_string())
    }
}
