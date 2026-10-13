# Change 008 Implementation Plan — Powerline ends follow their neighbours

Change request: a `powerline` decoration shapes one end of a widget
only, the arrow tip; the other end is flat. Two segments in a row show
the bar background as triangles above and below each tip, because the
next segment starts flat behind it. Shape both ends from the widget's
place in the bar: segments pointing the same way nest into each other
(`>===>`), and a segment at the screen edge ends flat against it. Listed
in [roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) (engine, decorations).

## Scope recap

Each end of a powerline widget is one of three shapes:

- **Tip**: the arrow, pointing out of the widget, `height / 2` long
  (today's front end).
- **Notch**: the same triangle cut into the widget, its corners reaching
  `height / 2` back over the neighbour, so the neighbour's tip fills it.
- **Flat**: a straight edge.

Which shape an end gets, for a widget pointing `direction`:

| End | Neighbour on that side | Shape |
|---|---|---|
| Front (the side `direction` points to) | the screen edge | Flat |
| Front | anything else (a widget, empty bar) | Tip |
| Back | the screen edge | Flat |
| Back | a powerline widget pointing the same way (its tip faces this widget) | Notch |
| Back | anything else (another decoration, a powerline pointing away, empty bar) | Flat |

So at each joint between two touching widgets:

| Left widget | Right widget | Joint |
|---|---|---|
| `right` | `right` | tip into notch (`>==>==>`) |
| `left` | `left` | notch around tip (`<==<==<`) |
| `right` | `left` | both tips, facing (`>< `) |
| `left` | `right` | both flat, back to back |

Neighbours are the closest widgets in the same group (left, center,
right) that are shown (non-zero span); hidden widgets (an empty tray, a
title with no window) are skipped. The screen edge is the left end of
the first shown widget of the left group and the right end of the last
shown widget of the right group, whatever the `margin`. With `spacing`
between widgets a notch still reaches `height / 2` back, so a same-way
chain shows an even chevron stripe of bar background, `spacing` wide.

Out of scope: new decoration kinds or options (a per-end override,
slanted or rounded powerline ends), qtile-style painting of the tip
area in the next widget's colour, neighbours across groups.

## Sources of truth

- `crates/locus-bar/src/engine/decor.rs`: `extra_width`, `fill`,
  `powerline`.
- `crates/locus-bar/src/engine/paint.rs`: `Engine::paint` (the per-group
  loop that fills decorations), `content` (text span inside a powerline).
- `crates/locus-bar/tests/paint.rs` and its snapshots
  (`decoration_powerline_{left,right}`).
- Powerline segment convention (vim-powerline, qtile-extras
  `PowerLineDecoration`): segments chain tip into the next one.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where ends are chosen | `decor` gets `Neighbor { Edge, Widget(Decoration), Empty }` and `fill` takes the neighbours on both sides; the powerline path picks each end's shape from them. `paint` computes the neighbours per group from the shown spans | Shape rules stay in `decor`, next to the geometry; `paint` only knows positions. |
| Width | `extra_width` unchanged (`height / 2` per powerline widget); a flat front end keeps that room as padding, a notch draws over the neighbour's span, not its own | Placement, hit-testing and content spans stay as they are; the bar does not reflow when a neighbour hides. |
| Config | No new fields; `Decoration::Powerline { direction }` and its wire form unchanged | Fixes how the existing decoration looks; old configs load unchanged. |
| Version | `0.1.5`, patch, untagged; `CHANGELOG.md` Fixed | A rendering fix, backwards compatible. |

## Files created / modified

- `crates/locus-bar/src/engine/decor.rs`: `Neighbor`, end shapes,
  `fill` signature, powerline path with both ends; unit tests of the
  end rules.
- `crates/locus-bar/src/engine/paint.rs`: neighbours per group in
  `paint`.
- `crates/locus-bar/tests/paint.rs`, `tests/snapshots/`: updated
  powerline snapshots, new chain snapshots.
- `Cargo.toml`, `Cargo.lock`, `config-template/Cargo.lock` if it pins
  the workspace version: `0.1.5`.
- `docs/architecture/bar.md`, `CHANGELOG.md`, `docs/roadmap.md`, this
  plan.

## Phase A — End shapes

`Neighbor`, the end rules and the two-ended path in `decor.rs`; `paint`
passes neighbours. Unit tests for the rules table.

## Phase B — Snapshots and docs

Snapshots, `bar.md` decoration paragraph, changelog, roadmap, version.

## Tests

- `decor` unit tests: every row of the ends table picks the stated
  shape for both directions.
- Paint snapshots:
  - `decoration_powerline_right`, `decoration_powerline_left`
    (re-accepted: first widget flat at the screen edge, second notched
    or tipped per the tables);
  - new `powerline_chain_left_group` (three `right` segments from the
    screen edge, one hidden between them) and
    `powerline_chain_right_group` (three `left` segments to the screen
    edge);
  - new `powerline_facing_and_back_to_back` (`right` then `left`, and
    `left` then `right`);
  - new `powerline_chain_with_spacing` (`spacing: 4`).
- `make ci` green.

## Definition of done

- Powerline segments nest with no bar background showing around tips;
  ends at the screen edge are flat; ends follow the tables above.
- Tests above pass; `make ci` green.
- Version `0.1.5` (untagged); changelog Fixed line ("Powerline
  decorations shape both ends: segments pointing the same way nest into
  each other, and the ends at the screen edge are flat").
- `bar.md` and the roadmap row updated.

## Open risks to watch during implementation

- Antialiased seams: a notch and the neighbour's tip share an edge drawn
  twice with antialiasing, which can leave a faint line of bar
  background along the diagonal. If visible in the snapshots, overlap
  the notch by half a physical pixel.
- A notch drawn over the neighbour's span lands after that neighbour's
  content is painted; it must only cover the area outside the tip, which
  holds while the neighbour's text stays inside its content span.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Overlap the notch by half a physical pixel only if a seam shows | Always overlapped (`0.5 / scale`) | The seam is inherent to two antialiased edges on one diagonal; overlapping unconditionally keeps every scale clean. |
| Hidden neighbour covered inside the left-group chain snapshot | Own snapshot, `powerline_skips_hidden_neighbours` (an unset `ipc_text` between two segments) | Keeps the chain snapshot to the plain case. |

## Status

Planned 2026-10-13. Done 2026-10-13: both phases landed as planned,
version `0.1.5` (untagged); `locus-bar` tests green, `make ci` blocked
by a pre-existing `locus-wm` invariants failure (fails on 5708594 too),
fixed by change 009; `make ci` green since.

| Deferred | Why | Where it would go |
|---|---|---|
