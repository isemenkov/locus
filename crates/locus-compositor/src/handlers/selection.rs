//! The clipboard (`wl_data_device`), the primary selection
//! (`zwp_primary_selection_v1`) and clipboard managers (`ext` and `wlr`
//! data control, for every client). Both selections follow the keyboard
//! focus. Client drag-and-drop runs Smithay's `DnDGrab`; Locus only draws
//! the icon, at the cursor plus the offset the client attached it with.

use smithay::input::Seat;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::ext_data_control::{
    DataControlHandler as ExtDataControlHandler, DataControlState as ExtDataControlState,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState,
};
use smithay::wayland::selection::wlr_data_control::{
    DataControlHandler as WlrDataControlHandler, DataControlState as WlrDataControlState,
};
use smithay::{
    delegate_data_control, delegate_data_device, delegate_ext_data_control,
    delegate_primary_selection,
};

use crate::state::LocusState;

/// The surface a client drags with, and where its top-left sits relative
/// to the cursor.
#[derive(Debug)]
pub(crate) struct DndIcon {
    pub(crate) surface: WlSurface,
    pub(crate) offset: Point<i32, Logical>,
}

impl SelectionHandler for LocusState {
    type SelectionUserData = ();
}

impl DataDeviceHandler for LocusState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for LocusState {
    fn started(
        &mut self,
        _source: Option<WlDataSource>,
        icon: Option<WlSurface>,
        _seat: Seat<Self>,
    ) {
        self.dnd_icon = icon.map(|surface| DndIcon {
            surface,
            offset: Point::default(),
        });
        self.schedule_cursor_frame();
    }

    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        self.dnd_icon = None;
        self.schedule_all_frames();
    }
}

impl ServerDndGrabHandler for LocusState {}

impl PrimarySelectionHandler for LocusState {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}

impl ExtDataControlHandler for LocusState {
    fn data_control_state(&self) -> &ExtDataControlState {
        &self.ext_data_control_state
    }
}

impl WlrDataControlHandler for LocusState {
    fn data_control_state(&self) -> &WlrDataControlState {
        &self.wlr_data_control_state
    }
}

delegate_data_device!(LocusState);
delegate_primary_selection!(LocusState);
delegate_ext_data_control!(LocusState);
delegate_data_control!(LocusState);

impl LocusState {
    /// A commit on the drag icon moves it by the offset it attached with.
    pub(crate) fn dnd_icon_commit(&mut self, surface: &WlSurface) {
        let Some(icon) = self
            .dnd_icon
            .as_mut()
            .filter(|icon| icon.surface == *surface)
        else {
            return;
        };
        let delta = with_states(surface, |states| {
            states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .buffer_delta
                .take()
        });
        if let Some(delta) = delta {
            icon.offset += delta;
        }
        self.schedule_cursor_frame();
    }
}
