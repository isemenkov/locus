use locus_core::Action;
use locus_wm::WmConfig;
use serde::{Deserialize, Serialize};

use crate::rules::RuleSet;
use crate::{
    BackdropHandoff, BarConfig, Config, PolkitConfig, PolkitHandoff, PromptStyle, SecretsConfig,
    SecretsMode, ValidConfig, WallpaperConfig, XwaylandConfig,
};

impl ValidConfig {
    /// The login screen's part of this config: the look, the keyboard, the
    /// input devices, the outputs, the backdrop and the bindings that switch
    /// the keyboard layout. Nothing that starts a program is left.
    #[must_use]
    pub fn for_greeter(self) -> Self {
        let style = PolkitHandoff::new(&self, 0).style();
        let user = self.config;
        // Every field is named, so a new one does not compile until someone
        // decides whether the login screen gets it.
        let config = Config {
            wm: WmConfig {
                border_width: user.wm.border_width,
                ..WmConfig::default()
            },
            rules: Vec::new(),
            bindings: user
                .bindings
                .into_iter()
                .filter(|binding| {
                    matches!(
                        binding.action,
                        Action::NextKeyboardLayout | Action::PrevKeyboardLayout
                    )
                })
                .collect(),
            wheel_bindings: Vec::new(),
            workspaces: Vec::new(),
            appearance: user.appearance,
            keyboard: user.keyboard,
            autostart: Vec::new(),
            bar: BarConfig {
                enabled: false,
                ..BarConfig::default()
            },
            outputs: user.outputs,
            input: user.input,
            xwayland: XwaylandConfig { enabled: false },
            wallpaper: WallpaperConfig::default(),
            polkit: PolkitConfig {
                enabled: false,
                font: Some(style.font),
                dim: style.dim,
                background: Some(style.background),
                text: Some(style.text),
                accent: Some(style.accent),
                error: Some(style.error),
            },
            secrets: SecretsConfig {
                mode: SecretsMode::Off,
                ..SecretsConfig::default()
            },
            backdrop: user.backdrop,
            pending: Vec::new(),
            origins: crate::config::Origins::default(),
        };
        Self {
            config,
            rules: RuleSet::default(),
            greeter: true,
        }
    }

    /// Made by [`ValidConfig::for_greeter`]: the compositor runs
    /// `locus-greeter` and ends with it.
    #[must_use]
    pub fn is_greeter(&self) -> bool {
        self.greeter
    }
}

/// What the compositor writes to `locus-greeter`'s stdin: one JSON object,
/// the card's look resolved from the polkit settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GreeterHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub style: PromptStyle,
    pub backdrop: BackdropHandoff,
}

impl GreeterHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            style: PolkitHandoff::new(config, protocol).style(),
            backdrop: config.backdrop().for_login(),
        }
    }
}
