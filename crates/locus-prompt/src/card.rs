//! What a card shows, top-down: the padlock, the title, an optional
//! message, detail lines, an optional identity line, one or more
//! password fields, the keyboard layout with a Caps Lock warning, an
//! error or info note, and the key hints. A logo takes the padlock's
//! place, above the card.

use std::rc::Rc;

use crate::Logo;

/// One password field; its typed characters never show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    /// The label inside the field, such as `Password:`.
    pub prompt: String,
}

impl Field {
    #[must_use]
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// Drawn above the card instead of the padlock in it, on outputs high
    /// enough for both.
    pub logo: Option<Rc<Logo>>,
    pub title: String,
    /// Wrapped body text under the title.
    pub message: Option<String>,
    /// Small faded lines, each cut with `…` when too long.
    pub details: Vec<String>,
    /// Who the password is for, above the fields.
    pub identity: Option<String>,
    pub fields: Vec<Field>,
    /// Index into `fields` of the field that takes the keys.
    pub focus: usize,
    /// Waiting for a check: the fields are dimmed.
    pub busy: bool,
    pub hints: String,
    pub info: Option<String>,
    pub error: Option<String>,
    /// Set by the overlay: the keyboard layout's short name.
    pub layout: Option<String>,
    /// Set by the overlay.
    pub caps_lock: bool,
    /// Set by the overlay: `0..=1`.
    pub pulse: f32,
    /// Set by the overlay: logical pixels.
    pub shake: f32,
}

/// What a lock screen shows on every output, above the field on the one
/// that has it. Of the [`Card`] there only the fields, the layout, Caps
/// Lock and the notes are drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LockView {
    /// Left out on an output too low for it.
    pub logo: Option<Rc<Logo>>,
    pub clock: String,
    pub date: String,
}
