use std::time::Instant;

use locus_core::{ScratchpadName, ScratchpadStatus, WindowId};

use crate::model::PadState;
use crate::reconcile::Outbox;
use crate::{Effect, State};

impl State {
    /// Empty: spawn and wait. Pending: nothing. Hidden: show on its target
    /// output and focus that output. Shown on the focused output, or a
    /// pinned pad shown elsewhere: hide. A global pad shown on another
    /// output moves to the focused one.
    pub(crate) fn toggle_scratchpad(
        &mut self,
        name: &ScratchpadName,
        now: Instant,
        outbox: &mut Outbox,
    ) {
        let Some(pad) = self.pads.iter().position(|pad| &pad.def.name == name) else {
            return;
        };
        match self.pads[pad].state {
            PadState::Empty => {
                outbox
                    .commands
                    .push(Effect::Spawn(self.pads[pad].def.command.clone()));
                self.pads[pad].state = PadState::Pending { since: now };
            }
            PadState::Pending { .. } => {}
            PadState::Hidden { window } => {
                if let Some(pool) = self.pad_target(pad) {
                    self.show(pad, window, pool);
                }
            }
            PadState::Shown { window, pool } => {
                if pool != self.focused && self.pads[pad].def.output.is_none() {
                    self.show(pad, window, self.focused);
                } else {
                    self.pads[pad].state = PadState::Hidden { window };
                }
            }
        }
    }

    /// Pending pads whose window did not map in time count as closed again,
    /// unless a window that has not drawn yet would claim them. Returns
    /// whether a pad closed.
    pub(crate) fn expire_pending(&mut self, now: Instant) -> bool {
        let timeout = self.config.scratchpad_timeout;
        let mut expired = false;
        for (i, pad) in self.pads.iter_mut().enumerate() {
            if let PadState::Pending { since } = pad.state
                && now.saturating_duration_since(since) >= timeout
                && !self.pending.values().any(|p| p.landing.pad == Some(i))
            {
                pad.state = PadState::Empty;
                expired = true;
            }
        }
        expired
    }

    /// The pool a pad shows on: its pinned output while connected, else the
    /// focused output. `None` while no output is connected.
    pub(crate) fn pad_target(&self, pad: usize) -> Option<usize> {
        let pinned = self.pads[pad].def.output.as_ref().and_then(|name| {
            self.pools
                .iter()
                .position(|pool| pool.output.as_ref().is_some_and(|slot| slot.name == *name))
        });
        let pool = pinned.unwrap_or(self.focused);
        self.pools[pool].output.is_some().then_some(pool)
    }

    /// Hides every pad shown on `pool`.
    pub(crate) fn hide_pads_on(&mut self, pool: usize) {
        for pad in &mut self.pads {
            if let PadState::Shown { window, pool: p } = pad.state
                && p == pool
            {
                pad.state = PadState::Hidden { window };
            }
        }
    }

    pub(crate) fn pad_status(&self, pad: usize) -> ScratchpadStatus {
        match self.pads[pad].state {
            PadState::Pending { .. } => ScratchpadStatus::Pending,
            PadState::Shown { .. } => ScratchpadStatus::Open,
            PadState::Hidden { window } if self.urgent.contains(&window) => {
                ScratchpadStatus::Urgent
            }
            PadState::Empty | PadState::Hidden { .. } => ScratchpadStatus::Closed,
        }
    }

    /// Shows `pad` on `pool`, hiding whatever pad was open there, and
    /// focuses that output.
    pub(crate) fn show(&mut self, pad: usize, window: WindowId, pool: usize) {
        self.hide_pads_on(pool);
        self.pads[pad].state = PadState::Shown { window, pool };
        self.focused = pool;
    }
}
