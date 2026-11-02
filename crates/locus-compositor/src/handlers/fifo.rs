//! `wp_fifo_v1` and `wp_commit_timing_v1`, in smithay's managed mode: a
//! commit waiting on a barrier or carrying a target time is held by a
//! blocker until Locus signals it.
//!
//! FIFO barriers a frame draws are taken with its feedback and signalled
//! when the frame is presented or discarded (`present.rs`). A surface no
//! frame draws (hidden workspace, closed scratchpad, output off) does not
//! hold its client: a commit that sets a barrier there arms a timer of its
//! last output's refresh, or [`UNSHOWN`] without one. Commit timers clear
//! at the presentation that reaches their target, or at the target itself.

use std::cell::Cell;
use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource, Weak};
use smithay::utils::{Clock, Monotonic, Time};
use smithay::wayland::commit_timing::{CommitTimerBarrierStateUserData, CommitTimerStateUserData};
use smithay::wayland::compositor::{Barrier, add_pre_commit_hook, with_states};
use smithay::wayland::fifo::FifoBarrierCachedState;
use smithay::{delegate_commit_timing, delegate_fifo};
use tracing::warn;

use locus_core::OutputId;

use super::ClientState;
use crate::state::{LocusState, OutputEntry};

delegate_fifo!(LocusState);
delegate_commit_timing!(LocusState);

/// How often barriers of a surface without an output clear; Mesa's own
/// minimum-progress interval.
const UNSHOWN: Duration = Duration::from_secs(1);

/// The output frame that last drew a surface.
#[derive(Clone, Copy, Debug)]
struct Shown {
    output: OutputId,
    frame: u64,
}

type ShownData = Cell<Option<Shown>>;

fn shown(surface: &WlSurface) -> Option<Shown> {
    with_states(surface, |states| {
        states.data_map.get::<ShownData>().and_then(Cell::get)
    })
}

/// The FIFO barriers and commit timers a frame owes the surfaces it drew,
/// and those of surfaces its output drew last time but not now.
#[derive(Default)]
pub(crate) struct Barriers {
    surfaces: Vec<WlSurface>,
    fifo: Vec<(WlSurface, Barrier)>,
}

impl Barriers {
    /// Takes the current FIFO barrier of every surface in `surfaces`.
    pub(crate) fn take(surfaces: Vec<WlSurface>) -> Self {
        let fifo = surfaces
            .iter()
            .filter(|surface| surface.is_alive())
            .filter_map(|surface| {
                let barrier = with_states(surface, |states| {
                    states
                        .cached_state
                        .get::<FifoBarrierCachedState>()
                        .current()
                        .barrier
                        .take()
                })?;
                Some((surface.clone(), barrier))
            })
            .collect();
        Self { surfaces, fifo }
    }

    /// Signals the barriers and the commit timers due by `deadline`;
    /// returns the clients whose blocked commits may now apply.
    pub(crate) fn release(self, deadline: Time<Monotonic>) -> Vec<Client> {
        let mut clients: Vec<Client> = Vec::new();
        let mut cleared = |surface: &WlSurface| {
            if let Some(client) = surface.client()
                && !clients.iter().any(|c| c.id() == client.id())
            {
                clients.push(client);
            }
        };
        for (surface, barrier) in self.fifo {
            barrier.signal();
            cleared(&surface);
        }
        for surface in self.surfaces.iter().filter(|s| s.is_alive()) {
            if signal_timers(surface, deadline) {
                cleared(surface);
            }
        }
        clients
    }

    /// The frame never reached the screen: each barrier goes back to its
    /// surface for the next frame, unless a newer one replaced it.
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only udev holds frames")
    )]
    pub(crate) fn restore(self) {
        for (surface, barrier) in self.fifo {
            if !surface.is_alive() {
                barrier.signal();
                continue;
            }
            with_states(&surface, |states| {
                let mut cached = states.cached_state.get::<FifoBarrierCachedState>();
                let current = &mut cached.current().barrier;
                if current.is_none() {
                    *current = Some(barrier);
                } else {
                    barrier.signal();
                }
            });
        }
    }
}

fn signal_timers(surface: &WlSurface, deadline: Time<Monotonic>) -> bool {
    with_states(surface, |states| {
        states
            .data_map
            .get::<CommitTimerBarrierStateUserData>()
            .and_then(|timers| timers.lock().ok().map(|mut t| t.signal_until(deadline)))
            .unwrap_or(false)
    })
}

impl OutputEntry {
    /// The frame about to be presented draws `surfaces`; the ones the last
    /// frame drew are returned for the barriers they still hold.
    pub(crate) fn drew(&mut self, surfaces: &[WlSurface]) -> Vec<WlSurface> {
        self.frames += 1;
        let stamp = Shown {
            output: self.id,
            frame: self.frames,
        };
        for surface in surfaces.iter().filter(|s| s.is_alive()) {
            with_states(surface, |states| {
                states
                    .data_map
                    .get_or_insert(ShownData::default)
                    .set(Some(stamp));
            });
        }
        let mut dropped = std::mem::replace(&mut self.fifo_drawn, surfaces.to_vec());
        dropped.retain(|surface| !surfaces.contains(surface));
        dropped
    }
}

impl LocusState {
    /// Lets commits of `clients` that waited on a cleared blocker apply.
    pub(crate) fn blockers_cleared(&mut self, clients: Vec<Client>) {
        let display = self.display.clone();
        for client in clients {
            if let Some(data) = client.get_data::<ClientState>() {
                data.compositor.blocker_cleared(self, &display);
            }
        }
    }

    /// Releases the barriers output `index` last drew, for an output that
    /// stops drawing (powered off or removed).
    pub(crate) fn release_output_barriers(&mut self, index: usize) {
        let surfaces = std::mem::take(&mut self.outputs[index].fifo_drawn);
        let clients = Barriers::take(surfaces).release(Clock::<Monotonic>::new().now());
        self.blockers_cleared(clients);
    }

    /// Watches `surface`'s commits for a target time, to wake at it.
    pub(crate) fn watch_commit_timer(surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            let target = with_states(surface, |states| {
                states
                    .data_map
                    .get::<CommitTimerStateUserData>()
                    .and_then(|timer| timer.borrow().timestamp)
            });
            if let Some(target) = target {
                state.wake_at(surface, Time::from(target));
            }
        });
    }

    fn wake_at(&self, surface: &WlSurface, target: Time<Monotonic>) {
        let after = Time::elapsed(&Clock::<Monotonic>::new().now(), target);
        let surface = surface.downgrade();
        self.after(after, surface, |state, surface| {
            if signal_timers(surface, Clock::<Monotonic>::new().now()) {
                state.blockers_cleared(surface.client().into_iter().collect());
            }
        });
    }

    /// A commit of `surface` applied: when it set a FIFO barrier, the
    /// output showing the surface draws a frame to clear it, or a timer
    /// clears it when no output shows it.
    pub(crate) fn fifo_commit(&mut self, surface: &WlSurface) {
        let waiting = with_states(surface, |states| {
            states
                .cached_state
                .get::<FifoBarrierCachedState>()
                .current()
                .barrier
                .as_ref()
                .is_some_and(|barrier| !barrier.is_signaled())
        });
        if !waiting {
            return;
        }
        if let Some(id) = self.showing(surface) {
            self.schedule_frame(id);
            return;
        }
        let after = shown(surface)
            .and_then(|shown| self.outputs.iter().find(|e| e.id == shown.output))
            .and_then(|entry| crate::present::refresh_interval(&entry.output))
            .unwrap_or(UNSHOWN);
        self.after(after, surface.downgrade(), |state, surface| {
            if state.showing(surface).is_some() {
                return;
            }
            let clients = Barriers::take(vec![surface.clone()]).release(Clock::new().now());
            state.blockers_cleared(clients);
        });
    }

    /// The powered output whose latest frame drew `surface`.
    fn showing(&self, surface: &WlSurface) -> Option<OutputId> {
        let shown = shown(surface)?;
        self.outputs
            .iter()
            .any(|e| e.id == shown.output && e.powered && e.frames == shown.frame)
            .then_some(shown.output)
    }

    fn after(
        &self,
        after: Duration,
        surface: Weak<WlSurface>,
        then: impl Fn(&mut Self, &WlSurface) + 'static,
    ) {
        let timer = Timer::from_duration(after);
        let inserted = self.handle.insert_source(timer, move |_, (), state| {
            if let Ok(surface) = surface.upgrade() {
                then(state, &surface);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            warn!(%err, "surface timer");
        }
    }
}
