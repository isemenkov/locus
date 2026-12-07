use std::fmt;

/// What ends `locus-polkit` with an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PolkitError {
    #[error("the configuration is not a polkit hand-off: {0}")]
    Config(String),
    #[error(
        "locus-polkit speaks IPC protocol {client} but the compositor speaks {compositor}; \
         install the locus-polkit built with this compositor"
    )]
    Incompatible { client: u32, compositor: u32 },
    #[error(
        "another polkit authentication agent is already registered for this session; \
         Locus's agent stays off until the next session"
    )]
    AgentExists,
    #[error("no login session found for this process: {0}")]
    NoSession(String),
    #[error("polkit restarted; registering again")]
    AuthorityGone,
    #[error("D-Bus: {0}")]
    Dbus(String),
    #[error("wayland: {0}")]
    Wayland(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl From<locus_prompt::WaylandError> for PolkitError {
    fn from(err: locus_prompt::WaylandError) -> Self {
        Self::Wayland(err.0)
    }
}

impl PolkitError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "polkit_config",
            Self::Incompatible { .. } => "polkit_incompatible",
            Self::AgentExists => "polkit_agent_exists",
            Self::NoSession(_) => "polkit_no_session",
            Self::AuthorityGone => "polkit_authority_gone",
            Self::Dbus(_) => "dbus",
            Self::Wayland(_) => "wayland",
            Self::Io { .. } => "io",
        }
    }

    /// `3` asks the supervisor not to restart: a restart could not help.
    /// Every other error is `1`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Incompatible { .. } | Self::AgentExists | Self::NoSession(_) => 3,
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
    fn codes_are_distinct_snake_case() {
        let all = [
            PolkitError::Config(String::new()),
            PolkitError::Incompatible {
                client: 1,
                compositor: 2,
            },
            PolkitError::AgentExists,
            PolkitError::NoSession(String::new()),
            PolkitError::AuthorityGone,
            PolkitError::Dbus(String::new()),
            PolkitError::Wayland(String::new()),
            PolkitError::io("", std::io::Error::other("x")),
        ];
        for e in &all {
            match e {
                PolkitError::Config(_)
                | PolkitError::Incompatible { .. }
                | PolkitError::AgentExists
                | PolkitError::NoSession(_)
                | PolkitError::AuthorityGone
                | PolkitError::Dbus(_)
                | PolkitError::Wayland(_)
                | PolkitError::Io { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(PolkitError::code).collect();
        assert_eq!(codes.len(), all.len());
        assert!(
            codes
                .iter()
                .all(|c| c.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        );
        let restart: Vec<_> = all.iter().map(PolkitError::exit_code).collect();
        assert_eq!(restart, [1, 3, 3, 3, 1, 1, 1, 1]);
    }
}
