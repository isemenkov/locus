#[derive(Debug, thiserror::Error, PartialEq)]
pub enum AnimError {
    #[error("cubic-bezier({x1}, {y1}, {x2}, {y2}) needs finite values and x1, x2 in [0, 1]")]
    InvalidBezier { x1: f64, y1: f64, x2: f64, y2: f64 },
}

impl AnimError {
    /// Stable machine-readable identifier, safe to match on across versions.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidBezier { .. } => "invalid_bezier",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn codes_are_distinct_snake_case() {
        let all = [AnimError::InvalidBezier {
            x1: 0.0,
            y1: 0.0,
            x2: 0.0,
            y2: 0.0,
        }];
        for e in &all {
            match e {
                AnimError::InvalidBezier { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(AnimError::code).collect();
        assert_eq!(codes.len(), all.len());
        for code in codes {
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }
}
