use locus_config::Modifiers;
use locus_core::Action;
use locus_ipc::KeyboardLayout;
use locus_wm::Event;
use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, Layout, ModifiersState};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::SERIAL_COUNTER;
use tracing::{debug, trace, warn};

use crate::handlers::activation::Press;
use crate::state::LocusState;

/// What an intercepted key press does.
enum Intercepted {
    Action(Action),
    /// xkb maps `Ctrl+Alt+Fn` to `XF86Switch_VT_n`.
    Vt(i32),
}

fn switches_layout(action: &Action) -> bool {
    matches!(
        action,
        Action::NextKeyboardLayout | Action::PrevKeyboardLayout
    )
}

/// The VT an `XF86Switch_VT_n` keysym switches to.
pub(crate) fn vt_switch(keysym: Keysym) -> Option<i32> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    let n = keysym.raw().checked_sub(first)?;
    (n < 12).then(|| i32::try_from(n + 1).ok()).flatten()
}

impl LocusState {
    /// A key press or release from any backend. A press matching a binding
    /// runs its action and is never seen by the client, nor is its release.
    /// On a backend with a session, a VT switch keysym switches VTs before
    /// bindings are looked up. While the session is locked or the polkit
    /// prompt holds the keyboard, layout switches are the only bindings
    /// that run; every other key goes to the lock surface or the prompt.
    pub(crate) fn key(&mut self, keycode: Keycode, key_state: KeyState, time: u32) {
        self.input_activity();
        self.seal_input_method();
        let keyboard = self.keyboard.clone();
        let serial = SERIAL_COUNTER.next_serial();
        if key_state == KeyState::Pressed {
            let client = keyboard
                .current_focus()
                .and_then(|surface| self.display.get_client(surface.id()).ok())
                .map(|client| client.id());
            self.press = Some(Press { serial, client });
        }
        let action = keyboard.input(
            self,
            keycode,
            key_state,
            serial,
            time,
            |state, mods, handle| {
                if key_state == KeyState::Released {
                    return match state.held.remove(&keycode) {
                        Some(timer) => {
                            if let Some(timer) = timer {
                                state.handle.remove(timer);
                            }
                            FilterResult::Intercept(None)
                        }
                        None => FilterResult::Forward,
                    };
                }
                if state.backend.switches_vt()
                    && let Some(vt) = vt_switch(handle.modified_sym())
                {
                    return FilterResult::Intercept(Some(Intercepted::Vt(vt)));
                }
                let Some(&level1) = handle.raw_syms().first() else {
                    return FilterResult::Forward;
                };
                match state.shell.keymap.lookup(modifiers(mods), level1) {
                    Some(action)
                        if switches_layout(action)
                            || !(state.locked() || state.polkit_prompt()) =>
                    {
                        FilterResult::Intercept(Some(Intercepted::Action(action.clone())))
                    }
                    _ => FilterResult::Forward,
                }
            },
        );
        self.refresh_keyboard_layout();
        let action = match action {
            Some(Some(Intercepted::Action(action))) => action,
            Some(Some(Intercepted::Vt(vt))) => {
                self.held.insert(keycode, None);
                self.backend.change_vt(vt);
                return;
            }
            _ => return,
        };
        trace!(?action, "binding");
        let timer = self.repeat_timer(&action);
        if let Some(Some(old)) = self.held.insert(keycode, timer) {
            self.handle.remove(old);
        }
        self.handle(Event::Action(action));
    }

    /// Switches to the keymap's next or previous layout, wrapping around.
    pub(crate) fn switch_keyboard_layout(&mut self, forward: bool) {
        let keyboard = self.keyboard.clone();
        keyboard.with_xkb_state(self, |mut xkb| {
            if forward {
                xkb.cycle_next_layout();
            } else {
                xkb.cycle_prev_layout();
            }
        });
        self.refresh_keyboard_layout();
    }

    /// Reads the active layout from xkb; subscribers hear of a change.
    pub(crate) fn refresh_keyboard_layout(&mut self) {
        let index = self.keyboard.modifier_state().serialized.layout_effective;
        if self
            .keyboard_layout
            .as_ref()
            .is_some_and(|layout| layout.index == index)
        {
            return;
        }
        let keyboard = self.keyboard.clone();
        let Some(name) = keyboard.with_xkb_state(self, |xkb| {
            let xkb = xkb.xkb().lock().ok()?;
            Some(xkb.layout_name(Layout(index)).to_owned())
        }) else {
            return;
        };
        let short = self
            .layout_names
            .get(usize::try_from(index).unwrap_or(usize::MAX))
            .filter(|short| !short.is_empty())
            .cloned()
            .unwrap_or_else(|| name.clone());
        let layout = KeyboardLayout { index, short, name };
        debug!(?layout, "keyboard layout");
        self.keyboard_layout = Some(layout.clone());
        self.ipc_send_event(locus_ipc::Event::KeyboardLayoutChanged { layout });
    }

    /// Forgets intercepted keys still held and stops their repeat: their
    /// releases will not arrive (the session went away).
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only a session can go away")
    )]
    pub(crate) fn release_held_keys(&mut self) {
        for (_, timer) in self.held.drain() {
            if let Some(timer) = timer {
                self.handle.remove(timer);
            }
        }
    }

    /// Spawning, closing, locking, quitting, toggling, running presets,
    /// switching keyboard layouts and scaling displays do not repeat:
    /// holding the key would open a terminal, or resize every window, per
    /// repeat.
    fn repeat_timer(
        &self,
        action: &Action,
    ) -> Option<smithay::reexports::calloop::RegistrationToken> {
        let interval = self.shell.repeat.interval?;
        if matches!(
            action,
            Action::Spawn(_)
                | Action::Close
                | Action::Lock
                | Action::Quit
                | Action::ToggleScratchpad(_)
                | Action::RunPreset(_)
                | Action::NextKeyboardLayout
                | Action::PrevKeyboardLayout
                | Action::ScaleOutput { .. }
        ) {
            return None;
        }
        let action = action.clone();
        let timer = Timer::from_duration(self.shell.repeat.delay);
        self.handle
            .insert_source(timer, move |_, (), state| {
                state.handle(Event::Action(action.clone()));
                TimeoutAction::ToDuration(interval)
            })
            .inspect_err(|err| warn!(%err, "key repeat timer not started"))
            .ok()
    }
}

/// The modifiers bindings know, from xkb's effective state; Lock and
/// `NumLock` never take part.
pub(crate) fn modifiers(state: &ModifiersState) -> Modifiers {
    let mut mods = Modifiers::empty();
    mods.set(Modifiers::SUPER, state.logo);
    mods.set(Modifiers::CTRL, state.ctrl);
    mods.set(Modifiers::ALT, state.alt);
    mods.set(Modifiers::SHIFT, state.shift);
    mods
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt_keysyms() {
        assert_eq!(vt_switch(Keysym::XF86_Switch_VT_1), Some(1));
        assert_eq!(vt_switch(Keysym::XF86_Switch_VT_12), Some(12));
        assert_eq!(vt_switch(Keysym::F1), None);
        assert_eq!(
            vt_switch(Keysym::from(Keysym::XF86_Switch_VT_12.raw() + 1)),
            None
        );
        assert_eq!(
            vt_switch(Keysym::from(Keysym::XF86_Switch_VT_1.raw() - 1)),
            None
        );
    }
}
