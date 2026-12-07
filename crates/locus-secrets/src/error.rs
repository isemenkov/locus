use std::fmt;

use crate::store::StoreError;

/// What ends `locus-secrets` with an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SecretsError {
    #[error("the configuration is not a Secret Service hand-off: {0}")]
    Config(String),
    #[error(
        "locus-secrets speaks IPC protocol {client} but the compositor speaks {compositor}; \
         install the locus-secrets built with this compositor"
    )]
    Incompatible { client: u32, compositor: u32 },
    #[error("another Secret Service owns org.freedesktop.secrets; locus-secrets stays off")]
    ServiceExists,
    #[error("D-Bus can start another Secret Service; locus-secrets stays off")]
    ServiceActivatable,
    #[error("no session bus: {0}")]
    NoBus(String),
    #[error("D-Bus: {0}")]
    Dbus(String),
    #[error("wayland: {0}")]
    Wayland(String),
    #[error(transparent)]
    Store(StoreError),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl From<locus_prompt::WaylandError> for SecretsError {
    fn from(err: locus_prompt::WaylandError) -> Self {
        Self::Wayland(err.0)
    }
}

impl SecretsError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "secrets_config",
            Self::Incompatible { .. } => "secrets_incompatible",
            Self::ServiceExists => "secrets_service_exists",
            Self::ServiceActivatable => "secrets_service_activatable",
            Self::NoBus(_) => "secrets_no_bus",
            Self::Dbus(_) => "dbus",
            Self::Wayland(_) => "wayland",
            Self::Store(_) => "secrets_store",
            Self::Io { .. } => "io",
        }
    }

    /// `3` asks the supervisor not to restart: a restart could not help.
    /// Every other error is `1`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Incompatible { .. }
            | Self::ServiceExists
            | Self::ServiceActivatable
            | Self::NoBus(_) => 3,
            _ => 1,
        }
    }

    pub(crate) fn dbus(err: impl fmt::Display) -> Self {
        Self::Dbus(err.to_string())
    }

    #[must_use]
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn codes_are_distinct_and_give_way_is_not_restarted() {
        let all = [
            SecretsError::Config(String::new()),
            SecretsError::Incompatible {
                client: 1,
                compositor: 2,
            },
            SecretsError::ServiceExists,
            SecretsError::ServiceActivatable,
            SecretsError::NoBus(String::new()),
            SecretsError::Dbus(String::new()),
            SecretsError::Wayland(String::new()),
            SecretsError::Store(StoreError::Exists(String::new())),
            SecretsError::io("", std::io::Error::other("x")),
        ];
        let codes: HashSet<_> = all.iter().map(SecretsError::code).collect();
        assert_eq!(codes.len(), all.len());
        let exits: Vec<_> = all.iter().map(SecretsError::exit_code).collect();
        assert_eq!(exits, [1, 3, 3, 3, 3, 1, 1, 1, 1]);
    }
}
