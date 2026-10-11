//! `zwp_pointer_constraints_v1` and `zwp_relative_pointer_v1`. Smithay
//! keeps the constraints; `pointer.rs` activates them (pointer and
//! keyboard focus on the surface) and applies them to motion.

use smithay::input::pointer::PointerHandle;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::pointer_constraints::{PointerConstraintsHandler, with_pointer_constraint};
use smithay::{delegate_pointer_constraints, delegate_relative_pointer};

use crate::state::LocusState;

impl PointerConstraintsHandler for LocusState {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.update_constraint();
    }

    /// A locked client tells where it draws its cursor: the cursor goes
    /// there without motion, so it is in place when the lock ends.
    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<Self>,
        location: Point<f64, Logical>,
    ) {
        let active = with_pointer_constraint(surface, pointer, |constraint| {
            constraint.is_some_and(|c| c.is_active())
        });
        if !active {
            return;
        }
        let Some(origin) = self
            .cursor
            .and_then(|c| self.hit(c))
            .filter(|hit| hit.surface == *surface)
            .map(|hit| hit.origin)
        else {
            return;
        };
        let to = origin + location;
        self.move_cursor(locus_core::Point::new(to.x, to.y));
    }
}

delegate_pointer_constraints!(LocusState);
delegate_relative_pointer!(LocusState);
