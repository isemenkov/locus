#[derive(Debug, thiserror::Error, PartialEq)]
pub enum LayoutError {
    #[error("gap must be finite and >= 0, got {0}")]
    InvalidGap(f64),
}

impl LayoutError {
    /// Stable machine-readable identifier, safe to match on across versions.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidGap(_) => "invalid_gap",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_gap_code() {
        assert_eq!(LayoutError::InvalidGap(-1.0).code(), "invalid_gap");
    }

    #[test]
    fn codes_are_snake_case() {
        let all = [LayoutError::InvalidGap(-1.0)];
        for e in &all {
            match e {
                LayoutError::InvalidGap(_) => {}
            }
            let code = e.code();
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }
}
