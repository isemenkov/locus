use std::panic::Location;

use locus_core::OutputName;
use serde::{Deserialize, Serialize};

use crate::builder::BuildError;
use crate::config::Loc;

/// Settings for one connector, matched by its name (`eDP-1`, `DP-2`,
/// `HDMI-A-1`). A connector without an entry takes its preferred mode at
/// scale 1, placed right of the configured ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputConfig {
    pub name: OutputName,
    /// `false` keeps the connector off even when a monitor is plugged in.
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: Option<ModeConfig>,
    #[serde(default)]
    pub scale: Option<f64>,
    /// Top-left corner in global logical pixels.
    #[serde(default)]
    pub position: Option<(i32, i32)>,
}

fn enabled() -> bool {
    true
}

impl OutputConfig {
    #[must_use]
    pub fn new(name: OutputName) -> Self {
        Self {
            name,
            enabled: true,
            mode: None,
            scale: None,
            position: None,
        }
    }
}

/// A mode in physical pixels; without `refresh_mhz` the highest refresh
/// offered at that size is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeConfig {
    pub width: u32,
    pub height: u32,
    /// Millihertz: `60000` is 60 Hz.
    #[serde(default)]
    pub refresh_mhz: Option<u32>,
}

/// Builder input for [`ConfigBuilder::output`](crate::ConfigBuilder::output).
#[derive(Debug)]
#[must_use]
pub struct Output {
    pub(crate) config: Option<OutputConfig>,
    pub(crate) pending: Vec<(BuildError, Loc)>,
}

impl Output {
    /// `name` is the connector name as the kernel spells it.
    #[track_caller]
    pub fn new(name: &str) -> Self {
        match OutputName::new(name) {
            Ok(name) => Self {
                config: Some(OutputConfig::new(name)),
                pending: Vec::new(),
            },
            Err(_) => Self {
                config: None,
                pending: vec![(BuildError::OutputName, Location::caller())],
            },
        }
    }

    /// Physical pixels at the highest refresh offered for that size.
    pub fn mode(mut self, width: u32, height: u32) -> Self {
        if let Some(c) = &mut self.config {
            c.mode = Some(ModeConfig {
                width,
                height,
                refresh_mhz: None,
            });
        }
        self
    }

    /// Physical pixels at `refresh_mhz` millihertz (`60000` is 60 Hz).
    pub fn mode_at(mut self, width: u32, height: u32, refresh_mhz: u32) -> Self {
        if let Some(c) = &mut self.config {
            c.mode = Some(ModeConfig {
                width,
                height,
                refresh_mhz: Some(refresh_mhz),
            });
        }
        self
    }

    /// A multiple of 1/120 in `0.25..=8`.
    pub fn scale(mut self, scale: f64) -> Self {
        if let Some(c) = &mut self.config {
            c.scale = Some(scale);
        }
        self
    }

    /// Top-left corner in global logical pixels.
    pub fn position(mut self, x: i32, y: i32) -> Self {
        if let Some(c) = &mut self.config {
            c.position = Some((x, y));
        }
        self
    }

    /// Keeps the connector off.
    pub fn off(mut self) -> Self {
        if let Some(c) = &mut self.config {
            c.enabled = false;
        }
        self
    }
}
