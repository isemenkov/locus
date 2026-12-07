use std::panic::Location;

use serde::{Deserialize, Serialize};

use crate::builder::BuildError;
use crate::config::Loc;
use crate::{Color, ValidConfig};

/// `locus-polkit`, the polkit authentication agent: a full-screen prompt
/// above every window when something asks for an administrator's
/// password. Unset colours and font follow the appearance and the bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolkitConfig {
    /// Off: Locus registers no agent, so another one can run.
    pub enabled: bool,
    /// Font families in fallback order; `None` takes the bar's.
    pub font: Option<Vec<String>>,
    /// Opacity of the dark overlay over every output, `0..=1`.
    pub dim: f32,
    /// The card; `None` takes `appearance.background`.
    pub background: Option<Color>,
    /// `None` takes the bar's foreground.
    pub text: Option<Color>,
    /// The field's outline and the lock icon; `None` takes the active
    /// border colour.
    pub accent: Option<Color>,
    /// Failure text; `None` takes the urgent border colour.
    pub error: Option<Color>,
}

impl Default for PolkitConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            font: None,
            dim: 0.6,
            background: None,
            text: None,
            accent: None,
            error: None,
        }
    }
}

/// Builder input for [`ConfigBuilder::polkit`](crate::ConfigBuilder::polkit).
#[derive(Debug, Default)]
#[must_use]
pub struct Polkit {
    pub(crate) config: PolkitConfig,
    pub(crate) pending: Vec<(BuildError, Loc)>,
}

impl Polkit {
    /// The defaults: enabled, overlay opacity `0.6`, colours and font from
    /// the appearance and the bar.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.config.enabled = enabled;
        self
    }

    pub fn font<S: Into<String>>(mut self, families: impl IntoIterator<Item = S>) -> Self {
        self.config.font = Some(families.into_iter().map(Into::into).collect());
        self
    }

    pub fn dim(mut self, opacity: f32) -> Self {
        self.config.dim = opacity;
        self
    }

    /// The card's `#rrggbb[aa]` colour.
    #[track_caller]
    pub fn background(mut self, colour: &str) -> Self {
        self.config.background = self.color(colour, Location::caller());
        self
    }

    #[track_caller]
    pub fn text(mut self, colour: &str) -> Self {
        self.config.text = self.color(colour, Location::caller());
        self
    }

    #[track_caller]
    pub fn accent(mut self, colour: &str) -> Self {
        self.config.accent = self.color(colour, Location::caller());
        self
    }

    #[track_caller]
    pub fn error(mut self, colour: &str) -> Self {
        self.config.error = self.color(colour, Location::caller());
        self
    }

    fn color(&mut self, colour: &str, at: Loc) -> Option<Color> {
        match Color::hex(colour) {
            Ok(c) => Some(c),
            Err(e) => {
                self.pending.push((BuildError::Color(e), at));
                None
            }
        }
    }
}

/// The look of the password card `locus-polkit` and `locus-secrets`
/// share, fallbacks resolved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PromptStyle {
    pub font: Vec<String>,
    /// Opacity of the dark overlay over every output, `0..=1`.
    pub dim: f32,
    pub background: Color,
    pub text: Color,
    pub accent: Color,
    pub error: Color,
    /// Rounded corners of the card and the field, logical pixels.
    pub corner_radius: f64,
}

/// What the compositor writes to `locus-polkit`'s stdin: one JSON object,
/// fallbacks already resolved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PolkitHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub enabled: bool,
    pub font: Vec<String>,
    pub dim: f32,
    pub background: Color,
    pub text: Color,
    pub accent: Color,
    pub error: Color,
    /// Rounded corners of the card and the field, logical pixels.
    pub corner_radius: f64,
}

impl PolkitHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        let polkit = config.polkit();
        let appearance = config.appearance();
        let bar = config.bar();
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            enabled: polkit.enabled,
            font: polkit.font.clone().unwrap_or_else(|| bar.font.clone()),
            dim: polkit.dim,
            background: polkit.background.unwrap_or(appearance.background),
            text: polkit.text.unwrap_or(bar.style.foreground),
            accent: polkit.accent.unwrap_or(appearance.border.active),
            error: polkit.error.unwrap_or(appearance.border.urgent),
            corner_radius: appearance.corner_radius,
        }
    }

    #[must_use]
    pub fn style(&self) -> PromptStyle {
        PromptStyle {
            font: self.font.clone(),
            dim: self.dim,
            background: self.background,
            text: self.text,
            accent: self.accent,
            error: self.error,
            corner_radius: self.corner_radius,
        }
    }
}
