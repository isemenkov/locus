use locus_core::{Logical, Point, Rect, ScrollOffset, Size};

use crate::style::inset;
use crate::{Arrangement, Tile, WorkspaceView, resolve_width};

const EPSILON: f64 = 1e-9;

pub(crate) fn arrange(view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement {
    let inner_gap = view.style.inner_gap();
    let viewport = inset(area, view.style.outer_gap());
    let lead = viewport.origin.x - area.origin.x;

    let mut starts = Vec::with_capacity(view.columns.len());
    let mut widths = Vec::with_capacity(view.columns.len());
    let mut x = lead;
    for column in view.columns {
        let width = resolve_width(column.width, area, view.style);
        starts.push(x);
        widths.push(width);
        x += width + inner_gap;
    }
    let extent = if view.columns.is_empty() {
        2.0 * lead
    } else {
        x - inner_gap + lead
    };

    let max_scroll = (extent - area.size.width).max(0.0);
    let clamp = |s: f64| {
        if s.is_nan() {
            0.0
        } else {
            s.clamp(0.0, max_scroll)
        }
    };
    let mut scroll = clamp(view.scroll.0);
    if let Some(i) = view.focus_index() {
        let show_left = starts[i] - lead;
        let show_right = starts[i] + widths[i] + lead - area.size.width;
        if scroll > show_left + EPSILON {
            scroll = show_left;
        } else if scroll < show_right - EPSILON {
            scroll = show_right;
        }
        scroll = clamp(scroll);
    }

    let tiles = view
        .columns
        .iter()
        .zip(starts.iter().zip(&widths))
        .map(|(column, (&start, &width))| {
            let rect = Rect::new(
                Point::new(area.origin.x + start - scroll, viewport.origin.y),
                Size::new(width, viewport.size.height),
            );
            Tile {
                window: column.window,
                rect,
                visible: rect.min_x() < area.max_x() && area.min_x() < rect.max_x(),
            }
        })
        .collect();

    Arrangement {
        tiles,
        scroll: ScrollOffset(scroll),
        track_extent: Some(extent),
    }
}
