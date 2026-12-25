use locus_core::Action;
use serde::{Deserialize, Serialize};

use crate::{Binding, Key, Modifiers, key_to_lower};

/// Whether a screen moves behind its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMode {
    /// A maze grows, is solved and starts again.
    #[default]
    Animated,
    /// The plain background.
    Hidden,
}

/// The background of the login and the lock screen. The key switches the
/// screen it is pressed on until that screen goes away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackdropConfig {
    /// What the login screen starts with.
    pub login: BackdropMode,
    /// What the lock screen starts with.
    pub lock: BackdropMode,
    pub toggle_mods: Modifiers,
    pub toggle_key: Key,
}

impl Default for BackdropConfig {
    fn default() -> Self {
        Self {
            login: BackdropMode::Animated,
            lock: BackdropMode::Animated,
            toggle_mods: Modifiers::empty(),
            toggle_key: Key::F2,
        }
    }
}

impl BackdropConfig {
    /// Whether the password field needs the switch key for itself.
    pub(crate) fn takes_a_field_key(&self) -> bool {
        let (mods, key) = (self.toggle_mods, key_to_lower(self.toggle_key));
        let edits = matches!(
            key,
            Key::Return
                | Key::KP_Enter
                | Key::Escape
                | Key::Tab
                | Key::ISO_Left_Tab
                | Key::BackSpace
        );
        let free = mods.intersects(Modifiers::ALT | Modifiers::SUPER);
        let types =
            !mods.contains(Modifiers::CTRL) && key.key_char().is_some_and(|c| !c.is_control());
        let clears = mods.contains(Modifiers::CTRL) && key == Key::u;
        edits || (!free && (types || clears)) || key.is_modifier_key() || key == Key::NoSymbol
    }

    #[must_use]
    pub fn for_login(&self) -> BackdropHandoff {
        self.starting(self.login)
    }

    #[must_use]
    pub fn for_lock(&self) -> BackdropHandoff {
        self.starting(self.lock)
    }

    fn starting(&self, mode: BackdropMode) -> BackdropHandoff {
        BackdropHandoff {
            mode,
            mods: self.toggle_mods,
            key: self.toggle_key,
        }
    }
}

/// One screen's part of [`BackdropConfig`], in its hand-off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackdropHandoff {
    pub mode: BackdropMode,
    pub mods: Modifiers,
    pub key: Key,
}

impl BackdropHandoff {
    /// The switch key as text, such as `F2` or `CTRL+b`.
    #[must_use]
    pub fn key_name(&self) -> String {
        chord(self.mods, self.key)
    }
}

pub(crate) fn chord(mods: Modifiers, key: Key) -> String {
    Binding::new(mods, key, Action::Quit).to_string()
}

/// Builder input for [`ConfigBuilder::backdrop`](crate::ConfigBuilder::backdrop).
#[derive(Debug, Default)]
#[must_use]
pub struct Backdrop {
    pub(crate) config: BackdropConfig,
}

impl Backdrop {
    /// The defaults: animated on both screens, switched with `F2`.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn login(mut self, mode: BackdropMode) -> Self {
        self.config.login = mode;
        self
    }

    pub fn lock(mut self, mode: BackdropMode) -> Self {
        self.config.lock = mode;
        self
    }

    /// The key that switches between the modes. It must not be one the
    /// password field uses.
    pub fn toggle(mut self, mods: Modifiers, key: Key) -> Self {
        self.config.toggle_mods = mods;
        self.config.toggle_key = key;
        self
    }
}
