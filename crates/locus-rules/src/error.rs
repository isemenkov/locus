use std::fmt;

use crate::RuleName;

#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    #[error("rule name {0:?} must be non-empty without control characters")]
    InvalidName(String),
    #[error("rule `{0}` is defined more than once")]
    DuplicateName(RuleName),
    #[error("rule `{rule}`: invalid regex {pattern:?}: {source}")]
    InvalidRegex {
        rule: RuleName,
        pattern: String,
        source: regex::Error,
    },
    #[error("rule `{rule}`: invalid glob {pattern:?}: {source}")]
    InvalidGlob {
        rule: RuleName,
        pattern: String,
        source: globset::Error,
    },
    #[error("rule `{rule}`: `all`/`any` must contain at least one matcher")]
    EmptyCombinator { rule: RuleName },
    #[error("rule `{rule}`: sets no effect")]
    NoEffects { rule: RuleName },
    #[error("rule `{rule}`: `scratchpad` cannot be combined with `workspace` or `output`")]
    ConflictingEffects { rule: RuleName },
    #[error("rule `{rule}`: needs at least one example that should match")]
    NoPositiveExample { rule: RuleName },
    #[error(
        "rule `{rule}`: example {index} {}",
        if *expected { "should match but does not" } else { "should not match but does" }
    )]
    ExampleMismatch {
        rule: RuleName,
        index: usize,
        expected: bool,
    },
    #[error("{count} rules exceed the limit of {}", u32::MAX)]
    TooManyRules { count: usize },
}

impl RuleError {
    /// Stable machine-readable identifier, safe to match on across versions.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidName(_) => "invalid_name",
            Self::DuplicateName(_) => "duplicate_name",
            Self::InvalidRegex { .. } => "invalid_regex",
            Self::InvalidGlob { .. } => "invalid_glob",
            Self::EmptyCombinator { .. } => "empty_combinator",
            Self::NoEffects { .. } => "no_effects",
            Self::ConflictingEffects { .. } => "conflicting_effects",
            Self::NoPositiveExample { .. } => "no_positive_example",
            Self::ExampleMismatch { .. } => "example_mismatch",
            Self::TooManyRules { .. } => "too_many_rules",
        }
    }
}

/// Every problem found by [`RuleSet::compile`](crate::RuleSet::compile), in
/// declaration order. Never empty.
#[derive(Debug)]
pub struct RuleErrors(pub(crate) Vec<RuleError>);

impl RuleErrors {
    #[must_use]
    pub fn errors(&self) -> &[RuleError] {
        &self.0
    }

    #[must_use]
    pub fn codes(&self) -> Vec<&'static str> {
        self.0.iter().map(RuleError::code).collect()
    }

    #[must_use]
    pub fn into_vec(self) -> Vec<RuleError> {
        self.0
    }
}

impl fmt::Display for RuleErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, e) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for RuleErrors {}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    #[allow(clippy::invalid_regex, reason = "needs a real regex::Error")]
    fn codes_are_distinct_snake_case() {
        let rule = RuleName::new("r").unwrap();
        let all = [
            RuleError::InvalidName(String::new()),
            RuleError::DuplicateName(rule.clone()),
            RuleError::InvalidRegex {
                rule: rule.clone(),
                pattern: "(".into(),
                source: regex::Regex::new("(").unwrap_err(),
            },
            RuleError::InvalidGlob {
                rule: rule.clone(),
                pattern: "[".into(),
                source: globset::Glob::new("[").unwrap_err(),
            },
            RuleError::EmptyCombinator { rule: rule.clone() },
            RuleError::NoEffects { rule: rule.clone() },
            RuleError::ConflictingEffects { rule: rule.clone() },
            RuleError::NoPositiveExample { rule: rule.clone() },
            RuleError::ExampleMismatch {
                rule,
                index: 0,
                expected: true,
            },
            RuleError::TooManyRules { count: 0 },
        ];
        for e in &all {
            match e {
                RuleError::InvalidName(_)
                | RuleError::DuplicateName(_)
                | RuleError::InvalidRegex { .. }
                | RuleError::InvalidGlob { .. }
                | RuleError::EmptyCombinator { .. }
                | RuleError::NoEffects { .. }
                | RuleError::ConflictingEffects { .. }
                | RuleError::NoPositiveExample { .. }
                | RuleError::ExampleMismatch { .. }
                | RuleError::TooManyRules { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(RuleError::code).collect();
        assert_eq!(codes.len(), all.len());
        for code in codes {
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }
}
