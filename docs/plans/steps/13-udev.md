# Step 13 Implementation Plan — udev backend

Detailed plan for running Locus on real hardware from a TTY, per
[roadmap.md](../../roadmap.md). Builds on
[step 12](12-bar-widgets.md) (its deviations table is the
baseline). Background: [README.md](../../architecture/README.md) sections 8
(config schema, validation), 9 (backends, pointer, frames, "one thread, no
locks"), 10 (`gles` elements, damage), 13 (error codes) and 14 (testing:
headless first, hardware by hand).

## Scope recap

Today Locus runs only nested (`winit`) or without a GPU (`headless`).
`Backend::output_removed`, `OutputEntry::global` and `remove_output` are
reachable only from tests, `PointerInput` is fed only by winit, cursor
images are ignored, and every output is a fake 60 Hz `Locus` mode. Step 13
makes Locus a session of its own:

- **Config** (`locus-config`): per-connector output settings (mode, scale,
  position, off) and libinput device settings (tap, natural scroll, accel),
  validated like everything else.
- **Render sharing** (`locus-render`, `locus-compositor`): the `gles`
  elements and winit's layer → element walk become renderer-generic, so
  winit (`GlesRenderer`) and udev (`MultiRenderer` over GBM/GLES) draw
  through one code path.
- **Cursor** (`locus-compositor`): `SeatHandler::cursor_image`,
  `wp_cursor_shape_v1`, xcursor theme loading with a built-in fallback,
  the cursor drawn last on the output under it (and in winit, with the
  host cursor hidden, so it is checkable nested).
- **Pointer across outputs**: relative motion moves the global cursor,
  clamped to the union of output rects, so it crosses edges where outputs
  touch.
- **udev backend** (feature `udev`): libseat session (VT switch, pause and
  resume), udev GPU discovery and hotplug, DRM/KMS via Smithay's
  `DrmOutputManager`/`DrmCompositor`, vblank-paced frames, connectors →
  `OutputAdded/Changed/Removed`, libinput → `key`/`PointerInput`,
  `linux_dmabuf` with feedback from the primary GPU, multi-GPU basics
  (render on the primary, copy to outputs of secondary GPUs).
- **Wiring** (`locus`): `BackendChoice::Udev`, backend picked from
  `LOCUS_BACKEND` or the environment.

Out of scope: touch screens, tablets and gestures (libinput events logged
and dropped), lid switch handling, DPMS/idle blanking (step 14 with
`idle_inhibit`), VRR, gamma/night light, direct scanout tuning beyond what
`DrmCompositor` does by itself, `relative_pointer`/`pointer_constraints`
(games; step 14), output management protocols (`wlr-output-management`),
runtime output changes from IPC, render-node selection per client,
session files and packaging (step 16).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Feature | `locus-compositor` feature `udev = ["smithay/backend_drm", "smithay/backend_gbm", "smithay/backend_egl", "smithay/backend_libinput", "smithay/backend_udev", "smithay/backend_session_libseat", "smithay/renderer_gl", "smithay/renderer_multi", "locus-render/gles"]`; `locus` feature `udev = ["locus-compositor/udev"]`, default features become `["winit", "udev"]` in `locus` only. | §9 names `udev` the production feature; the compositor crate keeps `winit` as its only default so its tests stay cheap. |
| Backend choice | `BackendChoice::Udev` (no spec: outputs come from hardware). `locus::run`: `LOCUS_BACKEND=winit\|udev\|headless` wins; else `udev` when neither `WAYLAND_DISPLAY` nor `DISPLAY` is set, else `winit`; a feature that is off falls back to the next with an `info!`. Socket, IPC and bar as winit (`Auto`). | Starting from a TTY "just works", starting inside a session stays nested, and the env var overrides both. |
| Session | `LibSeatSession::new()`; its notifier is a calloop source. `PauseSession` → `DrmOutputManager::pause` on every device, libinput `suspend`, drop held keys and repeat timers, cursor grab released. `ActivateSession` → libinput `resume`, `activate(false)` + `reset_buffers` per device, rescan connectors (monitors may have changed while away), `schedule_all_frames`. No session → `CompositorError::Session` (code `session`), message says to run from a TTY with seatd or logind. | Smithay's documented pattern; rescanning on resume covers docks changed on another VT. |
| VT switch | `input.rs` checks the pressed key's keysym for `XF86Switch_VT_1..=12` before binding lookup; on udev it calls `session.change_vt(n)` and intercepts the key; elsewhere it forwards. Not an `Action`. | xkb already maps `Ctrl+Alt+Fn` to these keysyms; an `Action` would add wire forms and config bindings for something no user rebinds. |
| GPUs | `udev::primary_gpu(seat)` (override `LOCUS_DRM_DEVICE=/dev/dri/cardN`), else the first of `all_gpus`. Every GPU becomes a `Device { drm: DrmOutputManager, gbm, render_node, surfaces: HashMap<crtc, OutputSurface> }`. Rendering: `GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>`, renderer for an output = `gpus.renderer(primary, device_node)` (copy when the output's GPU is not the primary). A secondary GPU removed → its outputs removed; the primary removed → `error!` and quit (code `backend`). | "Multi-GPU basics": hybrid laptops show external outputs on the dGPU with rendering on the iGPU, the common case; anything smarter is later. |
| DRM outputs | `DrmOutputManager` with `DrmCompositor` per CRTC (primary + cursor planes, overlay planes as Smithay decides), formats `Argb8888/Xrgb8888`. CRTC assignment: first free CRTC the connector's encoders allow, in connector order. Connector names `<type>-<id>` as the kernel spells them (`eDP-1`, `DP-2`, `HDMI-A-1`), so rule and config output names are stable across boots. | Smithay's highest-level DRM API already does damage-aware plane assignment and atomic commits; we only pick CRTCs and modes. |
| Mode, scale, position | Pure `outputs.rs`: `pick_mode(modes, config) -> Mode` (configured exact match, else configured size at its highest refresh, else the connector's preferred mode, else the largest × highest refresh; a configured mode not offered → `warn!` naming offered modes); `arrange(connected, configs) -> Vec<(name, position)>` (configured positions kept; others placed left to right after the rightmost configured edge, top-aligned, in connector order); scale = configured, else 1.0. `enabled: false` keeps the connector off. | Pure and table-tested; no DPI guessing (a wrong guess is worse than a known default; revisit with `fractional_scale` in step 14). |
| Output identity | `OutputSpec` gains `physical: Physical { make, model, serial, size_mm, refresh_mhz }` (headless and winit keep today's values, refresh real for udev); `configure_output` uses it. Make/model/serial come from EDID via `libdisplay-info` (`di_info`), "Unknown" when unreadable. | `wl_output`/`xdg_output` descriptions clients show; serial lets a later step match outputs by monitor instead of port. |
| Frame pacing | `schedule_frame(id)` on udev: idle output → `true` (render at the end of this turn); flip pending → remember `redraw` and return `false`. `DrmEvent::VBlank(crtc)` → `frame_submitted`, then `frames_ready(id)` if `redraw` (new per-output form of today's `frames_ready`). Frame callbacks keep going out after a successful render (presentation-time feedback is step 14). An empty frame (no damage) queues nothing and leaves the output idle. | §9 "udev uses vblank"; one frame in flight per output, idle session renders nothing, exactly as winit's redraw pacing. |
| Render sharing | `locus-render` `gles` elements (`Border`, `RoundedClip`, solids via `RenderCache`) implement `RenderElement<R>` for any `R: Renderer + AsMut<GlesRenderer>` whose `Frame: AsMut<GlesFrame>` (covers `GlesRenderer` and `MultiRenderer`); `RoundedClip` becomes generic over its inner `WaylandSurfaceRenderElement<R>`. `RenderCache` compiles its programs per GLES context (`RenderCache::new` takes `&mut GlesRenderer`; udev builds it on the primary renderer). winit's layer walk moves to `backend/elements.rs` as `fn elements<R>(renderer, cache, frame, rect, scale) -> Vec<OutputElement<R>>`, used by both backends. | One walk keeps popups, clips and borders identical nested and on hardware; the visible behaviour cannot drift between backends. |
| Cursor image | `SeatHandler::cursor_image` stores `CursorImageStatus` in `LocusState`. Named images: `cursor.rs` loads `XCURSOR_THEME` (default `default`) at `XCURSOR_SIZE` (default 24) × output scale with the `xcursor` crate, caches frames per (name, size), animates multi-frame cursors by delay; unknown names fall back to `default`, a missing theme to a built-in 24 px arrow (embedded RGBA). `Surface` status → the client surface drawn at cursor − hotspot. `Hidden` → nothing. Pointer leaving all client surfaces (layer gaps, background) resets to `default`. The compositor exports `XCURSOR_THEME`/`XCURSOR_SIZE` to spawned children only when the user set them (no `set_var`). | §9 "cursor images ignored until step 13". |
| Cursor shape | `wp_cursor_shape_manager_v1` global (Smithay `cursor_shape`), shapes mapped to xcursor names through Smithay's `CursorIcon`. | sctk clients (our bar included) and GTK 4/Qt 6 use it instead of shipping themes; cheap with the loader above. |
| Cursor drawing | The cursor is not a `locus-render` `Layer` (it is per-pointer, not per-scene): each backend appends it as the top element on the output containing the cursor; udev's `DrmCompositor` puts it on the cursor plane when it fits. winit hides the host cursor (`window.set_cursor_visible(false)`) and draws ours. Moving the cursor schedules a frame only on the outputs it was and is on. | Keeps the planner pure and scene-only; hardware cursor plane avoids full repaints on motion. |
| Pointer motion | `PointerInput::Relative { dx, dy, dx_unaccel, dy_unaccel }` (unaccelerated kept for step 14's `relative_pointer`). Pure `pointer::clamp(outputs: &[Rect], from, to) -> Point`: if `to` is inside some output it is the answer; else the point is clamped into the output containing `from`, so the cursor slides along edges and crosses only where outputs touch. First motion with no cursor starts at the focused output's centre. Absolute libinput motion (rare: VMs) maps onto the union bounding box. | Matches every tiling compositor's behaviour; pure function tested by table and proptest (result always inside some output). |
| libinput | `Libinput::new_with_udev(LibinputSessionInterface::from(session))`, `udev_assign_seat(session.seat())`, `LibinputInputBackend` as calloop source. Keyboard → `state.key` (same filter as winit); pointer motion/absolute/button/axis → `PointerInput` (axis: `v120` for wheels, continuous for finger with `source` kept). `DeviceAdded` applies `InputConfig` by device capabilities. Other events: `trace!` and drop. | One source, the same entry points as winit, so bindings and click-to-focus are already tested. |
| Input config | `locus-config` `InputConfig { touchpad: TouchpadConfig { tap: true, natural_scroll: true, disable_while_typing: true, accel_speed: 0.0, accel_profile: Adaptive, middle_emulation: false, click_method: ClickFinger }, mouse: MouseConfig { natural_scroll: false, accel_speed: 0.0, accel_profile: Adaptive } }`, `#[serde(default)]`. Applied best-effort: a setting the device rejects is `debug!`ed. | Tap and natural scroll are the first things a laptop user asks for; values map 1:1 to libinput calls. |
| Output config | `locus-config` `OutputConfig { name: OutputName, enabled: bool = true, mode: Option<ModeConfig { width, height, refresh_mhz: Option<u32> }>, scale: Option<f64>, position: Option<(i32, i32)> }`; builder `Config::builder().output(Output::new("eDP-1").scale(1.5).position(0, 0))`. Applied to headless/winit outputs too where it makes sense (scale, position), so nested checks it. | Daily-driver HiDPI and multi-monitor layout need it; config-as-code like everything else, runtime changes stay out. |
| Validation | New `ConfigErrorKind::InvalidOutput { output, field, value, expected }` (code `output`): duplicate names, scale not finite or outside `0.25..=8` or not a multiple of 1/120 (rounded value suggested), mode with zero size, `refresh_mhz == 0`, two configured outputs at the same position. Accel speed outside `-1..=1` → `InvalidInput` (code `input`). Unknown connector names are fine (not plugged in). | §8 loud errors at load; hardware facts (offered modes) are only known at runtime and only warn. |
| `linux_dmabuf` | Moved here from step 14: `DmabufState` with default feedback from the primary GPU's render node and formats from its renderer; udev imports through `MultiRenderer`; winit advertises its EGL formats too. Per-surface scanout feedback stays in step 14. | Without dmabuf (or `wl_drm`) Mesa EGL and Vulkan clients cannot start, so a TTY session could not run a browser or a terminal using GL; the GPU state lives here anyway. |
| Errors | New code `session` (`CompositorError::Session(String)`). No GPU / no render node / DRM init failures → `backend` with `backend: "udev"` and the device path. A failed `render_frame`/`queue_frame` → `renderer` naming the connector (logged, the next frame retries). | Same split as winit; only seat access is new enough to need its own code. |
| Dependencies | Through Smithay features: `drm`, `gbm`, `input`, `udev`, `libseat` (all MIT). Workspace: `xcursor = "0.3"` (MIT, already in the lock via `wayland-cursor`), `libdisplay-info = "0.2"` (MIT; system `libdisplay-info`, in the dev container). Only `locus-compositor` uses them. | `xtask deps` forbids `smithay` in pure crates only; `cargo deny` allowlist covers MIT. |
| Testing split | Pure: `outputs.rs` (mode pick, arrange), `pointer::clamp`, VT keysym detection, cursor theme fallback and frame selection, config validation. Headless: relative motion across outputs, cursor status and shape per surface (headless records the cursor in its frame), dmabuf global advertised with no GPU disabled. Hardware: by hand (phase G). | No DRM, seat or input devices in CI; everything above the device boundary is ordinary state. |

## Files created / modified

```
Cargo.toml                          xcursor, libdisplay-info in [workspace.dependencies]
crates/locus-config/
  src/output.rs                     OutputConfig, ModeConfig (serde default)
  src/input.rs                      InputConfig, TouchpadConfig, MouseConfig, AccelProfile, ClickMethod
  src/builder.rs                    .output(..), .input(..)
  src/config.rs                     Config.outputs, Config.input; ShellConfig carries both
  src/validate.rs                   output and input checks
  src/error.rs                      InvalidOutput (`output`), InvalidInput (`input`)
  tests/…                           one test per rule, wire snapshot, old configs still parse
crates/locus-render/
  src/gles/{border,clip,mod}.rs     RenderElement<R> for R: AsMut<GlesRenderer>; RoundedClip<R>
  tests/…                           compile-time check both renderers satisfy the bounds
crates/locus-compositor/
  Cargo.toml                        feature udev; xcursor, libdisplay-info (optional, udev)
  src/lib.rs                        BackendChoice::Udev; OutputSpec.physical; output config applied
  src/error.rs                      Session (`session`)
  src/state.rs                      cursor status, per-output frames_ready, output config lookup
  src/outputs.rs                    pick_mode, arrange (pure)
  src/cursor.rs                     xcursor loading, cache, fallback arrow, animation
  src/pointer.rs                    PointerInput::Relative, clamp, cursor-only redraw scheduling
  src/input.rs                      XF86Switch_VT_n interception (udev only)
  src/handlers/seat.rs              cursor_image
  src/handlers/cursor_shape.rs      wp_cursor_shape_v1
  src/handlers/dmabuf.rs            linux_dmabuf import through the backend's renderer
  src/backend/mod.rs                Udev variant; dead_code allows on output_removed removed
  src/backend/elements.rs           shared layer → element walk + cursor element (from winit.rs)
  src/backend/winit.rs              uses elements.rs; host cursor hidden; dmabuf formats
  src/backend/headless.rs           records the cursor (image name or surface, position)
  src/backend/udev/mod.rs           Udev backend: session, udev source, GpuManager, render, pacing
  src/backend/udev/device.rs        Device add/change/remove, connector scan, CRTC pick
  src/backend/udev/input.rs         libinput source → key / PointerInput, InputConfig apply
  src/backend/udev/edid.rs          libdisplay-info → Physical
  assets/cursor-default.rgba        built-in fallback arrow (24×24)
  tests/outputs_pure.rs             pick_mode and arrange tables
  tests/pointer.rs                  relative motion, edge crossing, clamp proptest
  tests/cursor.rs                   cursor_image, cursor_shape, fallback, leave → default
  tests/dmabuf.rs                   global present, feedback sent (headless: no formats)
crates/locus/
  Cargo.toml                        feature udev (default)
  src/lib.rs                        backend selection from LOCUS_BACKEND / environment
  tests/…                           backend selection table (pure helper)
config-template/src/main.rs         output and input examples
xtask/src/main.rs                   run-nested unchanged; lint/test already --all-features
```

Modified docs: `ARCHITECTURE.md` §8 (outputs, input), §9 (udev backend,
session, pacing, cursor, pointer clamp, dmabuf, `udev.rs` → `udev/`), §10
(renderer-generic elements), §13 (`session`, `output`, `input`), §14
(udev split: pure + headless, hardware by hand); `implementation-plan.md`
(step 13 status; `dmabuf` moved from step 14 to 13).

---

## Phase A — Config and pure helpers

`OutputConfig`, `InputConfig`, builder methods, validation, error kinds;
`outputs.rs` (`pick_mode`, `arrange`), `pointer::clamp`, VT keysym check;
`OutputSpec.physical`. Tests: one per `output`/`input` rule (duplicate
name, scale 0 / NaN / 9 / 1.3 → suggests 1.3083…, zero mode, zero
refresh, same position twice, accel 1.5); default config and template
still validate; step 12 configs without the new fields parse; wire
snapshot updated; `pick_mode` table (exact, size-only → highest refresh,
missing → preferred + warning, no preferred → largest, empty list → none);
`arrange` table (none configured → left to right; one configured at
`1920,0` → others after it; scaled output width uses logical size;
disabled skipped); `clamp` table (inside, across a shared edge, into a gap
→ slides along the edge, past the outer edge, diagonal corner) and
proptest (result always inside some rect for any rect set with ≥ 1 rect).

## Phase B — Renderer-generic elements

`locus-render` bounds generalised, `RoundedClip<R>`, `backend/elements.rs`
extracted from winit with no behaviour change. Tests: existing plan and
cache tests unchanged; a compile-only test instantiating the elements for
`GlesRenderer` and (with `udev`) `MultiRenderer<GbmGlesBackend<…>>`;
nested manual check that borders, clips, popups, bar and scrim look as
before (`cargo xtask run-nested`).

## Phase C — Cursor

`cursor_image`, `cursor_shape`, `cursor.rs`, cursor element in
`elements.rs`, winit hides the host cursor, headless records the cursor.
Tests (headless): a client `set_cursor` with a surface → recorded as that
surface at position − hotspot; `Hidden` (null surface) → none; a
`cursor_shape` client setting `text` → named `text`; moving onto the
background → `default`; a stale serial is ignored. Unit: unknown name →
`default`, no theme dir → built-in arrow, size × scale 2 picks the 48 px
frames, animated cursor frame at t.

## Phase D — Pointer across outputs

`PointerInput::Relative`, first-motion start point, redraw only of the
outputs the cursor left and entered. Tests (headless, two outputs side by
side and one offset vertically): motion crosses from `left` to `right`
and `enter` goes to the window under it; motion into the gap slides along
the edge; motion past the outer edge stops; button after crossing focuses
the window on the second output (`FocusOutput` implied by
`FocusWindow`); removing the output under the cursor moves the cursor
into the primary output.

## Phase E — udev backend

`backend/udev/`: session and notifier, udev monitor (`UdevBackend`),
device add/change/remove, `GpuManager`, connector scan with
`pick_mode`/`arrange`/EDID, CRTC assignment, `DrmCompositor` render via
`elements.rs`, vblank pacing, pause/resume, libinput source with
`InputConfig`, VT switch, `linux_dmabuf` feedback. Tests: compile and
clippy with `--features udev` (dev container and native); the pure parts
from phase A; a headless test that the frame pacing state machine
(`Idle → Pending → (VBlank) → Idle/Render`) behaves, extracted as a pure
`Pacing` type (schedule while idle → render now; schedule while pending →
deferred; vblank with deferred → render; vblank without → idle; pause →
dropped, resume → render).

## Phase F — Wiring

`BackendChoice::Udev`, `locus` features and selection, output config
applied to every backend, dead-code allows from step 8/11 removed
(`output_removed`, `OutputEntry::global`, `remove_output`,
`PointerInput`'s), config template examples. Tests: backend selection
table (env var × `WAYLAND_DISPLAY`/`DISPLAY` × features), headless output
config applied (scale and position of a named headless output), `locus`
builds with `--no-default-features --features udev` and with only
`winit`.

## Phase G — Manual check on hardware and docs

From a TTY (`seatd` or logind): Locus starts on a laptop panel at the
preferred mode; the bar, an shm client (`foot`) and dmabuf clients
(`alacritty` or `kitty`, `firefox`) open;
the cursor is the theme's arrow, turns into a text beam over the terminal
and a hand over links; `Ctrl+Alt+F2` switches to another VT and back with
everything redrawn and keys working; plugging an external monitor adds it
to the right of the panel with workspaces per the step 6 rules, unplugging
migrates its windows without closing any; the cursor crosses between
outputs only where they touch; the configured scale 1.5 on the panel is
honoured; touchpad tap and natural scroll work; on a hybrid-GPU laptop an
output on the dGPU shows content rendered on the iGPU; an idle session
renders no frames (`RUST_LOG=locus=trace` shows none); `pkill locus-bar`
brings the bar back. Steps 9–12 checklists on the same session.
ARCHITECTURE.md and implementation-plan.md updates, deviations, status
with measured test counts.

---

## Tests

- Pure first: mode pick, arrangement, clamping, pacing state machine,
  cursor loading, config validation run without a GPU or seat.
- Headless covers everything above the device boundary: cursor images,
  cursor shape, multi-output pointer motion, output config.
- Hardware paths (DRM, libseat, libinput, EDID, multi-GPU) are checked by
  hand; CI only builds and lints them.

## Definition of done

- `cargo xtask ci` green natively (without `pipewire`, as step 12) and
  `make ci` in the dev container with `--all-features`; `cargo xtask deps`
  passes; `cargo deny` with the new crates.
- `locus` starts from a TTY with no environment variables and the default
  config, and quits cleanly with the `Quit` binding, leaving the VT usable.
- No `step 13` dead-code allows left in the compositor.
- winit and udev draw through the same `elements.rs` walk.
- Every new `ConfigErrorKind` rule produced by a test.
- No `unsafe`, no extra threads in the compositor, no `set_var`.
- An idle session submits no DRM frames.
- ARCHITECTURE.md §8, §9, §10, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **Generic `gles` elements:** confirm `MultiRenderer`'s frame gives
  `AsMut<GlesFrame>` so `override_default_tex_program` (rounded clip) and
  pixel shaders work through it, as anvil does. If `GlesRenderer` itself
  lacks the `AsMut<GlesRenderer>` impl, add a small local trait
  implemented for both instead of the std bound.
- **`RenderCache` per context:** programs belong to one EGL context; with
  a secondary GPU the copy path must not try to use primary programs on
  the target renderer. Keep all drawing on the primary renderer only.
- **`libseat` without seatd/logind:** the error must say what to start;
  test once on a machine with neither.
- **Mode/CRTC pick on hybrid laptops:** some connectors share CRTCs;
  greedy assignment may leave a later monitor dark. Log a clear `warn!`
  and record; a matching-based assignment is later.
- **EDID crate:** `libdisplay-info` 0.2 needs the system library ≥ 0.2;
  if the bindings or the Arch/Debian versions disagree, fall back to the
  kernel's connector `EDID` blob parsed for make/model only (manufacturer
  PNP id + product name descriptor) and record it.
- **Frame callbacks on vblank:** sending them right after `queue_frame`
  (as today after render) can make clients render one frame ahead; if
  `weston-simple-egl` or Firefox stutter, move callbacks to the vblank
  handler.
- **Cursor plane:** some drivers reject the cursor plane at odd sizes;
  `DrmCompositor` falls back to compositing, which costs a repaint per
  motion. Watch CPU while moving the mouse over a static scene.
- **Session pause during a frame:** a flip pending when the session
  pauses never gets its vblank; resume must reset the pacing state, not
  wait for it.
- **Primary GPU removal** (eGPU unplug) quits the session; acceptable for
  basics, note in §9.
- **`dmabuf` on winit:** the host may not share formats usable by our
  context; if imports fail, advertise dmabuf only on udev and record it.
- **Wrong backend auto-pick:** a TTY session with `DISPLAY` left over in
  the environment (e.g. from a login shell profile) would try winit and
  fail; the winit error should mention `LOCUS_BACKEND=udev`.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `libdisplay-info = "0.2"` | `libdisplay-info = "0.3"` (crate), `auto` system-version detection | The 0.3 crate builds against system 0.2 (Debian trixie, dev container) and 0.3 (Arch); no fallback parser needed. |
| `RenderElement<R>` for `R: Renderer + AsMut<GlesRenderer>` with `Frame: AsMut<GlesFrame>` | Local trait `locus_render::gles::GlesBacked` (frame → `GlesFrame`, `GlesError` → `R::Error`) for `GlesRenderer` and, feature `multi`, `GbmMultiRenderer` | `GlesRenderer` has no `AsMut<GlesRenderer>`, and `MultiRenderer`'s error needs an explicit conversion; the risk section's fallback. |
| One `RenderCache` built on the primary renderer | One per output via `RenderCache::fresh()` (shaders shared) | `sweep()` after each output's frame would drop the other outputs' elements, re-creating their ids and damaging everything every frame. |
| `RoundedClip<R>` bounded `R: GlesBacked + ImportAll` | Struct bounded only by `Renderer`, impls by `GlesBacked + ImportAll` | `render_elements!` declares the enum with `R: Renderer` only. |
| `locus-render` smithay features `renderer_gl` | `renderer_gl` + `wayland_frontend` | The clip wraps `WaylandSurfaceRenderElement`; the crate only built through feature unification before. |
| `winit` feature without DRM | `winit` also enables `smithay/backend_drm` | `EGLDevice::try_get_render_node` (dmabuf feedback main device) is behind it; pure-Rust, no system library. |
| `OutputSpec.physical { make, model, serial, size_mm, refresh_mhz }` | Plus `pixels: Option<(i32, i32)>` | The `wl_output` mode (and so `DrmCompositor`'s mode source) must be the DRM mode exactly, not logical size × scale rounded. |
| `tests/outputs_pure.rs`, `tests/pointer.rs` for pure helpers; `tests/...` selection table in `locus` | Unit tests in `outputs.rs`, `pointer.rs` (+ proptest), `pacing.rs`, `cursor.rs`, `input.rs`, `locus/src/backend.rs`; headless multi-output motion in `tests/pointer_outputs.rs` | The helpers are crate-private; exposing them only for tests would widen the public API. |
| `assets/cursor-default.rgba` | The arrow is ASCII art in `cursor.rs`, rasterised at the output's integer scale | Reviewable in a diff, scales without blur, no binary asset. |
| `PointerInput::Relative` only | Also `PointerInput::Normalized { x, y }` | libinput absolute motion (VMs, tablets in absolute mode) maps onto the outputs' bounding box. |
| Scale 1.3 suggests 1.3083… | 1.3 is 156/120, valid; the test uses 1.31 → 1.3083… | Plan arithmetic slip. |
| `Physical.serial` used to match outputs | Stored and logged only | Smithay 0.7's `PhysicalProperties` has no serial; matching by monitor is a later step, as planned. |
| Arrangement "in connector order" | Device order (udev's), then connector index; a hot-plugged output is placed with the others first, then everything re-arranged (moved outputs get `OutputChanged`) | Same result at startup; on hotplug the new output's place is final in the common case (appended). |
| Cursor anchored at its hotspot | Same; headless records `Named { name, at: hotspot }` and `Surface { id, at: top-left }` in global coordinates | Test hook shape. |
| Native `cargo xtask ci` green | Lint stage (fmt, clippy `--all-features -D warnings`, deps DAG) green in the dev container; native tests excluding `locus-bar` green; container test run blocked by a full disk | Native `locus-bar` needs libclang for `libspa-sys` bindgen (as step 12); see status. |

## Status

Implemented (phases A–F), phase G (hardware) pending.

- Phase A: `OutputConfig`/`ModeConfig`/`Output` builder, `InputConfig`,
  `InvalidOutput` (`output`), `InvalidInput` (`input`), validation steps
  10–11, wire snapshot updated; pure `pick_mode`, `arrange`,
  `logical_size`, `configured`, `clamp`, `vt_switch`.
- Phase B: `GlesBacked`, generic `Border`/`RoundedClip<R>`,
  `backend/elements.rs` shared by winit and udev.
- Phase C: `cursor_image`, `wp_cursor_shape_v1`, `cursor.rs`, cursor
  element (`Kind::Cursor`), winit host cursor hidden, headless records it.
- Phase D: `Relative`/`Normalized` motion, clamp across outputs, first
  motion at the focused output's centre, cursor rehomed on unplug,
  per-output cursor redraws.
- Phase E: `backend/udev/` (session, udev monitor, `GpuManager`,
  connectors, CRTC/mode/arrange/EDID, `DrmOutputManager`, vblank
  `Pacing`, pause/resume, libinput with `InputConfig`, VT switch,
  `linux_dmabuf` on udev and winit).
- Phase F: `BackendChoice::Udev`, `locus` default features
  `["winit", "udev"]`, `LOCUS_BACKEND`/environment selection, output config
  on every backend, step 8/11 dead-code allows replaced by feature-gated
  ones, template examples.
- Tests added: config 6 (output checks, unique names/positions, empty
  name location, hand-written modes, accel speed, wire form + old configs
  parse), compositor units 17 (`pick_mode` ×2, `arrange` ×2, `configured`,
  `clamp` table/nowhere/proptest, `Pacing` ×4, cursor ×4, VT keysyms),
  headless 15 (`cursor.rs` 7, `pointer_outputs.rs` 7, `dmabuf.rs` 1),
  render 2 (renderer bounds), `locus` 1 (selection table).
- Checked: clippy `-D warnings` for `locus-compositor` with
  `--all-features`, `--no-default-features --features udev`, and
  `--no-default-features --features winit`; `locus` builds with only
  `udev` and only `winit`; workspace tests (excluding `locus-bar`) pass
  natively.
- Pending: `make ci` test stage (disk full in the container run), phase G
  hardware checklist from a TTY.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
