//! `ext_idle_notify_v1` and `zwp_idle_inhibit_manager_v1`. Every key,
//! motion, button and scroll is activity for every idle notification;
//! the timeouts are the idle daemon's. An inhibitor counts only while its
//! surface is drawn: a video on a hidden workspace lets the screen blank.

use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_parent;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::{delegate_idle_inhibit, delegate_idle_notify};

use crate::state::LocusState;

impl IdleNotifierHandler for LocusState {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle_notifier_state
    }
}

impl IdleInhibitHandler for LocusState {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibitors.push(surface);
        self.update_inhibit();
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.inhibitors.retain(|s| *s != surface);
        self.update_inhibit();
    }
}

delegate_idle_notify!(LocusState);
delegate_idle_inhibit!(LocusState);

impl LocusState {
    /// User input happened.
    pub(crate) fn activity(&mut self) {
        self.idle_notifier_state.notify_activity(&self.seat);
    }

    /// Idle is inhibited while some inhibitor's surface is drawn.
    pub(crate) fn update_inhibit(&mut self) {
        self.inhibitors.retain(Resource::is_alive);
        let inhibited = self.inhibitors.iter().any(|surface| self.drawn(surface));
        self.idle_notifier_state.set_is_inhibited(inhibited);
    }

    /// Whether `surface` (or the window, layer or lock surface it belongs
    /// to) was in the last frame of some output.
    fn drawn(&self, surface: &WlSurface) -> bool {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if let Some(id) = self.windows.id_of(&root) {
            return self.outputs.iter().any(|entry| entry.drawn.contains(&id));
        }
        self.layer_output(&root).is_some()
    }
}
