use serde::{Deserialize, Serialize};

use crate::{PromptStyle, ValidConfig};

/// Whether `locus-secrets`, Locus's Secret Service, serves
/// `org.freedesktop.secrets` for apps that keep logins through libsecret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretsMode {
    /// Runs unless another keyring already owns the name or D-Bus can
    /// start one (`gnome-keyring`, `KWallet`, `oo7-daemon`): their secrets stay
    /// where they are.
    #[default]
    Auto,
    /// Runs unless another keyring already owns the name.
    Always,
    /// Not started, so another keyring (`KeePassXC`) can take the name.
    Off,
}

/// `locus-secrets`'s settings. Its unlock card looks like the polkit
/// agent's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsConfig {
    pub mode: SecretsMode,
    /// Locks every keyring when a screen locker locks the session.
    pub lock_on_session_lock: bool,
}

impl Default for SecretsConfig {
    fn default() -> Self {
        Self {
            mode: SecretsMode::Auto,
            lock_on_session_lock: true,
        }
    }
}

/// Builder input for [`ConfigBuilder::secrets`](crate::ConfigBuilder::secrets).
#[derive(Debug, Default)]
#[must_use]
pub struct Secrets {
    pub(crate) config: SecretsConfig,
}

impl Secrets {
    /// The defaults: [`SecretsMode::Auto`], locked with the session.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mode(mut self, mode: SecretsMode) -> Self {
        self.config.mode = mode;
        self
    }

    pub fn lock_on_session_lock(mut self, lock: bool) -> Self {
        self.config.lock_on_session_lock = lock;
        self
    }
}

/// What the compositor writes to `locus-secrets`'s stdin: one JSON
/// object, the card's look resolved from the polkit settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecretsHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub mode: SecretsMode,
    pub lock_on_session_lock: bool,
    pub style: PromptStyle,
}

impl SecretsHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        let secrets = config.secrets();
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            mode: secrets.mode,
            lock_on_session_lock: secrets.lock_on_session_lock,
            style: crate::PolkitHandoff::new(config, protocol).style(),
        }
    }
}
