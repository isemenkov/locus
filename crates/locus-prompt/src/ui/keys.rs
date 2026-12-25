//! Key presses to prompt keys. Combinations with Alt or Super do nothing
//! (they reach the prompt only while compositor bindings are held back);
//! Ctrl only clears the line with `Ctrl+U`.

use locus_config::{BackdropHandoff, key_to_lower};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

/// A key press a prompt understands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Text(String),
    Backspace,
    ClearLine,
    Submit,
    Cancel,
    /// Tab.
    Next,
    /// Shift+Tab.
    Prev,
}

/// Whether the press switches the backdrop. It then types nothing.
#[must_use]
pub fn is_toggle(backdrop: &BackdropHandoff, keysym: Keysym, modifiers: Modifiers) -> bool {
    let mut held = locus_config::Modifiers::empty();
    held.set(locus_config::Modifiers::SUPER, modifiers.logo);
    held.set(locus_config::Modifiers::CTRL, modifiers.ctrl);
    held.set(locus_config::Modifiers::ALT, modifiers.alt);
    held.set(locus_config::Modifiers::SHIFT, modifiers.shift);
    let pressed = key_to_lower(locus_config::Key::new(keysym.raw()));
    held == backdrop.mods && pressed == key_to_lower(backdrop.key)
}

#[must_use]
pub fn key(event: &KeyEvent, modifiers: Modifiers) -> Option<Key> {
    match event.keysym {
        Keysym::Escape => return Some(Key::Cancel),
        Keysym::Return | Keysym::KP_Enter => return Some(Key::Submit),
        Keysym::BackSpace => return Some(Key::Backspace),
        Keysym::ISO_Left_Tab => return Some(Key::Prev),
        Keysym::Tab if modifiers.shift => return Some(Key::Prev),
        Keysym::Tab => return Some(Key::Next),
        _ => {}
    }
    if modifiers.alt || modifiers.logo {
        return None;
    }
    if modifiers.ctrl {
        return matches!(event.keysym, Keysym::u | Keysym::U).then_some(Key::ClearLine);
    }
    event
        .utf8
        .as_ref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        .map(|text| Key::Text(text.clone()))
}

#[cfg(test)]
mod tests {
    use locus_config::{BackdropMode, Key as Sym, Modifiers as Mods};

    use super::*;

    fn toggle(mods: Mods, key: Sym) -> BackdropHandoff {
        BackdropHandoff {
            mode: BackdropMode::Animated,
            mods,
            key,
        }
    }

    #[test]
    fn the_switch_key_needs_exactly_its_modifiers() {
        let plain = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..plain
        };
        let locks = Modifiers {
            caps_lock: true,
            num_lock: true,
            ..plain
        };
        let f2 = toggle(Mods::empty(), Sym::F2);
        assert!(is_toggle(&f2, Keysym::F2, plain));
        assert!(is_toggle(&f2, Keysym::F2, locks));
        assert!(!is_toggle(&f2, Keysym::F2, ctrl));
        assert!(!is_toggle(&f2, Keysym::F3, plain));
        let ctrl_b = toggle(Mods::CTRL, Sym::b);
        assert!(is_toggle(&ctrl_b, Keysym::b, ctrl));
        assert!(is_toggle(&ctrl_b, Keysym::B, ctrl));
        assert!(!is_toggle(&ctrl_b, Keysym::b, plain));
    }
}
