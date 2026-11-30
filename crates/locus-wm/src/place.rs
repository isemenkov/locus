use std::collections::BTreeMap;

use locus_core::hash::FastMap;
use locus_core::{LayoutKind, Logical, Rect, Size, WindowId, WindowProps, WindowRole};
use locus_layout::{Column, LayoutStyle};

use crate::State;
use crate::model::{
    AppRef, AppState, Configured, Home, Landing, Location, Owner, PadState, PendingWindow,
    WindowEntry, Workspace,
};

impl State {
    /// Remembers a window that has not drawn yet; [`State::settle`] predicts
    /// where it lands.
    pub(crate) fn pend_window(&mut self, id: WindowId, props: WindowProps) {
        let duplicate = self.windows.contains_key(&id) || self.pending.contains_key(&id);
        debug_assert!(!duplicate, "window {id} pending twice");
        if !duplicate {
            self.pending.insert(
                id,
                PendingWindow {
                    props,
                    fullscreen: false,
                    landing: Landing::default(),
                },
            );
        }
    }

    /// Re-predicts every pending window by mapping it, alone, on a copy of
    /// the model, so the prediction is what [`State::map_window`] would do.
    pub(crate) fn predict(&mut self) {
        let landings: Vec<(WindowId, Landing)> = self
            .pending
            .iter()
            .map(|(&id, pending)| {
                (
                    id,
                    self.landing(id, pending.props.clone(), pending.fullscreen),
                )
            })
            .collect();
        for (id, landing) in landings {
            if let Some(pending) = self.pending.get_mut(&id) {
                pending.landing = landing;
            }
        }
    }

    fn landing(&self, id: WindowId, props: WindowProps, fullscreen: bool) -> Landing {
        let mut model = Self {
            config: self.config.clone(),
            rules: self.rules.clone(),
            pools: self.pools.clone(),
            focused: self.focused,
            windows: self.windows.clone(),
            dialogs: self.dialogs.clone(),
            pads: self.pads.clone(),
            urgent: self.urgent.clone(),
            presets: self.presets.clone(),
            queue: self.queue.clone(),
            pending: BTreeMap::new(),
            observed: None,
        };
        model.map_window(id, props, fullscreen);
        let settled = model.settle();
        let Some(entry) = model.windows.get(&id) else {
            return Landing::default();
        };
        let pool =
            settled
                .frame
                .drawn
                .get(&id)
                .map(|&(pool, _)| pool)
                .or(match model.home_of(id) {
                    Some(Home::Track { pool, .. }) => Some(pool),
                    _ => None,
                });
        Landing {
            configured: entry.configured.map(|c| Configured { visible: true, ..c }),
            output: pool.and_then(|p| Some(model.pools[p].output.as_ref()?.id)),
            pad: match entry.location {
                Location::Scratchpad { pad } => Some(pad),
                Location::Track { .. } | Location::Overlay { .. } => None,
            },
            app: model.presets.iter().enumerate().find_map(|(preset, p)| {
                let app = p
                    .apps
                    .iter()
                    .position(|slot| slot.state == AppState::Claimed { window: id })?;
                Some(AppRef { preset, app })
            }),
        }
    }

    /// Resolves rules once and places the window, in this order: a window
    /// that is no dialog and matches the rule of the waiting preset app, else
    /// of the first late one, is that app's, and its rule's effects override the global ones as a tile; a
    /// rule `scratchpad` naming a defined pad without a window claims it; a
    /// dialog (rule `as_dialog`, else role, parent or fixed size) joins the
    /// overlays; anything else joins its target track: with a rule `slot`
    /// before the first column whose window has a higher slot, else at the
    /// end. Unslotted columns are not compared.
    ///
    /// The track target is the rule's output if connected, else the focused
    /// output; then the rule's workspace if it exists, else that output's
    /// active one. The window takes the workspace's focus if the track was
    /// empty, or if it should be focused (rule `focus`, else `focus_new`)
    /// and the workspace is active: a window opening elsewhere never
    /// switches workspaces or outputs, or steals a remembered focus. A
    /// window that takes the focus from another column remembers it, so
    /// closing it returns the focus there. A tile that asked for
    /// fullscreen before it drew enters it when it takes the focus. A
    /// scrolling track that inserts an unfocused column before its focus
    /// scrolls with it, so the focus stays where it is drawn. Rules
    /// `above_scratchpad` and `slot` are kept for tiles only.
    pub(crate) fn map_window(&mut self, id: WindowId, props: WindowProps, fullscreen: bool) {
        let duplicate = self.windows.contains_key(&id);
        debug_assert!(!duplicate, "window {id} mapped twice");
        if duplicate {
            return;
        }
        let mut effects = self.rules.resolve(&props).effects;
        let dialog = effects.as_dialog.unwrap_or_else(|| is_dialog(&props));
        if !dialog && let Some(app) = self.preset_claim(&props) {
            let slot = &mut self.presets[app.preset].apps[app.app];
            slot.state = AppState::Claimed { window: id };
            effects.merge(&slot.effects);
            effects.scratchpad = None;
            effects.as_dialog = Some(false);
        }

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
            let area = target.area();
            let ws = &mut target.workspaces[workspace];
            let column = Column {
                window: id,
                width: effects.width.unwrap_or(self.config.default_width),
            };
            let index = slot_index(&ws.columns, &self.windows, effects.slot);
            let keep_view = area.filter(|_| !focus && ws.layout == LayoutKind::Scroll);
            insert_keeping_view(ws, index, column, &self.config.style, keep_view);
            if focus || ws.focus.is_none() {
                ws.origin = ws.focus.map(|origin| (id, origin));
                ws.focus = Some(id);
            }
            if fullscreen && ws.focus == Some(id) {
                ws.fullscreen = Some(id);
            }
            if let Some(layout) = effects.layout {
                ws.layout = layout;
            }
            Location::Track { pool, workspace }
        };
        let above_scratchpad =
            matches!(location, Location::Track { .. }) && effects.above_scratchpad.unwrap_or(false);
        self.windows.insert(
            id,
            WindowEntry {
                props,
                location,
                configured: None,
                reported: None,
                above_scratchpad,
                slot: effects
                    .slot
                    .filter(|_| matches!(location, Location::Track { .. })),
            },
        );
    }

    /// A tile that is its workspace's track focus enters or leaves
    /// fullscreen; a pending window keeps the request for its map. Other
    /// windows are ignored.
    pub(crate) fn set_fullscreen(&mut self, id: WindowId, on: bool) {
        if let Some(pending) = self.pending.get_mut(&id) {
            pending.fullscreen = on;
            return;
        }
        let Some(Location::Track { pool, workspace }) = self.windows.get(&id).map(|e| e.location)
        else {
            return;
        };
        let ws = &mut self.pools[pool].workspaces[workspace];
        if on && ws.focus == Some(id) {
            ws.fullscreen = Some(id);
        } else if !on && ws.fullscreen == Some(id) {
            ws.fullscreen = None;
        }
    }

    /// Records a window's committed size: it places dialogs and centres a
    /// fullscreen window that draws smaller than its output.
    pub(crate) fn size_changed(&mut self, id: WindowId, reported: Size<Logical>) {
        let Some(entry) = self.windows.get_mut(&id) else {
            return;
        };
        entry.reported = Some(reported);
        if let Location::Overlay { size, .. } = &mut entry.location {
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

/// Before the first column whose window has a higher slot than `slot`,
/// else the end.
fn slot_index(
    columns: &[Column],
    windows: &FastMap<WindowId, WindowEntry>,
    slot: Option<u8>,
) -> usize {
    slot.and_then(|slot| {
        columns.iter().position(|c| {
            windows
                .get(&c.window)
                .and_then(|e| e.slot)
                .is_some_and(|s| s > slot)
        })
    })
    .unwrap_or(columns.len())
}

/// Inserts `column` at `index`; with `keep_view`, shifts the scroll by
/// how far that moved the focus, so the focus stays where it is drawn.
fn insert_keeping_view(
    ws: &mut Workspace,
    index: usize,
    column: Column,
    style: &LayoutStyle,
    keep_view: Option<Rect<Logical>>,
) {
    let keep_view = keep_view.filter(|_| index < ws.columns.len());
    let before = keep_view.and_then(|area| focus_x(ws, style, area));
    ws.columns.insert(index, column);
    if let (Some(area), Some(before)) = (keep_view, before)
        && let Some(after) = focus_x(ws, style, area)
    {
        ws.scroll.0 += after - before;
    }
}

/// Where the track focus of `ws` is drawn with its stored scroll.
fn focus_x(ws: &Workspace, style: &LayoutStyle, area: Rect<Logical>) -> Option<f64> {
    let focus = ws.focus?;
    ws.arrange(style, area)
        .tiles
        .into_iter()
        .find(|tile| tile.window == focus)
        .map(|tile| tile.rect.min_x())
}

fn is_dialog(props: &WindowProps) -> bool {
    props.role == WindowRole::Dialog
        || props.parent.is_some()
        || (props.min_size.is_some() && props.min_size == props.max_size)
}
