use locus_core::{Logical, Point, Rect, Size};

use crate::style::inset;
use crate::{Arrangement, Tile, WorkspaceView};

pub(crate) fn arrange(view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement {
    let n = view.columns.len();
    let gap = view.style.inner_gap();
    let inner = inset(area, view.style.outer_gap());
    let cols = column_count(n);
    let rows = n.div_ceil(cols.max(1));

    let row_spans = split(inner.origin.y, inner.size.height, rows, gap);
    let tiles = view
        .columns
        .chunks(cols.max(1))
        .zip(row_spans)
        .flat_map(|(row, (y, height))| {
            split(inner.origin.x, inner.size.width, row.len(), gap)
                .into_iter()
                .zip(row)
                .map(move |((x, width), column)| Tile {
                    window: column.window,
                    rect: Rect::new(Point::new(x, y), Size::new(width, height)),
                    visible: true,
                })
        })
        .collect();

    Arrangement {
        tiles,
        scroll: view.scroll,
        track_extent: None,
    }
}

/// Smallest `c` with `c·c >= n`, i.e. `ceil(sqrt(n))` without float rounding.
fn column_count(n: usize) -> usize {
    let mut c = 0;
    while c * c < n {
        c += 1;
    }
    c
}

/// Splits `[origin, origin + len]` into `count` equal spans separated by
/// `gap`. If the gaps leave less than 1 px per span, they are dropped.
fn split(origin: f64, len: f64, count: usize, gap: f64) -> Vec<(f64, f64)> {
    if count == 0 {
        return Vec::new();
    }
    let k = count_f64(count);
    let mut gap = gap;
    let mut size = (len - gap * (k - 1.0)) / k;
    if size < 1.0 {
        gap = 0.0;
        size = len / k;
    }
    (0..count)
        .map(|i| (origin + count_f64(i) * (size + gap), size))
        .collect()
}

fn count_f64(n: usize) -> f64 {
    u32::try_from(n).map_or(f64::from(u32::MAX), f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_count_is_ceil_sqrt() {
        for (n, c) in [(0, 0), (1, 1), (2, 2), (4, 2), (5, 3), (9, 3), (10, 4)] {
            assert_eq!(column_count(n), c, "n = {n}");
        }
    }
}
