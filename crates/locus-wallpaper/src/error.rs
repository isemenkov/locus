use std::fmt;

/// What ends `locus-wallpaper` with an error. A missing or broken image is
/// not here: it is logged and its output shows the colour. IPC failures
/// are logged and reconnected.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WallpaperError {
    #[error("the configuration is not a wallpaper hand-off: {0}")]
    Config(String),
    #[error(
        "locus-wallpaper speaks IPC protocol {client} but the compositor speaks {compositor}; \
         install the locus-wallpaper built with this compositor"
    )]
    Incompatible { client: u32, compositor: u32 },
    #[error("wayland: {0}")]
    Wayland(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl WallpaperError {
    /// Stable machine-readable identifier.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "wallpaper_config",
            Self::Incompatible { .. } => "wallpaper_incompatible",
            Self::Wayland(_) => "wayland",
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
            WallpaperError::Config(String::new()),
            WallpaperError::Incompatible {
                client: 1,
                compositor: 2,
            },
            WallpaperError::Wayland(String::new()),
            WallpaperError::io("", std::io::Error::other("x")),
        ];
        for e in &all {
            match e {
                WallpaperError::Config(_)
                | WallpaperError::Incompatible { .. }
                | WallpaperError::Wayland(_)
                | WallpaperError::Io { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(WallpaperError::code).collect();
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
