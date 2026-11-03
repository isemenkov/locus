use locus_core::{
    ColumnSnapshot, OutputSnapshot, OverlaySnapshot, OwnerSnapshot, ScratchpadSnapshot,
    StateSnapshot, WorkspaceSnapshot,
};

use crate::State;
use crate::model::{Home, Location, Owner, workspace_number};

impl State {
    #[must_use]
    pub fn snapshot(&self) -> StateSnapshot {
        let outputs = self
            .pools
            .iter()
            .enumerate()
            .filter_map(|(i, pool)| {
                let slot = pool.output.as_ref()?;
                Some(OutputSnapshot {
                    id: slot.id,
                    name: slot.name.clone(),
                    focused: i == self.focused,
                    area: slot.area,
                    active_workspace: workspace_number(pool.active)?,
                })
            })
            .collect();
        let workspaces = self
            .pools
            .iter()
            .enumerate()
            .flat_map(|(p, pool)| (0..pool.workspaces.len()).map(move |i| (p, i)))
            .filter_map(|(p, i)| self.workspace_snapshot(p, i))
            .collect();
        let overlays = self
            .dialogs
            .iter()
            .filter_map(|&id| {
                let entry = self.windows.get(&id)?;
                let Location::Overlay { owner, .. } = entry.location else {
                    return None;
                };
                let owner = match owner {
                    Owner::Window(window) => OwnerSnapshot::Window(window),
                    Owner::Workspace { pool, workspace } => OwnerSnapshot::Workspace {
                        output: self.pools[pool].output.as_ref().map(|slot| slot.id),
                        number: workspace_number(workspace)?,
                    },
                    Owner::Scratchpad(pad) => {
                        OwnerSnapshot::Scratchpad(self.pads[pad].def.name.clone())
                    }
                };
                Some(OverlaySnapshot {
                    window: id,
                    owner,
                    app_id: entry.props.app_id.clone(),
                    title: entry.props.title.clone(),
                })
            })
            .collect();
        let scratchpads = self
            .pads
            .iter()
            .enumerate()
            .map(|(i, pad)| {
                let props = pad
                    .state
                    .window()
                    .and_then(|id| self.windows.get(&id))
                    .map(|entry| &entry.props);
                ScratchpadSnapshot {
                    name: pad.def.name.clone(),
                    status: self.pad_status(i),
                    output: pad
                        .state
                        .shown_on()
                        .and_then(|p| self.pools[p].output.as_ref())
                        .map(|slot| slot.id),
                    window: pad.state.window(),
                    app_id: props.and_then(|p| p.app_id.clone()),
                    title: props.and_then(|p| p.title.clone()),
                }
            })
            .collect();
        StateSnapshot {
            outputs,
            workspaces,
            overlays,
            scratchpads,
            focused_output: self.pools[self.focused].output.as_ref().map(|s| s.id),
            focused_window: self.keyboard_focus(),
        }
    }

    fn workspace_snapshot(&self, pool: usize, index: usize) -> Option<WorkspaceSnapshot> {
        let p = &self.pools[pool];
        let workspace = &p.workspaces[index];
        let home = Home::Track {
            pool,
            workspace: index,
        };
        let track = p.area().filter(|_| index == p.active).and_then(|area| {
            let style = &self.config.style;
            workspace
                .arrange(style, area)
                .track_snapshot(&workspace.view(style), area)
        });
        Some(WorkspaceSnapshot {
            output: p.output.as_ref().map(|slot| slot.id),
            number: workspace_number(index)?,
            active: index == p.active,
            layout: workspace.layout,
            scroll: workspace.scroll,
            focus: workspace.focus,
            fullscreen: workspace.fullscreen,
            urgent: self.urgent.iter().any(|&id| self.home_of(id) == Some(home)),
            columns: workspace
                .columns
                .iter()
                .map(|column| {
                    let props = self.windows.get(&column.window).map(|e| &e.props);
                    ColumnSnapshot {
                        window: column.window,
                        width: column.width,
                        app_id: props.and_then(|p| p.app_id.clone()),
                        title: props.and_then(|p| p.title.clone()),
                    }
                })
                .collect(),
            track,
        })
    }
}
