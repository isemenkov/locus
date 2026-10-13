# Change 005 Implementation Plan — Windows join the layout on their first buffer

Change request: opening an app first shows a block in the border colour
where its tile will be, and the app's content appears only later. The
neighbours resize at the first moment and the content follows a few
hundred milliseconds later. Make a new window appear in one step: the
layout changes in the same frame as the window's first buffer, and no
placeholder is ever drawn. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md) (placement, effects),
[compositor.md](../../architecture/compositor.md) (windows) and
[render.md](../../architecture/render.md) (scene layers).

## Scope recap

Today a toplevel maps (`WindowMapped`) on its initial commit, before any
buffer, so the first configure carries its tile size. From then on it is
in the layout, the scene and the focus, and the planner fills its tile
with a `Layer::Solid` in its border colour until a buffer arrives
(`locus-render/src/plan.rs`, `buffered`). With the template's active
border `#BBC3D4` this shows as a light gray block for as long as the app
takes to draw its first frame.

The fix splits mapping in two:

- **Pending** (initial commit): `wm` learns the window and its props and
  configures it at the size and visibility it *will* get, without placing
  it. Nothing else changes: no layout, scene, focus, broadcast or
  animation. The compositor sends `wl_surface.enter` and the preferred
  scale of the output it will land on, so the first buffer is drawn at
  the right size and scale.
- **Mapped** (first buffer commit): `wm` places it as today (rules, track
  append, focus, dialogs, scratchpads). Neighbours resize, focus moves and
  the content appears in the same frame.

Covers every toplevel, including X11 ones (they come through
`xwayland-satellite` as `xdg_toplevel`s), dialogs and scratchpad windows.

Out of scope: an open animation for new windows; a timeout that maps a
window that never draws (it stays pending and invisible, as in niri);
changing the configure size protocol for dialogs (`0×0` stays); layer
shell surfaces (they already draw nothing until buffered).

## Sources of truth

- `crates/locus-compositor/src/handlers/xdg_shell.rs` `toplevel_commit`:
  map on initial commit, unmap on null buffer.
- `crates/locus-compositor/src/windows.rs` `Windows::{map, unmap,
  mapped}`, `WindowEntry::has_buffer`.
- `crates/locus-compositor/src/state.rs` output enter/leave after each
  frame (around `output.enter(toplevel.wl_surface())`), and
  `handlers/fractional_scale.rs` `send_scales`.
- `crates/locus-compositor/src/handlers/activation.rs`
  `request_activation`: resolves the surface to a `WindowId` and sends
  `FocusWindow` or `Urgent`.
- `crates/locus-wm/src/place.rs` `map_window` (rule resolution and
  placement), `reconcile.rs` `settle`/`observe`/`diff`/`configure_order`,
  `scratchpad.rs` `expire_pending`, `invariants.rs`.
- `crates/locus-wm/src/log.rs` (`VERSION`, replay) and
  `crates/locus-wm/tests/logs/*.jsonl` fixtures.
- niri `src/handlers/compositor.rs` / `src/layout`: windows are
  configured on the initial commit with the size they would get and
  inserted into the layout on the first buffer commit.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where the split lives | In `wm`: new `Event::WindowPending { id, props }` at the initial commit; `Event::WindowMapped { id, props }` keeps its meaning ("place it now") and is sent on the first buffer commit | The predicted size must come from the same placement code as the real one, and the event log must reproduce the pending configure. A compositor-only workaround (map but hide) would still resize the neighbours early. |
| Predicting the size | Split `map_window` into `resolve(&self, &props) -> Placement` (pure: pad claim, dialog owner/parent, or track pool/workspace/width/focus/layout) and `place(id, props, Placement)`. Prediction runs `resolve`, then for a track arranges a clone of the target workspace with the column appended (and the rule's layout) and reads the new tile; a pad gets the size it would be shown at (or the hidden fallback); a dialog `0×0` | One resolution path for both, so the pending size equals the mapped size by construction; cloning one workspace is cheap and only happens while a window is pending. |
| Pending state | `State::pending: BTreeMap<WindowId, PendingWindow { props, configured }>`, disjoint from `windows`. `settle` re-predicts every pending window, `observe` includes them in `configured`, `configure_order` appends them in id order | The prediction follows layout changes while pending (another window maps, an output changes) and re-configures through the normal diff. |
| Events on a pending id | `WindowPropsChanged` updates its props (prediction re-runs with the new app id/title); `WindowUnmapped` drops it with no other effect; `WindowSizeChanged`, `Urgent`, `FocusWindow` are ignored as for unknown ids; `WindowMapped` places it with the event's props and forgets the pending entry. `WindowMapped` without a prior `WindowPending` works as today | Keeps `handle` total; old logs (no `window_pending`) replay unchanged. |
| Visibility while pending | Configure `visible` as predicted: `true` on the active workspace in view, `false` (suspended) when a rule sends it to another workspace or a hidden pad | A suspended client may not draw, but a window landing out of view does not need a first frame quickly; the same flag it gets once mapped. |
| Scratchpad timeout | `expire_pending` keeps a `Pending` pad that a pending window's prediction claims | Otherwise a slow app that commits before the timeout but draws after it would land hidden instead of shown. |
| Output and scale before the first buffer | `wm` exposes `State::pending_output(id) -> Option<OutputId>` (the predicted pool's output, `None` for dialogs and hidden pads, which use the focused output). On `WindowPending` and after every `handle` that re-predicts, the compositor makes the pending window's `outputs` that one output, sends `wl_surface.enter`/`leave`, and marks scales stale. The per-frame leave loop skips windows without a buffer | Today the surface enters its output on the first frame that draws the placeholder; without a placeholder it would draw its first buffer at scale 1 and redraw. |
| xdg-activation before the first buffer | The compositor stores the request on `WindowEntry` (`activation: Option<bool>`, fresh or not) and sends `FocusWindow`/`Urgent` right after `WindowMapped` | Apps often activate from their startup token before drawing; `wm` would ignore the action for an unplaced id and the focus would be lost. Kept out of `wm` because it is protocol bookkeeping. |
| `Windows::mapped()` | Unchanged (id set = known to `wm`); every caller audited: pointer and focus already check `has_buffer` or the scene; the test harness's `window(app_id)` keeps returning pending ids, so tests can name a window before it draws | Minimal churn; the audit is a phase step. |
| Planner `Solid` for unbuffered windows | Kept as a defensive fallback; unreachable in the normal flow since only buffered windows are in the scene. Doc says so | Removing `Live::buffered` and `Layer::Solid` touches the render and capture paths for no user-visible gain. |
| Event log format | `log::VERSION` stays `1`: the line shapes are unchanged, `window_pending` is an added event variant, and every existing v1 log replays with the same checkpoints | Process: wire formats bump only when the format breaks. A log written by this build is not readable by a `0.1.0` replay, which nobody relies on (logs are replayed with the build that wrote them). |
| IPC | Pending windows are not in `StateSnapshot`, `OutputsChanged`/`TrackChanged` or `locusctl` output; they appear when mapped | They are not on screen yet; no protocol change. |
| Version | Patch, untagged (see Deviations: `0.1.3`). `CHANGELOG.md` Fixed | Process rules: a fix. |

## Files created / modified

- `crates/locus-wm/src/event.rs`: `Event::WindowPending`, `kind`, JSON
  round-trip test.
- `crates/locus-wm/src/place.rs`: `Placement`, `resolve`, `place`,
  prediction.
- `crates/locus-wm/src/state.rs`: `pending` field, dispatch,
  `pending_output`.
- `crates/locus-wm/src/reconcile.rs`: predict in `settle`, pending in
  `observe` and `configure_order`.
- `crates/locus-wm/src/scratchpad.rs`: `expire_pending` keeps claimed
  pads.
- `crates/locus-wm/src/invariants.rs`: pending ids disjoint from
  `windows`, each pending entry configured once an output exists.
- `crates/locus-wm/src/log.rs`: replay statistics know the new kind.
- `crates/locus-wm/src/lib.rs`: crate docs (mapping is two-step).
- `crates/locus-wm/tests/pending.rs` (new), `tests/common/mod.rs`
  (helper that sends pending then mapped), `tests/logs/` (one new
  fixture with pending windows).
- `crates/locus-compositor/src/handlers/xdg_shell.rs`: pending on initial
  commit, mapped on first buffer.
- `crates/locus-compositor/src/windows.rs`: `activation` on
  `WindowEntry`.
- `crates/locus-compositor/src/handlers/activation.rs`: defer before the
  first buffer.
- `crates/locus-compositor/src/state.rs`: enter the predicted output,
  skip leave for unbuffered windows.
- `crates/locus-compositor/tests/{map.rs,activation.rs,fractional_scale.rs,scratchpads.rs,dialogs.rs}`.
- `docs/architecture/{wm.md,compositor.md,render.md}`, `CHANGELOG.md`,
  `docs/roadmap.md`, this plan.

## Phase A — Pending windows in `wm`

`Placement`/`resolve`/`place` split with no behaviour change (existing
tests green), then `Event::WindowPending`, the `pending` map, prediction
in `settle`, configure diffing, event handling on pending ids, pad
expiry, invariants, `pending_output`. Tests in `tests/pending.rs`; all
existing log fixtures replay unchanged.

## Phase B — Compositor sends pending, then mapped

`toplevel_commit` sends `WindowPending` on the initial commit and
`WindowMapped` on the first buffer commit (with the then-current props);
the initial configure carries the predicted size. Output enter and
preferred scale for pending windows; leave loop exemption. Deferred
activation. `mapped()` caller audit.

## Phase C — Docs and fixtures

Architecture docs, crate docs, a recorded log fixture with pending
windows, changelog and roadmap.

## Tests

- `wm` `pending.rs`:
  - a pending window gets one `Configure` at exactly the size and
    visibility it has after `WindowMapped`, and no other effect (no
    neighbour configure, focus, broadcast, animation, redraw);
  - `WindowMapped` after it emits the neighbours' configures, focus,
    animations and redraw, and no second configure for the window when
    nothing moved in between;
  - a second window mapping while the first is pending re-configures the
    pending one to its new predicted size;
  - a rule sending the app to another workspace predicts
    `visible: false`; a props change that starts matching a rule
    re-predicts;
  - a pending dialog is configured `0×0`; a pending scratchpad window is
    configured to the pad size and keeps a `Pending` pad from expiring
    past `scratchpad_timeout`;
  - `WindowUnmapped` on a pending id leaves no trace; `FocusWindow`,
    `Urgent` on it do nothing;
  - `WindowMapped` with no `WindowPending` behaves as before.
- `wm` replay: every existing fixture replays with the same checkpoints;
  the new fixture replays; `Event` JSON round trip includes
  `window_pending`.
- `locus-compositor` `map.rs`:
  - `first_configure_carries_the_tile_size` still holds;
  - replaces `windows_draw_as_rects_until_they_have_a_buffer`: before the
    first buffer the frame has no layer for the new window and the
    existing neighbour keeps its rect and is not re-configured; after
    `draw` the frame has the new `Surface` and the neighbour at its new
    rect in the same frame;
  - `second_window_appends_and_takes_focus`: focus moves on the first
    buffer, not on the initial commit;
  - `null_buffer_unmaps_and_a_new_initial_commit_maps_again` still holds.
- `fractional_scale.rs`: a pending window receives `wl_surface.enter` and
  the output's preferred scale before it attaches a buffer, and keeps
  them after the next frame.
- `activation.rs`: an activation with a fresh spawn token sent before the
  first buffer focuses the window once it draws; a stale one marks it
  urgent then.
- `scratchpads.rs`, `dialogs.rs`: a pad window and a dialog appear with
  their first buffer, never as a solid.
- Manual: open ghostty and a GTK app on the udev backend and in a nested
  winit session; no gray block, neighbours resize in the frame the
  content appears; on a 1.5 scale output the first frame is sharp.
- `make ci` green.

## Definition of done

- No placeholder is drawn for a new window; layout, focus and content
  change in one frame on its first buffer.
- Tests above pass; `make ci` green.
- Version `0.1.3` (untagged); changelog Fixed line ("A new window no
  longer shows as a block in its border colour before its first frame: it
  joins the layout when it first draws").
- `wm.md`, `compositor.md`, `render.md`, crate docs and the roadmap row
  updated.

## Open risks to watch during implementation

- Clients that wait for a specific configure state before drawing (e.g.
  `suspended` unset or `activated` set) could stall while pending. We
  send `activated` only after mapping today too, but check GTK4, Qt6,
  Firefox, Chromium and ghostty actually draw on the initial configure.
- The predicted size can differ from the mapped size if the model changes
  between the last pending `settle` and `WindowMapped` in ways prediction
  missed (e.g. a rule matching on props that changed in the same commit
  as the buffer). The mapped configure then corrects it; the client
  redraws once. Test covers the ordinary case.
- `xwayland-satellite` may commit a buffer in the same commit as the
  initial one; then `WindowPending` and `WindowMapped` go out back to
  back, which must behave like today's single map.
- Some callers of `Windows::mapped()` may implicitly assume "in `wm`'s
  model"; the audit in Phase B must cover every one, not only the ones
  listed above.
- `focus_new` and dialog ownership now read the focus at first-buffer
  time, not initial-commit time; a dialog whose user switched focus in
  between gets the newer owner. Acceptable, but say so in `wm.md`.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Split `map_window` into `resolve` and `place`; predict a track window by arranging a cloned workspace | `predict` maps each pending window alone on a clone of the whole model (`RuleSet` behind an `Arc` to keep the clone cheap) and reads its configured size, output and pad | Exactly the mapped result for every kind (track, dialog, pad, rule output) with no second placement path; the cost is a model clone per pending window per `handle`, and windows are pending for a frame or two |
| `PendingWindow { props, configured }` | `PendingWindow { props, landing: Landing { configured, output, pad } }` | The prediction also yields the output (`pending_output`) and the claimed pad (`expire_pending`) |
| Version stays `0.1.1` | `0.1.3`, untagged; `CHANGELOG.md` section with Fixed and Changed | Change 006 landed first: every change bumps the version and `[Unreleased]` is gone |
| Test: a pending window "keeps" its scale after the next frame | Also checks it entered exactly once and was never left | The per-frame leave loop used to drop surfaces not in the plan |
| — | `crates/locus-compositor/tests/record.rs`: `windows_drawing_late_replay` writes `pending-windows.jsonl` | The new fixture is recorded like the others |
| — | `tests/isolation.rs`, `tests/xwayland.rs` and the harness's `toplevel()` (now draws its first buffer at the configured size) adjusted | Their windows are placed only once they draw |
| — | `crates/locus-bar/tests/session.rs`: its `Windows` client attaches a blank buffer at the configured size after the initial configure | Its toplevels never drew, so they stayed pending and the bar test found no columns |
| Test: a stale activation before the first buffer marks the window urgent | Runs with `focus_new(false)` | With the default, the new window takes focus as it maps, so urgency had nothing to show |

`Windows::mapped()` audit: pointer, focus and effects resolve ids from
`wm`'s scene or effects, which never name a pending window;
`send_scales` and output removal want pending windows included;
`xwayland_status` counts pending X windows too (debug output only);
the test harness's `window(app_id)` returns pending ids on purpose.

## Status

Implemented 2026-10-13. `make ci` green in the dev container: fmt,
clippy, 848 nextest tests (new `locus-wm` `pending.rs`, the
`pending-windows` replay fixture and its snapshot, and the compositor
`map`, `activation`, `fractional_scale`, `scratchpads`, `dialogs` and
`record` tests listed above), doctests, `cargo deny`, template. Version
`0.1.3` (untagged).

| Deferred | Why | Where it would go |
|---|---|---|
| Manual checks: ghostty and a GTK app on udev and nested winit show no gray block, neighbours resize in the frame the content appears, first frame sharp at scale 1.5; GTK4, Qt6, Firefox, Chromium draw on the pending configure | Needs a real session | This plan's status, once checked |
| Open animation for new windows | Separate feature; this change only removes the placeholder | A new change request |
| Timeout mapping a window that never draws | Matches other compositors; no known client needs it | A fix change request if one shows up |
