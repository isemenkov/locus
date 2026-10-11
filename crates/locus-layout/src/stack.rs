use locus_core::{Logical, Rect};

use crate::style::inset;
use crate::{Arrangement, Tile, WorkspaceView};

pub(crate) fn arrange(view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement {
    let rect = inset(area, view.style.outer_gap());
    let top = view.focus_index().unwrap_or(0);
    Arrangement {
        tiles: view
            .columns
            .iter()
            .enumerate()
            .map(|(i, column)| Tile {
                window: column.window,
                rect,
                visible: i == top,
            })
            .collect(),
        scroll: view.scroll,
        track_extent: None,
    }
}
