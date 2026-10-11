use smithay::delegate_cursor_shape;
use smithay::wayland::tablet_manager::TabletSeatHandler;

use crate::state::LocusState;

impl TabletSeatHandler for LocusState {}

delegate_cursor_shape!(LocusState);
