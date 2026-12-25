use locus_core::{Direction, Logical, OutputId, OutputName, OutputRef, Rect, Scale};

use crate::State;
use crate::model::{Location, OutputSlot, Owner, PadState, Pool};

impl State {
    /// The first output adopts the parked pool and takes focus; any later
    /// one gets a fresh pool and leaves focus where it is.
    pub(crate) fn add_output(&mut self, slot: OutputSlot) {
        let known = self.pool_of(slot.id).is_some();
        debug_assert!(!known, "output {} added twice", slot.id);
        if known {
            return;
        }
        if let [parked] = self.pools.as_mut_slice()
            && parked.output.is_none()
        {
            parked.output = Some(slot);
            self.focused = 0;
        } else {
            self.pools.push(Pool::new(&self.config, Some(slot)));
        }
    }

    /// The last output parks its pool with its memory. Any other one hands
    /// each workspace's columns, in order and with their widths, to the
    /// same-index workspace of the primary output (the oldest remaining),
    /// and its workspace-owned dialogs with them. Scratchpads open on it
    /// are hidden. Nothing is closed.
    pub(crate) fn remove_output(&mut self, id: OutputId) {
        let Some(removed) = self.pool_of(id) else {
            return;
        };
        self.hide_pads_on(removed);
        if self.pools.len() == 1 {
            self.pools[0].output = None;
            return;
        }
        let primary = usize::from(removed == 0);
        let source = self.pools[removed].workspaces.clone();
        for (index, workspace) in source.into_iter().enumerate() {
            let target = &mut self.pools[primary].workspaces[index];
            target.columns.extend(workspace.columns);
            if target.focus.is_none() {
                target.focus = workspace.focus;
                target.origin = workspace.origin;
            }
        }
        let renumber = |pool: usize| {
            if pool == removed {
                0
            } else {
                pool - usize::from(pool > removed)
            }
        };
        for entry in self.windows.values_mut() {
            match &mut entry.location {
                Location::Track { pool, .. }
                | Location::Overlay {
                    owner: Owner::Workspace { pool, .. },
                    ..
                } => *pool = renumber(*pool),
                Location::Overlay { .. } | Location::Scratchpad { .. } => {}
            }
        }
        for pad in &mut self.pads {
            if let PadState::Shown { pool, .. } = &mut pad.state {
                *pool = renumber(*pool);
            }
        }
        self.pools.remove(removed);
        self.focused = renumber(self.focused);
    }

    pub(crate) fn change_output(
        &mut self,
        id: OutputId,
        area: Rect<Logical>,
        bounds: Rect<Logical>,
        scale: Scale,
    ) {
        if let Some(pool) = self.pool_of(id)
            && let Some(slot) = &mut self.pools[pool].output
        {
            slot.area = area;
            slot.bounds = bounds;
            slot.scale = scale;
        }
    }

    pub(crate) fn focus_output(&mut self, target: &OutputRef) {
        if let Some(pool) = self.resolve_output(target) {
            self.focused = pool;
        }
    }

    /// The connected output called `name`, or the focused one for `None`.
    pub(crate) fn output_or_focused(&self, name: Option<OutputName>) -> Option<OutputId> {
        let pool = match name {
            Some(name) => self.resolve_output(&OutputRef::Name(name))?,
            None => self.focused,
        };
        self.pools[pool].output.as_ref().map(|slot| slot.id)
    }

    /// Sends the track focus of the focused output's active workspace to
    /// the end of the target output's active workspace. Nothing happens
    /// while a scratchpad has the keyboard.
    pub(crate) fn send_to_output(&mut self, target: &OutputRef, follow: bool) {
        let Some(pool) = self.resolve_output(target).filter(|&p| p != self.focused) else {
            return;
        };
        if self.shown_pad(self.focused).is_some() {
            return;
        }
        let from = (self.focused, self.pools[self.focused].active);
        let to = (pool, self.pools[pool].active);
        if self.transfer_column(from, to) && follow {
            self.focused = pool;
        }
    }

    /// `Next`/`Prev` walk outputs sorted by area origin (x, then y) and
    /// stop at the ends. `Dir` picks, among outputs whose centre lies
    /// strictly that way from the focused output's centre, the nearest
    /// along the direction, then across it, then by id.
    fn resolve_output(&self, target: &OutputRef) -> Option<usize> {
        let current = self.pools[self.focused].output.as_ref()?;
        let connected = || {
            self.pools
                .iter()
                .enumerate()
                .filter_map(|(i, pool)| Some((i, pool.output.as_ref()?)))
        };
        match target {
            OutputRef::Name(name) => connected()
                .find(|(_, slot)| slot.name == *name)
                .map(|(i, _)| i),
            OutputRef::Next | OutputRef::Prev => {
                let mut sorted: Vec<_> = connected().collect();
                sorted.sort_by(|(_, a), (_, b)| {
                    a.area
                        .origin
                        .x
                        .total_cmp(&b.area.origin.x)
                        .then(a.area.origin.y.total_cmp(&b.area.origin.y))
                        .then(a.id.cmp(&b.id))
                });
                let at = sorted.iter().position(|&(i, _)| i == self.focused)?;
                let next = if *target == OutputRef::Next {
                    at.checked_add(1)
                } else {
                    at.checked_sub(1)
                };
                next.and_then(|n| sorted.get(n)).map(|&(i, _)| i)
            }
            OutputRef::Dir(direction) => {
                let from = current.area.center();
                connected()
                    .filter_map(|(i, slot)| {
                        let delta = slot.area.center() - from;
                        let (along, across) = match direction {
                            Direction::Right => (delta.x, delta.y),
                            Direction::Left => (-delta.x, delta.y),
                            Direction::Down => (delta.y, delta.x),
                            Direction::Up => (-delta.y, delta.x),
                        };
                        (along > 0.0).then_some((along, across.abs(), slot.id, i))
                    })
                    .min_by(|a, b| {
                        a.0.total_cmp(&b.0)
                            .then(a.1.total_cmp(&b.1))
                            .then(a.2.cmp(&b.2))
                    })
                    .map(|(.., i)| i)
            }
        }
    }
}
