use serde::{Deserialize, Serialize};

use crate::{BackdropHandoff, PolkitHandoff, PromptStyle, ValidConfig};

/// What the compositor writes to `locus-lock`'s stdin: one JSON object,
/// the look resolved from the polkit settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LockHandoff {
    /// The compositor's crate version.
    pub locus: String,
    /// The IPC protocol version the compositor speaks.
    pub protocol: u32,
    pub style: PromptStyle,
    pub backdrop: BackdropHandoff,
}

impl LockHandoff {
    /// `protocol` is `locus_ipc::PROTOCOL_VERSION`, which this crate does
    /// not depend on.
    #[must_use]
    pub fn new(config: &ValidConfig, protocol: u32) -> Self {
        Self {
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            protocol,
            style: PolkitHandoff::new(config, protocol).style(),
            backdrop: config.backdrop().for_lock(),
        }
    }
}
