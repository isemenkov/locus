# Change 044 Implementation Plan — Client fullscreen

Change request: Flameshot's capture overlay opens as a tile, with
border and bar, instead of covering the screen. It works, but looks
wrong. Change 041 made windows that ask for fullscreen before their
first commit open as tiles and listed this as a risk; this change adds
the fullscreen state they ask for. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md),
[compositor.md](../../architecture/compositor.md) (windows) and
[render.md](../../architecture/render.md).

## Scope recap

A tile whose client calls `xdg_toplevel.set_fullscreen` is configured
with the `fullscreen` state at the full size of its output and drawn
over the whole output: no border, above the bar and other `top` layer
surfaces, below `overlay` layer surfaces, lock and cursor.
`unset_fullscreen`, closing the window or the window losing the track
focus return it to its tile. It keeps its column in the track all the
time, so the layout and change 043's return of focus are unaffected.

A request made before the first buffer (Flameshot) is held on the
pending window, so the first configure already carries the full output
size and the fullscreen state.

[scope.md](../../architecture/scope.md) says "Fullscreen is not a
layout (merged into Stack)". That is about a fullscreen *layout*; this
is the per-window state clients ask for (screenshot tools, video
players, games, Telegram's media viewer), which Stack cannot give
(Stack keeps the border and the bar). `scope.md` gets a line saying so.

Out of scope:

- A keybinding / `Action` to toggle fullscreen (own plan; the state
  added here is what it would toggle).
- Maximize (`set_maximized` stays ignored).
- Fullscreen of dialogs and scratchpad windows (requests ignored, as
  today).
- Honouring the `output` argument of `set_fullscreen`: the window goes
  fullscreen on the output it is on.
- Direct scanout of the fullscreen buffer.

## Sources of truth

- `xdg_shell` spec: `set_fullscreen`, `unset_fullscreen`, the
  `fullscreen` state and its configure size (the output size; a client
  may draw smaller, the compositor centres it on black).
- Smithay 0.7.0 `ToplevelSurface::with_pending_state`,
  `xdg_toplevel::State::Fullscreen`.
- `crates/locus-compositor/src/handlers/xdg_shell.rs` (041's request
  handlers), `src/effects.rs` (`Configure`), `src/outputs.rs` (area
  sent to `wm`), `src/frame.rs`.
- `crates/locus-wm/src/place.rs`, `src/reconcile.rs`, `src/scene.rs`,
  `src/event.rs`; `crates/locus-render/src/plan.rs` (layer order).
- Flameshot 14.0.0 `WAYLAND_DEBUG=1` trace from change 041.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Model | `Workspace.fullscreen: Option<WindowId>`, at most one per workspace, always a column of it | One window can cover an output at a time; keeping the column keeps the track intact |
| Event | `Event::WindowFullscreen { id, on: bool }`; on a pending id it updates the pending record | Pending prediction gives the first configure the right size |
| Output bounds | `OutputAdded` / `OutputChanged` gain `bounds: Rect<Logical>` (full output), `#[serde(default)]` falling back to `area` | `wm` only knows the usable area today |
| Configure | `Effect::Configure` gains `fullscreen: bool`; the compositor sets or clears `State::Fullscreen` with the size | The client must see the state, not only the size |
| Leaving fullscreen | `unset_fullscreen`, unmap, the window losing the track focus, being sent to another workspace or output | Avoids a fullscreen window hidden behind others with a full-output size |
| Scene | New `SceneKind::Fullscreen`, frame = content = `bounds`, no border; the workspace's other tiles are left out of the scene, its dialogs stay above | Nothing under it is visible; dialogs of the app must stay reachable |
| Layer order | `locus-render` plans a fullscreen item after `Top` and before `Overlay` shell surfaces | Covers the bar; notifications and lock stay above |
| Smaller buffer | Centred on black inside `bounds` | Spec; clients that ignore the size still look right |
| Focus | Unchanged: the fullscreen window is the track focus; its newest dialog takes the keyboard as today | No new focus path |
| Snapshot / IPC | `WorkspaceSnapshot.fullscreen: Option<WindowId>`, `#[serde(default)]`; `PROTOCOL_VERSION` stays 1 | Additive; `locusctl debug state` shows it |
| Event log | New variant and new defaulted fields are additive; `log::VERSION` stays 1; seed logs still parse | Old logs parse; only newer logs need the new code |
| `scope.md` | Add: client-requested fullscreen is a window state, not a layout | Keeps the scope note true (see Scope recap) |
| Version | patch `0.5.30` (untagged) | New feature, backwards compatible, before 1.0 |
| Tag | not due by this change | Additive wire changes only |

## Files created / modified

- `crates/locus-wm/src/event.rs`, `src/effect.rs`, `src/model.rs`,
  `src/place.rs`, `src/reconcile.rs`, `src/scene.rs`, `src/track.rs`,
  `src/snapshot.rs`, `src/invariants.rs`, `src/output.rs`
- `crates/locus-wm/tests/fullscreen.rs` (new), `tests/pending.rs`
- `crates/locus-core/src/snapshot.rs`
- `crates/locus-render/src/plan.rs`, its tests
- `crates/locus-compositor/src/handlers/xdg_shell.rs`, `src/effects.rs`,
  `src/outputs.rs`, `src/frame.rs`, `tests/map.rs`
- `docs/architecture/wm.md`, `compositor.md`, `render.md`, `scope.md`,
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — WM state

`bounds` on outputs; `Event::WindowFullscreen`; `Workspace.fullscreen`
set on a tile of that workspace, cleared on the exits listed in
Decisions; pending windows carry the flag and the prediction configures
them at `bounds`. `Configure.fullscreen`. Invariants: the fullscreen
window is a column and the track focus of its workspace.

## Phase B — Scene and render plan

`SceneKind::Fullscreen`; the scene of a workspace with a fullscreen
window holds it, then its dialogs (and an open scratchpad on top as
today). `locus-render` puts it between `Top` and `Overlay`, no border,
black behind a smaller buffer. No animation into or out of fullscreen
(the snap is the state change).

## Phase C — Compositor

`fullscreen_request` / `unfullscreen_request` send
`WindowFullscreen` (before the initial commit: kept on the entry and
sent after `WindowPending`, as activation is kept until `WindowMapped`).
`Configure` sets or clears `State::Fullscreen`. Outputs report
`bounds`. `debug!` lines of 042 for these two requests go.

## Phase D — Docs

`wm.md` fullscreen paragraph; `compositor.md` windows paragraph (no
longer "ignored"); `render.md` layer order; `scope.md` note. Changelog,
version, roadmap row, status.

## Tests

- WM: tile requests fullscreen → configure at `bounds` with
  `fullscreen`, scene holds it alone as `Fullscreen`; unset → back to its
  tile size, scene as before.
- WM: `FocusNext` away, unmap, `SendToWorkspace` each end fullscreen.
- WM: pending window with fullscreen → first configure at `bounds`
  with `fullscreen`; mapped straight into fullscreen.
- WM: dialog of a fullscreen window is in the scene above it.
- WM: a log written before this change (seed logs) still replays.
- Render: fullscreen item planned after `Top`, before `Overlay`; smaller
  buffer centred on black.
- Compositor: `set_fullscreen` before the initial commit → first
  configure carries the output size and `Fullscreen`; after mapping →
  same on the next configure; `unset_fullscreen` → tile size, state
  cleared. 041's tests updated (they asserted tile size).

## Definition of done

- Phases A–D landed; `make ci` green.
- `Cargo.toml` at `0.5.30`; `CHANGELOG.md` `## [0.5.30] - <date>
  (untagged)`, Added: windows that ask for fullscreen (Flameshot's
  capture overlay, video players) cover their whole output, above the
  bar, until they leave fullscreen, close or lose focus.
- Roadmap row 044 `done`; status filled; Flameshot checked in a live
  session.

## Open risks to watch during implementation

- Flameshot draws 1920×1080 with a viewport destination; on a scaled
  output the selection must still line up. Check live.
- Ending fullscreen on focus loss may fight clients that re-request it
  at once (some games); if seen, note it and keep the rule.
- A fullscreen window on an output whose bar is an exclusive layer
  surface: keyboard focus rules in `focus.rs` give exclusive `top`
  layers the keyboard; check the bar is not exclusive.
- 041's tests assume the tile size for early fullscreen requests; they
  change meaning, not just values.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| `bounds: Rect<Logical>` with a serde default falling back to `area` | `bounds: Option<Rect<Logical>>`, `None` = `area`, skipped when `None` | A plain serde default yields a zero rect, not `area`; the option says the fallback in the type |
| Smaller buffer centred by `locus-render` | `wm` centres it: the `Fullscreen` item's `content` is the committed size centred in `frame`; `WindowSizeChanged` is recorded for every window | One rect for render, pointer hit test and popups; `locus-render` has no buffer sizes |
| First configure carries fullscreen | `LocusState::handle_all` feeds `WindowPending` and `WindowFullscreen` together and applies their effects once | Two separate events would send the tile-size configure first |
| Files: `outputs.rs` reports `bounds` | `state.rs` and `handlers/layer_shell.rs` send the output events | That is where they are sent |
| Not listed | `pointer.rs` hit test puts a fullscreen window (and items above it) above `top` layers; `diagnostics.md` drops `set_fullscreen` from ignored requests | Input must match the draw order; the doc would be wrong otherwise |
| Not listed | A fullscreen request `wm` does not grant still gets a configure | `xdg_toplevel` asks the compositor to answer every `set_fullscreen` |
| `tests/pending.rs` gains the pending cases | They live in the new `tests/fullscreen.rs` with the other fullscreen cases | One file per feature |
| Not listed | Fullscreen tiles' neighbours on the workspace are configured `visible: false` | They are not drawn; matches the "configured visible = drawn" rule |

## Status

done: live-checked by the maintainer in daily use, no bugs found
(2026-11-27).

implemented, `make ci` green; the live Flameshot check (open risks:
scaled output, bar exclusivity, clients re-requesting fullscreen) is
pending.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Toggle-fullscreen keybinding | Not asked; needs a config builder API | Own change plan |
| Maximize | Not asked | Own change plan |
| `set_fullscreen(output)` on another output | Rare; needs moving the window | Own change plan |
| Direct scanout | Performance, not correctness | Render change plan |
