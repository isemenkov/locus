//! Key presses to prompt keys. Combinations with Alt or Super do nothing
//! (they reach the prompt only while compositor bindings are held back);
//! Ctrl only clears the line with `Ctrl+U`.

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
