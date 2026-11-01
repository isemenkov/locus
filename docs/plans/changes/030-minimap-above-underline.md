# Change 030 Implementation Plan — Minimap above the workspace bottom line

Change request: the active workspace's bottom line (change 029) and the
Scroll-layout minimap share the bar's bottom pixels, so with both on the
minimap's lower edge runs into the line. Draw the minimap above the
bottom line instead, with a gap, so both read. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[029](029-workspace-item-style.md) and
[bar.md](../../architecture/bar.md) (minimap, workspace items).

## Scope recap

- Minimap strip bottom today: `MINIMAP_BOTTOM` (2 px) above the bar's
  bottom edge; the viewport outline reaches 1 px further each way.
- New: when the active item has a bottom line (its state's
  `underline`, or its `hover.underline`), the strip's bottom sits
  `underline_width + MINIMAP_BOTTOM` above the bar's bottom edge, so
  the outline clears the line. Without one, the place is unchanged.
- Hover is part of the check so the strip does not jump while the
  pointer moves over the item.
- Clicks and scrolls are by x only, so hit testing is unchanged.
- The maintainer's config (`~/.config/locus/src/main.rs`, outside the
  repository) turns `minimap` on (already edited this session).

Out of scope: configurable minimap height or offset, the template's
`minimap: false`, minimap outside the Scroll layout.

## Sources of truth

- `crates/locus-bar/src/widgets/workspaces.rs`.
- `crates/locus-bar/tests/paint.rs` (pixel snapshots).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Placement | Strip above the line, line keeps the bottom edge | Maintainer chose it |
| Gap | `MINIMAP_BOTTOM` (2 px) between line and strip | Same gap the strip keeps from the edge today; the 1 px outline still clears the line |
| Trigger | Item state `underline` or `hover.underline` set | A stable place; no jump on hover |
| Version | patch, `0.5.17` (untagged) | Fix |
| Tag | not due from this change | Rule 4; template unchanged |

## Files created / modified

- `crates/locus-bar/src/widgets/workspaces.rs`
- `crates/locus-bar/tests/paint.rs` (+ new snapshot)
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)
- Outside the repo: `~/.config/locus/src/main.rs` (`minimap: true`)

## Phase A — Bar

`paint` picks the strip's bottom offset from the item's underline as
above.

## Phase B — Docs and config

`bar.md` paint note, changelog, version; the maintainer's config built
in the dev container.

## Tests

- Pixel snapshot: active workspace with a Scroll track and
  `active.underline` set shows the line on the bottom edge and the
  strip above it with no shared row.
- Existing minimap snapshots (no underline) unchanged.
- `make ci` passes.

## Definition of done

- Phases A–B landed, `make ci` passes.
- `Cargo.toml` at `0.5.17`; `CHANGELOG.md` `## [0.5.17] - 2026-11-01
  (untagged)` with the fix under Fixed.
- Roadmap row and this plan's status filled.

## Open risks to watch during implementation

- 24 px bar with a 2 px line: the strip moves up to rows 15–20; check
  the snapshot that it does not touch the text's descenders.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Viewport outline unchanged (rect 1 px out each way, stroke on its edge) | Outline rect 0.5 px out each way, so the 1 px stroke covers whole rows | The open risk showed: on a 24 px bar the half-pixel stroke smeared over two rows, touching the line and overlapping the digit's bottom row. Pixel-aligned, it keeps one clear row above the line and stops at the text; maintainer left the choice to the implementer. Existing minimap snapshots changed by the crisper outline |

## Status

done. Strip above the bottom line with one clear row between them;
outline pixel-aligned (see Deviations). On a 24 px bar the outline's top
row sits directly under the digit, without overlap.

| Deferred | Why | Where it would go |
| --- | --- | --- |
