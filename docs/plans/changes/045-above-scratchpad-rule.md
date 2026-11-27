# Change 045 Implementation Plan — Above-scratchpad rule effect

Change request: with a scratchpad terminal open, Flameshot's capture
overlay opens under it; it cannot be seen until the scratchpad is
closed. The open scratchpad is meant to stay above every window (wm.md:
"its dialogs and an open scratchpad stay above"), fullscreen video
players included. Only windows the user names should go above it.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md), [rules.md](../../architecture/rules.md)
and change 044.

## Scope recap

A new rule effect `above_scratchpad`. A tile mapped with it, while it is
the track focus of the active workspace (fullscreen or not), is drawn
above the open scratchpad of its output and its dialogs, with its own
dialogs above it, and takes the keyboard focus from the scratchpad. The
scratchpad stays open under it and is back on top (and focused) once the
window closes, leaves fullscreen focus or loses the track focus.

Windows without the effect, fullscreen ones included, keep today's
order: the open scratchpad stays above them.

Out of scope:

- A Flameshot rule in `config-template/` (the user's config adds it;
  a template change the last tag cannot build would make a tag due).
- The effect on dialogs and scratchpad windows (ignored).
- Raising tiles that are not the track focus.

## Sources of truth

- `crates/locus-rules/src/rule.rs` (`RuleEffects`, `merge`).
- `crates/locus-config/src/builder.rs` (rule builder).
- `crates/locus-wm/src/place.rs` (`map_window`), `src/model.rs`
  (`WindowEntry`), `src/scene.rs` (`scene_at`, `top`).
- `crates/locus-render/src/plan.rs` and
  `crates/locus-compositor/src/pointer.rs`: both stack by scene order
  and lift everything from the `Fullscreen` item on above `top` layers.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Mechanism | Rule effect, not a stacking rule for all fullscreen windows | The maintainer wants the scratchpad above fullscreen players; only named apps go above |
| Name | `RuleEffects.above_scratchpad: Option<bool>`, builder `.above_scratchpad(bool)`, merged like the others | Matches `as_dialog` / `focus` |
| Stored | Resolved once at map into `WindowEntry.above_scratchpad: bool` | Rules resolve at map only |
| Who is lifted | Only the active workspace's track focus with the flag | One window; a non-focused flagged tile under the pad would otherwise cover it for no reason |
| Scene order | Tiles (minus the lifted one), workspace dialogs not owned by it, open scratchpad, its dialogs, the lifted window, its dialogs | Its dialogs stay reachable above it |
| Keyboard | Focus stack: a lifted window (redirected to its newest dialog) wins over the open scratchpad | Flameshot needs Esc / Enter |
| Render / pointer | No code change expected: both follow scene order; a lifted `Fullscreen` item still splits at its position | Draw and hit order stay one rule |
| Event log / snapshot | `RuleEffects` field is `#[serde(default)]`; `log::VERSION` stays 1; no snapshot field | Additive |
| Version | patch `0.5.31` (untagged) | New backwards-compatible feature, before 1.0 |
| Tag | not due by this change | Additive only |

## Files created / modified

- `crates/locus-rules/src/rule.rs`, its tests
- `crates/locus-config/src/builder.rs`, `tests/builder.rs`
- `crates/locus-wm/src/model.rs`, `src/place.rs`, `src/scene.rs`,
  `tests/scratchpads.rs`
- `crates/locus-render/tests/plan.rs` (order check)
- `docs/architecture/wm.md`, `rules.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Rule effect

Field, builder method, `merge`, `is_empty` test; config builder method
with a builder test.

## Phase B — WM

`WindowEntry.above_scratchpad` set at map for track windows. `scene_at`
moves the lifted window and its dialogs after the scratchpad's dialogs;
`top` returns it (redirected) before the scratchpad.

## Phase C — Docs

`wm.md` (scene order, focus stack, fullscreen paragraph), `rules.md`
effect list. Changelog, version, roadmap row, status.

## Tests

- WM: open pad, map a flagged tile that takes focus → scene ends with
  pad then the tile; keyboard focus is the tile.
- WM: same with fullscreen request → `Fullscreen` item after the pad.
- WM: unflagged fullscreen tile → pad stays last and keeps the keyboard.
- WM: flagged tile loses the track focus (`FocusNext`) or unmaps → pad
  on top again and focused.
- WM: flagged tile's dialog is above it.
- Rules: `merge` carries `above_scratchpad`; config builder sets it.
- Render: plan of a scene with a lifted fullscreen item after a
  scratchpad puts the fullscreen surface last before `Overlay`.

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at `0.5.31`; `CHANGELOG.md` `## [0.5.31] - <date>
  (untagged)`, Added: rule effect `above_scratchpad`: a matching window
  that has the focus is drawn above an open scratchpad and takes the
  keyboard (for Flameshot's capture overlay).
- Roadmap row 045 `done`; status filled; Flameshot over the scratchpad
  terminal checked live with a rule in the user config.

## Open risks to watch during implementation

- With the pad open, `focus_new` puts Flameshot as track focus; a rule
  with `focus(false)` or another workspace would not lift it.
- Scrim position ("below the lowest dialog") with a lifted window
  between dialogs: check the scrim does not cover the lifted window.
- Flameshot's app_id under Wayland vs XWayland differs; the user's rule
  must match the one seen in `locusctl debug state`.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| No Flameshot rule in `config-template/` | Template has the same Flameshot rule as the user config (app id `org.flameshot.Flameshot` or `flameshot`) | Maintainer asked for it; the template no longer builds from tag v0.5.28, so a tag is due |
| No snapshot change | `default_config_wire_format` snapshot gains `"above_scratchpad": null` | The config wire format serializes every `RuleEffects` field |

## Status

done: live-checked by the maintainer in daily use, no bugs found
(2026-11-27).

implemented, live check pending: `make ci` green; user config built
(release). Flameshot over the scratchpad terminal not yet checked live.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Live check of Flameshot over the scratchpad | Needs the session restarted on the new build | Status update of this plan |
