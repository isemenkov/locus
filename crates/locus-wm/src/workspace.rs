use locus_core::{LayoutKind, WorkspaceRef};

use crate::State;
use crate::model::Location;

impl State {
    pub(crate) fn focus_workspace(&mut self, target: WorkspaceRef) {
        if let Some(index) = self.resolve_workspace(target) {
            self.pools[self.focused].set_active(index);
        }
    }

    pub(crate) fn send_to_workspace(&mut self, target: WorkspaceRef, follow: bool) {
        let pool = self.focused;
        let source = self.pools[pool].active;
        let Some(target) = self.resolve_workspace(target).filter(|&t| t != source) else {
            return;
        };
        if self.transfer_column((pool, source), (pool, target)) && follow {
            self.pools[pool].set_active(target);
        }
    }

    /// Moves `from`'s focused column, width kept, to the end of `to` and
    /// makes it that workspace's focus. The source refocuses as on close;
    /// the column's dialogs follow it by ownership. `false` if `from` is
    /// empty.
    pub(crate) fn transfer_column(&mut self, from: (usize, usize), to: (usize, usize)) -> bool {
        let source = &mut self.pools[from.0].workspaces[from.1];
        let Some(column) = source.focus.and_then(|id| source.remove(id)) else {
            return false;
        };
        let destination = &mut self.pools[to.0].workspaces[to.1];
        destination.columns.push(column);
        destination.focus = Some(column.window);
        if let Some(entry) = self.windows.get_mut(&column.window) {
            entry.location = Location::Track {
                pool: to.0,
                workspace: to.1,
            };
        }
        true
    }

    pub(crate) fn set_layout(&mut self, layout: LayoutKind) {
        self.pools[self.focused].active_mut().layout = layout;
    }

    /// `Next`/`Prev` stop at the ends; numbers past the pool and `Last`
    /// without history are `None`.
    fn resolve_workspace(&self, target: WorkspaceRef) -> Option<usize> {
        let pool = &self.pools[self.focused];
        let count = pool.workspaces.len();
        match target {
            WorkspaceRef::Number(n) => Some(usize::from(n.get().get()) - 1).filter(|&i| i < count),
            WorkspaceRef::Next => Some(pool.active + 1).filter(|&i| i < count),
            WorkspaceRef::Prev => pool.active.checked_sub(1),
            WorkspaceRef::Last => pool.previous.filter(|&i| i < count),
        }
    }
}
