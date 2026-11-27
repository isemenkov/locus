#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CoreError {
    #[error("proportion must be finite and in (0, 1], got {0}")]
    InvalidProportion(f32),
    #[error("scratchpad name {0:?} must be non-empty without whitespace or control characters")]
    InvalidScratchpadName(String),
    #[error("preset name {0:?} must be non-empty without whitespace or control characters")]
    InvalidPresetName(String),
    #[error("output name must be non-empty")]
    EmptyOutputName,
    #[error("command must have at least a program")]
    EmptyCommand,
    #[error("id space exhausted")]
    IdsExhausted,
}

impl CoreError {
    /// Stable machine-readable identifier, safe to match on across versions.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidProportion(_) => "invalid_proportion",
            Self::InvalidScratchpadName(_) => "invalid_scratchpad_name",
            Self::InvalidPresetName(_) => "invalid_preset_name",
            Self::EmptyOutputName => "empty_output_name",
            Self::EmptyCommand => "empty_command",
            Self::IdsExhausted => "ids_exhausted",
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
            CoreError::InvalidProportion(0.0),
            CoreError::InvalidScratchpadName(String::new()),
            CoreError::InvalidPresetName(String::new()),
            CoreError::EmptyOutputName,
            CoreError::EmptyCommand,
            CoreError::IdsExhausted,
        ];
        for e in &all {
            match e {
                CoreError::InvalidProportion(_)
                | CoreError::InvalidScratchpadName(_)
                | CoreError::InvalidPresetName(_)
                | CoreError::EmptyOutputName
                | CoreError::EmptyCommand
                | CoreError::IdsExhausted => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(CoreError::code).collect();
        assert_eq!(codes.len(), all.len());
        for code in codes {
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }
}
