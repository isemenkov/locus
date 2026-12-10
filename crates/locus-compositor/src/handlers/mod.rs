//! Protocol handlers. Smithay types stop here and in `windows.rs`: handlers
//! translate protocol traffic into `wm` events and never place windows.

pub(crate) mod activation;
mod compositor;
mod cursor_shape;
mod decoration;
mod dmabuf;
pub(crate) mod fifo;
mod foreign_toplevel_list;
mod fractional_scale;
mod idle;
mod image_capture_source;
pub(crate) mod image_copy_capture;
mod input_method;
pub(crate) mod layer_shell;
mod output;
pub(crate) mod output_power;
mod pointer_constraints;
mod presentation;
pub(crate) mod screencopy;
mod seat;
pub(crate) mod selection;
pub(crate) mod session_lock;
mod shm;
mod viewporter;
mod xdg_shell;

use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::wayland::compositor::CompositorClientState;

#[derive(Debug, Default)]
pub(crate) struct ClientState {
    pub(crate) compositor: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}

    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
