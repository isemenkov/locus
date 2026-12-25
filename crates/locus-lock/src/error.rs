/// What ends `locus-lock` with an error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LockError {
    #[error("the configuration is not a lock screen hand-off: {0}")]
    Config(String),
    #[error(
        "locus-lock speaks IPC protocol {client} but the compositor speaks {compositor}; \
         install the locus-lock built with this compositor"
    )]
    Incompatible { client: u32, compositor: u32 },
    #[error("uid {0} has no user name, so there is no password to check")]
    NoUser(u32),
    #[error("PAM service {service:?} cannot be used: {reason}")]
    Pam { service: String, reason: String },
    #[error("the password check does not start, so the screen was not locked")]
    NoCheck,
    #[error("the compositor refused the lock: another screen locker holds it")]
    Refused,
    #[error("wayland: {0}")]
    Wayland(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl From<locus_prompt::WaylandError> for LockError {
    fn from(err: locus_prompt::WaylandError) -> Self {
        Self::Wayland(err.0)
    }
}

impl LockError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "lock_config",
            Self::Incompatible { .. } => "lock_incompatible",
            Self::NoUser(_) => "lock_no_user",
            Self::Pam { .. } => "lock_pam",
            Self::NoCheck => "lock_no_check",
            Self::Refused => "lock_refused",
            Self::Wayland(_) => "wayland",
            Self::Io { .. } => "io",
        }
    }

    /// `3` for another IPC protocol, as every first-party client; else `1`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Incompatible { .. } => 3,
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
    fn codes_are_distinct_and_only_another_protocol_exits_3() {
        let all = [
            LockError::Config(String::new()),
            LockError::Incompatible {
                client: 1,
                compositor: 2,
            },
            LockError::NoUser(1),
            LockError::Pam {
                service: String::new(),
                reason: String::new(),
            },
            LockError::NoCheck,
            LockError::Refused,
            LockError::Wayland(String::new()),
            LockError::io("", std::io::Error::other("x")),
        ];
        let codes: HashSet<_> = all.iter().map(LockError::code).collect();
        assert_eq!(codes.len(), all.len());
        let exits: Vec<_> = all.iter().map(LockError::exit_code).collect();
        assert_eq!(exits, [1, 3, 1, 1, 1, 1, 1, 1]);
    }
}
