use std::num::NonZeroU8;
use std::time::Duration;

use locus_anim::AnimationConfig;
use locus_core::{ColumnWidth, Command, LayoutKind, OutputName, ScratchpadName};
use locus_layout::LayoutStyle;
use serde::{Deserialize, Serialize};

/// Window-management settings. Plain data: `locus-config` builds and
/// validates it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WmConfig {
    /// Workspaces per output, numbered from 1.
    pub workspaces: NonZeroU8,
    pub default_layout: LayoutKind,
    /// Width of a new column unless a rule sets one.
    pub default_width: ColumnWidth,
    /// Whether a new window takes focus unless a rule says otherwise.
    pub focus_new: bool,
    pub style: LayoutStyle,
    pub animation: AnimationConfig,
    /// One window each; on a duplicate name the first definition wins.
    pub scratchpads: Vec<ScratchpadDef>,
    /// How long a spawned scratchpad waits for its window before it counts
    /// as closed again. Written as `scratchpad_timeout_ms`.
    #[serde(rename = "scratchpad_timeout_ms", with = "millis")]
    pub scratchpad_timeout: Duration,
    /// Logical pixels of border around every window. Tiles and scratchpads
    /// keep their rect as the frame and are configured to the content
    /// inside it; dialogs keep their client size and get the frame around
    /// it. Copied from `appearance.border.width` by config validation, so
    /// it is not written in the `wm` section.
    #[serde(skip)]
    pub border_width: f64,
}

/// A named drop-down window, spawned by `command` on first toggle and
/// claimed by the first window a rule assigns to `name`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScratchpadDef {
    pub name: ScratchpadName,
    pub command: Command,
    /// Pinned to this output while it is connected; `None` shows on the
    /// focused output.
    #[serde(default)]
    pub output: Option<OutputName>,
    /// Shown by the bar instead of the name's first letter; wins over
    /// `label`.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

impl Default for WmConfig {
    fn default() -> Self {
        Self {
            workspaces: NonZeroU8::new(9).unwrap_or(NonZeroU8::MIN),
            default_layout: LayoutKind::default(),
            default_width: ColumnWidth::FULL,
            focus_new: true,
            style: LayoutStyle::default(),
            animation: AnimationConfig::default(),
            scratchpads: Vec::new(),
            scratchpad_timeout: Duration::from_secs(10),
            border_width: 0.0,
        }
    }
}

mod millis {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        u64::deserialize(d).map(Duration::from_millis)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn scratchpad_fields_deserialize() {
        let config: WmConfig = serde_json::from_str(
            r#"{"scratchpads":[{"name":"term","command":["foot"]}],"scratchpad_timeout_ms":2500}"#,
        )
        .unwrap();
        assert_eq!(config.scratchpad_timeout, Duration::from_millis(2500));
        assert_eq!(
            config.scratchpads,
            [ScratchpadDef {
                name: ScratchpadName::new("term").unwrap(),
                command: Command::new(["foot"]).unwrap(),
                output: None,
                icon: None,
                label: None,
            }]
        );
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<WmConfig>(&json).unwrap(), config);
    }
}
