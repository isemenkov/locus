use locus_core::{Logical, Size, WindowId, WindowProps, WindowRole};
use locus_layout::Column;

use crate::State;
use crate::model::{Location, Owner, PadState, WindowEntry};

impl State {
    /// Resolves rules once and places the window, in this order: a rule
    /// `scratchpad` naming a defined pad without a window claims it; a
    /// dialog (rule `as_dialog`, else role, parent or fixed size) joins the
    /// overlays; anything else appends to the end of its target track.
    ///
    /// The track target is the rule's output if connected, else the focused
    /// output; then the rule's workspace if it exists, else that output's
    /// active one. The window takes the workspace's focus if the track was
    /// empty, or if it should be focused (rule `focus`, else `focus_new`)
    /// and the workspace is active: a window opening elsewhere never
    /// switches workspaces or outputs, or steals a remembered focus.
    pub(crate) fn map_window(&mut self, id: WindowId, props: WindowProps) {
        let duplicate = self.windows.contains_key(&id);
        debug_assert!(!duplicate, "window {id} mapped twice");
        if duplicate {
            return;
        }
        let effects = self.rules.resolve(&props).effects;

        let pad = effects.scratchpad.as_ref().and_then(|name| {
            self.pads
                .iter()
                .position(|pad| &pad.def.name == name)
                .filter(|&i| self.pads[i].state.window().is_none())
        });
        let location = if let Some(pad) = pad {
            self.claim(pad, id);
            Location::Scratchpad { pad }
        } else if effects.scratchpad.is_none()
            && effects.as_dialog.unwrap_or_else(|| is_dialog(&props))
        {
            self.dialogs.push(id);
            let parent = props.parent.filter(|p| self.windows.contains_key(p));
            let owner = parent
                .or_else(|| self.keyboard_focus())
                .map_or_else(|| self.workspace_owner(), Owner::Window);
            Location::Overlay {
                owner,
                parent,
                size: None,
            }
        } else {
            let pool = effects
                .output
                .as_ref()
                .and_then(|name| {
                    self.pools.iter().position(|pool| {
                        pool.output.as_ref().is_some_and(|slot| slot.name == *name)
                    })
                })
                .unwrap_or(self.focused);
            let target = &mut self.pools[pool];
            let workspace = effects
                .workspace
                .map(|n| usize::from(n.get().get()) - 1)
                .filter(|&i| i < target.workspaces.len())
                .unwrap_or(target.active);
            let focus =
                effects.focus.unwrap_or(self.config.focus_new) && workspace == target.active;
            let ws = &mut target.workspaces[workspace];
            ws.columns.push(Column {
                window: id,
                width: effects.width.unwrap_or(self.config.default_width),
            });
            if focus || ws.focus.is_none() {
                ws.focus = Some(id);
            }
            if let Some(layout) = effects.layout {
                ws.layout = layout;
            }
            Location::Track { pool, workspace }
        };
        self.windows.insert(
            id,
            WindowEntry {
                props,
                location,
                configured: None,
            },
        );
    }

    /// Records a dialog's committed size; other windows ignore it.
    pub(crate) fn size_changed(&mut self, id: WindowId, reported: Size<Logical>) {
        if let Some(WindowEntry {
            location: Location::Overlay { size, .. },
            ..
        }) = self.windows.get_mut(&id)
        {
            *size = Some(reported);
        }
    }

    /// The focused output's active workspace as a dialog owner.
    pub(crate) fn workspace_owner(&self) -> Owner {
        Owner::Workspace {
            pool: self.focused,
            workspace: self.pools[self.focused].active,
        }
    }

    /// A pending pad shows its window; a pad nobody toggled keeps it hidden.
    fn claim(&mut self, pad: usize, window: WindowId) {
        let pending = matches!(self.pads[pad].state, PadState::Pending { .. });
        self.pads[pad].state = PadState::Hidden { window };
        if pending && let Some(pool) = self.pad_target(pad) {
            self.show(pad, window, pool);
        }
    }
}

fn is_dialog(props: &WindowProps) -> bool {
    props.role == WindowRole::Dialog
        || props.parent.is_some()
        || (props.min_size.is_some() && props.min_size == props.max_size)
}
