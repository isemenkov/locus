//! The window-management state as one serializable value: the payload of
//! `locusctl debug state` and of the IPC `State` reply. Plain data; the
//! window-management core builds it.

use serde::{Deserialize, Serialize};

use crate::{
    ColumnWidth, LayoutKind, Logical, OutputId, OutputName, Rect, ScratchpadName, ScratchpadStatus,
    ScrollOffset, TrackSnapshot, WindowId, WorkspaceNumber,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateSnapshot {
    /// Connected outputs, oldest first; the first one is the primary.
    pub outputs: Vec<OutputSnapshot>,
    /// Every output's workspaces in output order, numbered from 1.
    pub workspaces: Vec<WorkspaceSnapshot>,
    /// Dialogs in map order, oldest first.
    pub overlays: Vec<OverlaySnapshot>,
    /// In configuration order.
    pub scratchpads: Vec<ScratchpadSnapshot>,
    /// `None` while no output is connected.
    pub focused_output: Option<OutputId>,
    pub focused_window: Option<WindowId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputSnapshot {
    pub id: OutputId,
    pub name: OutputName,
    pub focused: bool,
    pub area: Rect<Logical>,
    pub active_workspace: WorkspaceNumber,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    /// `None` while no output is connected.
    pub output: Option<OutputId>,
    pub number: WorkspaceNumber,
    /// Shown on its output (not necessarily the focused output).
    pub active: bool,
    pub layout: LayoutKind,
    pub scroll: ScrollOffset,
    /// The track focus, remembered while the workspace is inactive.
    pub focus: Option<WindowId>,
    /// One of its windows or dialogs is urgent.
    pub urgent: bool,
    pub columns: Vec<ColumnSnapshot>,
    /// Resolved minimap data while the workspace is shown on an output in
    /// the Scroll layout; equal to its last `TrackChanged`.
    #[serde(default)]
    pub track: Option<TrackSnapshot>,
    /// The window covering the whole output while the workspace is shown;
    /// always `focus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen: Option<WindowId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnSnapshot {
    pub window: WindowId,
    pub width: ColumnWidth,
    pub app_id: Option<String>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverlaySnapshot {
    pub window: WindowId,
    pub owner: OwnerSnapshot,
    pub app_id: Option<String>,
    pub title: Option<String>,
}

/// What a dialog is shown with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerSnapshot {
    Window(WindowId),
    Workspace {
        output: Option<OutputId>,
        number: WorkspaceNumber,
    },
    Scratchpad(ScratchpadName),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScratchpadSnapshot {
    pub name: ScratchpadName,
    pub status: ScratchpadStatus,
    /// The output it is open on.
    pub output: Option<OutputId>,
    pub window: Option<WindowId>,
    /// The window's, while it has one.
    pub app_id: Option<String>,
    pub title: Option<String>,
}
