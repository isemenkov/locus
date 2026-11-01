# Change 029 Implementation Plan — Workspace and scratchpad item padding, per-state style and hover

Change request: in the workspaces widget, add padding to each workspace
item; draw the active workspace's text in the same colour as workspaces
with windows (today it takes `accent`, which in the maintainer's config
is a dark grey close to the empty-workspace `dim`, so active and empty
look alike); give the active workspace a background and a bottom line;
and make text colour, background and bottom line settable for every
workspace and scratchpad state, plus a hover look. The bar has no
hover today: the layer-shell transport keeps the pointer's x only for
clicks and never repaints on motion. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on step 11 and
[bar.md](../../architecture/bar.md) (workspaces widget, minimap).

## Scope recap

- New type `ItemStyle { foreground, background, underline }`, each
  `Option<Color>`, `None` by default.
- `WorkspacesOptions` gets:
  - `item_padding: Option<f32>`: logical px left and right inside each
    workspace and scratchpad item. `None` takes the bar's `padding`.
    The widget's outer edges keep the bar's `padding`.
  - `underline_width: f32`: bottom line thickness in logical px,
    default `2.0`, for workspace and scratchpad items.
  - `workspace: WorkspaceStates { occupied, empty, active, urgent,
    hover }`, each an `ItemStyle`.
  - `scratchpad: ScratchpadStates { closed, pending, open, urgent,
    hover }`, each an `ItemStyle`.
- `hover` goes over every other state of its kind, field by field: the
  item under the pointer takes each field `hover` sets and keeps the
  rest from its state.
- Hover plumbing in `locus-bar`, usable by any widget later:
  - `Widget::hover(view, cx, span, x) -> Option<usize>`: which part of
    the widget is under logical `x`; default `None` (no hover look).
    Workspaces returns the item index.
  - `Cx::pointer: Option<f32>`: the pointer's logical x on this
    surface while it is over the bar, `None` otherwise; `paint` reads
    it to find its hovered item.
  - `Engine::hover(view, width, scale, x) -> Option<HoverKey>`
    (group, widget, part) and `Engine::paint` takes the pointer x.
  - Transport: each surface keeps `pointer: Option<f64>` (set on
    Enter / Motion, cleared on Leave) and its `HoverKey`; the key joins
    the redraw key, so a repaint happens only when the hovered part
    changes, not on every motion event.
- Workspace resolution is per field, so states layer instead of
  replacing each other. A workspace's base state is `occupied` or `empty`; `active`
  goes over it, `urgent` over both:
  - `foreground`: urgent → `urgent.foreground` else bar `urgent`;
    active → `active.foreground` else `accent`; else the base state's
    `foreground`, else today's (`occupied`: widget foreground,
    `empty`: `dim`). With nothing set, colours equal today's.
  - `background`, `underline`: the first set one of `urgent` (if
    urgent), `active` (if active), the base state; none set draws
    nothing. So an urgent active workspace keeps the active background
    unless `urgent.background` is set.
- Scratchpad states are exclusive (one `ScratchpadStatus` each), so
  no layering, except `pending`, which falls back field by field to
  `open` (both draw `accent` today). `foreground` unset keeps today's:
  `closed` `dim`, `pending` / `open` `accent`, `urgent` bar `urgent`.
  `background` / `underline` unset draw nothing.
- Background fills the item's full rectangle (item width × bar
  height); underline runs along its bottom edge. Paint order per item:
  background, underline, text, minimap.
- Validation: `item_padding` finite and `>= 0`, `underline_width`
  finite and `> 0`, with field paths like the other widget checks.
- The maintainer's config (`~/.config/locus/src/main.rs`, outside the
  repository) sets `item_padding: Some(12.0)` and
  `workspace.active: ItemStyle { foreground: color(FOREGROUND),
  background: color(GRAY3), underline: color(WHITE1) }` (the active
  text in the occupied-workspace colour); `scratchpad.open` takes the
  same active look so an open scratchpad reads like the active
  workspace. Values are a first proposal
  and easy to change.

Out of scope: hover looks for other widgets (the trait hook allows
them later), pointer cursor shape, hover in menus (already has its
own), a gap between items, rounded backgrounds, per-state fonts or
padding, changing the defaults or `config-template/`.

## Sources of truth

- `crates/locus-config/src/{bar,validate,lib}.rs` (option structs,
  re-exports), `crates/locus/src/prelude.rs`.
- `crates/locus-bar/src/widgets/workspaces.rs`.
- `crates/locus-bar/tests/paint.rs` (pixel snapshots of the widget).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Opt-in fields, defaults unchanged | New fields, all `None` = today | Existing configs and snapshots keep their look; changing what `accent` means for the active workspace would be breaking |
| Per-state shape | One `ItemStyle` type; `workspace` and `scratchpad` groups of states | Maintainer asked for per-state options for both item kinds; grouping keeps `workspace.urgent` and `scratchpad.urgent` apart and leaves room for more fields |
| Workspace layering | Per field, `urgent` over `active` over base state | An urgent or active workspace keeps whatever the other state sets unless it overrides that field |
| Hover state | `hover` inside each states group, top of the layering | Same shape as the other states; per field so a hover can add only a background |
| Hover repaint | Hovered part in the redraw key; `Widget::hover` default `None` | Repaints only on a change of hovered part; widgets without a hover look cost nothing |
| Scratchpad `pending` | Own state, falls back to `open` per field | Matches `ScratchpadStatus`; today both look the same, so setting `open` alone keeps them alike |
| Serialization | `skip_serializing_if = "is_default"` on the new fields | Same as `icon_sizes`: a handoff with defaults stays byte-identical |
| Underline place | Bottom edge of the bar, over the minimap's lower pixel if both are on | The minimap is off in the maintainer's config; the overlap is cosmetic and documented |
| Version | patch, `0.5.16` (untagged) | New backwards-compatible options |
| Tag | not due from this change (template unchanged); `0.5.15` already left one due | Rule 4 |

## Files created / modified

- `crates/locus-config/src/{bar,validate,lib}.rs`,
  `crates/locus/src/prelude.rs`
- `crates/locus-config/tests/{serde,validate}.rs`
- `crates/locus-bar/src/widgets/{mod,workspaces}.rs` (`Widget::hover`,
  `Cx::pointer`)
- `crates/locus-bar/src/engine/paint.rs` (`Engine::hover`, pointer in
  `paint`, callers)
- `crates/locus-bar/src/transport/layer_shell.rs` (pointer state,
  Leave, redraw key)
- `crates/locus-bar/tests/paint.rs` (+ new snapshots)
- `config-template/README.md` (option list, if it lists workspace options)
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)
- Outside the repo: `~/.config/locus/src/main.rs` (backup first)

## Phase A — Config schema

`ItemStyle`, `WorkspaceStates`, `ScratchpadStates`, the new fields, defaults, serde skip, validation,
re-export in the prelude.

## Phase B — Bar

`items` uses `item_padding` and resolves each item's colours by the
rules above; `paint` fills background and underline before the text.

## Phase C — Hover

`Widget::hover`, `Cx::pointer`, `Engine::hover`, engine `paint` with
the pointer; transport pointer state and redraw on hover change;
workspaces `hover` layering.

## Phase D — Docs and config

`bar.md` workspaces notes, changelog, version; the maintainer's config
values above, built inside the dev container.

## Tests

- Config: defaults serialize without the new keys; round trip with all
  set; `item_padding` `< 0` / NaN and `underline_width` `<= 0` / NaN
  rejected with their paths.
- Bar, colour resolution (unit): nothing set gives today's colours for
  each state; each state's fields apply; urgent active keeps the active
  background when `urgent.background` is unset and takes it when set;
  an empty active workspace takes `active` over `empty`; each
  scratchpad status takes its state's fields, `pending` falls back to
  `open` field by field, nothing set gives today's colours.
- Bar: measured width follows `item_padding`; pixel snapshot with
  `active` background and underline set shows both under the active
  item only, text in `active.foreground`; one with an open scratchpad
  styled; existing snapshots unchanged.
- Hover: `Engine::hover` returns the workspace item under `x`, `None`
  off the widget, between groups and for widgets without a hover; a
  pixel snapshot with the pointer over an inactive workspace shows the
  `hover` fields over its state; with no `hover` set, pointer or not
  paints identical pixels.
- `make ci` passes.

## Definition of done

- Phases A–D landed, `make ci` passes.
- `Cargo.toml` at `0.5.16`; `CHANGELOG.md` `## [0.5.16] - <date>
  (untagged)` with the new options under Added.
- Roadmap row and this plan's status filled.

## Open risks to watch during implementation

- The transport is not unit-tested; Enter / Motion / Leave handling is
  checked by hand in a nested session. Leave must clear the hover even
  when the pointer leaves for a menu popup.

- The powerline decoration paints behind the content span; the active
  background must stay inside the item, not cover the arrow.
- Fractional scale: background edges should align with the item bounds
  without a seam against neighbours.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| `config-template/` unchanged (out of scope) | Template takes the maintainer's values: `item_padding: Some(12.0)`, `workspace.active` and `scratchpad.open` styled | Maintainer asked during implementation; the template pins `v0.5.13`, which lacks the new options, so a tag is due |
| Width test compares bar `padding` against `item_padding` | Also checks `item_padding: Some(padding)` equals unset | Covers the fallback directly |

## Status

done (2026-11-01, `0.5.16`, untagged; tag due: `config-template/`
uses options the pinned `v0.5.13` lacks). Hover in a nested session not
checked by hand yet.

| Deferred | Why | Where it would go |
| --- | --- | --- |
