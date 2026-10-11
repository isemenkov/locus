use locus_core::{ColumnInfo, ColumnWidth, Logical, Rect, ScrollOffset, TrackSnapshot, WindowId};
use serde::{Deserialize, Serialize};

use crate::{LayoutStyle, resolve_width};

/// One track column: a window and its width. A workspace's track order is
/// a slice of these.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub window: WindowId,
    pub width: ColumnWidth,
}

/// What layout needs to know about a workspace.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceView<'a> {
    /// Track order, left to right. Layouts never reorder it.
    pub columns: &'a [Column],
    /// A window not in `columns` is treated as no focus.
    pub focus: Option<WindowId>,
    /// The workspace's stored scroll, as returned by the last [`Arrangement`].
    pub scroll: ScrollOffset,
    pub style: &'a LayoutStyle,
}

impl WorkspaceView<'_> {
    pub(crate) fn focus_index(&self) -> Option<usize> {
        let focus = self.focus?;
        self.columns.iter().position(|c| c.window == focus)
    }
}

/// Where one window goes, in logical pixels.
///
/// `visible` means the compositor draws it: in Scroll, the column overlaps
/// the area horizontally; in Stack, it is the top window; in Grid, always.
/// Hidden tiles (`visible: false`) keep the rect they would occupy (the
/// full stack rect, or their off-screen track position) so the client is
/// configured with a stable size; the compositor just does not draw them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    pub window: WindowId,
    pub rect: Rect<Logical>,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    /// One per column, in the same order as [`WorkspaceView::columns`].
    pub tiles: Vec<Tile>,
    /// Scroll: clamped to `[0, max(0, track_extent − area.width)]` and moved
    /// minimally to show the focused column. Other layouts pass the input
    /// through, so switching back to Scroll restores the position. The
    /// caller stores it back as the workspace's scroll.
    pub scroll: ScrollOffset,
    /// Scroll only: track length in logical pixels, outer gaps included.
    pub track_extent: Option<f64>,
}

impl Arrangement {
    /// The bar's minimap data for a Scroll arrangement; `None` for other
    /// layouts. `view` and `area` must be the ones passed to `arrange`.
    #[must_use]
    pub fn track_snapshot(
        &self,
        view: &WorkspaceView<'_>,
        area: Rect<Logical>,
    ) -> Option<TrackSnapshot> {
        self.track_extent?;
        Some(TrackSnapshot {
            columns: view
                .columns
                .iter()
                .map(|c| ColumnInfo {
                    window: c.window,
                    width: resolve_width(c.width, area, view.style),
                })
                .collect(),
            scroll: self.scroll,
            viewport_width: area.size.width,
            focused: view.focus_index().map(|i| view.columns[i].window),
        })
    }
}
