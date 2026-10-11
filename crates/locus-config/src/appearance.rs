use std::fmt;

use serde::{Deserialize, Serialize};

/// Window decoration settings. Gaps live in
/// [`LayoutStyle`](crate::layout::LayoutStyle).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub border: Border,
    /// Logical pixels; `0` draws square corners.
    pub corner_radius: f64,
    /// Drawn where no window covers the output.
    pub background: Color,
    /// Dims everything below the lowest dialog on an output; alpha `0`
    /// disables it.
    pub scrim: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Border {
    /// Logical pixels; `0` draws no border.
    pub width: f64,
    pub active: Color,
    pub inactive: Color,
    pub urgent: Color,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            border: Border::default(),
            corner_radius: 8.0,
            background: Color::rgb(0x1a, 0x1b, 0x26),
            scrim: Color::rgba(0, 0, 0, 0x66),
        }
    }
}

impl Default for Border {
    fn default() -> Self {
        Self {
            width: 2.0,
            active: Color::rgb(0x7a, 0xa2, 0xf7),
            inactive: Color::rgb(0x3b, 0x42, 0x61),
            urgent: Color::rgb(0xf7, 0x76, 0x8e),
        }
    }
}

/// Straight-alpha RGBA. Serialized as `"#rrggbb"` when opaque, else
/// `"#rrggbbaa"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("colour {0:?} must be `#rrggbb` or `#rrggbbaa`")]
pub struct ColorError(pub String);

impl Color {
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 0xff)
    }

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#rrggbb` or `#rrggbbaa`, digits in either case.
    ///
    /// # Errors
    ///
    /// [`ColorError`] for any other form.
    pub fn hex(s: &str) -> Result<Self, ColorError> {
        let err = || ColorError(s.to_owned());
        let digits = s.strip_prefix('#').ok_or_else(err)?;
        if !(digits.len() == 6 || digits.len() == 8)
            || !digits.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(err());
        }
        let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| err());
        let a = if digits.len() == 8 { byte(6)? } else { 0xff };
        Ok(Self::rgba(byte(0)?, byte(2)?, byte(4)?, a))
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 0xff {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

impl TryFrom<String> for Color {
    type Error = ColorError;

    fn try_from(s: String) -> Result<Self, ColorError> {
        Self::hex(&s)
    }
}

impl From<Color> for String {
    fn from(c: Color) -> Self {
        c.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses_both_forms() {
        assert_eq!(Color::hex("#7aA2f7").unwrap(), Color::rgb(0x7a, 0xa2, 0xf7));
        assert_eq!(Color::hex("#00000080").unwrap(), Color::rgba(0, 0, 0, 0x80));
    }

    #[test]
    fn hex_rejects_other_forms() {
        for bad in [
            "7aa2f7", "#7aa2f", "#7aa2f7f", "#gggggg", "#+1+2+3", "#ééé", "",
        ] {
            assert_eq!(Color::hex(bad), Err(ColorError(bad.to_owned())), "{bad}");
        }
    }

    #[test]
    fn display_round_trips() {
        for c in [Color::rgb(1, 2, 3), Color::rgba(0xff, 0, 0x10, 0)] {
            assert_eq!(Color::hex(&c.to_string()).unwrap(), c);
        }
        assert_eq!(Color::rgb(1, 2, 3).to_string(), "#010203");
        assert_eq!(
            serde_json::to_string(&Color::rgba(1, 2, 3, 4)).unwrap(),
            r##""#01020304""##
        );
        assert!(serde_json::from_str::<Color>(r#""red""#).is_err());
    }
}
