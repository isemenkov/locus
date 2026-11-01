use locus_core::WindowId;

use crate::State;
use crate::model::{Home, Location, Owner, PadState};

impl State {
    /// Makes `id` the keyboard focus. A tile's output takes focus, its
    /// workspace becomes active (hiding a scratchpad open there) and its
    /// column the track focus; a dialog does the same for the end of its
    /// owner chain and is raised with its ancestors; a hidden scratchpad
    /// window opens. What the focus stack derives from that wins, so a
    /// workspace-owned dialog still keeps the keyboard. Unknown windows and
    /// windows without an output are ignored.
    pub(crate) fn focus_window(&mut self, id: WindowId) {
        if self.keyboard_focus() == Some(id) {
            return;
        }
        let Some(home) = self.home_of(id) else {
            return;
        };
        match home {
            Home::Track { pool, workspace } => {
                if self.pools[pool].output.is_none() {
                    return;
                }
                self.hide_pads_on(pool);
                self.focused = pool;
                self.pools[pool].set_active(workspace);
                if let Some(root) = self.chain_root(id) {
                    self.pools[pool].workspaces[workspace].focus = Some(root);
                }
            }
            Home::Pad(pad) => match self.pads[pad].state {
                PadState::Hidden { window } => {
                    let Some(pool) = self.pad_target(pad) else {
                        return;
                    };
                    self.show(pad, window, pool);
                }
                PadState::Shown { pool, .. } => self.focused = pool,
                PadState::Empty | PadState::Pending { .. } => return,
            },
        }
        self.raise_chain(id);
    }

    /// The tile at the end of `id`'s owner chain; `None` for a chain ending
    /// in a workspace or scratchpad.
    fn chain_root(&self, id: WindowId) -> Option<WindowId> {
        let mut window = id;
        for _ in 0..=self.dialogs.len() {
            match self.windows.get(&window)?.location {
                Location::Track { .. } => return Some(window),
                Location::Overlay {
                    owner: Owner::Window(owner),
                    ..
                } => window = owner,
                Location::Overlay { .. } | Location::Scratchpad { .. } => return None,
            }
        }
        None
    }

    /// Raises `id` and the dialogs it is owned through, outermost first,
    /// so `id` is the newest of its chain. Each raised dialog takes its own
    /// dialogs along, so owners stay before what they own in map order.
    fn raise_chain(&mut self, id: WindowId) {
        let mut chain = Vec::new();
        let mut window = id;
        while let Some(Location::Overlay { owner, .. }) =
            self.windows.get(&window).map(|entry| entry.location)
        {
            if chain.contains(&window) {
                break;
            }
            chain.push(window);
            match owner {
                Owner::Window(next) => window = next,
                Owner::Workspace { .. } | Owner::Scratchpad(_) => break,
            }
        }
        for dialog in chain.into_iter().rev() {
            self.raise_tree(dialog, self.dialogs.len());
        }
    }

    fn raise_tree(&mut self, dialog: WindowId, depth: usize) {
        self.dialogs.retain(|&d| d != dialog);
        self.dialogs.push(dialog);
        let Some(depth) = depth.checked_sub(1) else {
            return;
        };
        let children: Vec<WindowId> = self
            .dialogs
            .iter()
            .copied()
            .filter(|&d| self.owner(d) == Some(Owner::Window(dialog)))
            .collect();
        for child in children {
            self.raise_tree(child, depth);
        }
    }
}
