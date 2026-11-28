use std::sync::Arc;
use std::time::Instant;

use locus_core::{
    LayoutKind, Logical, OutputId, OutputName, Rect, Scale, ScrollOffset, Size, WindowId,
    WindowProps, WorkspaceId, WorkspaceNumber,
};
use locus_layout::{Arrangement, Column, LayoutStyle, WorkspaceView, arrange};
use locus_rules::{RuleEffects, RuleSet};

use crate::WmConfig;
use crate::config::{PresetDef, ScratchpadDef};

#[derive(Clone, Debug)]
pub(crate) struct OutputSlot {
    pub(crate) id: OutputId,
    pub(crate) name: OutputName,
    pub(crate) area: Rect<Logical>,
    /// The whole output, bar zones included: what a fullscreen window
    /// covers.
    pub(crate) bounds: Rect<Logical>,
    pub(crate) scale: Scale,
}

#[derive(Clone, Debug)]
pub(crate) struct Workspace {
    pub(crate) layout: LayoutKind,
    pub(crate) columns: Vec<Column>,
    pub(crate) focus: Option<WindowId>,
    pub(crate) scroll: ScrollOffset,
    /// `(opened, origin)`: `opened` took the focus from `origin` when it
    /// mapped and has held it since.
    pub(crate) origin: Option<(WindowId, WindowId)>,
    /// The column drawn over the whole output; always the track focus.
    pub(crate) fullscreen: Option<WindowId>,
}

impl Workspace {
    pub(crate) fn new(layout: LayoutKind) -> Self {
        Self {
            layout,
            columns: Vec::new(),
            focus: None,
            scroll: ScrollOffset::default(),
            origin: None,
            fullscreen: None,
        }
    }

    pub(crate) fn view<'a>(&'a self, style: &'a LayoutStyle) -> WorkspaceView<'a> {
        WorkspaceView {
            columns: &self.columns,
            focus: self.focus,
            scroll: self.scroll,
            style,
        }
    }

    pub(crate) fn arrange(&self, style: &LayoutStyle, area: Rect<Logical>) -> Arrangement {
        arrange(self.layout, &self.view(style), area)
    }

    pub(crate) fn position(&self, id: WindowId) -> Option<usize> {
        self.columns.iter().position(|c| c.window == id)
    }

    pub(crate) fn focus_index(&self) -> Option<usize> {
        self.position(self.focus?)
    }

    /// Removes `id`'s column. If it had focus, the column it took the focus
    /// from at map gets it back while that is still here; else the column
    /// that takes its index, else the one to its left.
    pub(crate) fn remove(&mut self, id: WindowId) -> Option<Column> {
        let i = self.position(id)?;
        let column = self.columns.remove(i);
        if self.focus == Some(id) {
            let origin = self
                .origin
                .filter(|&(opened, _)| opened == id)
                .map(|(_, origin)| origin)
                .filter(|&origin| self.position(origin).is_some());
            self.focus = origin.or_else(|| {
                self.columns
                    .get(i)
                    .or_else(|| i.checked_sub(1).and_then(|j| self.columns.get(j)))
                    .map(|c| c.window)
            });
        }
        self.forget_stale_origin();
        Some(column)
    }

    /// Ends fullscreen once its window lost the track focus or left.
    pub(crate) fn forget_stale_fullscreen(&mut self) {
        if self.fullscreen.is_some() && self.fullscreen != self.focus {
            self.fullscreen = None;
        }
    }

    /// Drops the origin once its window lost the focus or the origin left.
    pub(crate) fn forget_stale_origin(&mut self) {
        if let Some((opened, origin)) = self.origin
            && (self.focus != Some(opened) || self.position(origin).is_none())
        {
            self.origin = None;
        }
    }
}

/// One output's workspaces. With `output: None` the pool is parked: it keeps
/// its memory until an output adopts it. Only the sole pool can be parked.
#[derive(Clone, Debug)]
pub(crate) struct Pool {
    pub(crate) output: Option<OutputSlot>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) active: usize,
    pub(crate) previous: Option<usize>,
}

impl Pool {
    pub(crate) fn new(config: &WmConfig, output: Option<OutputSlot>) -> Self {
        Self {
            output,
            workspaces: (0..config.workspaces.get())
                .map(|_| Workspace::new(config.default_layout))
                .collect(),
            active: 0,
            previous: None,
        }
    }

    pub(crate) fn set_active(&mut self, index: usize) {
        if index != self.active {
            self.previous = Some(self.active);
            self.active = index;
        }
    }

    pub(crate) fn area(&self) -> Option<Rect<Logical>> {
        self.output.as_ref().map(|slot| slot.area)
    }

    pub(crate) fn bounds(&self) -> Option<Rect<Logical>> {
        self.output.as_ref().map(|slot| slot.bounds)
    }

    pub(crate) fn workspace_id(&self, index: usize) -> Option<WorkspaceId> {
        Some(WorkspaceId {
            output: self.output.as_ref()?.id,
            number: workspace_number(index)?,
        })
    }

    pub(crate) fn active(&self) -> &Workspace {
        &self.workspaces[self.active]
    }

    pub(crate) fn active_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active]
    }
}

pub(crate) fn workspace_number(index: usize) -> Option<WorkspaceNumber> {
    WorkspaceNumber::new(u8::try_from(index + 1).ok()?)
}

#[derive(Clone, Debug)]
pub(crate) struct WindowEntry {
    pub(crate) props: WindowProps,
    pub(crate) location: Location,
    /// What the compositor was last told.
    pub(crate) configured: Option<Configured>,
    /// The last size the client committed.
    pub(crate) reported: Option<Size<Logical>>,
    /// A tile drawn above the open scratchpad while it is the track focus.
    pub(crate) above_scratchpad: bool,
    /// The rule slot a tile mapped with; later tiles are inserted by it.
    pub(crate) slot: Option<u8>,
}

/// A window's configure: content size, whether it is drawn, and whether
/// it is fullscreen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Configured {
    pub(crate) size: Size<Logical>,
    pub(crate) visible: bool,
    pub(crate) fullscreen: bool,
}

impl Configured {
    pub(crate) fn new(size: Size<Logical>, visible: bool) -> Self {
        Self {
            size,
            visible,
            fullscreen: false,
        }
    }
}

/// A window known before its first buffer, and where it would land if it
/// mapped now.
#[derive(Clone, Debug)]
pub(crate) struct PendingWindow {
    pub(crate) props: WindowProps,
    /// Asked for fullscreen before it drew.
    pub(crate) fullscreen: bool,
    pub(crate) landing: Landing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Landing {
    /// Always drawn: a client told it is suspended before its first buffer
    /// may never draw, so it never maps.
    pub(crate) configured: Option<Configured>,
    pub(crate) output: Option<OutputId>,
    /// The scratchpad it would claim.
    pub(crate) pad: Option<usize>,
    /// The waiting or late preset app it would claim.
    pub(crate) app: Option<AppRef>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Location {
    Track {
        pool: usize,
        workspace: usize,
    },
    /// A dialog. `parent` is what it is centred on; `size` is the last size
    /// the client reported.
    Overlay {
        owner: Owner,
        parent: Option<WindowId>,
        size: Option<Size<Logical>>,
    },
    Scratchpad {
        pad: usize,
    },
}

/// What a dialog is shown with: it is drawn exactly when its owner is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Window(WindowId),
    Workspace { pool: usize, workspace: usize },
    Scratchpad(usize),
}

/// Where a dialog's owner chain ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Home {
    Track { pool: usize, workspace: usize },
    Pad(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Pad {
    pub(crate) def: ScratchpadDef,
    pub(crate) state: PadState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadState {
    Empty,
    /// Spawned at `since`; the window shows when it maps.
    Pending {
        since: Instant,
    },
    Hidden {
        window: WindowId,
    },
    Shown {
        window: WindowId,
        pool: usize,
    },
}

impl PadState {
    pub(crate) fn window(self) -> Option<WindowId> {
        match self {
            Self::Hidden { window } | Self::Shown { window, .. } => Some(window),
            Self::Empty | Self::Pending { .. } => None,
        }
    }

    pub(crate) fn shown_on(self) -> Option<usize> {
        match self {
            Self::Shown { pool, .. } => Some(pool),
            _ => None,
        }
    }
}

/// A preset and the state of each of its apps, index-aligned with
/// `def.apps`.
#[derive(Clone, Debug)]
pub(crate) struct Preset {
    pub(crate) def: PresetDef,
    pub(crate) apps: Vec<PresetSlot>,
}

#[derive(Clone, Debug)]
pub(crate) struct PresetSlot {
    /// The app's rule alone; empty when it does not compile.
    pub(crate) matcher: Arc<RuleSet>,
    pub(crate) effects: RuleEffects,
    pub(crate) state: AppState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppState {
    Idle,
    Queued,
    /// Launched at `since`; the next matching window that maps is its own.
    Waiting {
        since: Instant,
    },
    Claimed {
        window: WindowId,
    },
    /// Gave up at `since`; for [`PRESET_LATE_CLAIM`](crate::preset::PRESET_LATE_CLAIM)
    /// the next matching window no waiting app takes is still its own.
    Late {
        since: Instant,
    },
}

/// One app of one preset, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AppRef {
    pub(crate) preset: usize,
    pub(crate) app: usize,
}
