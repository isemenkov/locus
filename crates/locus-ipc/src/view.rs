use locus_core::{
    OutputId, OwnerSnapshot, StateSnapshot, WindowId, WorkspaceNumber, WorkspaceSnapshot,
};

use crate::{WindowInfo, WindowKind};

/// The `workspaces` reply: every workspace in output order.
#[must_use]
pub fn workspaces(state: &StateSnapshot) -> Vec<WorkspaceSnapshot> {
    state.workspaces.clone()
}

/// The `windows` reply: tiles in workspace and column order, then dialogs
/// in map order, then scratchpad windows in configuration order.
#[must_use]
pub fn windows(state: &StateSnapshot) -> Vec<WindowInfo> {
    let focused = |id: WindowId| state.focused_window == Some(id);
    let mut out: Vec<WindowInfo> = Vec::new();
    for workspace in &state.workspaces {
        for column in &workspace.columns {
            out.push(WindowInfo {
                id: column.window,
                app_id: column.app_id.clone(),
                title: column.title.clone(),
                kind: WindowKind::Tile,
                output: workspace.output,
                workspace: Some(workspace.number),
                focused: focused(column.window),
            });
        }
    }
    for overlay in &state.overlays {
        let (output, workspace) = placement(state, &overlay.owner);
        out.push(WindowInfo {
            id: overlay.window,
            app_id: overlay.app_id.clone(),
            title: overlay.title.clone(),
            kind: WindowKind::Dialog,
            output,
            workspace,
            focused: focused(overlay.window),
        });
    }
    for pad in &state.scratchpads {
        let Some(window) = pad.window else {
            continue;
        };
        out.push(WindowInfo {
            id: window,
            app_id: pad.app_id.clone(),
            title: pad.title.clone(),
            kind: WindowKind::Scratchpad,
            output: pad.output,
            workspace: None,
            focused: focused(window),
        });
    }
    out
}

/// The output and workspace a dialog is shown with, following owners that
/// are themselves dialogs.
fn placement(
    state: &StateSnapshot,
    owner: &OwnerSnapshot,
) -> (Option<OutputId>, Option<WorkspaceNumber>) {
    let mut owner = owner;
    for _ in 0..=state.overlays.len() {
        match owner {
            OwnerSnapshot::Workspace { output, number } => return (*output, Some(*number)),
            OwnerSnapshot::Scratchpad(name) => {
                let output = state
                    .scratchpads
                    .iter()
                    .find(|pad| &pad.name == name)
                    .and_then(|pad| pad.output);
                return (output, None);
            }
            OwnerSnapshot::Window(window) => {
                if let Some(workspace) = state
                    .workspaces
                    .iter()
                    .find(|ws| ws.columns.iter().any(|c| c.window == *window))
                {
                    return (workspace.output, Some(workspace.number));
                }
                if let Some(pad) = state.scratchpads.iter().find(|p| p.window == Some(*window)) {
                    return (pad.output, None);
                }
                match state.overlays.iter().find(|o| o.window == *window) {
                    Some(parent) => owner = &parent.owner,
                    None => return (None, None),
                }
            }
        }
    }
    (None, None)
}
