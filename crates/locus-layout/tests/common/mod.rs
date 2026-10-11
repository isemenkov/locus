#![allow(dead_code, reason = "each test binary uses a subset")]
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::fmt::Write;
use std::num::{NonZeroU32, NonZeroU64};

use locus_core::{ColumnWidth, Logical, Point, Proportion, Rect, ScrollOffset, Size, WindowId};
use locus_layout::{Arrangement, Column, LayoutStyle};
use proptest::prelude::*;

pub(crate) const EPS: f64 = 1e-6;

pub(crate) fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPS
}

pub(crate) fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

pub(crate) fn prop(p: f32) -> ColumnWidth {
    ColumnWidth::Proportion(Proportion::new(p).unwrap())
}

pub(crate) fn fixed(px: u32) -> ColumnWidth {
    ColumnWidth::Fixed(NonZeroU32::new(px).unwrap())
}

pub(crate) fn columns(widths: &[ColumnWidth]) -> Vec<Column> {
    (1..)
        .zip(widths)
        .map(|(n, &width)| Column {
            window: window(n),
            width,
        })
        .collect()
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

pub(crate) const UNKNOWN: u64 = 999;

#[derive(Clone, Debug)]
pub(crate) struct Case {
    pub(crate) columns: Vec<Column>,
    pub(crate) focus: Option<WindowId>,
    pub(crate) scroll: ScrollOffset,
    pub(crate) style: LayoutStyle,
    pub(crate) area: Rect<Logical>,
}

pub(crate) fn width_strategy() -> impl Strategy<Value = ColumnWidth> {
    prop_oneof![
        Just(ColumnWidth::FULL),
        (1e-4_f32..=1.0).prop_map(prop),
        (f32::MIN_POSITIVE..1e-3).prop_map(prop),
        (1_u32..=8000).prop_map(fixed),
    ]
}

pub(crate) fn area_strategy() -> impl Strategy<Value = Rect<Logical>> {
    (
        -5000.0..5000.0_f64,
        -5000.0..5000.0_f64,
        1.0..=8000.0_f64,
        1.0..=3000.0_f64,
    )
        .prop_map(|(x, y, w, h)| rect(x, y, w, h))
}

pub(crate) fn case_strategy() -> impl Strategy<Value = Case> {
    (
        prop::collection::vec(width_strategy(), 0..=12),
        any::<prop::sample::Index>(),
        0_u8..3,
        -10_000.0..50_000.0_f64,
        0.0..=64.0_f64,
        0.0..=64.0_f64,
        area_strategy(),
    )
        .prop_map(|(widths, idx, focus_kind, scroll, inner, outer, area)| {
            let columns = columns(&widths);
            let focus = match focus_kind {
                0 if !columns.is_empty() => Some(columns[idx.index(columns.len())].window),
                1 => Some(window(UNKNOWN)),
                _ => None,
            };
            Case {
                columns,
                focus,
                scroll: ScrollOffset(scroll),
                style: LayoutStyle::new(inner, outer).unwrap(),
                area,
            }
        })
}

pub(crate) fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

pub(crate) fn fmt_rect(r: &Rect<Logical>) -> String {
    format!(
        "x={} y={} w={} h={}",
        round3(r.origin.x),
        round3(r.origin.y),
        round3(r.size.width),
        round3(r.size.height)
    )
}

/// A labelled box for [`draw`]; hidden boxes use dotted borders.
pub(crate) struct Shape {
    pub(crate) label: String,
    pub(crate) rect: Rect<Logical>,
    pub(crate) visible: bool,
}

const PX_PER_COL: f64 = 20.0;
const PX_PER_ROW: f64 = 40.0;

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test drawing, coordinates are small and non-negative"
)]
fn cell(v: f64, min: f64, scale: f64) -> usize {
    ((v - min) / scale).round().max(0.0) as usize
}

/// Draws `shapes` at 1 char = 20 × 40 logical px, visible ones on top. The
/// first line marks `area`'s horizontal extent with `[====]`, the left
/// gutter its vertical extent with `‖`. The drawing spans the bounding box
/// of `area` and all shapes.
pub(crate) fn draw(area: Rect<Logical>, shapes: &[Shape]) -> String {
    let mut bounds = area;
    for s in shapes {
        bounds = bounds.union(&s.rect);
    }
    let (x0, y0) = (bounds.min_x(), bounds.min_y());
    let cols = cell(bounds.max_x(), x0, PX_PER_COL) + 1;
    let rows = cell(bounds.max_y(), y0, PX_PER_ROW) + 1;
    let mut grid = vec![vec![' '; cols]; rows];

    let ordered = shapes
        .iter()
        .filter(|s| !s.visible)
        .chain(shapes.iter().filter(|s| s.visible));
    for s in ordered {
        let c0 = cell(s.rect.min_x(), x0, PX_PER_COL);
        let c1 = cell(s.rect.max_x(), x0, PX_PER_COL).max(c0 + 1) - 1;
        let r0 = cell(s.rect.min_y(), y0, PX_PER_ROW);
        let r1 = cell(s.rect.max_y(), y0, PX_PER_ROW).max(r0 + 1) - 1;
        let (h, v, corner) = if s.visible {
            ('-', '|', '+')
        } else {
            ('.', ':', '.')
        };
        if s.visible {
            for row in grid.iter_mut().take(r1 + 1).skip(r0) {
                row[c0..=c1].fill(' ');
            }
        }
        for row in grid.iter_mut().take(r1 + 1).skip(r0) {
            row[c0] = v;
            row[c1] = v;
        }
        grid[r0][c0..=c1].fill(h);
        grid[r1][c0..=c1].fill(h);
        for (r, c) in [(r0, c0), (r0, c1), (r1, c0), (r1, c1)] {
            grid[r][c] = corner;
        }
        if c1 > c0 + s.label.len() {
            for (i, ch) in s.label.chars().enumerate() {
                grid[r0][c0 + 1 + i] = ch;
            }
        }
    }

    let mut out = String::new();
    let a0 = cell(area.min_x(), x0, PX_PER_COL);
    let a1 = cell(area.max_x(), x0, PX_PER_COL).max(a0 + 1) - 1;
    let mut ruler = vec![' '; cols];
    ruler[a0..=a1].fill('=');
    ruler[a0] = '[';
    ruler[a1] = ']';
    let ruler: String = ruler.into_iter().collect();
    writeln!(out, "  {}", ruler.trim_end()).unwrap();
    let ar0 = cell(area.min_y(), y0, PX_PER_ROW);
    let ar1 = cell(area.max_y(), y0, PX_PER_ROW).max(ar0 + 1) - 1;
    for (r, row) in grid.into_iter().enumerate() {
        let gutter = if (ar0..=ar1).contains(&r) { '‖' } else { ' ' };
        let line: String = format!("{gutter} {}", row.into_iter().collect::<String>());
        writeln!(out, "{}", line.trim_end()).unwrap();
    }
    out
}

pub(crate) fn render_arrangement(area: Rect<Logical>, arrangement: &Arrangement) -> String {
    let shapes: Vec<Shape> = arrangement
        .tiles
        .iter()
        .map(|t| Shape {
            label: format!("#{}", t.window),
            rect: t.rect,
            visible: t.visible,
        })
        .collect();
    let mut out = draw(area, &shapes);
    writeln!(out).unwrap();
    writeln!(out, "area: {}", fmt_rect(&area)).unwrap();
    writeln!(out, "scroll: {}", round3(arrangement.scroll.0)).unwrap();
    match arrangement.track_extent {
        Some(e) => writeln!(out, "track_extent: {}", round3(e)).unwrap(),
        None => writeln!(out, "track_extent: none").unwrap(),
    }
    for t in &arrangement.tiles {
        let vis = if t.visible { "visible" } else { "hidden" };
        writeln!(out, "#{}: {} {vis}", t.window, fmt_rect(&t.rect)).unwrap();
    }
    out
}
