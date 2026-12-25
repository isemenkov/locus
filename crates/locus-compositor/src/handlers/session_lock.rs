//! `ext_session_lock_v1`. Once a locker asks, every output draws only its
//! lock surface, or the background until that surface commits; the locker
//! hears `locked`, and IPC subscribers `lock_changed`, once every output
//! that is on rendered such a frame. While locked,
//! the keyboard goes to the lock surface of the output last clicked (the
//! focused one at first), bindings are off but VT and keyboard layout
//! switching, IPC actions
//! are refused, screencopy fails, image copy captures wait. A locker that dies leaves the session
//! locked on the background until a new locker locks and unlocks it.

use std::collections::HashSet;

use locus_core::OutputId;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::delegate_session_lock;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use tracing::{debug, info, warn};

use crate::client_supervisor::Need;
use crate::convert;
use crate::focus::Lock;
use crate::state::LocusState;

/// Where locking stands.
#[derive(Debug, Default)]
enum Phase {
    #[default]
    Unlocked,
    /// Waiting for every output that is on to render a locked frame.
    Locking(SessionLocker),
    Locked,
}

/// The session lock's state.
#[derive(Debug, Default)]
pub(crate) struct SessionLock {
    phase: Phase,
    /// The locker's lock object, to tell whether it still runs.
    locker: Option<ExtSessionLockV1>,
    surfaces: Vec<(OutputId, LockSurface)>,
    /// Outputs that rendered a locked frame since locking began.
    rendered: HashSet<OutputId>,
    /// The output whose lock surface has the keyboard.
    focus: Option<OutputId>,
    warned: bool,
}

impl SessionLockHandler for LocusState {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    /// Refused while a live locker holds the lock. A new locker after one
    /// died takes over at once: nothing but the background shows.
    fn lock(&mut self, confirmation: SessionLocker) {
        let lock = &mut self.lock;
        if !matches!(lock.phase, Phase::Unlocked)
            && lock.locker.as_ref().is_some_and(Resource::is_alive)
        {
            debug!("lock refused: the session is already locked");
            return;
        }
        lock.locker = Some(confirmation.ext_session_lock().clone());
        lock.warned = false;
        lock.surfaces.retain(|(_, surface)| surface.alive());
        if matches!(lock.phase, Phase::Locked) {
            info!("a new locker took over the lock");
            confirmation.lock();
            return;
        }
        info!("locking the session");
        lock.phase = Phase::Locking(confirmation);
        lock.rendered.clear();
        self.lock.focus = self.wm.snapshot().focused_output;
        self.fail_screencopies(None);
        self.refresh_focus();
        self.schedule_all_frames();
        self.confirm_lock();
    }

    fn unlock(&mut self) {
        info!("session unlocked");
        self.lock = SessionLock::default();
        self.image_copy.all_changed();
        self.refresh_focus();
        self.schedule_all_frames();
        self.ipc_send_event(locus_ipc::Event::LockChanged { locked: false });
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(entry) = Output::from_resource(&output)
            .and_then(|output| self.outputs.iter().find(|e| e.output == output))
        else {
            debug!("lock surface for an unknown output");
            return;
        };
        let id = entry.id;
        configure(&surface, entry.rect);
        self.lock.surfaces.retain(|(output, _)| *output != id);
        self.lock.surfaces.push((id, surface));
        self.schedule_frame(id);
    }
}

delegate_session_lock!(LocusState);

/// Sizes a lock surface to its output.
fn configure(surface: &LockSurface, rect: locus_core::Rect<locus_core::Logical>) {
    let size = convert::size(rect.size);
    let size = (
        u32::try_from(size.w).unwrap_or(0),
        u32::try_from(size.h).unwrap_or(0),
    );
    surface.with_pending_state(|state| state.size = Some(size.into()));
    surface.send_configure();
}

impl LocusState {
    pub(crate) fn locked(&self) -> bool {
        !matches!(self.lock.phase, Phase::Unlocked)
    }

    /// Locked, and no output shows the session any more.
    pub(crate) fn lock_confirmed(&self) -> bool {
        matches!(self.lock.phase, Phase::Locked)
    }

    /// Whether the session needs a locker to get unlocked.
    pub(crate) fn lock_need(&self) -> Need {
        if !self.locked() {
            Need::Unlocked
        } else if self.lock.locker.as_ref().is_some_and(Resource::is_alive) {
            Need::Held
        } else {
            Need::Locker
        }
    }

    /// The lock as focus sees it: the lock surface of the focused output,
    /// else any.
    pub(crate) fn lock_candidate(&self) -> Lock<WlSurface> {
        if !self.locked() {
            return Lock::Unlocked;
        }
        let surface = self
            .lock
            .focus
            .and_then(|id| self.lock_surface(id))
            .or_else(|| {
                self.lock
                    .surfaces
                    .iter()
                    .find_map(|(id, _)| self.lock_surface(*id))
            });
        Lock::Locked(surface)
    }

    /// Output `id`'s lock surface once it has a buffer.
    pub(crate) fn lock_surface(&self, id: OutputId) -> Option<WlSurface> {
        let (_, surface) = self
            .lock
            .surfaces
            .iter()
            .find(|(output, surface)| *output == id && surface.alive())?;
        let surface = surface.wl_surface();
        with_renderer_surface_state(surface, |state| state.buffer().is_some())
            .unwrap_or(false)
            .then(|| surface.clone())
    }

    /// A commit on a lock surface redraws its output and may give it the
    /// keyboard.
    pub(crate) fn lock_commit(&mut self, surface: &WlSurface) {
        let Some(id) = self
            .lock
            .surfaces
            .iter()
            .find(|(_, lock)| lock.wl_surface() == surface)
            .map(|(id, _)| *id)
        else {
            return;
        };
        self.schedule_frame(id);
        self.refresh_focus();
    }

    /// A click on output `id` while locked moves the keyboard to its lock
    /// surface.
    pub(crate) fn lock_clicked(&mut self, id: OutputId) {
        if self.lock.focus != Some(id) && self.lock_surface(id).is_some() {
            self.lock.focus = Some(id);
            self.refresh_focus();
        }
    }

    /// Output `id` rendered a locked frame.
    pub(crate) fn lock_rendered(&mut self, id: OutputId) {
        if self.locked() {
            self.lock.rendered.insert(id);
            self.confirm_lock();
        }
    }

    /// Confirms the lock once every output that is on rendered a locked
    /// frame. One turned on later draws the lock from its first frame.
    pub(crate) fn confirm_lock(&mut self) {
        let all = self
            .outputs
            .iter()
            .filter(|entry| entry.powered)
            .all(|entry| self.lock.rendered.contains(&entry.id));
        if !all || !matches!(self.lock.phase, Phase::Locking(_)) {
            return;
        }
        if let Phase::Locking(confirmation) = std::mem::replace(&mut self.lock.phase, Phase::Locked)
        {
            info!("session locked");
            confirmation.lock();
            self.ipc_send_event(locus_ipc::Event::LockChanged { locked: true });
        }
    }

    /// Resizes lock surfaces whose output changed.
    pub(crate) fn lock_output_changed(&mut self, id: OutputId) {
        let Some(rect) = self.outputs.iter().find(|e| e.id == id).map(|e| e.rect) else {
            return;
        };
        for (_, surface) in self.lock.surfaces.iter().filter(|(o, _)| *o == id) {
            configure(surface, rect);
        }
    }

    /// Forgets dead lock surfaces; a dead locker is reported once.
    pub(crate) fn lock_check(&mut self) {
        if !self.locked() {
            return;
        }
        let before = self.lock.surfaces.len();
        self.lock.surfaces.retain(|(_, surface)| surface.alive());
        if self.lock.surfaces.len() != before {
            self.schedule_all_frames();
            self.refresh_focus();
        }
        let dead = !self.lock.locker.as_ref().is_some_and(Resource::is_alive);
        if dead && !self.lock.warned {
            self.lock.warned = true;
            warn!(
                "the screen locker exited without unlocking; the session stays locked: run the locker again"
            );
        }
    }
}
