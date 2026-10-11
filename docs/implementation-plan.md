# Locus — Implementation Plan

Steps 0 (scaffolding), 1 (core), 2 (layout), 3 (rules), 4 (animation), 5 (wm track +
workspaces), 6 (wm overlays, scratchpads, outputs), 7 (config), 8 (compositor bring-up), 9 (render), 10 (IPC), 11 (bar engine) and 12 (bar system widgets) are done, 13 (udev backend) is implemented; the other member crates exist
but are empty. See the [architecture doc](ARCHITECTURE.md) and the design/research docs it
links. Steps below follow its build order
(section 17), split finer for individual detailing later. Each step gets its
own `docs/stepN-implementation-plan.md` before work starts.

## Step 0 — Scaffolding (done)
Cargo workspace root (`resolver = "3"`, `[workspace.package]`,
`[workspace.dependencies]`, `[workspace.lints]`), `rust-toolchain.toml`,
`deny.toml` (license allowlist, advisories, duplicates), empty member crates
wired per the dependency DAG, `xtask` (lint, deny, snapshot review), CI
skeleton (fmt, clippy, nextest, deny).

## Step 1 — Core (done)
`locus-core`: ID newtypes over `NonZero*`, `euclid` geometry with
`Logical`/`Physical` units + `Scale`, `WindowProps`/`WindowRole`,
`LayoutKind`, `ColumnWidth`, `ScratchpadName`, `Action` vocabulary,
`StateChange`, `Clock` trait + fake clock for tests.

## Step 2 — Layout (done)
`locus-layout`: `WorkspaceView` → `Arrangement` via enum-dispatched
`arrange` for Scroll (columns, gaps, hard-stop clamping, minimal scroll to
focused column), Stack (top window full area, rest hidden tiles), Grid
(`ceil(sqrt(n))` columns). `place_overlay`, `place_scratchpad`. `proptest`
invariants + `insta` ASCII-strip snapshots.

## Step 3 — Rules (done)
`locus-rules`: `Matcher`/`Pattern`/`RuleEffects`/`RuleExample`,
`RuleSet::compile` (regex + globset, loud errors naming the rule, rule
without positive example rejected, examples verified at compile),
required-app-id prefilter index, declaration-order `resolve`.

## Step 4 — Animation (done)
`locus-anim`: `Animation`, `Easing` enum (`Linear`, `EaseOutCubic`,
`CubicBezier`), retarget-from-current-rect, `AnimationConfig` with
disabled = duration 0, keyed `AnimationSet`. Tests driven by fake `Clock`,
`proptest` invariants, `insta` curve table.

## Step 5 — WM core: track + workspaces (done)
`locus-wm`: `State`, `Event`, `Effect`, `handle`. Single output, workspaces
with per-workspace layout/scroll/order/focus memory, track ops (focus
next/prev no-wrap, move column, resize/set width, close slides neighbours),
layout switch keeping order and focus, rule-driven placement on map.
Scenario tests + debug-build invariant check after every `handle`.

## Step 6 — WM core: overlays, scratchpads, outputs (done)
Dialog detection → overlay set via `place_overlay`; scratchpad lifecycle
(pending spawn, claim on map, toggle, global vs per-output, urgent);
multi-output pools, `FocusOutput`/`SendToOutput`, output hotplug
(migration to primary, nothing closed); `StateSnapshot` serialization.
Animation requests emitted as effects.

## Step 7 — Config (done)
`locus-config`: schema types (`serde::Deserialize` from day one), plain
builder API, `validate()` → `ValidConfig` (duplicate bindings, undefined
scratchpads, rule examples), `xkeysym` keys + `bitflags` modifiers.
`locus::default_config()`, `config-template/` crate with
`config_is_valid` test.

## Step 8 — Compositor bring-up (winit) (done)
`locus-compositor` with `winit` feature: calloop loop, `LocusState`,
`windows.rs` id map, `compositor`/`xdg_shell`/`seat`/`output` handlers →
`wm::Event`, `bindings.rs` keymap, `input.rs` keyboard → `Action`,
`effects.rs` executor (configure, focus, spawn, close). Plain solid rects
first, then real client surfaces. `locus` composition root + `run(config)`.
Integration tests with in-process `wayland-client` test clients.

## Step 9 — Render (done; manual client checklist pending)
Borders take space in `wm` (`WmConfig::border_width`, `Scene` items with
frame + content). `locus-render`: pure `Planner` (layers: surfaces or
solids, borders, scrim below the lowest dialog, ghosts of windows sliding
out) and, behind `gles`, `RenderCache` with the embedded border and
rounded-clip shaders (named failures, code `shader`), `Border`,
`RoundedClip`, solids with stable ids so `OutputDamageTracker` redraws
only what changed. `frame.rs` feeds the compositor's `AnimationSet`;
winit renders on redraw requests while anything moves. See
[step9-implementation-plan.md](step9-implementation-plan.md) for status.

## Step 10 — IPC + locusctl (done; nested-session checklist pending)
`locus-ipc`: `Request`/`Event`/`Envelope`/`IpcError` + `ErrorCode`,
newline-JSON `Codec`, client, `insta` schema snapshots, codec round-trip
proptest. `ipc_server.rs` calloop source at
`$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock` (`0700`), subscriptions fed
from `Effect::Broadcast`. `locusctl` (`clap`): `action`, `subscribe`,
`debug state`. See
[step10-implementation-plan.md](step10-implementation-plan.md) for status.

## Step 11 — Bar engine + navigator widgets (done; nested-session checklist pending)
`locus-bar` process: hand-off JSON on stdin, layer-shell transport per
output, engine (layout groups, `tiny-skia` decorations, `cosmic-text` font
stacks), `locus_ipc` provider, workspaces widget with minimap +
scratchpad zone, layout and title widgets, click → `Action` over IPC.
Compositor: `zwlr_layer_shell_v1` with exclusive zones shrinking the wm
area, layer items in the plan, backend-independent `pointer.rs`
(click-to-focus, implicit grab), `bar_supervisor.rs` spawn/restart with
backoff. `Action::FocusWindow`. PNG paint snapshots. See
[step11-implementation-plan.md](step11-implementation-plan.md) for status.

## Step 12 — Bar system widgets (done; nested-session checklist pending)
Providers as calloop sources: sysfs (battery), PipeWire (volume), `zbus`
on dedicated thread (SNI tray, MPRIS, NetworkManager), script
(line-per-update stdout). Widgets: clock, battery, volume, network, tray,
mpris, `custom_script`, `ipc_text`. IPC `set_bar_text`/`bar_texts`,
`locusctl bar-text`. See
[step12-implementation-plan.md](step12-implementation-plan.md) for status.

## Step 13 — udev backend (implemented; hardware checklist pending)
`udev` feature: DRM/KMS, libseat session, libinput (feeding step 11's
`PointerInput`), cursor rendering and client cursor images, pointer
motion across outputs, output hotplug into `OutputAdded/Removed/Changed`,
multi-GPU basics, per-connector output config and libinput settings,
`linux_dmabuf` (moved from step 14: Mesa GL clients need it). See
[step13-implementation-plan.md](step13-implementation-plan.md).

## Step 14 — Daily-driver protocols (implemented; hardware checklist pending)
Layer-shell keyboard interactivity and popups for third-party clients
(and for the bar: tray context menus over `com.canonical.dbusmenu`), `data_device`, `xdg_decoration`,
`xdg_activation` (→ urgent), `fractional_scale`, `viewporter`,
`presentation`, per-surface dmabuf scanout feedback, `session_lock`, `idle_inhibit`, screencopy +
portal support; also `primary_selection`, data control, `idle_notify`, output power,
`relative_pointer`/`pointer_constraints` (moved from step 13). See
[step14-implementation-plan.md](step14-implementation-plan.md). For step 15
Locus now advertises what `xwayland-satellite` uses from its host:
`wp_viewporter`, `zwp_linux_dmabuf_v1`, `zwp_primary_selection_v1`,
`zwp_relative_pointer_v1`, `zwp_pointer_constraints_v1`,
`xdg_activation_v1`, `wp_fractional_scale_v1`, `zxdg_output_manager_v1`;
running satellite once on hardware (step 14 phase I) confirms the list.

## Step 15 — XWayland (implemented; nested and hardware checklist pending)
`xwayland` feature launching `xwayland-satellite` as a supervised child,
`DISPLAY` exported to spawned processes. No X11 code in Locus: satellite
presents X11 windows as ordinary `xdg_toplevel`s, so they go through the
normal rules and dialog detection. Verify satellite's required protocols
against step 14. Risks to check with real X11 apps: parent and size hints
reaching Locus (dialog detection depends on them), X11↔Wayland
drag-and-drop limits, blurry or mis-sized X11 apps under fractional scale,
popup/menu/tray placement.
Locus owns the X display (lock + sockets) and starts satellite on the
first X client. See
[step15-implementation-plan.md](step15-implementation-plan.md) for
status.

## Step 16 — Hardening (implemented; manual checklists and tag pending)
Recorded event-log replay as regression suite, performance pass (frame
time, damage coverage, rule prefilter under large rule sets), crash
isolation checks (bar kill/restart, misbehaving clients), packaging
(session file, `.desktop` entry), release of tagged `locus` for the
template crate's git dependency. Implemented: `LOCUS_RECORD` event logs
with `cargo xtask replay` and a replay suite of recorded seed logs,
`divan` benches and a title-regex prefilter, frame statistics
(`locusctl debug frames`) and damage tests, the crash-isolation suite
with a non-blocking bar hand-off, the session entry, `locus-session` and
`cargo xtask install`, `CHANGELOG.md`, `cargo xtask release-check` and the
tag workflow. `v0.1.0` tagged 2026-10-11 (with change 001). Pending:
the combined manual run of steps 9–15's checklists and a display manager
starting the session, which step 16 meant to run before the tag. See [step16-implementation-plan.md](step16-implementation-plan.md).

## Change requests
Work after step 16 follows the same discipline. Every change request gets
a plan before any code is written:

1. Take the next free number `NNN` (zero-padded, three digits) and write
   `docs/changes/NNN-<slug>-implementation-plan.md` in the step-plan
   format: scope recap, sources of truth, decisions table, files created /
   modified, phases, tests, definition of done, open risks, and a status
   section with measured actuals and an explicit deferral table.
2. Add a row to the table below with status `planned`.
3. Implement against the plan. Departures go into the plan's
   `Deviations` section, not silently into code.
4. When done, fill the status section, update the row, and update
   [ARCHITECTURE.md](ARCHITECTURE.md) and `CHANGELOG.md` where the change
   touches them.

Exempt: config-only changes, ones that edit configuration values alone
(`config-template/` settings, `*.toml` tool configs, CI or docker settings)
and touch no Rust code in `crates/`, `xtask/` or the `locus-config` schema.
A change that starts as config-only and turns out to need code gets a plan
at that point, before the code.

| # | Change | Plan | Status |
| --- | --- | --- | --- |
| 001 | First-party wallpaper tool: `locus-wallpaper` client with per-workspace images | [001-wallpaper](changes/001-wallpaper-implementation-plan.md) | released in `v0.1.0`; manual checks pending |

## Dependency notes
Steps 1-7 are pure crates: build and test without GPU, seat or Wayland
session, each standing alone before the next per the DAG. Steps 2, 3 and 4
only need step 1 and can run in parallel; step 5 needs all three. Step 10's
`locus-ipc` schema crate only depends on `locus-core`, so it can start after
step 1; its server half needs step 8. Step 11's engine and widget painting
can be built against fake provider data once step 7 fixes the bar config
schema; the live transport needs steps 8 and 10. Steps 13-15 need step 9's
render path. Deferred items (runtime config reload, `wgpu`, sticky windows,
overview, drag-and-drop) stay in the architecture doc's section 16, not
here.
