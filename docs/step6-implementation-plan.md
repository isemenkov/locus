# Step 6 Implementation Plan — WM core: overlays, scratchpads, outputs

Detailed plan for the second `locus-wm` step per
[implementation-plan.md](implementation-plan.md). Builds on
[step 5](step5-implementation-plan.md) (its deviations table is the
baseline, not its original proposals). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 1 (product scope), 3
(invariants), 4 (`place_overlay`, `place_scratchpad`), 5 (rule `output`,
`scratchpad`, `as_dialog`), 6 (wm), 7 (animation), 11 (snapshot over IPC)
and 14 (testing).

## Scope recap

Step 6 finishes the pure state machine. Covered:

- **Multi-output.** One workspace pool per connected output, output focus,
  `FocusOutput`, `SendToOutput { follow }`, rule `output` effect, hotplug
  migration (removed output's windows go to the primary output, nothing is
  closed), parked pool only when no output is left.
- **Dialogs.** Detection at map (`role`, parent, fixed min = max size,
  rule `as_dialog` override) into the overlay set, owned by a window or a
  workspace, placed with `place_overlay`, visible with their owner,
  keyboard focus redirected to a focused window's newest dialog.
- **Scratchpads.** Definitions in `WmConfig`; lifecycle closed → pending
  (spawned) → claimed on map → open/hidden → closed on unmap; pending
  timeout via `Tick`; global (follow focused output) or pinned to an output
  name; urgency; `ScratchpadChanged` broadcasts.
- **Per-window urgency** as diffable state, cleared on focus.
- **Animation requests.** `Effect::StartAnimation` for windows whose drawn
  rect changes on a screen that stays the same (scroll pans, resizes, moves,
  close slides) and for scratchpad slide in/out.
- **`State::scene(output)`**: everything the compositor draws on one output,
  in stacking order.
- **`StateSnapshot`** moved to `locus-core` as the stable, `Serialize +
  Deserialize` IPC payload, with outputs, overlays and scratchpads.
- Scenario tests per area, the proptest suite extended to every new event
  and action, invariants for the exactly-one-place rule across track,
  overlay and scratchpad.

Out of scope: config builder and `validate()` (step 7: duplicate pad
names, rules naming undefined pads or out-of-range workspaces, primary
output setting). Restoring a re-plugged output's windows (open risk below).
Pointer focus and click-to-focus on dialogs (step 13). Scrim drawing and
input modality (render, step 9; compositor, step 8). Anything Wayland.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Pools | `pools: Vec<Pool>` in output connection order, one per connected output; `focused: usize` indexes it. The parked pool exists only while no output is connected (`pools.len() == 1`, `output: None`). `pending_outputs` is removed. | Step 5's deviation deferred the `Vec` to this step. Every connected output having a pool removes the "screen connected but empty" state entirely. |
| Primary output | The oldest connected output (`pools[0]` after removals keep order). | Deterministic with no config; a `primary` setting can be added in step 7 by reordering `pools`. |
| Output added | With a parked pool: adopt it (step 5 path) and focus it. Otherwise: push a fresh pool (`config.workspaces` empty workspaces, `default_layout`); output focus does not move. | Plugging a monitor in must not steal focus or move windows. |
| Output removed | Not the last: each workspace's columns are appended, in order and with their widths, to the same-index workspace of the primary output (primary = oldest remaining). A target workspace with no focus takes the source's focus. Workspace-owned dialogs re-anchor to the target workspace; window-owned ones follow their owner automatically. Open scratchpads shown there are hidden. The removed pool's layout/scroll memory is dropped. Output focus moves to primary if it was on the removed output. The last output: park the pool (step 5 path), memory kept, pads hidden. | §6 "migration to primary, nothing closed". Same-index keeps "web stuff on 1" intact. The parked path is reused for the last output, as step 5's risks required. |
| Output ordering for `Next`/`Prev` | Sorted by `(area.origin.x, area.origin.y)`; no wrap (as workspaces). `Dir(d)`: among outputs whose area center lies strictly in direction `d` from the focused center, the one with the smallest distance along `d`, ties by perpendicular distance, then by id. None → no effects. | Matches physical arrangement; no-wrap is product-wide. |
| `FocusOutput` | Sets `focused`. Keyboard focus = the new output's top (see focus stack). | Output focus is its own shortcut (§1). |
| `SendToOutput { target, follow }` | Moves the focused column to the end of the target output's active workspace, width kept, as `SendToWorkspace` across pools (source refocuses as on close; the column becomes the target workspace's focus). Its dialogs follow by ownership. `follow` also focuses the target output. Same output or unresolved target: no effects. Focus on a scratchpad: no effects. | One code path with `SendToWorkspace` (`move_column(from, to)`), so both get the same refocus behaviour. |
| Workspace actions | `FocusWorkspace`/`SendToWorkspace`/`SetLayout`/track actions apply to the focused output's pool. With a scratchpad open on the focused output, track and workspace actions still act on the track underneath; only `Close` targets the keyboard focus. | Keybindings stay predictable; the pad is an overlay, not a mode. |
| Placement target | Output: rule `output` name if connected, else focused output. Workspace: rule `workspace` in that pool, else that pool's active one. "Never steals the screen" from step 5 extends to outputs: a window placed on an unfocused output never moves output focus. | §5 rule effects; same interruption reasoning as step 5. |
| Dialog detection | `effects.as_dialog.unwrap_or(role == Dialog \|\| parent.is_some() \|\| (min_size.is_some() && min_size == max_size))`. A rule `scratchpad` match wins over dialog detection. | §6 text, with the rule override last so a misdetected app can be fixed in config. |
| Dialog ownership | `Owner::Window(id)` when the parent is a known window (any location), else the keyboard focus at map time if any, else `Owner::Workspace { pool, index }` of the focused output's active workspace. When an owner window unmaps, its dialogs pass to the owner's own owner (dialog chain), else to `Owner::Workspace` of the workspace it lived on, else to `Owner::Scratchpad(name)` if it was a pad. | Owners give visibility and focus for free and make dialogs follow `SendToWorkspace`/`SendToOutput`. Parentless dialogs (portals, polkit) almost always belong to what the user was just using. |
| Dialog visibility | Visible iff its owner is drawn: owner window visible (tile visible on an active workspace, open pad, or visible dialog), owner workspace active on a connected output, owner pad open. | A dialog over a hidden window would float over unrelated content. |
| Dialog size | New `Event::WindowSizeChanged { id, size }` (the size the client committed). Dialogs are configured with `size = 0×0` ("client chooses", xdg semantics) until a size is reported; a reported size larger than the output area is configured down to the area. Tiles ignore the event. Rect = `place_overlay(reported, owner_rect, output.area)`; before any report, `min_size` else `0×0`. | `wm` must place dialogs (no placement in handlers) but only the client knows its natural size. |
| Focus stack | Keyboard focus = `top(focused output)`: the open scratchpad's newest visible dialog, else the open scratchpad, else the active workspace's track focus redirected to its newest visible dialog (recursively), else the newest workspace-owned dialog, else `None`. "Newest" = map order. | One derived rule, still computed, never stored, as in step 5. A track focus change away from a window with a dialog leaves the dialog shown but unfocused; coming back refocuses it. |
| Scratchpad config | `WmConfig::scratchpads: Vec<ScratchpadDef { name: ScratchpadName, command: Command, output: Option<OutputName> }>` and `scratchpad_timeout: Duration` (serde `scratchpad_timeout_ms`, default 10 s). `output: None` = global (shows on the focused output at toggle time); `Some(name)` = pinned, falls back to the focused output when that output is not connected. Duplicate names: first wins + `debug_assert!` (step 7 rejects). | ARCHITECTURE "global or per-output" read as global vs pinned; one process per pad keeps the exactly-one-place rule simple. |
| Scratchpad lifecycle | `Closed` (no window) → `ToggleScratchpad`: `Effect::Spawn(command)`, `Pending { since, show: true }`. A `WindowMapped` whose resolved `scratchpad` names a defined pad without a window claims it: shown if pending, else hidden (`Closed` status while hidden, window kept). A pad that already has a window ignores the rule; the window goes to the track. `Tick` after `since + scratchpad_timeout` returns `Pending` to `Closed`. Toggle while pending: no effects. Pad window unmaps: pad back to `Closed` (empty). Unknown name: no effects. | Claim-on-map is §6. Ignoring a second claimant keeps one window per pad. The timeout is why `Tick` was reserved; it uses the `Clock` already passed to `handle`. |
| Show / hide | Toggle a hidden pad: show on its target output (pinned, else focused output), output focus moves there. Toggle a pad open on the focused output: hide. Toggle a global pad open on another output: move it to the focused output. Showing a pad on an output hides any other pad open there (at most one open pad per output). Pad window rect = output area (no gaps). | Fullscreen, always on top, slides down (§1). One pad per output keeps the stack and focus rule trivial. |
| Scratchpad status | `ScratchpadStatus` derived per pad: `Pending`; `Open` when shown; `Urgent` when hidden and its window is urgent; else `Closed`. Diffed → `ScratchpadChanged`. | Bar indicators (§12) are exactly these states. |
| Urgency | `urgent: BTreeSet<WindowId>` in `State`. `Event::Urgent` inserts (and still broadcasts `Urgent`); a window loses urgency when it becomes the keyboard focus or unmaps. Urgent on the keyboard-focused window is ignored. | Step 5 deferred per-window urgency; the bar and pad status need it as state, not as one-shot events. |
| Animation request | `Effect::StartAnimation(AnimationRequest { window: WindowId, from: Rect<Logical>, to: Rect<Logical> })`. The compositor feeds it to `AnimationSet::animate` with `State::animation_config()`. Emitted from the reconcile diff for windows drawn on the same output both before and after whose rect changed, including off-screen tiles of the active workspace (so pans slide in). Not emitted for workspace switches, output moves, new windows or dialogs. Pad show: `from = place_scratchpad(area, 0)`, `to = area`; hide: the reverse. Emitted even when animations are disabled (duration 0, §7). | `wm` decides what animates, `anim` where it is (§7). Retargeting in `AnimationSet` makes repeated requests safe. |
| Drawing hidden windows | Contract for step 8/9: a window with a live animation is drawn at its animated rect even if `scene` no longer lists it, so a hiding pad slides out after its `visible: false` configure. | Avoids a "leaving" state in `wm` that would need frame-rate ticks. |
| Scene | `State::scene(output) -> Option<Scene { output, area, tiles: Vec<Tile>, overlays: Vec<Placed { window, rect }>, focus: Option<WindowId> }>`, `overlays` bottom to top: workspace dialogs, open pad, pad dialogs. `arrangement(ws)` stays. | One query per frame per output; stacking is decided in `wm`, not reinvented in render. |
| Effect order | `RequestClose`/`Spawn`/`Exit` (action order), `Configure` (pools in order; per pool track order by workspace, then dialogs by map order, then pads by config order), `SetKeyboardFocus`, `StartAnimation` (same order as configure), `Broadcast`s (outputs, workspace, layout, track, focus, title, scratchpad, urgent), `Redraw` (pool order). | Step 5's order with the new kinds slotted where a client would want them: size before focus, focus before visuals. |
| `Redraw` | Per output: its `Scene` (visible tiles, overlays, area/scale, focus) changed, or an animation started on it. | Step 5's precise rule extended to overlays. |
| Snapshot location | `StateSnapshot` and its parts move to `locus-core::snapshot`, deriving `Serialize + Deserialize`. Shape: `{ outputs: [{ id, name, focused, area, active_workspace }], workspaces: [{ output: Option<OutputId>, number, active, layout, scroll, focus, urgent: bool, columns }], overlays: [{ window, owner, app_id, title }], scratchpads: [{ name, status, output: Option<OutputId>, window }], focused_output, focused_window }`. `locus-wm` builds it. | `locus-ipc` depends only on `locus-core` (§11 DAG); `locusctl debug state` and the bar must deserialize it. |
| Snapshot stability | `insta` JSON snapshot of a populated `StateSnapshot` in `locus-core` tests. | Same schema-diff-is-protocol-change rule as §11. |
| `OutputInfo` | Gains `area: Rect<Logical>`. | The bar places per-output instances; `Dir` users need geometry. |

## Files created / modified

```
crates/locus-core/src/
  snapshot.rs     StateSnapshot, OutputSnapshot, WorkspaceSnapshot,
                  ColumnSnapshot, OverlaySnapshot, OwnerSnapshot,
                  ScratchpadSnapshot (Serialize + Deserialize)
  change.rs       OutputInfo.area
  lib.rs          re-exports
crates/locus-core/tests/snapshot.rs   JSON round trip + insta schema
crates/locus-wm/src/
  config.rs       ScratchpadDef, scratchpads, scratchpad_timeout
  event.rs        WindowSizeChanged
  effect.rs       StartAnimation, AnimationRequest
  model.rs        Vec<Pool>, Location::{Track, Overlay, Scratchpad}, Owner,
                  DialogEntry, Pad, PadState
  state.rs        dispatch, focus stack, scene, animation_config
  output.rs       add/remove/change, migration, FocusOutput, resolve OutputRef
  overlay.rs      detection, ownership, re-owning on unmap, placement
  scratchpad.rs   toggle, claim, timeout, show/hide
  place.rs        output target, dialog/pad branches
  workspace.rs    move_column(from, to) shared by send-to-workspace/output
  reconcile.rs    per-pool settle, Observed with scenes/pads/urgency, anim diff
  snapshot.rs     builds locus_core::StateSnapshot (types gone from here)
  invariants.rs   new checks
crates/locus-wm/tests/
  common/mod.rs   multi-output harness, FakeCompositor per output + overlays
  outputs.rs      rewritten: hotplug, migration, focus/send output, Dir
  overlays.rs     detection, ownership, visibility, focus redirect, size
  scratchpads.rs  lifecycle, timeout, pinned/global, urgency
  animation.rs    requests for pans, resizes, close slides, pad slides
  invariants.rs   strategies extended
```

Modified: no new dependencies anywhere. `docs/ARCHITECTURE.md` §3
(snapshot in core), §6 (scene, focus stack, dialog ownership, scratchpad
lifecycle, migration, effect order, `StartAnimation` contract,
`Event::WindowSizeChanged`, `WmConfig` scratchpad fields),
§11 (snapshot payload), `docs/implementation-plan.md` (step 6 status).
Step 5 snapshots will change where outputs/urgency fields appear; review
each diff.

---

## Phase A — Multi-output pools

Refactor first, behaviour-preserving for one output: `pool` →
`pools[focused]`, `Location::Track { pool, workspace }`, `settle`/`observe`
per pool. Existing step 5 tests must pass unchanged except for the
`pending_outputs` → pooled-output change (an unfocused second output now
has its own pool and gets `OutputsChanged` + configures nothing).

Then: `add_output`/`remove_output` per the decisions table,
`FocusOutput`, `SendToOutput`, rule `output`, `OutputInfo.area`.

```rust
struct State {
    config: WmConfig,
    rules: RuleSet,
    pools: Vec<Pool>,
    focused: usize,
    windows: HashMap<WindowId, WindowEntry>,
    dialogs: Vec<WindowId>,          // map order, for "newest"
    pads: Vec<Pad>,                  // config order
    urgent: BTreeSet<WindowId>,
}
```

## Phase B — Overlays

```rust
enum Location {
    Track { pool: usize, workspace: usize },
    Overlay { owner: Owner, parent: Option<WindowId>, size: Option<Size<Logical>> },
    Scratchpad { pad: usize },
}
enum Owner { Window(WindowId), Workspace { pool: usize, workspace: usize }, Scratchpad(usize) }
```

`parent` is kept separately from `owner` for centering (`place_overlay`
uses the parent's drawn rect, or the area if the parent is hidden or gone).
`WindowUnmapped` on an owner re-owns its dialogs before removal.
Migration rewrites `Owner::Workspace` indices.

## Phase C — Scratchpads

```rust
struct Pad { def: ScratchpadDef, state: PadState }
enum PadState {
    Empty,
    Pending { since: Instant, show: bool },
    Hidden { window: WindowId },
    Shown { window: WindowId, pool: usize },
}
```

`handle` reads `clock.now()` once per call (toggle and `Tick`).
`Configure` for a pad window: the output area size, `visible` iff `Shown`;
hidden pads keep the size of the output they were last shown on (or the
focused output's area when claimed hidden).

## Phase D — Animation requests and scene

`Observed` gains per-output drawn rects for all tiles of the active
workspace and the shown pad. Diff: same output, same window, both present,
rect changed → request. Pad state `Hidden ↔ Shown` → slide request. Then
`scene()`, `animation_config()`, `Redraw` per output.

## Phase E — Snapshot in core

Move types, add the new fields, `Deserialize`, `insta` JSON snapshot in
`locus-core`. `locus-wm` builds it. Update the step 5 text renderer in
`tests/common` to also print outputs, overlays and pads:

```
output 1 "left" 1920x1080 *
* ws1 scroll   scroll=0     [foot]* [firefox] (0.5)
    dialog [gimp-export] owner=firefox 400x300
  ws2 stack                 (empty)
output 2 "right" 2560x1440
* ws1 scroll   scroll=0     (empty)
pad term  open on 1  [foot-scratch]*
pad music closed
```

## Phase F — Proptest and docs

Strategies gain: 1–3 outputs added/removed/changed with random areas;
dialog maps (role, parent among live ids, fixed size), size reports;
`ToggleScratchpad` over 2 defined pads + 1 undefined, maps claiming pads;
`Tick` with the `ManualClock` advanced by random durations; every new
action. After each event, on top of step 5's checks: invariants,
`FakeCompositor` (now tracking visibility and size per window and the
focus) agrees with `scene()` for every output, effect order holds, and a
second `Tick` at the same instant yields no effects.

Docs and ARCHITECTURE.md updates last, with the deviations table.

---

## Invariants (additions)

- Every window is in exactly one of: one track column, the overlay list,
  one pad's `Hidden`/`Shown` (§3), and its `Location` agrees.
- No owner cycles; every `Owner::Window` names a live window; indices in
  `Owner::Workspace`/`Scratchpad` are in range.
- At most one `Shown` pad per pool; `Shown.pool` in range.
- `Pending` pads have no window; pad windows are never in `dialogs`.
- `pools` non-empty; a pool with `output: None` only when it is the only
  pool; output ids unique; `focused < pools.len()`.
- Every workspace in every pool has `config.workspaces` workspaces.
- The keyboard focus is never urgent.
- Settled scroll and configured state hold for every pooled output
  (step 5's checks per pool).

## Tests

- `outputs.rs`: second output gets its own pool and no focus; focus/send
  by name, next/prev (no wrap), each `Dir`, unknown name; send with and
  without follow; rule `output` to connected and disconnected name;
  removing a non-primary output migrates into same-index workspaces in
  order, keeps widths, keeps target focus; removing primary makes the next
  oldest primary; removing the last parks and re-adding adopts;
  `OutputChanged` on an unfocused output reconfigures only its windows.
- `overlays.rs`: each detection trigger and the `as_dialog` override both
  ways; dialog over a hidden owner is hidden; switching workspace hides and
  restores; focus redirect and moving track focus away and back; nested
  dialogs; owner unmapping re-owns (chain, workspace, pad); `SendToWorkspace`
  and `SendToOutput` carry dialogs; size report places and clamps;
  parentless dialog owned by the focused window; parentless with empty
  track owned by the workspace.
- `scratchpads.rs`: toggle spawns once, second toggle while pending is a
  no-op, timeout via `Tick`, claim shows; manual launch claims hidden;
  second claimant goes to the track; hide returns focus to the track;
  global pad follows focused output; pinned pad on disconnected output
  falls back; opening a second pad hides the first on that output; pad
  unmap → `Closed`; urgency → `Urgent` while hidden, cleared when shown;
  pad shown on a removed output becomes hidden; undefined name no-op.
- `animation.rs`: focus pan emits requests for every moved tile including
  the one sliding in; resize and move column; close slide on unmap; no
  requests on workspace switch, new map, output change of a different
  output; pad slide in/out rects equal `place_scratchpad` at 0 and 1.
- `insta` session snapshots: one per new file, event list + effects +
  final render.
- Every step 5 "step 6 no-op" test is replaced by a behaviour test.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container
  (fmt, clippy `-D warnings`, deps DAG unchanged: `locus-wm` → core,
  layout, rules, anim; `locus-core` still has no internal deps).
- Every `Event` and `Action` variant has a scenario test; no match arm in
  `wm` is a no-op placeholder any more.
- Proptest suite passes at the default case count in debug and release;
  regression files and snapshots reviewed and committed.
- `cargo doc -p locus-core -p locus-wm` without warnings; docs state the
  focus stack, dialog ownership, scratchpad lifecycle, migration rule,
  animation contract and effect order.
- ARCHITECTURE.md §3, §6, §11 and implementation-plan.md updated;
  deviations recorded below.

## Open risks to watch during implementation

- **Re-plug memory:** undocking a laptop and redocking leaves everything
  on the laptop screen. Restoring by `OutputName` (keep the removed pool's
  layout memory and window list, move still-live windows back on re-add)
  is the obvious follow-up; it must not be half-built here. Revisit after
  step 13 with real hotplug.
- **First dialog frame:** a dialog drawn before its size report has no
  real rect. The compositor may skip drawing it until
  `WindowSizeChanged`; decide in step 8 against real clients.
- **Workspace-owned dialogs trap focus:** an orphan dialog takes keyboard
  focus whenever its workspace is active. Fine for short-lived dialogs;
  if a real app leaves one open, consider giving the track focus priority
  once the user navigates.
- **Dialog ownership misfires:** "keyboard focus at map time" picks the
  wrong owner if a background app pops a dialog. Watch with XWayland
  (step 15), where parent hints are less reliable.
- **Animation volume:** a scroll pan on a workspace with many columns
  emits one request per tile. Fine at human rates; if step 16 profiling
  flags it, emit one track-offset request instead.
- **Pinned pads and output names:** names come from the compositor
  (connector names under udev, synthetic under winit); a config written on
  one machine may pin to a name that never appears. The focused-output
  fallback hides that; step 7 could warn.
- **Snapshot in core:** moving it widens `locus-core`'s public surface;
  keep it plain data with no behaviour so the crate stays dependency-free.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Focus stack: track focus before the newest workspace-owned dialog | Workspace-owned dialogs (redirected to their newest dialog) come before the track focus. | With the track first, an orphan dialog over a non-empty track could never get the keyboard, so `Close` could not reach it until pointer focus (step 13). This is the order the "workspace-owned dialogs trap focus" risk describes. |
| `PadState::Pending { since, show }` | `Pending { since }`. | Only a toggle creates a pending pad, and it always means "show when it maps"; a manual launch of an empty pad claims it hidden. |
| `Scene { output, area, tiles, overlays, focus }` | Also `scale`. | Render needs it per frame and `Redraw` must fire on a scale change, which the scene diff now covers. |
| Toggle semantics for pads open on another output covered globals only | A pinned pad open on an unfocused output hides on toggle. | Showing moves output focus to the pad, so reaching this state means the user moved away; hiding is what "toggle" means for a pad that cannot move. |
| Phase F: `FakeCompositor` checks sizes against `scene()` for every window | Tiles: size and visibility against `arrangement` per workspace. Pads: rect and configured size equal the area. Every window: configured visible exactly when some scene draws it, drawn at most once. Dialog sizes are checked in `overlays.rs`, not by the fake. | A dialog's drawn rect is `place_overlay`'s result, which can be smaller than the configured (reported) size, so a size equality check would be wrong for them. |
| Files: `overlay.rs`; focus stack and scene in `state.rs` | No `overlay.rs`. Detection and ownership in `place.rs`, re-owning on unmap in `track.rs` (`unmap_window`), placement, scene and focus stack in a new `scene.rs` (`Frame`: one pass over tiles, open pads, then dialogs in map order). | Owners always map before their dialogs, so one ordered pass computes every drawn rect; keeping it in one module avoids a second traversal for focus. |
| — | A rule `scratchpad` naming an undefined pad skips dialog detection and tiles, like a claim on a full pad. | One rule outcome for "wanted a pad, did not get one"; step 7 rejects undefined names. |
| — | With no output connected, toggling a hidden pad does nothing and a pending pad claims hidden. | `Shown` requires an output (invariant); parking already hides pads. |
| — | Pad slide-in is also requested when a pending pad's window maps and when a global pad moves to the focused output (no slide-out on the old one). | Both are "the pad appears"; the old output simply stops drawing it. |
| — | `OutputChanged` of an output requests animations for its own windows (their rects change on the same output). | Falls out of the general rule; the plan's test only excluded other outputs. |
| — | A send-with-follow that leaves the scene identical (same window at the same rect) no longer redraws. | Step 5 compared the workspace index; the plan's rule is "scene changed". `workspaces__workspace_session` lost one `redraw`. |
| — | `Event::Urgent` on the keyboard focus is dropped without a broadcast; the step 5 test was rewritten accordingly. | "Ignored" in the decisions table; broadcasting urgency the model then refuses to hold would let the bar disagree with the snapshot. |
| — | `WorkspaceSnapshot.urgent` also counts dialogs whose owner chain ends on that workspace. | They are drawn there; the bar shows the workspace. |
| — | `Scenario` keeps a `focused_workspace()` helper instead of a snapshot field. | The plan's snapshot shape has `focused_output` + `OutputSnapshot.active_workspace`; the helper derives it. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG unchanged, nextest 228/228 + doctests, deny). Natively: clippy,
`cargo test -p locus-core -p locus-wm` in debug and release, `cargo doc
-p locus-core -p locus-wm` with `-D warnings`. `locus-wm`: 94 scenario
tests (new `overlays.rs` 16, `scratchpads.rs` 14, `animation.rs` 6,
`outputs.rs` rewritten to 16; the step 5 no-op test replaced), two
serde unit tests, one proptest extended to 1–3+ positioned outputs, dialog
maps (role, live or dead parent, fixed size), size reports, two defined
pads plus an undefined one, claiming maps, rules for `output`/`as_dialog`,
clock advances with `Tick`, and every `OutputRef`. `locus-core`: snapshot
JSON round trip + `insta` wire format. Snapshots reviewed: four step 5
sessions changed (area in `outputs_changed`, `animate` lines, output
header format; one dropped redraw, see deviations) and four new ones
(`overlays__overlay_session`, `scratchpads__scratchpad_session`,
`animation__animation_session`, `snapshot__snapshot_wire_format`). No
proptest regression file: the suite never failed on the final code.
Mutation checks: skipping dialog re-owning on unmap and skipping pad
hiding on output removal each fail the proptest within a few cases.
