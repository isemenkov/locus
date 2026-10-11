# Step 2 Implementation Plan — Layout

Detailed plan for the `locus-layout` step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 1 (scroll track, layouts), 3
(core data model, invariants), 4 (layout engine), 13 (errors) and 14
(testing).

## Scope recap

Step 2 = pure functions from "what is on this workspace" to "where each
window goes": `WorkspaceView` → `Arrangement` via enum-dispatched `arrange`
for Scroll, Stack and Grid; `place_overlay` for dialogs;
`place_scratchpad` for the slide-down scratchpad; `LayoutStyle` (gaps).
Plain data in, plain data out, no state, no `Clock`, no I/O. Tested with
`proptest` invariants and `insta` ASCII-strip snapshots.

Out of scope: deciding *when* to scroll, resize or reorder (step 5, `wm`
owns order, widths, focus and stores the returned scroll), clamping
`ResizeColumn` results (step 5), animating between arrangements (step 4 +
step 6 emit/interpolate), borders and rounded corners (step 9, render),
window `min_size`/`max_size` (strict tiling: the tile is the size; dialog
detection from fixed sizes is step 6), bar exclusive zones (the caller
passes the usable `area`), building `LayoutStyle` from user config (step 7).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Column input | `WorkspaceView.columns: &[Column]` with `Column { window: WindowId, width: ColumnWidth }`, replacing `order: &[WindowId]` + `widths: &HashMap<WindowId, ColumnWidth>`. `wm` stores `Vec<Column>` per workspace as its order. | A separate map allows a window in the order without a width (or a stale width for a removed window); one slice makes both unrepresentable and keeps order and width moving together on `MoveColumn`. The §3 invariant ("order is a Vec, layouts never reorder it") holds unchanged. ARCHITECTURE.md §4 updated. |
| Proportion base | `usable = area.width - 2·outer_gap`; a `Proportion(p)` column resolves to `p·(usable + inner_gap) − inner_gap`, then clamped to `[min(1, usable), usable]`. `Fixed(px)` is clamped to the same range. | With this formula two `0.5` columns plus one inner gap fill the viewport exactly, three `1/3` likewise (niri's convention). Clamping to `usable` guarantees every column can be fully visible, so "focused column fully in view" is always satisfiable. |
| Width resolution is public | `pub fn resolve_width(width: ColumnWidth, area: Rect<Logical>, style: &LayoutStyle) -> f64`. | `wm` needs it to apply `WidthDelta::Pixels` to a proportional column and to fill `TrackSnapshot`; a second copy of the formula would drift. |
| Hidden tiles | `Tile { window, rect, visible: bool }`. Hidden tiles keep the rect they would occupy (Stack: the full stack rect; Scroll: their off-screen track position), not a zero size. | A zero-size configure tells an xdg client "pick your own size", so every Stack switch would make background windows resize twice. `Effect::Configure` already carries `visible`. ARCHITECTURE.md §4 updated. |
| Scroll visibility | In Scroll, `visible` = tile intersects the viewport. Off-screen columns are still emitted with real track coordinates. | The compositor skips drawing invisible tiles but keeps their configure size stable; the animation step can slide a column in from its true position. |
| Scroll memory across layouts | Stack and Grid return the input `scroll` unchanged and `track_extent: None`. | Switching Scroll → Stack → Scroll restores the previous position, which is the §1 "switching keeps order and focus" promise extended to scroll. |
| Scroll focus rule | After clamping, if the focused column is not fully inside `[scroll + outer_gap, scroll + area.width − outer_gap]`, move by the minimum amount that makes it so, then clamp to `[0, max(0, track_extent − area.width)]`. No focus or unknown focus → clamp only. | §4: minimal scroll + hard stops. Keeping the outer gap visible next to the focused column matches the hard-stop position of the first and last column, so edge and middle columns look the same. |
| Unknown focus | `focus` not in `columns` is treated as `None`; no panic, no `debug_assert`. | `arrange` stays total; ownership invariants are `wm`'s debug check (step 5), and proptest can feed arbitrary views. |
| Stack | Focused window (or the first column if focus is `None`/unknown) is the only visible tile; every tile gets `area` inset by `outer_gap`. Order preserved. | §4. Fullscreen merged into Stack (§1); a gapless fullscreen look is `outer_gap = 0`, per-layout gaps are deferred (risks). |
| Grid | `cols = ceil(sqrt(n))`, `rows = ceil(n / cols)`, row-major in track order. Cells in the last, partial row stretch to share the full row width. Inner gaps between cells, outer gap around. | Balanced per §4; stretching avoids an empty hole in the bottom-right corner, which reads as a missing window. |
| Overlay | `place_overlay(dialog, parent, area)`: size clamped to `area`, centered on `parent` if given else on `area`, then shifted to lie fully inside `area`. | §1 dialogs are centered overlays; a parent near an edge must not push the dialog off screen. |
| Scratchpad progress | `place_scratchpad(area: Rect<Logical>, progress: f64)`, `progress` clamped to `[0, 1]`; `0` = fully above `area` (bottom edge on `area`'s top), `1` = `area`. Linear in `progress`. | `f64` matches the rest of the logical geometry (§3 decision); easing belongs to `anim`, so the mapping here is linear. ARCHITECTURE.md §4 signature updated. |
| `LayoutStyle` | Owned by `locus-layout`: `LayoutStyle { inner_gap: f64, outer_gap: f64 }`, private fields, `new() -> Result<_, LayoutError>` (finite, `>= 0`), `serde(try_from)`, `Default` = 0/0. | Layout is the only consumer of gaps; config (step 7) depends on `wm` → `layout` and can embed it. Parse, don't validate, same as `Proportion`. |
| Degenerate areas | `arrange` never fails and never produces negative sizes: if `area` minus gaps is smaller than 1 px, sizes clamp to `0` and positions to the area origin. | A tiny nested winit window or an absurd gap must not crash the compositor; §13 says pure crates degrade, not abort. |
| Errors | `LayoutError { InvalidGap(f64) }` with `code()`. | §13: one `thiserror` enum per crate. Only `LayoutStyle::new` returns it; layout functions are total. |
| Track snapshot | `Arrangement::track_snapshot(&self, view, area) -> Option<TrackSnapshot>` (`Some` for Scroll). | §12 minimap data comes from `StateChange::TrackChanged`; producing it next to the arrangement keeps resolved widths and viewport in one place. |
| serde | `Tile`, `Arrangement`, `Column` derive `Serialize + Deserialize`; `LayoutStyle` with `try_from`. | §4: `Arrangement` is dumpable over IPC (`locusctl debug state`, step 10) and config deserializes `LayoutStyle` (step 7). |

## Files created / modified

```
crates/locus-layout/Cargo.toml          deps: locus-core, serde, thiserror; dev: proptest, insta, serde_json
crates/locus-layout/src/
  lib.rs          #![forbid(unsafe_code)], module decls, re-exports, `arrange`
  view.rs         WorkspaceView, Column, Tile, Arrangement, track_snapshot
  style.rs        LayoutStyle, resolve_width
  scroll.rs       arrange_scroll
  stack.rs        arrange_stack
  grid.rs         arrange_grid
  place.rs        place_overlay, place_scratchpad
  error.rs        LayoutError
crates/locus-layout/tests/
  common/mod.rs   proptest strategies, ASCII renderer, approx helpers
  invariants.rs   proptest suite
  arrange.rs      insta ASCII snapshot cases
  snapshots/      insta snapshots
crates/locus-layout/proptest-regressions/   committed when proptest writes one
```

Modified: root `Cargo.toml` (`[workspace.dependencies]`: `proptest`),
`docs/ARCHITECTURE.md` (§4 per decisions above, §14 unchanged),
`docs/implementation-plan.md` (step 2 status).

---

## Phase A — Dependencies and types

Root `[workspace.dependencies]`, version current at implementation time:

```toml
proptest = { version = "<current>", default-features = false, features = ["std"] }
```

- Default features pull `rusty-fork`/`tempfile` (fork + timeout) which
  this suite does not need. Check whether `std` alone still writes
  failure-persistence files; if not, add the persistence feature rather
  than losing regressions.
- `cargo xtask deny` must stay green: proptest's tree (`rand`,
  `rand_chacha`, `bit-set`, `regex-syntax`, …) is MIT/Apache, but
  `rand` may duplicate a version already in the graph; resolve or add a
  documented `skip` in `deny.toml`.
- Dev-dependency only, so `cargo xtask deps` (ignores dev edges) is
  unaffected.

### `view.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column { pub window: WindowId, pub width: ColumnWidth }

#[derive(Clone, Copy, Debug)]
pub struct WorkspaceView<'a> {
    pub columns: &'a [Column],
    pub focus: Option<WindowId>,
    pub scroll: ScrollOffset,
    pub style: &'a LayoutStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile { pub window: WindowId, pub rect: Rect<Logical>, pub visible: bool }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub tiles: Vec<Tile>,          // same order as view.columns
    pub scroll: ScrollOffset,      // clamped (Scroll) or passed through
    pub track_extent: Option<f64>, // Scroll only, logical px incl. outer gaps
}
```

### `style.rs`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawLayoutStyle")]
pub struct LayoutStyle { inner_gap: f64, outer_gap: f64 }

impl LayoutStyle {
    pub fn new(inner_gap: f64, outer_gap: f64) -> Result<Self, LayoutError>;
    pub const fn inner_gap(&self) -> f64;
    pub const fn outer_gap(&self) -> f64;
}

pub fn resolve_width(width: ColumnWidth, area: Rect<Logical>, style: &LayoutStyle) -> f64;
```

### `lib.rs`

```rust
pub fn arrange(kind: LayoutKind, view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement {
    match kind {
        LayoutKind::Scroll => scroll::arrange(view, area),
        LayoutKind::Stack => stack::arrange(view, area),
        LayoutKind::Grid => grid::arrange(view, area),
    }
}
```

No trait, no `dyn` (§4 closed set).

---

## Phase B — Scroll

`scroll::arrange(view, area)`:

1. Resolve widths with `resolve_width`; column `i` starts at
   `x_i = outer + Σ_{j<i}(w_j + inner)` in track space.
2. `track_extent = outer + Σ w + inner·(n−1) + outer` (`2·outer` for
   `n = 0`).
3. `max_scroll = max(0, track_extent − area.width)`; clamp input scroll.
4. If the focused column `[x_f, x_f + w_f]` is not inside
   `[scroll + outer, scroll + area.width − outer]`, set `scroll` to the
   nearest value that makes it so; clamp again (can only matter in
   degenerate areas).
5. Tile `i`: `rect = (area.x + x_i − scroll, area.y + outer, w_i,
   area.height − 2·outer)`, `visible = rect` intersects `area`.

- Every tile height equal (§1: always full height).
- `n = 0`: no tiles, `scroll = 0`, `track_extent = Some(2·outer)`.
- Floating-point: comparisons in step 4 use an epsilon of `1e-9` so a
  column that is visible up to rounding does not jitter the offset.

---

## Phase C — Stack and Grid

### `stack.rs`

- `inner = area` inset by `outer_gap`.
- Top window = `focus` if present in `columns`, else first column.
- Every column gets `Tile { rect: inner, visible: window == top }`.
- `scroll` passed through, `track_extent: None`.

### `grid.rs`

- `n = 0` → empty. Otherwise `cols = ceil(sqrt(n))` via integer search
  (smallest `c` with `c·c >= n`, avoids float `sqrt` rounding at perfect
  squares), `rows = ceil(n / cols)`.
- Cell height `(inner.height − inner_gap·(rows−1)) / rows`; full-row cell
  width `(inner.width − inner_gap·(cols−1)) / cols`; last row uses its own
  count `n − cols·(rows−1)` in place of `cols`.
- Row-major in track order; all `visible: true`; `scroll` passed through.
- Pedantic cast lints: `usize → f64` via `f64::from(u32::try_from(..))`
  with a saturating fallback, or a local `count_f64` helper; no bare `as`.

---

## Phase D — Overlay and scratchpad placement

### `place.rs`

```rust
pub fn place_overlay(dialog: Size<Logical>, parent: Option<Rect<Logical>>, area: Rect<Logical>) -> Rect<Logical>;
pub fn place_scratchpad(area: Rect<Logical>, progress: f64) -> Rect<Logical>;
```

- `place_overlay`: size = `dialog.min(area.size)` (negative/NaN input
  sizes clamp to 0); center = parent's center or area's; then translate so
  the rect lies inside `area`.
- `place_scratchpad`: `progress = progress.clamp(0, 1)` with NaN → 0;
  `rect = area` translated by `−(1 − progress)·area.height` on y.

---

## Tests

### `tests/invariants.rs` (proptest)

Strategies in `tests/common`: `0..=12` columns of distinct IDs, widths
mixing `Proportion` (whole `(0, 1]` range incl. tiny) and `Fixed`
(`1..=8000`), focus drawn from the columns, `None`, or an unknown ID,
scroll in `[-10_000, 50_000]`, areas from `1×1` to `8000×3000` at
arbitrary origins, gaps `0..=64`.

- **All layouts:** `tiles.len() == columns.len()`; `tiles[i].window ==
  columns[i].window` (order preserved); no negative or NaN sizes;
  `arrange` is a fixed point: re-arranging with the returned `scroll`
  yields the same `Arrangement`.
- **Scroll:** consecutive tiles strictly left-to-right, separated by
  exactly `inner_gap` (no overlaps); equal heights inside `area`
  vertically; `0 <= scroll <= max(0, extent − area.width)`; focused tile
  fully inside `[area.left + outer, area.right − outer]` whenever
  `usable >= 1`; minimality: if the clamped input already showed the
  focused column, output scroll equals clamped input; `visible` matches
  intersection with `area`.
- **Stack:** exactly one visible tile when non-empty, and it is the focus
  (or first); all rects equal and inside `area`; scroll passed through.
- **Grid:** all tiles inside `area`, pairwise non-overlapping, row-major
  positions, all visible; scroll passed through.
- **`resolve_width`:** result in `(0, usable]` for `usable >= 1`; `k`
  columns of `Proportion(1/k)` plus gaps fill `usable` within `1e-6`.
- **`place_overlay`:** result inside `area`; equals the centered rect
  whenever that already fits.
- **`place_scratchpad`:** `progress = 1` → `area`; `progress = 0` →
  bottom edge on `area.top`; `y` monotone in `progress`; size constant.

Float comparisons go through one `approx_eq(a, b)` helper (`1e-6`
absolute) in `tests/common`.

### `tests/arrange.rs` (insta)

An ASCII renderer in `tests/common` draws the track (Scroll) or area
(Stack/Grid) at 1 char = 20 logical px: tiles as boxes labelled with the
window ID, hidden tiles in lower-case/dotted borders, the viewport framed
by `|`. Each snapshot holds the drawing plus a tile list with exact
coordinates (the drawing loses precision; the list does not).

Cases: empty workspace; one full column; three full columns focus
first/middle/last; mixed `0.5`/`0.5`/`Fixed(300)`; input scroll past the
end and negative (clamped); `Fixed` wider than the viewport; focus `None`
and unknown; Stack with 3 windows focus 2 and focus `None`; Grid `n = 1,
2, 3, 4, 5, 7, 9, 10`; overlay centered on a parent, overlapping an edge,
larger than `area`; scratchpad at `0`, `0.5`, `1`.

### Unit tests

`LayoutStyle::new` rejects negative, NaN, infinite gaps (also through
`serde_json::from_str`); `LayoutError::code` distinct `snake_case`; grid
column count `1→1, 2→2, 4→2, 5→3, 9→3, 10→4`.

## Definition of done

- `cargo xtask ci` green natively and `make ci` green in the dev
  container (lint incl. `deps`, nextest + doctests, deny).
- Public API matches this plan or every difference is in the deviations
  table.
- Proptest suite passes at the default case count; any regression file
  proptest writes is committed.
- Snapshots reviewed (`cargo xtask` snapshot review) and committed.
- `cargo doc -p locus-layout` builds without warnings; doc comments state
  units (logical px), what `visible` means, and the scroll clamp rule.
- `docs/ARCHITECTURE.md` §4 updated: `columns: &[Column]`, hidden tiles
  keep their rect, `place_scratchpad` takes `f64`, `LayoutStyle` fields,
  `resolve_width`.
- Step 2 marked done in `docs/implementation-plan.md`.

## Open risks to watch during implementation

- **`f32` `Proportion` × `f64` geometry:** step 1 flagged this. If
  `f64::from(p.get())` clutters `resolve_width` and tests, switch
  `Proportion` to `f64` in `locus-core` now (updates step 1 snapshots)
  rather than in step 5.
- **Float equality in snapshots:** `insta` JSON of `f64` coordinates can
  differ in the last digit across refactors. Round coordinates to 3
  decimals in the snapshot tile list only; invariants keep full precision.
- **Per-layout gaps:** "Fullscreen merged into Stack" may want zero gaps
  in Stack while Scroll keeps them. Not modelled here; if step 7 config
  needs it, add `stack_outer_gap: Option<f64>` to `LayoutStyle`.
- **Border width:** tiles are the window's outer frame; step 9 draws
  borders inside or outside that rect. If borders must not overlap gaps,
  `LayoutStyle` gains a `border` inset then; noting so step 9 does not
  re-derive layout.
- **Minimal scroll vs. centering:** some scrolling WMs center the focused
  column. §4 specifies minimal movement; if daily use disagrees, a
  `ScrollAnchor` style option fits in `LayoutStyle` without API change.
- **Proptest run time** on CI with 12 columns × 4 layouts is small, but
  the nextest `ci` profile should not get a per-test timeout lower than
  proptest's shrinking needs.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Scroll `visible` = tile intersects the viewport | `visible` = tile overlaps `area` horizontally. | With a degenerate height (area < 1 px after gaps) every tile has zero height, so a 2-D intersection would hide the focused column. Columns are always full height, so the horizontal test is the meaningful one. |
| Degenerate areas: sizes 0, positions at area origin | Per axis: an axis with less than 1 px after outer gaps collapses to size 0 at the area origin. Grid additionally drops inner gaps along an axis when they would leave a cell under 1 px, splitting the space evenly instead. | Keeps Grid tiles inside `area` and non-overlapping even for absurd gaps, rather than pushing zero-size cells outside the area. |
| `resolve_width` proptest: `k × Proportion(1/k)` fills `usable` within `1e-6` | Within `1e-5 · usable`. `Proportion` stays `f32`. | `f32` `1/k` is off by ~`6e-8` relative, which at 8000 px is a few thousandths of a pixel. Not visible, and `f64::from(p.get())` appears once in `resolve_width`, so switching `Proportion` to `f64` is not worth touching step 1 now (re-evaluate in step 5 with `WidthDelta`). |
| Proptest regressions in `crates/locus-layout/proptest-regressions/` | `failure_persistence: FileFailurePersistence::Direct("proptest-regressions/invariants.txt")`. | The default `SourceParallel` cannot locate `lib.rs` from an integration test and silently skips persisting. `std` alone (no `fork`/`timeout`) does persist; verified with a forced failure. No regression file exists yet. |
| `deny.toml` skip for proptest's duplicates | None needed. | proptest adds `getrandom 0.3`/`r-efi 5`/`syn 2` next to insta's `getrandom 0.4` and serde's `syn 3`, but `cargo deny check` reports no duplicate for them (dev-only edges); skips were flagged as unmatched. |
| Grid proptest: row-major positions | Checked only when the area is at least 1 px in both axes after outer gaps. | In a collapsed area all rows share one `y`. |
| ASCII renderer: hidden tiles lower-case | Hidden tiles get dotted borders (`.`/`:`), labels sit in the top border (`+#3---+`), the area is marked by a `[===]` ruler on top and a `‖` gutter on the left; visible tiles are drawn last and clear what is under them. | IDs are numeric, so case carries nothing; labels in the border fit Grid cells one row tall. |
| `TrackSnapshot.focused` | The view's focus if it is one of the columns, else `None`. | Same "unknown focus = no focus" rule as `arrange`. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG, nextest 63/63 + doctests, deny). Natively: `cargo clippy`,
`cargo test -p locus-layout`, `cargo doc -p locus-layout` with
`-D warnings` green. 27 insta snapshots reviewed and committed.
