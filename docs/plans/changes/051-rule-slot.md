# Change 051 Implementation Plan — Rule effect `slot`

Change request: the maintainer opens the same apps on the same
workspaces in the same order every session. Autostart and `workspace`
rules already place them, but a new window appends to the end of its
track in map order, and apps finish starting at different speeds, so
the order changes from session to session. A rule should fix a window's
position in its track regardless of map order. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md) ("Placement at map only") and
[rules.md](../../architecture/rules.md); change 052 (presets) builds on
it.

## Scope recap

A new rule effect `slot: u8`. A track window mapped with a slot is
inserted before the first column of its target track whose window has a
higher slot; with none, it appends. Columns without a slot are ignored by
the comparison. Equal slots keep map order. Windows without a slot
append as today.

Out of scope:

- Keeping the order after map: `MoveColumn`, `SendToWorkspace` and
  output moves ignore slots (rules resolve at map only).
- Slots for dialogs and scratchpad windows (ignored).
- Rules in `config-template/` (change 052 decides on examples).

## Sources of truth

- `crates/locus-rules/src/rule.rs` (`RuleEffects`, `merge`).
- `crates/locus-config/src/builder.rs` (`RuleBuilder`).
- `crates/locus-wm/src/place.rs` (`map_window`), `src/model.rs`
  (`WindowEntry`).
- Change 045 (`above_scratchpad`): same shape of rule effect.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Name and type | `RuleEffects.slot: Option<u8>`, builder `.slot(u8)`, merged like the others (later rule wins) | 256 positions per track is plenty; matches the other effects |
| Insert position | Before the first column with a slot `>` the new one, else the end | Deterministic final order whatever the map order; equal slots stay in map order |
| Unslotted columns | Not compared; a slotted window may land before or after them depending on what is around | Keeps the rule local; unslotted windows behave exactly as today |
| Stored | `WindowEntry.slot: Option<u8>`, set at map for track windows | Later inserts compare against it |
| After map | Slot ignored by moves; a window sent to another workspace appends there | Placement at map only, as for every other effect |
| Focus | Unchanged: `focus_new` / rule `focus` decide; the track slides to the focus as today | An inserted column is still a new column |
| Pending prediction | No extra code: it maps on a copy of the model | Prediction and map stay one path |
| Event log / snapshot | `#[serde(default)]` field; `log::VERSION` stays 1; config wire snapshot gains `"slot": null` | Additive |
| Version | patch `0.6.4` (untagged) | New backwards-compatible feature, before 1.0 |
| Tag | not due by this change | Additive, template untouched |

## Files created / modified

- `crates/locus-rules/src/rule.rs`, its tests
- `crates/locus-config/src/builder.rs`, `tests/builder.rs`, wire
  snapshot
- `crates/locus-wm/src/model.rs`, `src/place.rs`, new
  `tests/slots.rs`
- `docs/architecture/wm.md`, `rules.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Rule effect

Field, `merge`, `is_empty`; `RuleBuilder::slot`; builder test.

## Phase B — WM

`WindowEntry.slot`; `map_window` computes the insert index from the
target workspace's columns and their entries' slots, then inserts there
instead of `push`.

## Phase C — Docs

`wm.md` placement paragraph, `rules.md` effect list. Changelog, version,
roadmap row, status.

## Tests

- Map slots 3, 1, 2 on one workspace → track order 1, 2, 3.
- Equal slots → map order.
- Unslotted window mapped between slotted ones → appends; a later slot
  lower than every existing slot goes first.
- Slotted window on a non-active workspace: order right, focus there
  unchanged rules.
- Pending window with a slot: predicted size and visibility equal the
  mapped ones (existing pending invariant test covers a slotted rule).
- `MoveColumn` after map is not undone by a later slotted map
  (documented behaviour: insert compares slots, moved column keeps its
  slot).
- Rules: `merge` carries `slot`; builder sets it.

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at `0.6.4`; `CHANGELOG.md` `## [0.6.4] - <date>
  (untagged)`, Added: rule effect `slot`: windows with a slot keep their
  order in the track whatever order they open in.
- Roadmap row 051 `done`; status filled.

## Open risks to watch during implementation

- Inserting before the focused column shifts the scroll: check the
  track does not jump when a background slotted window maps on the
  active workspace without focus.
- `Workspace.origin` refers to window ids, not indices: verify no code
  assumes a new column is last (e.g. "newest column" lookups).
- The wm invariant checker may assume append; extend it if so.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Open risk: check the track does not jump when a background slotted window maps before the focus | `map_window` shifts the stored scroll of a scrolling track by how far the insert moved the focus tile, so the focus stays where it is drawn | Without it the scroll is a pixel offset and every visible column jumps right by the new column's width |
| Insert inline in `map_window` | `slot_index` and `insert_keeping_view` helpers in `place.rs` | `map_window` went over clippy's 100-line limit |
| Builder test only | `RuleEffects::with_slot` added beside the other `with_*` setters; property-test rule set gives `mail`, `pip` and `tile` slots | Tests and the random event sequences need slotted rules; covers the pending prediction too |

## Status

done. `wm.md`, `rules.md`, changelog `0.6.4` (untagged) updated.
`make ci` green; the invariant checker did not assume append and
needed no change.

| Deferred | Why | Where it would go |
| --- | --- | --- |
