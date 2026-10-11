use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::delegate_dmabuf;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use tracing::debug;

use crate::state::LocusState;

/// `zwp_linux_dmabuf_v1`: buffers are imported by the backend's renderer
/// when created, so a client learns at once that one cannot be used.
impl DmabufHandler for LocusState {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        if self.backend.import_dmabuf(&dmabuf) {
            if notifier.successful::<Self>().is_err() {
                debug!("dmabuf client gone before its buffer was created");
            }
        } else {
            notifier.failed();
        }
    }
}

delegate_dmabuf!(LocusState);
