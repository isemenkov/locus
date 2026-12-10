//! `ext_foreign_toplevel_list_v1`, for every client: each window from its
//! first buffer until it unmaps, with its title and app id. A handle names
//! its window for `image_capture_source`.

use locus_core::{WindowId, WindowProps};
use smithay::delegate_foreign_toplevel_list;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use crate::state::LocusState;

impl ForeignToplevelListHandler for LocusState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.foreign_toplevel_list
    }
}

delegate_foreign_toplevel_list!(LocusState);

/// The window `handle` was made for; it may be gone.
pub(crate) fn window(handle: &ForeignToplevelHandle) -> Option<WindowId> {
    handle.user_data().get::<WindowId>().copied()
}

impl LocusState {
    /// Lists the window of `surface` as `id`.
    pub(crate) fn list_window(&mut self, surface: &WlSurface, id: WindowId, props: &WindowProps) {
        let handle = self.foreign_toplevel_list.new_toplevel::<Self>(
            props.title.clone().unwrap_or_default(),
            props.app_id.clone().unwrap_or_default(),
        );
        handle.user_data().insert_if_missing_threadsafe(|| id);
        if let Some(entry) = self.windows.get_mut(surface) {
            entry.listed = Some(handle);
        }
    }

    pub(crate) fn unlist_window(&mut self, handle: Option<ForeignToplevelHandle>) {
        if let Some(handle) = handle {
            self.foreign_toplevel_list.remove_toplevel(&handle);
        }
    }
}

/// Sends `handle`'s clients the title and app id in `props` when either
/// changed.
pub(crate) fn update(handle: &ForeignToplevelHandle, props: &WindowProps) {
    let title = props.title.as_deref().unwrap_or_default();
    let app_id = props.app_id.as_deref().unwrap_or_default();
    if handle.title() == title && handle.app_id() == app_id {
        return;
    }
    handle.send_title(title);
    handle.send_app_id(app_id);
    handle.send_done();
}
