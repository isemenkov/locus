use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Easing;

/// Global animation settings. Disabled means duration zero on the same code
/// path: animations still exist but land on their target immediately.
///
/// In config, `duration` is written as integer milliseconds under
/// `duration_ms`; missing fields take their defaults. Range checks belong to
/// config validation, not to this type.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationConfig {
    pub enabled: bool,
    #[serde(rename = "duration_ms", with = "millis")]
    pub duration: Duration,
    pub curve: Easing,
}

impl AnimationConfig {
    /// `duration` when enabled, otherwise zero.
    #[must_use]
    pub fn effective_duration(&self) -> Duration {
        if self.enabled {
            self.duration
        } else {
            Duration::ZERO
        }
    }
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration: Duration::from_millis(150),
            curve: Easing::EaseOutCubic,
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
    use crate::CubicBezier;

    #[test]
    fn round_trips_as_milliseconds() {
        let json = r#"{"enabled":true,"duration_ms":150,"curve":"ease_out_cubic"}"#;
        let config: AnimationConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config, AnimationConfig::default());
        assert_eq!(serde_json::to_string(&config).unwrap(), json);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let config: AnimationConfig = serde_json::from_str(r#"{"duration_ms":200}"#).unwrap();
        assert_eq!(
            config,
            AnimationConfig {
                duration: Duration::from_millis(200),
                ..AnimationConfig::default()
            }
        );
        let config: AnimationConfig =
            serde_json::from_str(r#"{"curve":{"cubic_bezier":[0.25,0.1,0.25,1.0]}}"#).unwrap();
        assert_eq!(config.curve, Easing::CubicBezier(CubicBezier::EASE));
        assert_eq!(
            serde_json::from_str::<AnimationConfig>("{}").unwrap(),
            AnimationConfig::default()
        );
    }

    #[test]
    fn disabled_means_zero_duration() {
        let config = AnimationConfig {
            enabled: false,
            ..AnimationConfig::default()
        };
        assert_eq!(config.effective_duration(), Duration::ZERO);
        assert_eq!(
            AnimationConfig::default().effective_duration(),
            Duration::from_millis(150)
        );
    }
}
