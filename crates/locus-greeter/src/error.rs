/// What ends `locus-greeter` with an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GreeterError {
    #[error("the configuration is not a greeter hand-off: {0}")]
    Config(String),
    #[error(
        "locus-greeter speaks IPC protocol {client} but the compositor speaks {compositor}; \
         install the locus-greeter built with this compositor"
    )]
    Incompatible { client: u32, compositor: u32 },
    #[error("GREETD_SOCK is not set; the login screen runs only under greetd")]
    NoGreetd,
    #[error(
        "no user account can log in: none has a login shell and a uid in the range of /etc/login.defs"
    )]
    NoUsers,
    #[error(
        "the session launcher {0:?} has characters a shell could interpret; \
         install Locus under a path of letters, digits and /._-"
    )]
    SessionPath(String),
    #[error("greetd closed the connection")]
    GreetdGone,
    #[error("wayland: {0}")]
    Wayland(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl From<locus_prompt::WaylandError> for GreeterError {
    fn from(err: locus_prompt::WaylandError) -> Self {
        Self::Wayland(err.0)
    }
}

impl GreeterError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "greeter_config",
            Self::Incompatible { .. } => "greeter_incompatible",
            Self::NoGreetd => "greeter_no_greetd",
            Self::NoUsers => "greeter_no_users",
            Self::SessionPath(_) => "greeter_session_path",
            Self::GreetdGone => "greeter_greetd_gone",
            Self::Wayland(_) => "wayland",
            Self::Io { .. } => "io",
        }
    }

    /// `3` tells the compositor that a restart could not help, so it ends
    /// the login screen. Every other error is `1`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Incompatible { .. } | Self::NoGreetd | Self::NoUsers | Self::SessionPath(_) => 3,
            _ => 1,
        }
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
    fn codes_are_distinct_and_only_hopeless_errors_exit_3() {
        let all = [
            GreeterError::Config(String::new()),
            GreeterError::Incompatible {
                client: 1,
                compositor: 2,
            },
            GreeterError::NoGreetd,
            GreeterError::NoUsers,
            GreeterError::SessionPath(String::new()),
            GreeterError::GreetdGone,
            GreeterError::Wayland(String::new()),
            GreeterError::io("", std::io::Error::other("x")),
        ];
        let codes: HashSet<_> = all.iter().map(GreeterError::code).collect();
        assert_eq!(codes.len(), all.len());
        let exits: Vec<_> = all.iter().map(GreeterError::exit_code).collect();
        assert_eq!(exits, [1, 3, 3, 3, 3, 1, 1, 1]);
    }
}
