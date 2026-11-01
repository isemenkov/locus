# Change 039 Implementation Plan — Minimap without underline

Change request: in the bar's workspaces widget the active workspace's
bottom line (its `underline`) and the minimap strip above it look bad
together. When the active workspace shows a minimap (Scroll layout),
draw only the minimap, not the line. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) (minimap, workspace items).

## Scope recap

- `locus-bar` workspaces widget: an item that carries a minimap track
  draws no underline, neither its state's nor its `hover` look's. The
  strip then sits `minimap_style.bottom` above the bar's bottom edge,
  as it does today for an item without a line.
- The track exists only for the active workspace in Scroll layout
  (`Arrangement::track_snapshot` is `None` otherwise) with
  `minimap: true` and at least one column, so Stack, Grid, empty
  workspaces and `minimap: false` keep their underline unchanged.
  Scratchpad items are untouched.
- No config field changes; `underline_width` and `ItemStyle.underline`
  keep their meaning everywhere else.

Out of scope: a config switch to keep the line under the minimap,
other minimap styling.

## Sources of truth

- `crates/locus-bar/src/widgets/workspaces.rs` (`paint`: underline fill,
  `line` offset of the strip).
- `crates/locus-layout/src/view.rs` (`track_snapshot`: Scroll only).
- `docs/architecture/bar.md` minimap and workspace items paragraphs.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where | Unconditional in the widget, no new option | Requested look; a switch can come later if someone wants the line back |
| Hover | Hover underline also hidden on the minimap item | Same clash; hover background and text still apply |
| Strip position | `line = 0` for minimap items | Without a line the strip uses the same `bottom` gap as an unlined item |
| Wire formats | no bump | Bar rendering only |
| Version | patch, next free after 038's claim (`0.5.23` if neither 037 nor 038 has landed) (untagged) | Visual fix, no API or config change |
| Tag | due, not new (template already needs options newer than the last tag) | Rule 4 |

## Files created / modified

- `crates/locus-bar/src/widgets/workspaces.rs` (+ unit tests)
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Widget

In `paint`, skip the underline fill and use `line = 0.0` when
`item.track.is_some()`. Move the decision into a small pure helper
(underline colour for an item given hover) so it is unit-testable.

## Phase B — Docs

`bar.md`: minimap paragraph says the active item with a minimap draws
no bottom line; paint order notes the underline is skipped there.
Changelog, version, roadmap row, status.

## Tests

- Helper: item with a track and an `active` underline → no underline;
  same item hovered with a `hover` underline → none; item without a
  track → its underline as before; hover underline on a trackless item
  → drawn.
- Existing workspaces widget tests stay green.

## Definition of done

- Phases A–B landed; `make ci` green.
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)`, Fixed: the active workspace in Scroll layout draws its
  minimap without the bottom line.
- Roadmap row 039 `done`; status filled.

## Open risks to watch during implementation

- 037 and 038 are `planned` and claim `0.5.23`/`0.5.24`; whichever
  lands first takes the next patch, this one the one after.
- Users who styled `active.underline` lose it in Scroll layout; noted
  in the changelog.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Existing workspaces widget tests stay green | `paint.rs` minimap tests updated: `workspaces_minimap_above_the_underline` renamed `workspaces_minimap_without_the_underline` (asserts no underline pixels, new snapshot), geometry and `label_gap` offsets drop `underline_width`, `workspaces_minimap_colours` snapshot regenerated | They asserted the old strip position above the line |

## Status

done in `0.5.23` (untagged), 2026-11-01. `item_colors` helper in the
workspaces widget drops the underline on the minimap item; `make ci`
green.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Option to keep the line under the minimap | Not requested | `WorkspacesOptions` bool |
