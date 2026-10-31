# Step 11 Implementation Plan — Bar engine + navigator widgets

Detailed plan for the `locus-bar` process, its navigator widgets and the
compositor side it needs, per [roadmap.md](../../roadmap.md).
Builds on [step 10](10-ipc.md) (its deviations table is
the baseline). Background: [README.md](../../architecture/README.md) sections 1
(bar as first-class navigator), 2 (DAG: `bar` depends on `core`, `config`,
`ipc`; only `bar` touches D-Bus/PipeWire/sysfs), 9 (`bar_supervisor.rs`,
spawn, one thread), 10 (draw plan), 11 (subscribe-then-state, reconnect on
close), 12 (bar), 13 (error codes) and 14 (PNG paint snapshots).

## Scope recap

Today `BarConfig` is validated and then ignored: nothing spawns a bar, the
compositor has no `zwlr_layer_shell_v1`, `wm` always gets the full output
as its usable area, and winit pointer events are dropped. Step 11 makes
the bar real for the navigator half:

- **Core action** (`locus-core`, `locus-wm`, `locusctl`):
  `Action::FocusWindow(WindowId)`, so minimap segments, tile clicks and
  scripts can focus a window by id.
- **Compositor side** (`locus-compositor`): layer-shell global, exclusive
  zones shrinking the area handed to `wm`, layer surfaces in the draw plan,
  backend-independent pointer routing (`pointer.rs`: every surface kind,
  implicit grab, click-to-focus) fed by winit now and by libinput in
  step 13, `bar_supervisor.rs` spawning `locus-bar` with its config on
  stdin and restarting it with backoff.
- **Engine** (`locus-bar`, pure part): model built from `StateSnapshot`,
  per-output view, left/center/right layout, `cosmic-text` font stacks,
  `tiny-skia` decorations (pill, powerline, box), paint into a `Pixmap`,
  hit regions → `Action`s.
- **Widgets:** `workspaces` (numbers/labels/icons, urgent, clickable
  minimap of the active track, scratchpad zone), `layout`, `title`.
- **Runtime** (`locus-bar`, imperative part): calloop loop, non-blocking
  `locus_ipc` provider (subscribe-then-state, reconnect), one
  `smithay-client-toolkit` layer surface per output, shm buffers, clicks
  and wheel → `Action`s over IPC.

Out of scope: system widgets and their providers (clock, battery, volume,
network, tray, mpris, `custom_script`, `ipc_text`: step 12, they paint as
nothing and log once at `debug`), layer-shell keyboard interactivity,
popups and the rest of third-party layer-shell polish (step 14),
`wp_fractional_scale` (step 14; the bar uses the integer buffer scale),
libinput, cursor rendering and client cursor images (step 13; winit shows
the host cursor), focus-follows-mouse (click-to-focus only; a config
switch can come later), pointer constraints and gestures, runtime config
reload, theming from the system.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Config hand-off | The supervisor writes one JSON object to the bar's stdin, then closes it: `BarHandoff { locus: String /* crate version */, protocol: u32, bar: BarConfig, workspaces: Vec<WorkspaceConfig> /* labels, icons */, appearance: Appearance }`, built by `BarHandoff::new(&ValidConfig)` in `locus-config`. `locus-bar --config FILE` reads the same JSON from a file (development, standalone runs). | §12's "inherited fd" without `unsafe` `pre_exec` or a fd-passing crate: stdin is an inherited fd that `std::process::Command` already pipes. Labels and colours are config, not wm state, so they are not in the snapshot. |
| Version skew | The bar is a separately built binary (the user's config crate links `locus`, `locus-bar` is installed on its own). The bar compares `protocol` with `locus_ipc::PROTOCOL_VERSION` and `locus` with its own version; a protocol mismatch exits with code `3` and `error[bar_incompatible]`, a crate-version mismatch only `warn!`s. Exit `3` means "do not restart". | A stale `locus-bar` after an upgrade must fail loudly once, not crash-loop. |
| Bar binary discovery | `BarSpec { Disabled, Auto, Command(Command) }` in `HeadlessSpec` (default `Disabled`) and for winit (`Auto`). `Auto`: `LOCUS_BAR` env, else `locus-bar` next to `std::env::current_exe()`, else `locus-bar` on `PATH`; nothing found → one `warn!`, no bar. `bar.enabled == false` → no bar. | Same shape as `IpcSpec`; tests stay hermetic; §2 "spawned by binary name, not linked". |
| Supervisor | `bar_supervisor.rs`: spawn through `spawn.rs` (so the bar gets `WAYLAND_DISPLAY` and `LOCUS_SOCKET`) with `stdin(piped)`, write the hand-off, drop the pipe. Exit noticed in the existing 1 s reap tick. Restart delay 1 s, doubling to 30 s, reset after 60 s alive; exit code `3` or spawn failure → `error!` and stop. Timer is a calloop `Timer` on the compositor's `Clock`. Compositor exit leaves the bar to die on Wayland EOF (exit 0). | §12 crash isolation. Using the compositor `Clock` makes backoff testable with `ManualClock`. |
| Layer shell (server) | Smithay `WlrLayerShellState` + `WlrLayerShellHandler` in `handlers/layer_shell.rs`, one `LayerMap` per output (`layer_map_for_output`). Surfaces with no output go to the focused output. Keyboard interactivity is accepted and treated as `none` (warned once) until step 14; popups are not supported. | The bar needs it now; step 14 finishes it for third-party clients on the same handler. |
| Usable area | After every layer commit, arrange the `LayerMap`; when `non_exclusive_zone()` differs from the area `wm` has, send `Event::OutputChanged { area }` (and `OutputAdded` uses it). `wm` already takes "the usable region (bar zones excluded)". | One path for bar zones; tiles, dialogs and scratchpads all stay inside the usable area, so the bar (and its scratchpad zone) stays visible over an open scratchpad. |
| Layer stacking | Draw plan order per output: `background`, `bottom`, the existing scene (tiles, borders, scrim, dialogs, scratchpads, ghosts), `top`, `overlay`. `locus-render`'s `Planner::build` takes a `&[LayerItem { surface id, rect, layer }]` next to the scene; headless records them as layers. | Keeps the planner pure; the bar is a `top` surface so nothing in the scene covers it. |
| `FocusWindow` | `Action::FocusWindow(WindowId)` (wire `{"type":"focus_window","args":3}`). Tile: focus its output, activate its workspace, focus the column (scroll as `FocusNext` does, minimal). Dialog: same for its owner chain, then the dialog. Scratchpad window: open its scratchpad on the focused output if hidden, then focus. Unknown or unmapped id: no-op, `debug!`. `locusctl action focus-window <id>`; the every-`Action`-has-a-CLI-spelling test forces it. | One action serves minimap clicks, tile clicks and scripts (`locusctl windows` already prints ids). Additive wire form, no protocol bump; schema snapshot added. |
| Pointer routing | New `pointer.rs`, backend-independent: input is `PointerInput { Motion { output, pos }, Button { code, pressed }, Axis { source, dx, dy, discrete } }`; position is kept in global logical space. Hit order mirrors the draw plan top-down: `overlay`, `top` layers, scratchpad, dialogs, tiles (clipped to their visible rect on the track), `bottom`, `background`. Smithay `PointerHandle` sends enter/leave/motion/button/axis/frame with surface-local coordinates. Implicit grab: while any button is down, focus stays on the pressed surface. Winit feeds it now; step 13's libinput calls the same function. Test-support: `pointer_move(output, x, y)`, `pointer_button(code, pressed)`, `pointer_axis(dy)`. | One pointer path for every backend instead of a bar-only shortcut that step 13 would replace. Implicit grab is required by the protocol for drags (text selection) to work. |
| Focus policy | Click-to-focus: a button press on a tile or dialog that is not focused runs `Event::Action(FocusWindow(id))` through the same `handle` + effects path as keys, then the press is delivered. Layer surfaces never take keyboard focus from a click. No focus-follows-mouse. Cursor-image requests are accepted and ignored until step 13 draws cursors. | §6 "every input becomes an `Action`"; the conservative default for a scroll-track WM, where hover focus would scroll the track under the cursor. |
| Bar crate shape | `locus-bar` becomes lib + bin: `src/lib.rs` (engine, widgets, model, providers, transport as modules) and a thin `src/main.rs`. `#![forbid(unsafe_code)]`. The engine, model and widgets never import sctk or calloop. | Tests link the library; the pure part is tested without a Wayland session (§14). |
| Model | `BarModel` = the last `StateSnapshot` + the hand-off. IPC events are only triggers: each burst of events (one calloop dispatch) causes one `state` request; the reply replaces the snapshot. `WorkspaceSnapshot` gains `track: Option<TrackSnapshot>` (resolved column widths, scroll, viewport, focus; `Some` for workspaces shown on an output). | No second reducer that could drift from `wm`. The minimap needs resolved widths in the snapshot too, otherwise the initial state has none until the first `track_changed`. Additive field (snapshots updated, no protocol bump). |
| Per-output view | `OutputView::new(&BarModel, &OutputName)`: that output's workspaces, its active workspace's track, its layout, and a title = the focused window if this output is focused, else its active workspace's remembered focus. Scratchpads: global ones on every bar, per-output ones only where open. | §1: independent workspace pools per output; the bar on an unfocused output stays meaningful. |
| Widget trait | `trait Widget { fn measure(&self, view: &OutputView, cx: &mut Cx) -> f32; fn paint(&self, view, cx, rect, pixmap); fn hit(&self, view, cx, rect, point) -> Vec<Action>; fn scroll(&self, view, delta) -> Vec<Action>; }` enum-dispatched (`AnyWidget`). Unknown/step-12 widgets measure 0. | §12's trait; a click can need two actions (below), so `Vec` instead of `Option`. |
| Click actions | Every click first sends `FocusOutput(name)` when the bar's output is not focused, then: workspace → `FocusWorkspace(n)`; minimap segment → `FocusWindow(id)`; scratchpad → `ToggleScratchpad(name)`; layout → `CycleLayout`. Wheel on workspaces → `FocusWorkspace(next/prev)`, on the minimap → `FocusNext`/`FocusPrev` (discrete steps only, smooth-scroll accumulated to one step per 15 px). Sent in order on the one IPC connection; a later click waits for earlier replies, never blocking the loop; an error reply is `warn!`ed. | Actions act on the focused output; clicking another monitor's bar should act there, like a pointer click focuses. |
| Layout | Groups are laid out at their natural widths: left from the left edge, right from the right edge, center centred on the bar and shifted to avoid overlap; when space runs out the title (or the last widget in left) is truncated with `…`, never overlapping. `padding`, `spacing`, `margin` in logical px. | Predictable, testable as pure arithmetic on widths. |
| Style config | New fields behind `#[serde(default)]`, no renames: `BarConfig.style: BarStyle { background, foreground, dim, accent, urgent: Color, padding, spacing, margin: f32, decoration: Decoration }`, `Decoration { None, Pill { radius }, Box { radius }, Powerline { direction } }`, `BarConfig.widgets: WidgetOptions { workspaces: WorkspacesOptions { minimap, scratchpads, show_empty, style }, layout: { style }, title: { max_chars, style } }` where `style: WidgetStyle { font: Option<Vec<String>>, foreground, background: Option<Color>, decoration: Option<Decoration> }`. Defaults derive from `Appearance` (border active → accent, urgent → urgent). | §12 "options behind `#[serde(default)]`, never by renaming"; per-kind options keep `WidgetConfig`'s unit variants (and their wire form) untouched. |
| Validation | New `ConfigErrorKind::InvalidBarStyle { field, value }` (code `bar_style`) for non-finite or negative paddings/radii and `max_chars == 0`. Font names are not checked at validate time (system fonts are not visible to a pure crate). | §8 loud errors at load; fonts are environment, handled by the bar. |
| Text | `cosmic-text` `FontSystem` loaded once (system fonts via `fontdb`); a font stack becomes `Attrs` family + explicit fallback list; each missing family is `warn!`ed once; no usable family at all → `error[font]`, exit 1. Shaped `Buffer`s are cached per (text, font, size) and reused across frames. Glyphs rasterised with `swash` into the `Pixmap`. | §12 font stacks with fallbacks and per-widget overrides; shaping is the expensive part. |
| Decorations | `engine/decor.rs` builds `tiny_skia::Path`s: rounded rect (pill/box), powerline arrow (left/right) with antialiasing. Geometry in logical px × buffer scale. | §12 Qtile-style decorations. |
| Minimap | Under the active workspace's number: one segment per column, widths proportional to resolved widths over the track's total, viewport (scroll, viewport width) drawn as an outline, the focused column filled with `accent`. Empty track → no strip. Height 3 px logical, hit height the full bar height under the strip's span (a 3 px target is unusable). | §12 minimap. |
| Scratchpad zone | After the workspaces: one glyph (the scratchpad's name initial, or `icon` if configured later) per scratchpad; closed = `dim`, pending/open = `accent`, urgent = `urgent`. | §1 closed/open/urgent indicators. |
| IPC provider | `providers/locus_ipc.rs`: non-blocking `UnixStream` as a calloop `Generic` source, `locus_ipc::LineBuffer` + `JsonLines`, own id counter (not the blocking `Client`). On connect: `subscribe [all]`, then `state`. On close/error: clear the model's snapshot (bar shows an empty navigator), reconnect after 250 ms doubling to 5 s. | §11: subscribe-then-state is race-free; the compositor drops a slow subscriber at 4 MiB and the bar reconnects. |
| Transport | `transport/layer_shell.rs` with `smithay-client-toolkit`: one layer surface per `wl_output`, matched to `OutputSnapshot.name` via the `wl_output` v4 name; anchored top/bottom + left + right, height `bar.height`, exclusive zone = height, keyboard interactivity none, layer `top`. `SlotPool` shm buffers, ARGB8888 converted from `tiny-skia`'s premultiplied RGBA. Buffer scale = output integer scale. Redraw only when the view of that output changed (compare `OutputView` values), damage the whole surface. | §12; drawing on change keeps an idle session idle. |
| Bar errors | `BarError` (`thiserror`, `code()`): `bar_config` (stdin/file not a hand-off), `bar_incompatible`, `wayland` (no compositor, no layer-shell global), `font`, `io`. `main` prints `error[code]: message`; exit 0 on Wayland EOF, 1 error, 3 incompatible. IPC errors are logged and reconnected, never fatal. | §13 style. |
| Dependencies | Workspace: `tiny-skia = "0.12"` (`std`, `simd`, `png-format`; BSD-3-Clause), `cosmic-text = "0.19"` (`std`, `swash`, `fontconfig`; MIT/Apache), `smithay-client-toolkit = "0.21"` (`calloop`, no `xkbcommon`: the bar takes no keyboard; MIT), `wayland-client` (already present), `anyhow` for the bin. Exact patch versions pinned at implementation. Only `locus-bar` uses them. | sctk 0.21 is on calloop 0.14 and wayland-client 0.31 like Smithay 0.7 (checked), so no duplicate loop crates; sctk 0.19 (winit's) would pull calloop 0.13. `xtask deps`: `bar` is not pure, so wayland/calloop are allowed; no new workspace edges. |

## Files created / modified

```
Cargo.toml                          tiny-skia, cosmic-text, smithay-client-toolkit in [workspace.dependencies]
crates/locus-core/src/action.rs     Action::FocusWindow(WindowId)
crates/locus-core/src/snapshot.rs   WorkspaceSnapshot.track: Option<TrackSnapshot>
crates/locus-wm/src/focus.rs        focus_window: tile, dialog owner chain, scratchpad
crates/locus-wm/tests/…             FocusWindow scenarios
crates/locusctl/src/action.rs       focus-window <id>
crates/locus-core/tests/…           snapshot wire-format .snap updated
crates/locus-wm/src/snapshot.rs     fill track for shown workspaces (same values reconcile broadcasts)
crates/locus-ipc/tests/…            schema .snap updated (state reply)
crates/locus-config/
  src/bar.rs                        BarStyle, Decoration, WidgetOptions, WidgetStyle, BarHandoff
  src/validate.rs                   bar style checks
  src/error.rs                      InvalidBarStyle (code `bar_style`)
  tests/…                           error snapshot, hand-off round trip, default wire format
crates/locus-render/src/plan.rs     LayerItem + layer-shell layers in the plan
crates/locus-compositor/
  Cargo.toml                        smithay wayland_frontend layer-shell bits (already in `desktop`; verify)
  src/handlers/layer_shell.rs       WlrLayerShellHandler, LayerMap arrange, usable area → wm
  src/handlers/seat.rs              pointer capability, cursor-image requests accepted
  src/pointer.rs                    PointerInput → hit-test, enter/leave, implicit grab, click-to-focus
  src/backend/winit.rs              winit pointer events → PointerInput
  src/bar_supervisor.rs             BarSpec, spawn with hand-off, reap, backoff
  src/spawn.rs                      variant taking piped stdin
  src/frame.rs                      layer items per output into the planner
  src/lib.rs                        BarSpec in HeadlessSpec/winit, test-support pointer_*, bar_pid()
  tests/layer_shell.rs              exclusive zone, stacking, unmap, output removal
  tests/pointer.rs                  hit order, enter/leave, grab, click-to-focus, axis
  tests/bar_supervisor.rs           hand-off on stdin, restart/backoff, exit 3, disabled, missing binary
crates/locus/src/lib.rs             BarSpec::Auto for winit and headless binary
crates/locus-bar/
  Cargo.toml                        lib + bin; deps above; dev: insta, proptest, tempfile, locus-compositor (test-support)
  src/main.rs                       args (--config), read hand-off, run → ExitCode
  src/lib.rs                        crate docs, run(handoff)
  src/error.rs                      BarError + code()
  src/model.rs                      BarModel, OutputView
  src/engine/layout.rs              group layout, truncation
  src/engine/text.rs                FontSystem, stacks, shaping cache, glyph raster
  src/engine/decor.rs               pill/box/powerline paths
  src/engine/paint.rs               view + widgets → Pixmap, hit regions
  src/widgets/{mod,workspaces,layout,title}.rs
  src/providers/locus_ipc.rs        non-blocking IPC source, subscribe-then-state, reconnect
  src/transport/layer_shell.rs      sctk layer surfaces, shm, pointer → hit-test
  tests/fonts/                      one OFL fixture font + its licence
  tests/layout.rs                   group placement, centring, truncation, proptests
  tests/paint.rs                    PNG snapshots per widget/decoration/scale
  tests/model.rs                    OutputView from representative snapshots, click → actions
  tests/ipc_provider.rs             scripted server on UnixStream::pair
  tests/session.rs                  headless compositor + real locus-bar binary
xtask/src/main.rs                   run-nested builds locus-bar first and sets LOCUS_BAR
config-template/src/main.rs         bar style example
```

Modified docs: `ARCHITECTURE.md` §3 (`FocusWindow`, snapshot `track`),
§6 (`FocusWindow` semantics), §9 (layer shell, usable area, `pointer.rs`
and click-to-focus, `bar_supervisor.rs`), §11 (`focus-window`), §10 (layer items in the plan), §12 (actual
hand-off, model, widget trait, click actions, style config, exit codes),
§13 (`bar_style`, `BarError` codes), §14 (bar and layer-shell tests);
`implementation-plan.md` (step 11 status; step 13 narrowed to libinput,
cursors and multi-output pointer motion; step 14's layer-shell entry
narrowed to keyboard interactivity and popups).

---

## Phase A — Schema: action, config, hand-off, snapshot

`Action::FocusWindow` in core, `wm` and `locusctl`. `BarStyle`,
`Decoration`, `WidgetOptions`, `WidgetStyle`, defaults from `Appearance`,
`InvalidBarStyle`, `BarHandoff::new`. `WorkspaceSnapshot.track` filled by
`wm`. Tests: `FocusWindow` scenarios (tile on an inactive workspace of
another output: output, workspace and focus change, track scrolls the
minimum, one `WorkspaceFocused` + `FocusChanged` broadcast; dialog via its
owner chain; hidden scratchpad window opens; already focused → no
effects; unknown id → no effects; invariant check passes), IPC schema
snapshot of the new action, `locusctl action focus-window 3` parse; one test per new error code (non-finite padding,
negative radius, `max_chars == 0`); default `BarConfig` wire-format snapshot;
an old-form config (no `style`/`widgets`) still deserializes; hand-off
round trip; `wm` scenario snapshots show `track` for active workspaces and
`None` for inactive ones, equal to the last `TrackChanged`; IPC `state`
schema snapshot updated.

## Phase B — Compositor: layer shell, area, plan, pointer

Layer-shell handler, `LayerMap` arrange, area → `OutputChanged`, planner
layer items, `pointer.rs`. Tests (`tests/layer_shell.rs`,
headless, `wayland-client` + `wayland-protocols` wlr layer-shell client):
global advertised; a 28 px top bar with exclusive zone shrinks the wm area
to `y = 28, h = 1052` and tiles re-place; a bottom one likewise; unmap
restores the full area; two outputs each with a bar; output removed with a
bar on it (surface gets `closed`, no panic); recorded layers put the bar
above tiles and above an open scratchpad; a surface with keyboard
interactivity `exclusive` maps and gets no keyboard focus.
`tests/pointer.rs`: motion over the bar, a tile, a dialog and an open
scratchpad enters the topmost one with surface-local coordinates, and
moving between them sends `leave` then `enter`; motion over the gap
between tiles leaves focus empty; a press on an unfocused tile focuses it
(keyboard `enter`, same broadcasts as a key binding) and the client gets
the button; a press on the bar does not move keyboard focus; implicit
grab: press on a tile, move onto the bar, release → motion and release
go to the tile, then focus moves to the bar; axis reaches the surface
under the cursor; a tile scrolled half off-screen is hit only on its
visible part; the surface under the cursor unmapping sends `leave`.

## Phase C — Bar engine (pure)

Model, `OutputView`, layout, text, decor, paint, three widgets, hit-test.
Tests: `layout.rs` (left/center/right placement, center shifted around a
wide left group, truncation with `…`, proptest: no two widget rects overlap
and all lie within the bar for any widths); `model.rs` (per-output
workspaces, title on focused vs unfocused output, global vs per-output
scratchpads, click/wheel → the exact `Action` lists including the leading
`FocusOutput`, minimap segment → `FocusWindow` of that column, smooth
scroll accumulation); `paint.rs` PNG snapshots (`insta` binary) with the fixture
font: workspaces with labels, icons, urgent, empty-hidden; minimap with
three columns, viewport and focus; scratchpad zone in each status;
layout and title (long title truncated); every `Decoration`; scale 1 and 2;
bar background only. A missing font family falls back and is reported
once.

## Phase D — Bar runtime

`providers/locus_ipc.rs`, `transport/layer_shell.rs`, `main.rs`, `BarError`.
Tests: `ipc_provider.rs` against a scripted server on `UnixStream::pair`
(sends `subscribe` then `state`; a burst of five events causes one `state`
request; action lists sent in order; server close → snapshot cleared and
reconnect attempted with backoff via a fake connector); hand-off parsing
(valid, garbage → `bar_config`, wrong protocol → exit 3 / `bar_incompatible`);
`tests/session.rs`: headless `Compositor` on a real Wayland and IPC socket
in a tempdir, driven on a thread, with `CARGO_BIN_EXE_locus-bar` started
with a hand-off: the bar maps one layer surface per output, the wm area
shrinks, a `pointer_button` on workspace 2's rect focuses workspace 2,
a click on the second minimap segment focuses that column's window,
killing the compositor ends the bar with exit 0.

## Phase E — Supervisor and wiring

`bar_supervisor.rs`, `BarSpec`, `locus` and `xtask run-nested` wiring.
Tests (`tests/bar_supervisor.rs`, `BarSpec::Command` pointing at a small
shell script in a tempdir): the script receives exactly
`BarHandoff::new(&config)` as JSON on stdin; a script that exits 1 is
restarted after 1 s, 2 s, 4 s (`ManualClock` + `tick`); 60 s of uptime
resets the delay; exit 3 is not restarted; `bar.enabled = false` and
`BarSpec::Disabled` spawn nothing; a missing command warns once and does
not retry; the child sees `WAYLAND_DISPLAY` and `LOCUS_SOCKET`.

## Phase F — Manual check and docs

Nested (`cargo xtask run-nested`): bar appears on top with the default
config, tiles start below it; switching workspaces by key updates the
highlight; scrolling the track and resizing columns move the minimap;
toggling a scratchpad lights its indicator and the bar stays visible over
it; clicking a workspace, a minimap segment and the layout widget acts;
wheel over workspaces walks them; clicking an unfocused foot window
focuses it, text selection by drag works across the bar, wheel scrolls
foot's scrollback; `locusctl action focus-window <id>` from `locusctl
windows`; `pkill locus-bar` → bar back within ~1 s, tiles shift back and
forth; long titles truncate; a missing font family falls back with one
warning; idle session: bar redraws nothing (`WAYLAND_DEBUG=1` quiet).
Step 9 and step 10 checklists can run in the same session.
ARCHITECTURE.md and implementation-plan.md updates, deviations table,
status with measured test counts.

---

## Tests

- Pure first: layout arithmetic, model views, click mapping and paint
  snapshots run without a session and with a fixture font only (no system
  fonts in tests: `FontSystem` built from a `fontdb` holding the fixture).
- Compositor layer-shell and supervisor tests stay headless, like the
  Wayland and IPC tests.
- One end-to-end test runs the real `locus-bar` binary against a headless
  compositor in-process.
- Only the nested session (phase F) exercises winit and the real pointer.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container;
  `cargo xtask deps` passes with no new workspace edges; `cargo deny`
  run with the new dependencies (licences, no tokio).
- Every new `ConfigErrorKind` and `BarError` code produced by a test.
- Every widget, decoration and scratchpad status has a PNG snapshot at
  scale 1; workspaces also at scale 2.
- Exclusive zones change the wm area, and tiles never overlap the bar in
  any layout (test per layout).
- `FocusWindow` reachable from keys' code path, IPC, `locusctl` and the
  bar; pointer routing has no winit-specific logic (winit only converts
  events), so step 13 adds a source, not a policy.
- No `unsafe`, no tokio, no `set_var`; compositor still one thread, bar
  one thread (step 12 adds the zbus thread).
- An idle session with a bar writes nothing on IPC and commits no new
  bar buffers.
- ARCHITECTURE.md §9, §10, §12, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **Two sctk versions in the lockfile:** the old pair is pinned upstream
  (Smithay 0.7 → winit 0.30, latest stable 0.30.13 → sctk 0.19 →
  calloop 0.13), so it cannot be upgraded from here; calloop 0.13 is
  already a duplicate today. The bar takes sctk 0.21 anyway: no new
  calloop version, it stays on the same API generation as Smithay, and
  it will not need a port when Smithay moves winit. The old pair exists
  only with the `winit` feature (nested development backend), so a
  udev-only build (step 13) has a single sctk and calloop. `deny` warns,
  not fails; leave it and drop it when Smithay updates winit.
- **Layer frame callbacks:** `WlrLayerShellState`, `layer_map_for_output`
  and `LayerMap::non_exclusive_zone` exist in Smithay 0.7 (checked); layer
  surfaces still need their own frame callbacks and `send_configure`
  after `arrange` in `frame.rs`/the handler, or the bar never draws.
- **Output name timing:** Smithay 0.7 advertises `wl_output` v4 and sends
  `name` (checked); the bar must wait for sctk's `OutputInfo` to be
  complete before creating the surface, and handle a snapshot that does
  not yet list a new output (empty bar until the next `state`).
- **Click-to-focus vs scroll animation:** a click on a partially visible
  tile scrolls the track under the cursor; the button is delivered at the
  pre-scroll position. Acceptable (same as niri); note it in §9.
- **Area change churn:** a bar mapping changes the area once, which
  re-places every tile; make sure the initial-commit order (bar before or
  after the first window) does not animate tiles in from the wrong place.
- **Pixel determinism:** `tiny-skia` has SIMD paths per arch and `swash`
  hinting may differ between versions; pin both, run PNG snapshots on
  x86_64, and compare with a small per-channel tolerance if CI on aarch64
  disagrees.
- **Font loading cost:** `fontdb::load_system_fonts` scans every font
  directory at startup (100+ ms on large systems); measure, and load only
  the families in the stacks if it is noticeable on bar restarts.
- **Snapshot-per-burst cost:** a `state` reply per event burst is small
  today; measure while holding a resize key (step 10 risk) and switch to
  applying `track_changed` directly if replies lag.
- **Version skew in practice:** users who rebuild their config crate but
  not `locus-bar` hit `bar_incompatible`; the template README must say
  how to install the matching bar.
- **Pointer focus leakage:** routing pointer to layer surfaces only must
  not confuse clients that expect `leave` when the cursor moves onto a
  tile; send `leave` when the hit surface changes to none.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `BarHandoff::new(&ValidConfig)` | `BarHandoff::new(&ValidConfig, protocol)`; the compositor passes `locus_ipc::PROTOCOL_VERSION` | `locus-config` may not depend on `locus-ipc` (no new DAG edges). |
| Hand-off fields `locus, protocol, bar, workspaces, appearance` | Also `scratchpads: Vec<ScratchpadDef>` (`#[serde(default)]`) | Which pads are pinned to an output is config, not in the snapshot; the bar needs it for "per-output ones only where open". |
| `BarStyle` colours all `Color` | `accent` and `urgent` are `Option<Color>`, resolved by `BarStyle::accent/urgent(&Appearance)` | Defaults derived from the border colours stay derived when the user changes the border. |
| Decoration fill unspecified | `WidgetStyle.background`, else a 20 % wash of the widget's foreground; nothing behind `Decoration::None` without a background | The bar's `dim` colour is also the empty-workspace text colour and would hide it. |
| `InvalidBarStyle { field, value }` | Also `expected` (`"finite and >= 0"`, `"at least 1"`) | One code covers lengths and `max_chars`; the message says which rule broke. |
| Fonts: explicit fallback list per stack | First installed family of the stack; per-glyph fallback is cosmic-text's over all loaded fonts | cosmic-text's `Fallback` wants `&'static str` lists; the visible behaviour (a missing family falls back, warned once, none → `font`) is the same. |
| Tests with the fixture font only | Also `LOCUS_BAR_FONTS` (colon-separated files) replaces system fonts in the binary | Keeps the end-to-end test independent of the machine's fonts. |
| Layout: title truncates when space runs out | Then center widgets are hidden from the last, right ones from the first, left ones from the last | Needed for the "no overlap, inside the bar, any widths" proptest. |
| Widget `hit(view, cx, rect, point)` | `hit(view, cx, span, x)` and `scroll(view, cx, span, x, steps)` | The bar is one row and the minimap's hit area is the full height, so only `x` matters. |
| Implicit grab in `pointer.rs` | Smithay's default `ClickGrab`; `pointer.rs` re-checks the surface under the cursor after release and whenever anything drawn changed | Same behaviour without a second grab implementation; also covers "the surface under the cursor unmapping sends `leave`" and tiles scrolling under a still cursor. |
| Layer unmap by destroy | Also null-buffer commits unmap until the next initial commit | The protocol's unmap; the test covers both. |
| `FocusWindow` dialog: "focus the dialog" | The dialog and its ancestors are raised in map order, each with its own dialogs | Dialog order is draw and focus order; raising a subtree keeps owners before what they own (otherwise a raised owner hid its children). |
| Supervisor restart timer: calloop `Timer` on the compositor clock | Checked in the existing 1 s tick against the compositor clock | Same clock, no second timer; restart granularity is the 1 s tick. |
| `xtask deps`: bar not pure | Unchanged; the bar pulls `rustix` through sctk's shm, allowed for non-pure crates | — |
| `cargo deny` with the new dependencies | Not installed here; licences checked by hand from `cargo metadata` (all within the allowlist), no tokio. New duplicates: `skrifa`/`read-fonts`/`font-types` (swash vs cosmic-text), `calloop-wayland-source` 0.3/0.4, sctk 0.19/0.21 (the winit pair, as planned) | `deny` warns on duplicates, does not fail. `RUSTSEC-2026-0192` (`ttf-parser` unmaintained, via `fontdb` 0.23 ← cosmic-text) is ignored in `deny.toml` like smithay's `cgmath`: no release of either avoids it. |

## Status

Phases A–E done; phase F docs done; the nested-session checklist (run by
hand in a winit window) is pending. An automated stand-in, `locus-bar`'s
`tests/session.rs`, runs the real binary against a headless compositor on
real sockets: a bar maps on each of two outputs and the wm areas shrink by
28 px, a click on workspace 2 and back on 1 switches workspaces, a click
on the second minimap segment focuses that column, an idle session renders
no new frames, and dropping the compositor ends the bar with exit 0.

Natively: `cargo fmt --check`, clippy `-D warnings --workspace
--all-targets --all-features`, `cargo xtask deps` and `cargo xtask
template` are green; `cargo test --workspace` 526 passed, 0 failed with
default, `--all-features` and `--no-default-features`. In the dev
container (`make ci`): fmt, clippy, nextest (524 passed), doctests,
`cargo deny` (after ignoring `RUSTSEC-2026-0192`, see deviations;
duplicate warnings only) and the template check are green.

New tests: `locus-wm` `focus_window.rs` 6 (tile on another output's
inactive workspace, minimal scroll, dialog chains, hidden scratchpad,
no-ops, snapshot `track`) and `FocusWindow` in the invariants proptest;
`locus-core` 1 (snapshot without `track`); `locus-config` 5 (bar style
errors, decoration wire form, default bar snapshot, old-form bar, accent
fallback, hand-off round trip); `locusctl` `focus-window` spelling and bad
ids; `locus-render` 1 (shell levels around the scene); `locus-compositor`
`layer_shell.rs` 9, `pointer.rs` 8, `bar_supervisor.rs` 6; `locus-bar`
unit 1, `layout.rs` 7 (one proptest), `model.rs` 8, `paint.rs` 14 (11 PNG
snapshots), `ipc_provider.rs` 6, `session.rs` 1.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
