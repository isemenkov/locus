# Layout engine (`locus-layout`)

Pure functions from "what is on this workspace" to "where each thing goes":

```rust
pub struct Column { pub window: WindowId, pub width: ColumnWidth }

pub struct WorkspaceView<'a> {
    pub columns: &'a [Column],
    pub focus: Option<WindowId>,
    pub scroll: ScrollOffset,
    pub style: &'a LayoutStyle,
}

pub struct Tile { pub window: WindowId, pub rect: Rect<Logical>, pub visible: bool }

pub struct Arrangement {
    pub tiles: Vec<Tile>,
    pub scroll: ScrollOffset,
    pub track_extent: Option<f64>,
}

pub struct LayoutStyle { inner_gap: f64, outer_gap: f64 } // validated, serde(try_from)

pub fn arrange(kind: LayoutKind, view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement;
pub fn resolve_width(width: ColumnWidth, area: Rect<Logical>, style: &LayoutStyle) -> f64;
pub fn place_overlay(dialog: Size<Logical>, parent: Option<Rect<Logical>>, area: Rect<Logical>) -> Rect<Logical>;
pub fn place_scratchpad(area: Rect<Logical>, progress: f64) -> Rect<Logical>;
```

- **Closed set → enum dispatch.** `LayoutKind` is an enum and `arrange`
  matches on it. No `dyn Layout` trait objects: the set of layouts is a
  product decision, not a plugin point. A trait can be introduced later if
  user-defined layouts become a requirement; it would wrap the same functions.
- **Columns** carry window and width together, so a window without a width
  (or a stale width) is unrepresentable; `wm` stores `Vec<Column>` as the
  workspace order. `resolve_width` turns `Proportion(p)` into
  `p·(usable + inner_gap) − inner_gap` (`usable = area.width − 2·outer_gap`)
  and clamps every width to `[1, usable]`; `wm` uses it for pixel resizes
  and `TrackSnapshot`.
- **Scroll:** columns laid left to right using `ColumnWidth`, gaps from
  `LayoutStyle`, all full height. Off-screen columns keep their real track
  position; `visible` = the column overlaps the area horizontally. `scroll`
  is clamped to `[0, track_extent - area.width]` (hard stops). When focus changes, the
  offset moves the minimum amount needed to bring the focused column fully
  into view, keeping the outer gap beside it. `arrange` returns the clamped
  offset; `wm` stores it back (workspace scroll memory). Stack and Grid
  pass `scroll` through unchanged, so switching back restores it.
- **Stack:** the focused (top) window gets `area` inset by the outer gap;
  the others are kept in order with the same rect and `visible: false`, so
  clients keep a stable configure size (a zero size would tell them to pick
  their own), the compositor skips drawing them and the bar still lists
  them.
- **Grid:** balanced `ceil(sqrt(n))` columns, rows filled in track order;
  the last, partial row stretches its cells to the full width.
- **Overlay / scratchpad:** `place_overlay` centers on the parent (or the
  area), shrinks to fit and shifts inside `area`. `place_scratchpad` is
  linear in `progress ∈ [0, 1]` (0 = just above `area`); easing is `anim`'s.
- **Total functions:** layout never fails; degenerate areas (less than 1 px
  after gaps) collapse sizes to 0 instead of panicking. Only
  `LayoutStyle::new` returns `LayoutError`.
- `Arrangement` is plain data (`Debug + PartialEq + serde`), so it is
  snapshot-testable and can be dumped over IPC for debugging.

Tests: `proptest` invariants (tiles inside the track, no overlaps, order
preserved, offset inside the hard stops, focused column fully visible) plus
`insta` snapshots that render arrangements as ASCII strips for review.
