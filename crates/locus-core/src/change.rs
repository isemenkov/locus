use serde::{Deserialize, Serialize};

use crate::{
    LayoutKind, Logical, OutputId, OutputName, Rect, ScratchpadName, ScrollOffset, WindowId,
    WorkspaceId,
};

/// Observable state transition, broadcast to the bar and IPC subscribers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateChange {
    WorkspaceFocused {
        workspace: WorkspaceId,
    },
    LayoutChanged {
        workspace: WorkspaceId,
        layout: LayoutKind,
    },
    FocusChanged {
        window: Option<WindowId>,
    },
    TitleChanged {
        window: WindowId,
        title: Option<String>,
    },
    TrackChanged {
        workspace: WorkspaceId,
        track: TrackSnapshot,
    },
    ScratchpadChanged {
        name: ScratchpadName,
        status: ScratchpadStatus,
    },
    Urgent {
        window: WindowId,
    },
    OutputsChanged {
        outputs: Vec<OutputInfo>,
    },
}

/// What the bar's minimap needs to draw a track without redoing layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackSnapshot {
    pub columns: Vec<ColumnInfo>,
    pub scroll: ScrollOffset,
    /// Logical pixels.
    pub viewport_width: f64,
    pub focused: Option<WindowId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnInfo {
    pub window: WindowId,
    /// Resolved width in logical pixels.
    pub width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScratchpadStatus {
    Closed,
    /// Spawned, waiting for its window to map.
    Pending,
    Open,
    Urgent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub id: OutputId,
    pub name: OutputName,
    pub focused: bool,
    /// Usable region in the global logical space, bar zones excluded.
    pub area: Rect<Logical>,
}
