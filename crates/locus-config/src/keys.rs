use std::fmt;

use locus_core::Action;
use serde::{Deserialize, Serialize};

/// An X11 keysym, the type xkbcommon reports. Serialized as the raw `u32`.
pub type Key = xkeysym::Keysym;

bitflags::bitflags! {
    /// Modifier set of a [`Binding`]. Serialized as text, e.g.
    /// `"SUPER | SHIFT"`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct Modifiers: u8 {
        const SUPER = 1 << 0;
        const CTRL = 1 << 1;
        const ALT = 1 << 2;
        const SHIFT = 1 << 3;
    }
}

/// A key chord and the action it triggers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub mods: Modifiers,
    pub key: Key,
    pub action: Action,
}

impl Binding {
    #[must_use]
    pub fn new(mods: Modifiers, key: Key, action: Action) -> Self {
        Self { mods, key, action }
    }

    /// Identity used for duplicate detection and, from step 8, lookup:
    /// `SHIFT` lives in `mods`, so the keysym is folded to lower case and
    /// `SUPER+SHIFT+a` equals `SUPER+SHIFT+A`. The compositor must look up
    /// the pressed key the same way: every held modifier, and the key's
    /// unshifted (level 1) keysym folded to lower case, so `SUPER+SHIFT+1`
    /// matches although xkb reports `exclam`.
    #[must_use]
    pub fn chord(&self) -> (Modifiers, Key) {
        (self.mods, key_to_lower(self.key))
    }
}

/// Folds `key` to its lower-case keysym when it maps to an upper-case
/// character with a single-character lower case; any other key is returned
/// unchanged.
#[must_use]
pub fn key_to_lower(key: Key) -> Key {
    let Some(c) = key.key_char() else {
        return key;
    };
    if !c.is_uppercase() {
        return key;
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => Key::from_char(l),
        _ => key,
    }
}

/// A mouse wheel direction, after libinput's `natural_scroll`: the way
/// the content moves. A tilt wheel scrolls left and right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wheel {
    Up,
    Down,
    Left,
    Right,
}

/// A modifier set plus a wheel direction and the action one wheel step
/// triggers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WheelBinding {
    pub mods: Modifiers,
    pub wheel: Wheel,
    pub action: Action,
}

impl WheelBinding {
    #[must_use]
    pub fn new(mods: Modifiers, wheel: Wheel, action: Action) -> Self {
        Self {
            mods,
            wheel,
            action,
        }
    }

    /// Identity used for duplicate detection and lookup.
    #[must_use]
    pub fn chord(&self) -> (Modifiers, Wheel) {
        (self.mods, self.wheel)
    }
}

impl fmt::Display for WheelBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, _) in self.mods.iter_names() {
            write!(f, "{name}+")?;
        }
        write!(f, "Wheel{:?}", self.wheel)
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, _) in self.mods.iter_names() {
            write!(f, "{name}+")?;
        }
        match self.key.name() {
            Some(name) => f.write_str(name.strip_prefix("XK_").unwrap_or(name)),
            None => write!(f, "{:#x}", self.key.raw()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_lower_folds_letters_only() {
        assert_eq!(key_to_lower(Key::A), Key::a);
        assert_eq!(key_to_lower(Key::a), Key::a);
        assert_eq!(key_to_lower(Key::Agrave), Key::agrave);
        assert_eq!(key_to_lower(Key::Cyrillic_A), Key::Cyrillic_a);
        for key in [Key::Return, Key::_1, Key::grave, Key::F1, Key::space] {
            assert_eq!(key_to_lower(key), key, "{key:?}");
        }
    }

    #[test]
    fn chord_ignores_case() {
        let mods = Modifiers::SUPER | Modifiers::SHIFT;
        let upper = Binding::new(mods, Key::A, Action::Quit);
        let lower = Binding::new(mods, Key::a, Action::Close);
        assert_eq!(upper.chord(), lower.chord());
    }

    #[test]
    fn modifiers_text_round_trip() {
        let mods = Modifiers::SUPER | Modifiers::SHIFT;
        let json = serde_json::to_string(&mods).unwrap();
        assert_eq!(json, r#""SUPER | SHIFT""#);
        assert_eq!(serde_json::from_str::<Modifiers>(&json).unwrap(), mods);
        assert_eq!(
            serde_json::from_str::<Modifiers>(r#""""#).unwrap(),
            Modifiers::empty()
        );
        assert!(serde_json::from_str::<Modifiers>(r#""HYPER""#).is_err());
    }

    #[test]
    fn key_serializes_as_raw_keysym() {
        assert_eq!(serde_json::to_string(&Key::Return).unwrap(), "65293");
        assert_eq!(serde_json::from_str::<Key>("97").unwrap(), Key::a);
    }

    #[test]
    fn binding_display() {
        let b = Binding::new(
            Modifiers::SUPER | Modifiers::SHIFT,
            Key::Return,
            Action::Quit,
        );
        assert_eq!(b.to_string(), "SUPER+SHIFT+Return");
        assert_eq!(
            Binding::new(Modifiers::empty(), Key::new(0x1234_5678), Action::Quit).to_string(),
            "0x12345678"
        );
    }

    #[test]
    fn wheel_binding_display_and_wire_format() {
        let b = WheelBinding::new(Modifiers::SUPER, Wheel::Down, Action::FocusNext);
        assert_eq!(b.to_string(), "SUPER+WheelDown");
        assert_eq!(
            WheelBinding::new(Modifiers::empty(), Wheel::Left, Action::Quit).to_string(),
            "WheelLeft"
        );
        let json = serde_json::to_string(&b).unwrap();
        assert_eq!(
            json,
            r#"{"mods":"SUPER","wheel":"down","action":{"type":"focus_next"}}"#
        );
        assert_eq!(serde_json::from_str::<WheelBinding>(&json).unwrap(), b);
    }
}
