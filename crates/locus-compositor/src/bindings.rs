use std::collections::HashMap;

use locus_config::{Binding, Key, Modifiers, Wheel, WheelBinding, key_to_lower};
use locus_core::Action;

/// The configured bindings, keyed the way [`Binding::chord`] and
/// [`WheelBinding::chord`] define a binding's identity.
#[derive(Debug, Default)]
pub(crate) struct Keymap {
    chords: HashMap<(Modifiers, Key), Action>,
    wheels: HashMap<(Modifiers, Wheel), Action>,
}

impl Keymap {
    pub(crate) fn new(bindings: &[Binding], wheels: &[WheelBinding]) -> Self {
        Self {
            chords: bindings
                .iter()
                .map(|binding| (binding.chord(), binding.action.clone()))
                .collect(),
            wheels: wheels
                .iter()
                .map(|binding| (binding.chord(), binding.action.clone()))
                .collect(),
        }
    }

    pub(crate) fn lookup_wheel(&self, mods: Modifiers, wheel: Wheel) -> Option<&Action> {
        self.wheels.get(&(mods, wheel))
    }

    /// `mods` are every held modifier; `level1` is the key's unshifted
    /// keysym in the active layout.
    pub(crate) fn lookup(&self, mods: Modifiers, level1: Key) -> Option<&Action> {
        self.chords.get(&(mods, key_to_lower(level1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_folds_case_like_chord() {
        let keymap = Keymap::new(
            &[
                Binding::new(Modifiers::SUPER | Modifiers::SHIFT, Key::A, Action::Quit),
                Binding::new(Modifiers::SUPER, Key::_1, Action::Close),
            ],
            &[],
        );
        let shifted = Modifiers::SUPER | Modifiers::SHIFT;
        assert_eq!(keymap.lookup(shifted, Key::a), Some(&Action::Quit));
        assert_eq!(keymap.lookup(shifted, Key::A), Some(&Action::Quit));
        assert_eq!(
            keymap.lookup(Modifiers::SUPER, Key::_1),
            Some(&Action::Close)
        );
        assert_eq!(keymap.lookup(shifted, Key::_1), None);
        assert_eq!(keymap.lookup(Modifiers::SUPER, Key::a), None);
    }

    #[test]
    fn wheel_lookup_needs_exact_mods() {
        let keymap = Keymap::new(
            &[Binding::new(Modifiers::SUPER, Key::l, Action::Close)],
            &[WheelBinding::new(
                Modifiers::SUPER,
                Wheel::Down,
                Action::FocusNext,
            )],
        );
        assert_eq!(
            keymap.lookup_wheel(Modifiers::SUPER, Wheel::Down),
            Some(&Action::FocusNext)
        );
        assert_eq!(keymap.lookup_wheel(Modifiers::SUPER, Wheel::Up), None);
        assert_eq!(
            keymap.lookup_wheel(Modifiers::SUPER | Modifiers::SHIFT, Wheel::Down),
            None
        );
        assert_eq!(keymap.lookup_wheel(Modifiers::empty(), Wheel::Down), None);
    }
}
