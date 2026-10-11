use std::fmt;

/// What ends `locus-bar` with an error. IPC failures are not here: they
/// are logged and reconnected.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BarError {
    #[error("the configuration is not a bar hand-off: {0}")]
    Config(String),
    #[error(
        "locus-bar speaks IPC protocol {bar} but the compositor speaks {compositor}; \
         install the locus-bar built with this compositor"
    )]
    Incompatible { bar: u32, compositor: u32 },
    #[error("wayland: {0}")]
    Wayland(String),
    #[error("no font of the stack {stack:?} is installed")]
    Font { stack: Vec<String> },
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl BarError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "bar_config",
            Self::Incompatible { .. } => "bar_incompatible",
            Self::Wayland(_) => "wayland",
            Self::Font { .. } => "font",
            Self::Io { .. } => "io",
        }
    }

    /// `3` asks the supervisor not to restart; every other error is `1`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Incompatible { .. } => 3,
            _ => 1,
        }
    }

    pub(crate) fn wayland(err: impl fmt::Display) -> Self {
        Self::Wayland(err.to_string())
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
            BarError::Config(String::new()),
            BarError::Incompatible {
                bar: 1,
                compositor: 2,
            },
            BarError::Wayland(String::new()),
            BarError::Font { stack: Vec::new() },
            BarError::io("", std::io::Error::other("x")),
        ];
        for e in &all {
            match e {
                BarError::Config(_)
                | BarError::Incompatible { .. }
                | BarError::Wayland(_)
                | BarError::Font { .. }
                | BarError::Io { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(BarError::code).collect();
        assert_eq!(codes.len(), all.len());
        assert!(
            codes
                .iter()
                .all(|c| c.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        );
        assert_eq!(all[1].exit_code(), 3);
        assert_eq!(all[0].exit_code(), 1);
    }
}
