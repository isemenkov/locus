use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::delegate_compositor;
use smithay::desktop::PopupKind;
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
};
use tracing::warn;

use super::ClientState;
use crate::state::LocusState;

impl CompositorHandler for LocusState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    #[expect(
        clippy::expect_used,
        reason = "every client is inserted with ClientState"
    )]
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("client inserted without ClientState")
            .compositor
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        Self::watch_commit_timer(surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            self.toplevel_commit(&root);
            self.layer_commit(&root);
            self.dnd_icon_commit(&root);
            self.lock_commit(&root);
            if matches!(&self.cursor_status, CursorImageStatus::Surface(cursor) if *cursor == root)
            {
                self.image_copy.cursor_changed();
                self.schedule_cursor_frame();
            }
        }
        self.popups.commit(surface);
        self.captured_window_commit(surface);
        if let Some(popup) = self.popups.find_popup(surface) {
            if let PopupKind::Xdg(popup) = popup
                && !popup.is_initial_configure_sent()
            {
                self.scales_stale = true;
                if let Err(err) = popup.send_configure() {
                    warn!(%err, "popup configure");
                }
            }
            self.schedule_all_frames();
        }
        self.fifo_commit(surface);
    }
}

delegate_compositor!(LocusState);
