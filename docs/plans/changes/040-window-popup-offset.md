# Change 040 Implementation Plan — Window popup offset

Change request: Firefox's main menu opens partly under the bar, and
pointer motion over it does not reach the item under the cursor, so no
item can be chosen. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (popups and grabs,
pointer hit order).

## Scope recap

Three faults, all about popups of a window whose window geometry does
not start at its surface's top-left (client-side shadows: Firefox, GTK):

- **Drawn off by the geometry offset.** `backend/elements.rs` `popups`
  draws a window popup at `content − geometry.loc + popup_offset −
  popup.geometry.loc`. `popup_offset` from
  `PopupManager::popups_for_surface` is relative to the parent's window
  geometry, so the `geometry.loc` term must be added back, not dropped:
  Smithay's own `Window::render_elements` and `Window::surface_under`
  use `geometry.loc + popup_offset − popup.geometry.loc` from the
  surface origin. Our hit test goes through `Window::surface_under`, so
  input lands `geometry.loc` away from where the menu is drawn: hover
  and clicks hit the wrong item.
- **Constrained against a shifted output.** `popup_geometry` subtracts
  the root's *surface* origin (`content − geometry.loc`) from the output
  rect, while the positioner works relative to the window geometry. The
  constraint rect is off by the same offset, so flips and slides land
  wrong.
- **Slid under the bar.** Window popups are constrained into the whole
  output, so a tall menu slides up into the bar's exclusive zone. Window
  popups are drawn just above their window, below `top` layers, and the
  bar is hit first, so that part is hidden and dead.

Fix: draw window popups at the geometry origin as Smithay does, build
the constraint rect from the geometry origin, and constrain window
popups to the output's usable area (`OutputEntry::area`, the output
minus exclusive zones). Layer popups keep the whole output.

Out of scope: drawing window popups above `top` layers, popups of
Xwayland windows (X11 menus are their own windows).

## Sources of truth

- Smithay 0.7.0 `desktop/wayland/window.rs` (`render_elements`,
  `surface_under`) and `desktop/wayland/popup/manager.rs`
  (`get_popup_toplevel_coords`).
- `xdg_positioner` spec: positions relative to the parent's window
  geometry.
- `crates/locus-compositor/src/backend/elements.rs` (`popups`),
  `src/frame.rs` (`Surface::offset`, `layer_items`),
  `src/handlers/xdg_shell.rs` (`popup_geometry`, `root_origin`),
  `src/pointer.rs` (`hit`).
- `docs/architecture/compositor.md` popups paragraph.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Draw position | `content.origin + popup_offset − popup.geometry.loc` (geometry origin, no `− offset`) | Matches Smithay's renderer and our hit test |
| Testable seam | `frame.rs` computes window popups' positions into `Frame::window_popups` (window, surface, output-local `at`), as it does for layer popups; `elements.rs` draws from it; headless records it | One computation for draw and test; headless can assert it |
| Constraint origin | `root_origin` returns the window geometry origin (`content.origin`) for windows | Positioner coordinates are geometry-relative |
| Constraint rect | Window popups: the output's `area` (minus exclusive zones); layer popups: the output `rect` | A menu never slides under the bar; a bar's own menu may cover other zones |
| Z order | unchanged (popups above their window, below `top`) | With the usable area as bound nothing covers them but non-exclusive layers |
| Wire formats | no bump | Rendering and placement only |
| Version | patch `0.5.24` (next free if 037/038 land first) (untagged) | Bug fix |
| Tag | due, not new (template already needs options newer than the last tag) | Rule 4 |

## Files created / modified

- `crates/locus-compositor/src/frame.rs`, `src/backend/elements.rs`,
  `src/backend/headless.rs`, `src/lib.rs` (test API
  `window_popups(output)`), `src/handlers/xdg_shell.rs`
- `crates/locus-compositor/tests/popups.rs`, `tests/common/mod.rs`
  (set a toplevel's window geometry if missing)
- `docs/architecture/compositor.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Draw at the geometry origin

`frame.rs`: collect each drawn window's popups with a buffer into
`Frame::window_popups` at `content.origin + popup_offset −
popup.geometry.loc` (output-local). `elements.rs` `popups` uses those
positions, keeping the draw order (popups of a window right above its
border/surface). Headless records them per output; `lib.rs` exposes
them behind `test-support`.

## Phase B — Constraint rect

`root_origin` returns the geometry origin for windows; `popup_geometry`
uses `area` for window roots, `rect` for layer roots.

## Phase C — Docs

`compositor.md`: popups paragraph names the usable area for window
popups and the geometry-relative placement. Changelog, version, roadmap
row, status.

## Tests

- Window with geometry `(20, 20, w, h)` inside a larger buffer: its
  popup is drawn where `surface_under` hits it (`window_popups` position
  equals the configured popup rect at the window's content origin), and
  a pointer move to the popup's centre enters the popup surface.
- Same window: a popup at the right edge with `FlipX` flips at the same
  x as a zero-offset window (constraint not shifted).
- Bar with a 30 px exclusive zone at the top, popup anchored near the
  window top with `SlideY` and taller than the space below: configured
  `y ≥ 30` in global terms, height fits the usable area.
- Layer popup test stays green (whole output).
- Existing popup tests stay green.

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)`, Fixed: menus of windows with client-side shadows
  (Firefox) are drawn where they take the pointer, and window menus stay
  out of the bar's exclusive zone.
- Roadmap row 040 `done`; status filled.

## Open risks to watch during implementation

- Whether Firefox's window geometry offset is really non-zero here; if
  the drawn position already matches, the hover fault comes from
  somewhere else and Phase A is still right but not the whole fix.
- Popups of a window scrolled partly off its output: constraint uses the
  output its scene item is on, as today.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Headless records window popups | Also compared for headless damage (a moved or new window popup damages the whole output, as layer popups do) | Keeps damage tests honest for the new record |

## Status

done (0.5.24, untagged). Window popups are drawn from
`Frame::window_popups` at the geometry origin; the constraint rect uses
the geometry origin and the output's usable area for windows, the whole
output for layer surfaces. Tag due, not new.

| Deferred | Why | Where it would go |
| --- | --- | --- |
