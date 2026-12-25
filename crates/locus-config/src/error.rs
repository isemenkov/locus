use std::fmt;
use std::num::NonZeroU8;
use std::panic::Location;

use locus_core::{CoreError, PresetName, ScratchpadName, WorkspaceNumber};

use crate::ColorError;
use crate::layout::LayoutError;
use crate::rules::RuleError;

/// One problem found by [`Config::validate`](crate::Config::validate), with
/// the builder call it came from when known.
#[derive(Debug)]
pub struct ConfigError {
    kind: ConfigErrorKind,
    location: Option<&'static Location<'static>>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigErrorKind {
    #[error(transparent)]
    Core(CoreError),
    #[error(transparent)]
    Layout(LayoutError),
    #[error(transparent)]
    Rule(RuleError),
    #[error(transparent)]
    Color(ColorError),
    #[error("at least one workspace is required")]
    NoWorkspaces,
    #[error("workspace numbers start at 1, got 0")]
    InvalidWorkspaceNumber,
    #[error("a fixed width must be at least 1 px")]
    InvalidWidth,
    #[error("{context}: command has an empty program")]
    EmptyCommand { context: String },
    #[error(
        "binding {index} `{binding}` repeats binding {first}{}",
        first_location.map_or_default(|l| format!(" (first bound at {l})"))
    )]
    DuplicateBinding {
        binding: String,
        index: usize,
        first: usize,
        first_location: Option<&'static Location<'static>>,
    },
    #[error(
        "wheel binding {index} `{binding}` repeats wheel binding {first}{}",
        first_location.map_or_default(|l| format!(" (first bound at {l})"))
    )]
    DuplicateWheelBinding {
        binding: String,
        index: usize,
        first: usize,
        first_location: Option<&'static Location<'static>>,
    },
    #[error("scratchpad `{name}` is defined more than once")]
    DuplicateScratchpad { name: ScratchpadName },
    #[error("{context} names scratchpad `{name}`, which is not defined")]
    UndefinedScratchpad {
        name: ScratchpadName,
        context: String,
    },
    #[error("scratchpad `{name}` can never get a window: no rule assigns windows to it")]
    UnclaimedScratchpad { name: ScratchpadName },
    #[error("preset `{name}` is defined more than once")]
    DuplicatePreset { name: PresetName },
    #[error("preset `{name}` has no apps")]
    EmptyPreset { name: PresetName },
    #[error("preset `{preset}` app {app}: no `app_id` or `when` says which window is its own")]
    PresetAppWithoutMatcher { preset: PresetName, app: usize },
    #[error("{context} names preset `{name}`, which is not defined")]
    UndefinedPreset { name: PresetName, context: String },
    #[error("preset timeout {ms} ms must be between 1 and {} ms", crate::validate::MAX_PRESET_TIMEOUT.as_millis())]
    PresetTimeout { ms: u128 },
    #[error("{context} names workspace {number}, but only {count} are configured")]
    WorkspaceOutOfRange {
        number: WorkspaceNumber,
        count: NonZeroU8,
        context: String,
    },
    #[error("{context} has scale {value}; expected {expected}")]
    InvalidScale {
        context: String,
        value: f64,
        expected: String,
    },
    #[error("workspace {number} is defined more than once")]
    DuplicateWorkspaceDef { number: WorkspaceNumber },
    #[error("animation duration {ms} ms exceeds the limit of {} ms", crate::validate::MAX_ANIMATION.as_millis())]
    AnimationDuration { ms: u128 },
    #[error("scratchpad timeout {ms} ms must be between 1 and {} ms", crate::validate::MAX_SCRATCHPAD_TIMEOUT.as_millis())]
    ScratchpadTimeout { ms: u128 },
    #[error("`{field}` must be finite and >= 0, got {value}")]
    InvalidAppearance { field: &'static str, value: f64 },
    #[error("bar height must be at least 1 px")]
    BarHeight,
    #[error("the bar is enabled but its font stack is empty")]
    EmptyFontStack,
    #[error("`bar.{field}` must be {expected}, got {value}")]
    InvalidBarStyle {
        field: String,
        value: f64,
        expected: &'static str,
    },
    #[error("bar widget {widget}: `{field}` is {value}; expected {expected}")]
    InvalidWidget {
        widget: String,
        field: String,
        value: String,
        expected: String,
    },
    #[error("output {output}: `{field}` is {value}; expected {expected}")]
    InvalidOutput {
        output: String,
        field: &'static str,
        value: String,
        expected: String,
    },
    #[error("input: `{field}` is {value}; expected {expected}")]
    InvalidInput {
        field: &'static str,
        value: f64,
        expected: &'static str,
    },
    #[error("{context}: path {path:?} must be {expected}")]
    InvalidWallpaper {
        context: String,
        path: String,
        expected: &'static str,
    },
    #[error("polkit: `{field}` is {value}; expected {expected}")]
    InvalidPolkit {
        field: &'static str,
        value: String,
        expected: &'static str,
    },
    #[error(
        "backdrop: `toggle` is {key}, which the password field uses; expected a key that types nothing, such as F2"
    )]
    BackdropKey { key: String },
}

impl ConfigErrorKind {
    /// Stable machine-readable identifier, safe to match on across versions.
    /// Wrapped errors keep the code of the error they wrap.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Core(e) => e.code(),
            Self::Layout(e) => e.code(),
            Self::Rule(e) => e.code(),
            Self::Color(_) => "invalid_color",
            Self::NoWorkspaces => "no_workspaces",
            Self::InvalidWorkspaceNumber => "invalid_workspace_number",
            Self::InvalidWidth => "invalid_width",
            Self::EmptyCommand { .. } => "empty_command",
            Self::DuplicateBinding { .. } => "duplicate_binding",
            Self::DuplicateWheelBinding { .. } => "duplicate_wheel_binding",
            Self::DuplicateScratchpad { .. } => "duplicate_scratchpad",
            Self::UndefinedScratchpad { .. } => "undefined_scratchpad",
            Self::UnclaimedScratchpad { .. } => "unclaimed_scratchpad",
            Self::DuplicatePreset { .. } => "duplicate_preset",
            Self::EmptyPreset { .. } => "empty_preset",
            Self::PresetAppWithoutMatcher { .. } => "preset_app_without_matcher",
            Self::UndefinedPreset { .. } => "undefined_preset",
            Self::PresetTimeout { .. } => "preset_timeout",
            Self::WorkspaceOutOfRange { .. } => "workspace_out_of_range",
            Self::InvalidScale { .. } => "invalid_scale",
            Self::DuplicateWorkspaceDef { .. } => "duplicate_workspace_def",
            Self::AnimationDuration { .. } => "animation_duration",
            Self::ScratchpadTimeout { .. } => "scratchpad_timeout",
            Self::InvalidAppearance { .. } => "invalid_appearance",
            Self::BarHeight => "bar_height",
            Self::EmptyFontStack => "empty_font_stack",
            Self::InvalidBarStyle { .. } => "bar_style",
            Self::InvalidWidget { .. } => "bar_widget",
            Self::InvalidOutput { .. } => "output",
            Self::InvalidInput { .. } => "input",
            Self::InvalidWallpaper { .. } => "wallpaper",
            Self::InvalidPolkit { .. } => "polkit",
            Self::BackdropKey { .. } => "backdrop_key",
        }
    }
}

impl ConfigError {
    #[must_use]
    pub fn new(kind: ConfigErrorKind, location: Option<&'static Location<'static>>) -> Self {
        Self { kind, location }
    }

    #[must_use]
    pub fn kind(&self) -> &ConfigErrorKind {
        &self.kind
    }

    #[must_use]
    pub fn code(&self) -> &'static str {
        self.kind.code()
    }

    /// The builder call this error is about, if it came from one.
    #[must_use]
    pub fn location(&self) -> Option<&'static Location<'static>> {
        self.location
    }
}

/// `error[code]: message`, then `  --> file:line:col` when located.
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code(), self.kind)?;
        if let Some(l) = self.location {
            write!(f, "\n  --> {l}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.kind.source()
    }
}

/// Every problem [`Config::validate`](crate::Config::validate) found, in
/// check order. Never empty.
#[derive(Debug)]
pub struct ConfigErrors(pub(crate) Vec<ConfigError>);

impl ConfigErrors {
    #[must_use]
    pub fn errors(&self) -> &[ConfigError] {
        &self.0
    }

    #[must_use]
    pub fn codes(&self) -> Vec<&'static str> {
        self.0.iter().map(ConfigError::code).collect()
    }

    #[must_use]
    pub fn into_vec(self) -> Vec<ConfigError> {
        self.0
    }
}

impl fmt::Display for ConfigErrors {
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

impl std::error::Error for ConfigErrors {}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    #[expect(clippy::too_many_lines, reason = "one entry per error kind")]
    fn codes_are_distinct_snake_case() {
        let name = ScratchpadName::new("p").unwrap();
        let preset = PresetName::new("p").unwrap();
        let number = WorkspaceNumber::new(1).unwrap();
        let all = [
            ConfigErrorKind::Core(CoreError::InvalidScratchpadName(String::new())),
            ConfigErrorKind::Layout(LayoutError::InvalidGap(-1.0)),
            ConfigErrorKind::Rule(RuleError::InvalidName(String::new())),
            ConfigErrorKind::Color(ColorError(String::new())),
            ConfigErrorKind::NoWorkspaces,
            ConfigErrorKind::InvalidWorkspaceNumber,
            ConfigErrorKind::InvalidWidth,
            ConfigErrorKind::EmptyCommand {
                context: String::new(),
            },
            ConfigErrorKind::DuplicateBinding {
                binding: String::new(),
                index: 1,
                first: 0,
                first_location: None,
            },
            ConfigErrorKind::DuplicateWheelBinding {
                binding: String::new(),
                index: 1,
                first: 0,
                first_location: None,
            },
            ConfigErrorKind::DuplicateScratchpad { name: name.clone() },
            ConfigErrorKind::UndefinedScratchpad {
                name: name.clone(),
                context: String::new(),
            },
            ConfigErrorKind::UnclaimedScratchpad { name },
            ConfigErrorKind::DuplicatePreset {
                name: preset.clone(),
            },
            ConfigErrorKind::EmptyPreset {
                name: preset.clone(),
            },
            ConfigErrorKind::PresetAppWithoutMatcher {
                preset: preset.clone(),
                app: 1,
            },
            ConfigErrorKind::UndefinedPreset {
                name: preset,
                context: String::new(),
            },
            ConfigErrorKind::PresetTimeout { ms: 0 },
            ConfigErrorKind::WorkspaceOutOfRange {
                number,
                count: NonZeroU8::MIN,
                context: String::new(),
            },
            ConfigErrorKind::InvalidScale {
                context: String::new(),
                value: 0.0,
                expected: String::new(),
            },
            ConfigErrorKind::DuplicateWorkspaceDef { number },
            ConfigErrorKind::AnimationDuration { ms: 0 },
            ConfigErrorKind::ScratchpadTimeout { ms: 0 },
            ConfigErrorKind::InvalidAppearance {
                field: "",
                value: 0.0,
            },
            ConfigErrorKind::BarHeight,
            ConfigErrorKind::EmptyFontStack,
            ConfigErrorKind::InvalidBarStyle {
                field: String::new(),
                value: 0.0,
                expected: "",
            },
            ConfigErrorKind::InvalidWidget {
                widget: String::new(),
                field: String::new(),
                value: String::new(),
                expected: String::new(),
            },
            ConfigErrorKind::InvalidOutput {
                output: String::new(),
                field: "",
                value: String::new(),
                expected: String::new(),
            },
            ConfigErrorKind::InvalidInput {
                field: "",
                value: 0.0,
                expected: "",
            },
            ConfigErrorKind::InvalidWallpaper {
                context: String::new(),
                path: String::new(),
                expected: "",
            },
            ConfigErrorKind::InvalidPolkit {
                field: "",
                value: String::new(),
                expected: "",
            },
            ConfigErrorKind::BackdropKey { key: String::new() },
        ];
        for e in &all {
            match e {
                ConfigErrorKind::Core(_)
                | ConfigErrorKind::Layout(_)
                | ConfigErrorKind::Rule(_)
                | ConfigErrorKind::Color(_)
                | ConfigErrorKind::NoWorkspaces
                | ConfigErrorKind::InvalidWorkspaceNumber
                | ConfigErrorKind::InvalidWidth
                | ConfigErrorKind::EmptyCommand { .. }
                | ConfigErrorKind::DuplicateBinding { .. }
                | ConfigErrorKind::DuplicateWheelBinding { .. }
                | ConfigErrorKind::DuplicateScratchpad { .. }
                | ConfigErrorKind::UndefinedScratchpad { .. }
                | ConfigErrorKind::UnclaimedScratchpad { .. }
                | ConfigErrorKind::DuplicatePreset { .. }
                | ConfigErrorKind::EmptyPreset { .. }
                | ConfigErrorKind::PresetAppWithoutMatcher { .. }
                | ConfigErrorKind::UndefinedPreset { .. }
                | ConfigErrorKind::PresetTimeout { .. }
                | ConfigErrorKind::WorkspaceOutOfRange { .. }
                | ConfigErrorKind::InvalidScale { .. }
                | ConfigErrorKind::DuplicateWorkspaceDef { .. }
                | ConfigErrorKind::AnimationDuration { .. }
                | ConfigErrorKind::ScratchpadTimeout { .. }
                | ConfigErrorKind::InvalidAppearance { .. }
                | ConfigErrorKind::BarHeight
                | ConfigErrorKind::EmptyFontStack
                | ConfigErrorKind::InvalidBarStyle { .. }
                | ConfigErrorKind::InvalidWidget { .. }
                | ConfigErrorKind::InvalidOutput { .. }
                | ConfigErrorKind::InvalidInput { .. }
                | ConfigErrorKind::InvalidWallpaper { .. }
                | ConfigErrorKind::InvalidPolkit { .. }
                | ConfigErrorKind::BackdropKey { .. } => {}
            }
        }
        let codes: HashSet<_> = all.iter().map(ConfigErrorKind::code).collect();
        assert_eq!(codes.len(), all.len());
        for code in codes {
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }

    #[test]
    fn renders_like_a_compiler() {
        let at = Location::caller();
        let e = ConfigError::new(ConfigErrorKind::BarHeight, Some(at));
        assert_eq!(
            e.to_string(),
            format!("error[bar_height]: bar height must be at least 1 px\n  --> {at}")
        );
        let errors = ConfigErrors(vec![
            e,
            ConfigError::new(ConfigErrorKind::EmptyFontStack, None),
        ]);
        assert_eq!(errors.to_string().lines().count(), 3);
    }
}
