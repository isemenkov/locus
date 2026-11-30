use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Non-empty, without whitespace or control characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScratchpadName(Arc<str>);

impl ScratchpadName {
    /// # Errors
    ///
    /// [`CoreError::InvalidScratchpadName`] if `name` is empty or contains
    /// whitespace or control characters.
    pub fn new(name: impl Into<Arc<str>>) -> Result<Self, CoreError> {
        let name = name.into();
        if !is_plain_name(&name) {
            return Err(CoreError::InvalidScratchpadName(name.to_string()));
        }
        Ok(Self(name))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Non-empty, without whitespace or control characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PresetName(Arc<str>);

impl PresetName {
    /// # Errors
    ///
    /// [`CoreError::InvalidPresetName`] if `name` is empty or contains
    /// whitespace or control characters.
    pub fn new(name: impl Into<Arc<str>>) -> Result<Self, CoreError> {
        let name = name.into();
        if !is_plain_name(&name) {
            return Err(CoreError::InvalidPresetName(name.to_string()));
        }
        Ok(Self(name))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Connector-style output name such as `DP-1`; non-empty.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OutputName(Arc<str>);

impl OutputName {
    /// # Errors
    ///
    /// [`CoreError::EmptyOutputName`] if `name` is empty.
    pub fn new(name: impl Into<Arc<str>>) -> Result<Self, CoreError> {
        let name = name.into();
        if name.is_empty() {
            return Err(CoreError::EmptyOutputName);
        }
        Ok(Self(name))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! name_impls {
    ($ty:ident) => {
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Borrow<str> for $ty {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $ty {
            type Error = CoreError;

            fn try_from(name: String) -> Result<Self, CoreError> {
                Self::new(name)
            }
        }

        impl From<$ty> for String {
            fn from(name: $ty) -> Self {
                name.0.to_string()
            }
        }
    };
}

name_impls!(ScratchpadName);
name_impls!(PresetName);
name_impls!(OutputName);

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn scratchpad_name_validation() {
        assert_eq!(ScratchpadName::new("term").unwrap().as_str(), "term");
        for bad in ["", "my term", "tab\there", "nl\n", "bell\u{7}"] {
            assert_eq!(
                ScratchpadName::new(bad),
                Err(CoreError::InvalidScratchpadName(bad.to_owned()))
            );
            let json = serde_json::to_string(bad).unwrap();
            assert!(
                serde_json::from_str::<ScratchpadName>(&json).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn preset_name_validation() {
        assert_eq!(PresetName::new("claude").unwrap().to_string(), "claude");
        assert_eq!(PresetName::new("dev").unwrap().as_str(), "dev");
        for bad in ["", "two words", "nl\n"] {
            assert_eq!(
                PresetName::new(bad),
                Err(CoreError::InvalidPresetName(bad.to_owned()))
            );
            let json = serde_json::to_string(bad).unwrap();
            assert!(
                serde_json::from_str::<PresetName>(&json).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn output_name_validation() {
        assert_eq!(OutputName::new("DP-1").unwrap().to_string(), "DP-1");
        assert_eq!(OutputName::new("DP-1").unwrap().as_str(), "DP-1");
        assert_eq!(OutputName::new(""), Err(CoreError::EmptyOutputName));
        assert!(serde_json::from_str::<OutputName>(r#""""#).is_err());
    }

    #[test]
    fn names_serialize_as_strings() {
        let name = ScratchpadName::new("term").unwrap();
        let json = serde_json::to_string(&name).unwrap();
        assert_eq!(json, r#""term""#);
        assert_eq!(serde_json::from_str::<ScratchpadName>(&json).unwrap(), name);
    }

    #[test]
    fn lookup_by_str() {
        let map = HashMap::from([(OutputName::new("DP-1").unwrap(), 1)]);
        assert_eq!(map.get("DP-1"), Some(&1));
    }
}
