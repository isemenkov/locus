# Change 013 Implementation Plan — Labels cut by round-off, icon gap

Change request: the `network` widget on ethernet shows `..` instead of
its Nerd Font icon (`format_ethernet: "\u{f0200}"`). Fix it at the
root. Also add an option for the gap between a widget's icon and its
value, and more room between widget content and the widget's sides
(the user's answer: raise the template's `padding`, no new option).
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
change 012 and [bar.md](../../architecture/bar.md) (widgets, text
engine).

## Scope recap

### The `..` bug

A label widget's width is measured as
`text + 2 * padding (+ powerline tip)`; at paint the engine subtracts
the tip again (`engine/paint.rs` `content`) and the widget subtracts
the padding (`widgets/mod.rs` `room`). `(m + a + b) - b - a` can come
out one ulp below `m`, so `measure > room` holds for a widget that got
exactly its natural width, a limit is passed, and cosmic-text
ellipsizes the run. A lone icon run is replaced by `…`, which reads as
`..` at bar size. The same comparison sits in `title` and in
`Cx::draw`'s per-run cut. Whether a widget hits it depends on its
exact float values, which is why only `network` showed it.

Fix: a widget is cut only when its text is wider than its room by more
than a small slack (0.01 logical px: far above float error, far below
a visible pixel). One helper on `Cx` decides the limit for every
caller, and `Cx::draw` uses the same slack per run.

### Icon gap

- `bar.style.icon_gap: f32`, logical pixels, default `0.0` (today's
  look), and `WidgetStyle::icon_gap: Option<f32>` over it, like
  `icon_size`.
- Drawn between every icon piece and the text piece next to it, on top
  of whatever the format has there (`"{icon} {value}"` keeps its
  space; `"{icon}{value}"` gets exactly the gap). Applies wherever
  `Cx::{measure,draw}` lines are drawn: label widgets, `title`,
  `layout`, `keyboard_layout`, workspaces. Not between tray icons.
- Validated like the other lengths: finite and `>= 0`.

### Side room

No new option: `bar.style.padding` already sets the room on both sides
of every widget. The template's `padding` goes from 4 to 8, and the
template sets `icon_gap: 3.0`.

Out of scope: separate left/right padding, per-widget padding, gap
between adjacent icons.

## Sources of truth

- `crates/locus-bar/src/widgets/{mod,title}.rs` (`Cx::{runs,measure,
  draw}`, `Label` paint), `crates/locus-bar/src/engine/{paint,text}.rs`
  (`content`, `shape`'s ellipsis).
- `crates/locus-config/src/{bar,validate}.rs`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Bug fix shape | Cut only when wider than the room by more than 0.01 logical px, in one `Cx` helper and in `Cx::draw` | Every caller recomputes the room by subtraction; a tolerance at the comparison covers all of them, including the per-run cut and the icon gap's subtractions. |
| Icon gap placement | Between every icon and text piece, added to the format's own spacing | The user's choice; keeps template formats unchanged. |
| Where the gap lives | `BarStyle::icon_gap` + `WidgetStyle::icon_gap` | Same override path as `icon_size`. |
| Side room | Template `padding` 4 → 8 | The user's choice: the option exists. |
| Version | `0.5.0`, minor; tagged; template moves to `v0.5.0`; section states `IPC protocol version 1` | New public fields on `BarStyle` and `WidgetStyle` break exhaustive struct literals (change 011/012 precedent). The handoff gains serde-defaulted fields only, so the protocol stays 1. |

## Files created / modified

- `crates/locus-config/src/{bar,validate}.rs`: `icon_gap` fields,
  validation.
- `crates/locus-bar/src/widgets/{mod,title}.rs`: limit helper, slack,
  gap in runs.
- Tests (below); `config-template/` (padding, icon gap, tag, README);
  `~/.config/locus` built against it.
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml`, default bar wire snapshot.

## Phase A — Fit fix

`Cx::limit`, slack in `Cx::draw`, `Label` and `title` paint on it.

## Phase B — Icon gap

Config fields and validation, `Look::icon_gap`, runs carry the gap,
measure and draw add it.

## Phase C — Template, docs, version

## Tests

- `locus-bar` unit/integration: a line drawn with a limit one ulp under
  its measure paints the same pixels as with no limit; a label painted
  in a span rebuilt from its measure through padding and powerline
  round trips is never cut (sweep of paddings and icon sizes).
- `locus-bar/tests/icons.rs`: `icon_gap` widens `"{icon} {name}"` by
  the gap per icon/text boundary, not a lone icon or plain text;
  per-widget value beats the bar's; gap with equal icon and text sizes
  still applies.
- `locus-config/tests`: `icon_gap` validation (negative, NaN, per
  widget), serde defaults, wire snapshot.

## Definition of done

- `make ci` green.
- `Cargo.toml` at `0.5.0`; `CHANGELOG.md` `## [0.5.0] - <date>` with
  `### Added` (`icon_gap`), `### Fixed` (cut labels), `### Changed`
  (**Breaking:** new style fields; template padding),
  `IPC protocol version 1`.
- Template on `v0.5.0`; roadmap row `done`; `bar.md` updated;
  `~/.config/locus` builds.

## Open risks to watch during implementation

- Splitting runs when the gap is non-zero but sizes are equal changes
  shaping across the boundary; only for configs that set a gap.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Existing paint snapshots unchanged | `paint__native_widgets` re-recorded: its clock now reads `Fri, 09 Oct 26` instead of `Fri, 09 Oct …` | The old snapshot had the round-off cut baked in; the date fit all along. |

## Status

Done, 0.5.0. `make ci` green: 911 tests, 0 failures. With the slack set
to 0 both new fit tests fail (padding 0.2, tip 12.5 cuts a lone icon),
so they catch the bug. `~/.config/locus` copied from the template; its
build is pending (the dev container ran out of disk). Manual check on
hardware pending: ethernet icon shown, padding 8, icon gap 3.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| Separate left/right or per-widget padding | Not wanted: raising `padding` is enough | `WidgetStyle::padding` |
