//! Who gets the keyboard. `wm` owns window focus (`Effect::SetKeyboardFocus`
//! updates [`LocusState::focus`]); layer surfaces, popup grabs and the
//! session lock are compositor state `wm` never sees. [`resolve`] ranks
//! them, and [`LocusState::refresh_focus`] is the one place the seat's
//! keyboard focus is set: after every effect batch and every layer, lock or
//! popup change.
//!
//! Precedence, highest first: the lock surface (or nothing while locked
//! without one), the newest mapped `exclusive` layer on `top`/`overlay`, a
//! popup grab, an `on_demand` layer that was clicked, the window `wm`
//! focused. A popup grab rooted in the exclusive layer beats that layer;
//! any other grab loses to it and is dismissed.
//!
//! While `locus-polkit`'s or `locus-secrets`'s prompt (an exclusive layer
//! of namespace [`POLKIT_NAMESPACE`] or [`SECRETS_NAMESPACE`]) holds the
//! keyboard, no binding runs but the keyboard layout switches; see
//! [`LocusState::polkit_prompt`].

use locus_core::WindowId;
use smithay::desktop::{
    LayerSurface, PopupKind, PopupManager, PopupUngrabStrategy, find_popup_root_surface,
    layer_map_for_output,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, SERIAL_COUNTER};
use smithay::wayland::shell::wlr_layer::{KeyboardInteractivity, Layer as WlrLayer};

use crate::handlers::layer_shell;
use crate::state::{ActiveGrab, LocusState};

/// The layer namespace of `locus-polkit`'s password prompt.
pub(crate) const POLKIT_NAMESPACE: &str = "locus-polkit";
pub(crate) const SECRETS_NAMESPACE: &str = "locus-secrets";

/// What holds the keyboard.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeyboardTarget<S, L, P> {
    Lock(S),
    Layer(L),
    Popup(P),
    Window(WindowId),
    None,
}

/// What a popup grab is rooted in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GrabRoot<L> {
    Layer(L),
    Window,
}

/// The session lock as focus sees it.
#[derive(Clone, Debug)]
pub(crate) enum Lock<S> {
    Unlocked,
    /// Locked, with the lock surface of the focused output once it exists.
    Locked(Option<S>),
}

/// Everything that may want the keyboard.
#[derive(Clone, Debug)]
pub(crate) struct Candidates<S, L, P> {
    pub(crate) lock: Lock<S>,
    pub(crate) exclusive: Option<L>,
    pub(crate) grab: Option<(P, GrabRoot<L>)>,
    pub(crate) on_demand: Option<L>,
    pub(crate) window: Option<WindowId>,
}

/// The precedence table. A grab that does not win must be dismissed.
pub(crate) fn resolve<S, L: PartialEq, P>(
    candidates: Candidates<S, L, P>,
) -> KeyboardTarget<S, L, P> {
    let Candidates {
        lock,
        exclusive,
        grab,
        on_demand,
        window,
    } = candidates;
    if let Lock::Locked(surface) = lock {
        return surface.map_or(KeyboardTarget::None, KeyboardTarget::Lock);
    }
    match (exclusive, grab) {
        (Some(layer), Some((popup, GrabRoot::Layer(root)))) if root == layer => {
            KeyboardTarget::Popup(popup)
        }
        (Some(layer), _) => KeyboardTarget::Layer(layer),
        (None, Some((popup, _))) => KeyboardTarget::Popup(popup),
        (None, None) => match (on_demand, window) {
            (Some(layer), _) => KeyboardTarget::Layer(layer),
            (None, Some(window)) => KeyboardTarget::Window(window),
            (None, None) => KeyboardTarget::None,
        },
    }
}

type Target = KeyboardTarget<WlSurface, LayerSurface, PopupKind>;

impl LocusState {
    /// Moves the seat's keyboard to what [`resolve`] picks now. A popup
    /// grab that ended or lost is dropped (and dismissed).
    pub(crate) fn refresh_focus(&mut self) {
        if self
            .layer_focus
            .as_ref()
            .is_some_and(|layer| !layer.alive() || !self.layer_mapped(layer))
        {
            self.layer_focus = None;
        }
        let grab = self.popup_grab.as_ref().and_then(|active| {
            if active.grab.has_ended() {
                return None;
            }
            let popup = self.popups.find_popup(&active.grab.current_grab()?)?;
            Some((popup, active.root.clone()))
        });
        let target = resolve(Candidates {
            lock: self.lock_candidate(),
            exclusive: self.exclusive_layer(),
            grab,
            on_demand: self.layer_focus.clone(),
            window: self.focus,
        });
        if !matches!(target, KeyboardTarget::Popup(_))
            && let Some(active) = self.popup_grab.take()
        {
            self.end_grab(active);
        }
        let surface = self.target_surface(&target);
        let keyboard = self.keyboard.clone();
        if keyboard.current_focus() != surface {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
            self.update_constraint();
        }
        self.seal_input_method();
    }

    /// Dismisses what is left of a popup grab and releases the keyboard
    /// and pointer grabs it installed.
    fn end_grab(&mut self, mut active: ActiveGrab) {
        active.grab.ungrab(PopupUngrabStrategy::All);
        let serials = [Some(active.grab.serial()), active.grab.previous_serial()];
        let keyboard = self.keyboard.clone();
        if serials.into_iter().flatten().any(|s| keyboard.has_grab(s)) {
            keyboard.unset_grab(self);
        }
        let pointer = self.pointer.clone();
        if serials.into_iter().flatten().any(|s| pointer.has_grab(s)) {
            let time = crate::convert::millis(self.started.elapsed());
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), time);
        }
    }

    fn target_surface(&self, target: &Target) -> Option<WlSurface> {
        match target {
            KeyboardTarget::Lock(surface) => Some(surface.clone()),
            KeyboardTarget::Layer(layer) => Some(layer.wl_surface().clone()),
            KeyboardTarget::Popup(popup) => Some(popup.wl_surface().clone()),
            KeyboardTarget::Window(id) => self
                .windows
                .by_id(*id)
                .and_then(|entry| entry.toplevel())
                .map(|toplevel| toplevel.wl_surface().clone()),
            KeyboardTarget::None => None,
        }
    }

    /// The newest mapped layer surface on `top` or `overlay` asking for the
    /// keyboard exclusively.
    fn exclusive_layer(&self) -> Option<LayerSurface> {
        self.outputs
            .iter()
            .flat_map(|entry| {
                let map = layer_map_for_output(&entry.output);
                map.layers()
                    .filter(|layer| {
                        matches!(layer.layer(), WlrLayer::Top | WlrLayer::Overlay)
                            && interactivity(layer) == KeyboardInteractivity::Exclusive
                            && layer_shell::buffered(layer)
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .max_by_key(layer_shell::shell_id)
    }

    /// `locus-polkit`'s or `locus-secrets`'s prompt holds the keyboard:
    /// bindings other than the keyboard layout switches are passed to it
    /// instead of run, so nothing moves focus or workspace under the
    /// prompt. Another client naming its layer so only gives up its own
    /// bindings.
    pub(crate) fn polkit_prompt(&self) -> bool {
        let Some(focus) = self.keyboard.current_focus() else {
            return false;
        };
        self.exclusive_layer().is_some_and(|layer| {
            [POLKIT_NAMESPACE, SECRETS_NAMESPACE].contains(&layer.namespace())
                && *layer.wl_surface() == focus
        })
    }

    fn layer_mapped(&self, layer: &LayerSurface) -> bool {
        self.layer_output(layer.wl_surface()).is_some() && layer_shell::buffered(layer)
    }

    /// A click on `layer`: it takes the keyboard when it accepts it on
    /// demand (`exclusive` below the scene counts as on demand).
    pub(crate) fn layer_clicked(&mut self, layer: &LayerSurface) {
        let takes = match interactivity(layer) {
            KeyboardInteractivity::OnDemand => true,
            KeyboardInteractivity::Exclusive => {
                matches!(layer.layer(), WlrLayer::Background | WlrLayer::Bottom)
            }
            KeyboardInteractivity::None => false,
        };
        if takes && self.layer_focus.as_ref() != Some(layer) {
            self.layer_focus = Some(layer.clone());
            self.refresh_focus();
        }
    }

    /// A click on a window takes the keyboard back from an on-demand layer.
    pub(crate) fn window_clicked(&mut self) {
        if self.layer_focus.take().is_some() {
            self.refresh_focus();
        }
    }

    /// The root a popup grab is rooted in, or `None` when its root is gone.
    pub(crate) fn grab_root(
        &self,
        popup: &PopupKind,
    ) -> Option<(WlSurface, GrabRoot<LayerSurface>)> {
        let root = find_popup_root_surface(popup).ok()?;
        if self.windows.get(&root).is_some() {
            return Some((root, GrabRoot::Window));
        }
        let index = self.layer_output(&root)?;
        let layer = layer_map_for_output(&self.outputs[index].output)
            .layer_for_surface(&root, smithay::desktop::WindowSurfaceType::TOPLEVEL)
            .cloned()?;
        Some((root, GrabRoot::Layer(layer)))
    }

    /// Dismisses every popup of `root` (a layer surface going away).
    pub(crate) fn dismiss_popups(root: &WlSurface) {
        for (popup, _) in PopupManager::popups_for_surface(root) {
            if let Err(err) = PopupManager::dismiss_popup(root, &popup) {
                tracing::debug!(?err, "popup already gone");
            }
        }
    }
}

fn interactivity(layer: &LayerSurface) -> KeyboardInteractivity {
    layer.cached_state().keyboard_interactivity
}

#[cfg(test)]
mod tests {
    use super::*;

    type T = KeyboardTarget<&'static str, &'static str, &'static str>;

    fn window(n: u64) -> WindowId {
        WindowId::from_raw(std::num::NonZeroU64::new(n).unwrap())
    }

    fn none() -> Candidates<&'static str, &'static str, &'static str> {
        Candidates {
            lock: Lock::Unlocked,
            exclusive: None,
            grab: None,
            on_demand: None,
            window: None,
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table")]
    fn precedence_table() {
        let all = Candidates {
            lock: Lock::Locked(Some("lock")),
            exclusive: Some("launcher"),
            grab: Some(("menu", GrabRoot::Window)),
            on_demand: Some("panel"),
            window: Some(window(1)),
        };
        let cases: [(&str, Candidates<_, _, _>, T); 12] = [
            ("nothing", none(), T::None),
            (
                "window alone",
                Candidates {
                    window: Some(window(1)),
                    ..none()
                },
                T::Window(window(1)),
            ),
            ("lock beats all", all.clone(), T::Lock("lock")),
            (
                "locked without a lock surface: nobody",
                Candidates {
                    lock: Lock::Locked(None),
                    ..all.clone()
                },
                T::None,
            ),
            (
                "exclusive beats a grab on a window",
                Candidates {
                    lock: Lock::Unlocked,
                    ..all.clone()
                },
                T::Layer("launcher"),
            ),
            (
                "a grab rooted in the exclusive layer beats it",
                Candidates {
                    lock: Lock::Unlocked,
                    grab: Some(("menu", GrabRoot::Layer("launcher"))),
                    ..all.clone()
                },
                T::Popup("menu"),
            ),
            (
                "a grab rooted in another layer loses",
                Candidates {
                    lock: Lock::Unlocked,
                    grab: Some(("menu", GrabRoot::Layer("bar"))),
                    ..all.clone()
                },
                T::Layer("launcher"),
            ),
            (
                "grab beats on demand",
                Candidates {
                    lock: Lock::Unlocked,
                    exclusive: None,
                    ..all.clone()
                },
                T::Popup("menu"),
            ),
            (
                "grab beats the window",
                Candidates {
                    grab: Some(("menu", GrabRoot::Window)),
                    window: Some(window(1)),
                    ..none()
                },
                T::Popup("menu"),
            ),
            (
                "on demand beats the window",
                Candidates {
                    on_demand: Some("panel"),
                    window: Some(window(1)),
                    ..none()
                },
                T::Layer("panel"),
            ),
            (
                "exclusive beats on demand and the window",
                Candidates {
                    exclusive: Some("launcher"),
                    on_demand: Some("panel"),
                    window: Some(window(1)),
                    ..none()
                },
                T::Layer("launcher"),
            ),
            (
                "on demand without a window",
                Candidates {
                    on_demand: Some("panel"),
                    ..none()
                },
                T::Layer("panel"),
            ),
        ];
        for (case, candidates, expected) in cases {
            assert_eq!(resolve(candidates), expected, "{case}");
        }
    }
}
