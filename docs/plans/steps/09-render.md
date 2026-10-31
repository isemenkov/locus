# Step 9 Implementation Plan — Render

Detailed plan for `locus-render` and its wiring into `locus-compositor`
per [roadmap.md](../../roadmap.md). Builds on
[step 8](08-compositor.md) (its deviations table is the
baseline). Background: [README.md](../../architecture/README.md) sections 2
(DAG, GPU code only in `locus-render`), 6 (scene, animation contract,
configure carries size only), 7 (`AnimationSet`, retargeting), 9
(frames, backends), 10 (rendering), 13 (error codes) and 14 (tests).

## Scope recap

Step 8 draws a background clear colour, client surfaces with Smithay's
stock elements, and a solid rect for windows without a buffer. Every
window sits at its settled rect; `StartAnimation` is stored and ignored.
Step 9 makes the output look and move like Locus:

- **Geometry:** borders get real space. Tiles and the open scratchpad are
  configured to their rect minus the border; dialogs keep their client
  size and get the border around it. `wm` owns that rule, so configure
  sizes, scene rects and animation rects agree.
- **Elements** (`locus-render`): `SolidRect` (background, buffer-less
  windows, scrim), `Border` (rounded stroke, pixel shader), `RoundedClip`
  (client surface clipped to a rounded rect, texture shader),
  `DialogScrim` (dims what is under a dialog).
- **Shaders:** `.frag` files embedded with `include_str!`, compiled once
  at renderer init; a failure stops startup naming the file.
- **Animation:** `StartAnimation` feeds an `AnimationSet<WindowId>`;
  frames draw windows at their current animated rect, keep drawing a
  window whose animation outlives its scene entry (scratchpad slide-out),
  and keep scheduling frames while anything on the output moves.
- **Damage:** stable element ids and commit counters so
  `OutputDamageTracker` only redraws what changed; a debug switch tints
  damaged regions.
- **Frame pacing:** winit renders on its redraw request; an animating
  output asks for the next one instead of spinning the loop.

Out of scope: udev/DRM frame scheduling and presentation feedback
(steps 13/14), `wp_presentation`, fractional-scale protocol (step 14),
blur, shadows, crossfades of resized buffers, workspace-switch or
window-open animations (`wm` does not emit them; §6), `wgpu` (§16),
pixel-exact screenshot tests.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Border placement | Tiles and scratchpads: the scene rect is the **frame**; the client gets `frame.inflate(-border.width)` as its configure size and content rect. Dialogs: the scene rect is the **content** (client size, shrunk to `area.inflate(-width)`); the frame is `content.inflate(width)`. Width `0` makes frame = content. | Drawing the border inside a client-sized tile would cover client pixels; drawing it outside a tile would eat the gap and overlap neighbours at small gaps. Dialogs are client-sized, so insetting them would shrink them on every configure round. |
| Who owns the inset | `wm`: `WmConfig::border_width` (from `appearance.border.width` in `ValidConfig::into_parts`). `Configure` sizes for tiles/scratchpads are the content size; `Scene` items carry both `frame` and `content`; `StartAnimation` rects are frames. | One place decides geometry; the compositor never adjusts sizes, so configure, draw and animation can't disagree (§6 "configure carries size only" stays true). |
| Scene shape | `Scene { output, area, scale, items: Vec<SceneItem>, focus, urgent: Vec<WindowId> }`, `SceneItem { window, frame, content, kind: Tile \| Dialog \| Scratchpad }`, bottom to top (tiles in track order, then overlays). Replaces `tiles: Vec<Tile>` + `overlays: Vec<Placed>`. | The frame builder needs kind (scrim under dialogs, rounded clip everywhere), urgency (border colour) and both rects; today it reaches into `windows` and guesses. One ordered list matches draw order. |
| Scrim | `appearance.scrim: Color`, default `#00000066`; alpha `0` disables. Drawn once per output, over everything below the **lowest** dialog in the scene, covering the output area. Static, no fade. | `wm` never animates dialogs (§6), so a fading scrim would be the only moving part; a fade can come with dialog animations if ever added. |
| Urgent border | Border colour: `urgent` if the window is in `Scene::urgent`, else `active` if it is `Scene::focus`, else `inactive`. | `wm` clears urgency on focus, so urgent and active never compete. |
| Pure / GPU split | `locus-render` has two halves: **`plan`** (always compiled, no Smithay): `plan::build(&Scene, &Appearance, &Live) -> Vec<Layer>` where `Layer` is `Solid { rect, color }`, `Border { frame, width, radius, color }`, `Surface { window, content, clip_radius }`, `Scrim { rect, color }`; **`gles`** (feature `gles`): Smithay render elements, shaders and `RenderCache`. | Headless tests and `insta` snapshots assert the exact draw plan without a GPU; the GLES half only translates layers, so a renderer swap replaces one module (§10). |
| DAG | `locus-render` depends on `core`, `config`, `wm` (for `Scene`), and `smithay` with only `renderer_gl` under `gles`. `locus-compositor`'s `winit` feature enables `locus-render/gles`. Surface elements are still built in the compositor (it owns `WlSurface`) and handed to `RoundedClip::wrap`. | §2's "only the compositor touches Smithay" becomes "only the compositor touches Wayland objects; only `locus-render` contains GPU code". `wm` is pure, so the new edge keeps `render` free of protocol state. |
| `DrawItem` / `Fill` | Removed; the headless backend records `Vec<Layer>` per output. Test helpers that read frames switch to layers. | One description of a frame instead of two. |
| Animated rects | `LocusState::animations: AnimationSet<WindowId>`; `StartAnimation` → `animate(window, from, to, now, wm.animation_config())`. Each frame reads `clock.now()` once and maps every scene item's frame to `current(window, now)` (content re-derived with the same inset rule). Unmap → `remove`; `prune` after each frame. | §7; one `now` per frame keeps borders and surfaces in step. |
| Ghosts | The frame builder remembers, per output, each window's last drawn `(kind, z-index)`. A window not in the scene but with a live animation whose last frame was on this output is drawn at its animated rect at that z-index (above it only things that were above it). Removed when its animation ends. | §6: "a hidden scratchpad slides out"; the scene drops it immediately, the animation must still be drawn. |
| Surfaces during resize | Surface drawn at the animated content origin at its buffer size, clipped to the animated content rect (rounded). No scaling. A buffer smaller than the rect leaves the background (or border) visible until the client catches up. | Scaling buffers looks worse than a brief gap at 100–200 ms; no stale-texture crossfade machinery this step. |
| Corner radius | Clip radius = `corner_radius` for content; border outer radius = `corner_radius + width`, inner = `corner_radius`; both clamped to half the smaller side. Radius `0` skips the clip shader entirely (plain surface elements). | Concentric corners look right; skipping the shader keeps the common square case on Smithay's default path. |
| Popups | Not clipped (they may extend past the window); drawn above their window at the animated origin. | Menus cut by a rounded clip are a bug, not a style. |
| Shaders | `shaders/border.frag` (pixel shader: rounded-rect SDF stroke with 1 px anti-aliasing, uniforms `size`, `radius_outer`, `radius_inner`, `width`, `color`), `shaders/rounded_clip.frag` (texture shader: SDF alpha mask, uniforms `geo_size`, `geo_offset`, `radius`). Compiled by `RenderCache::new(&mut GlesRenderer)` via `compile_custom_pixel_shader` / `compile_custom_texture_shader`. | §10; SDF stroke gives one element per border instead of four rects plus corners. |
| Shader errors | `locus_render::RenderError` (`thiserror`, codes `shader`, `gl`): `Shader { file: &'static str, log: String }`. Mapped to a new `CompositorError::Shader` with code `shader`, raised by `Compositor::new` (winit init). | §10 "fails startup with the file name"; `renderer` stays the per-frame, non-fatal code. |
| Damage | Each border, scrim and solid has a persistent `Id` and a `CommitCounter` in `RenderCache`, keyed by window (or output for background/scrim); the counter bumps only when its size, radius, width or colour changes. Moving an element changes only its geometry, so the tracker damages old ∪ new rect. Entries for vanished windows are dropped after the frame. | §10 "animations damage only the union of old and new rects" falls out of Smithay's tracker once ids are stable; recreating elements per frame (step 8's solids aside) would damage everything. |
| Damage debug | `LOCUS_DEBUG_DAMAGE=1` draws each frame's damage rects as translucent red solids on top (winit only). | Damage bugs are invisible otherwise; the headless backend cannot show them. |
| Frame pacing | `Backend::schedule_frame(output)`: winit → `window().request_redraw()`, and `Redraw` effects also go through it; rendering happens on `WinitEvent::Redraw`. Headless → marks the output dirty (tests step with `ManualClock`). After a frame, an output with a live animation on any item or ghost schedules the next one. | Step 8 renders on loop idle; with animations that would spin the CPU between vsyncs. udev replaces this with vblank in step 13. |
| Frame callbacks | Sent only to windows drawn in the frame, with the frame's `now` (unchanged), and only after a successful render. | A failed frame must not tell clients it was presented. |
| Clear colour | Background stays the damage tracker's clear colour; `SolidRect` is used for buffer-less windows and the scrim. | Clearing is free; a full-output element would always be damaged on resize anyway. |

## Files created / modified

```
crates/locus-render/
  Cargo.toml          locus-wm, smithay (optional, renderer_gl); feature gles
  src/lib.rs          crate docs, re-exports
  src/error.rs        RenderError + code()
  src/plan.rs         Layer, Live (animated rects + ghosts), build()
  src/geometry.rs     frame/content inset rule, radius clamping (shared with wm via core helper if needed)
  src/gles/mod.rs     RenderCache (shaders, ids, commit counters), Layer → elements
  src/gles/border.rs  Border element (PixelShaderElement wrapper)
  src/gles/clip.rs    RoundedClip wrapper over surface elements (tex program override)
  src/gles/solid.rs   SolidRect / scrim elements with stable ids
  shaders/border.frag
  shaders/rounded_clip.frag
crates/locus-render/tests/
  plan.rs             insta snapshots of layer lists for representative scenes
crates/locus-wm/
  src/config.rs       WmConfig::border_width
  src/scene.rs        Scene { items, urgent }, SceneItem, SceneKind
  src/reconcile.rs    configure sizes = content; animation rects = frames
  tests/              scene/configure/animation scenarios updated + border cases
crates/locus-config/
  src/appearance.rs   scrim colour; width/radius validation if missing
  src/config.rs       into_parts passes border width to WmConfig
  tests/              validation + wire-format snapshot updates
crates/locus-compositor/
  Cargo.toml          winit enables locus-render/gles
  src/state.rs        AnimationSet, per-output last-drawn map, schedule_frame
  src/effects.rs      StartAnimation → animate; Redraw → schedule_frame
  src/frame.rs        scene + animations → plan::build; surfaces collected per Surface layer
  src/backend/*.rs    headless records layers; winit translates via RenderCache, redraw-driven
  src/error.rs        CompositorError::Shader (code `shader`)
  tests/              frame assertions on layers; new animate.rs, decor.rs
crates/locus/tests/default_config.rs  wire-format snapshot (scrim)
config-template/                      scrim in example if appearance is shown
```

Modified docs: `ARCHITECTURE.md` §2 (render DAG edge and Smithay
wording), §6 (frame vs content, scene shape), §9 (frames, pacing,
ghosts), §10 (actual elements, cache, damage debug), §13 (`shader`
code), §14 (render plan snapshots); `implementation-plan.md` (step 9
status).

---

## Phase A — Geometry in `wm` and config

`WmConfig::border_width`, `appearance.scrim`, validation of border width
and corner radius (finite, `>= 0`) if not already present. `Scene` reshaped
to `items` + `urgent`; configure sizes become content sizes; dialogs
shrink to the deflated area. Tests: a tile of 800 px with border 2 is
configured 796 wide; a dialog's 400×300 commit yields content 400×300
and frame 404×304; border 0 keeps step 8 sizes exactly (existing
scenario expectations unchanged with width 0); `StartAnimation` carries
frames; urgent window listed in its output's scene. Compositor compiles
against the new scene with no visual change.

## Phase B — Draw plan and animation in the shell

`locus-render::plan` + `geometry`, headless backend recording layers,
`AnimationSet` wiring, ghosts, `schedule_frame`. Tests
(`locus-render/tests/plan.rs`, compositor `decor.rs`, `animate.rs`):
layer order (solids/surfaces, borders, scrim under the lowest dialog,
dialogs above); border colours for focus/urgent/inactive; radius
clamping on tiny windows; `FocusNext` with a `ManualClock` draws tiles
at the halfway rect after half the duration and settles exactly at the
end; a hidden scratchpad keeps being drawn (ghost) until its slide ends,
then disappears; animations disabled → settled on the first frame; the
output stops scheduling frames once nothing moves.

## Phase C — GLES elements and shaders

`gles` module: `RenderCache::new` compiles both shaders, `Border`,
`RoundedClip`, solids; winit backend translates layers and wraps surface
elements; `CompositorError::Shader`. Tests: shader sources parse-check
in a unit test (non-empty, declare the expected uniforms — catches
renames without a GPU); `shader` error code test is a documented
GPU-only case like `renderer`. Manual: rounded corners and borders
visible, square when `corner_radius = 0`, no border when `width = 0`.

## Phase D — Damage and pacing

Stable ids and commit counters in `RenderCache`, `LOCUS_DEBUG_DAMAGE`,
redraw-driven winit rendering, frame callbacks after successful renders
only. Unit tests on `RenderCache`'s bookkeeping (pure part: counter bumps
only on changed parameters, entries dropped for vanished windows).
Manual with damage debug on: an idle session damages nothing; typing in
`foot` damages only its surface; `FocusNext` damages only the moving
columns' old ∪ new rects; CPU idle when nothing animates.

## Phase E — Manual checklist and docs

Runs the outstanding step 8 phase E checklist too (`foot` + a GTK app:
tiling, bindings, dialog centring, scratchpad, clean quit), plus:
column scroll/resize/move animate smoothly and retarget on key repeat,
scratchpad slides in and out, dialog shows bordered with scrim, urgent
border colour (via a client setting `xdg_activation` is step 14 — use a
`wm` test hook or skip and note it). ARCHITECTURE.md and
implementation-plan.md updates, deviations table, status with measured
test counts.

---

## Tests

- Pure first: `wm` scenarios for geometry, `locus-render` plan unit
  tests and `insta` snapshots (layer lists printed one per line:
  kind, window, rect, colour/radius) for a scroll track, a stack, a
  grid, a dialog with scrim, an open scratchpad, an urgent tile.
- Compositor integration tests stay headless, as in step 8, now
  asserting recorded layers; animation tests advance `ManualClock` and
  call `dispatch(0)` between steps.
- GPU paths (shader compile, element drawing, damage) are covered by
  phase D/E manual checks and recorded in the status section, as winit
  was in step 8.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container;
  `cargo test --no-default-features` builds `locus-render` without
  Smithay; DAG check updated for the `render → wm` edge only.
- Every `Layer` variant is produced by at least one test; every
  animation path in §6 (pan, resize, reorder, close slide, scratchpad
  in/out) has a headless test at mid-flight and at the end.
- `cargo xtask run-nested` passes phase E's checklist with the default
  config, including the step 8 items.
- No per-frame allocation of element ids; idle session renders no
  frames (checked with `RUST_LOG=locus=trace` frame spans).
- `unsafe` absent from `locus-render` and `locus-compositor`, or each use
  `#[allow]`ed with a `// SAFETY:` note.
- ARCHITECTURE.md §2, §6, §9, §10, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **Smithay 0.7 shader API:** verify `compile_custom_pixel_shader`,
  `compile_custom_texture_shader`, `GlesFrame::override_default_tex_program`
  and `PixelShaderElement` exist with the expected shapes in `=0.7.0`;
  if the texture override is missing, `RoundedClip` falls back to drawing
  surface textures itself via `render_texture_from_to` with the custom
  program.
- **`Scene` reshape churn:** many `wm` tests read `tiles`/`overlays`;
  add `Scene::tiles()`/`overlays()` iterators first so tests migrate
  mechanically, then drop them if unused.
- **Client geometry vs content rect:** clients with client-side shadows
  (GTK) have `window.geometry().loc != 0`; the clip must use the
  geometry rect, not the buffer rect, or shadows show inside rounded
  corners.
- **Fractional scale:** SDF uniforms are in physical px; borders of odd
  logical width at 1.25 scale can blur. Round frame rects to physical
  px before building elements.
- **Ghost z-order** when several pads or dialogs animate at once; keep
  the rule "same index as last drawn" and test two overlapping ghosts.
- **Winit redraw coalescing:** `request_redraw` while not visible may
  never fire; animations must still finish (prune by time on the next
  frame, not by frame count).
- **Damage with the scrim:** a full-output scrim changing colour damages
  everything; colour only changes on config, so acceptable.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `locus-render/src/geometry.rs` for the inset rule and radius clamping | `border_content` / `border_frame` in `locus-layout` (`place.rs`); `clamp_radius` in `plan.rs` | `wm` needs the inset and cannot depend on `locus-render`; `layout` already holds the pure placement functions both sides use. |
| Dialog scene rect is the content, tiles' the frame | Every `SceneItem` carries both `frame` and `content = border_content(frame)`, for every kind | One rule for all kinds; dialog sizes still come from the client (frame grows around them), so nothing shrinks on configure rounds. |
| `plan::build(&Scene, &Appearance, &Live) -> Vec<Layer>` | `Planner::build(..) -> Plan { layers, windows, animating }`, one `Planner` per output; `Live` also carries a `buffered` predicate; layers name their window | Ghosts keep the stack position of the previous frame, which needs memory; the shell needs the windows drawn (frame callbacks) and whether to schedule another frame; `Solid` replaces `Surface` until a buffer exists. |
| Ghost logic in the frame builder | The compositor's `settle_ghosts` (effects) decides which animations survive a window leaving the scene and cuts an output's ghosts on a workspace switch or send-away; `Planner` only places them | Which animation started in the same batch is known only where effects are executed. |
| `Border` as a `PixelShaderElement` wrapper | Own `gles::Border` element over a rect in physical pixels; shader uniforms (`color`, `radius_outer`, `radius_inner`, `width`) in physical pixels, no `scale` uniform | `PixelShaderElement` areas are integer logical rects and cannot be rounded like clips and solids (per edge, in physical px), which left 1 px seams between border and content at fractional scales. |
| `rounded_clip.frag` uniforms `geo_size`, `geo_offset`, `radius` | `geo_size`, `input_to_geo` (scale + offset from texture coordinates to clip pixels), `radius` | Texture coordinates cover the whole buffer; mapping through `src` and the texture size keeps the mask right under `wp_viewporter` crops. |
| `RoundedClip` shares the surface element's id | Own id per surface, replaced when the clip's offset to the surface, size or radius changes; commit counter and damage stay the surface's | With a shared id, a clip that changed without a client commit (column resized in place, border width 0) left stale pixels. `RoundedClip` wraps `WaylandSurfaceRenderElement` only and draws unclipped for transformed or solid-colour buffers. |
| `RenderError` codes `shader`, `gl` | `shader` only | No other GL failure reaches `locus-render`'s API; per-frame failures stay the compositor's `renderer`. |
| `LOCUS_DEBUG_DAMAGE=1` draws red solids over damage rects | Sets Smithay's `DebugFlags::TINT` | Tints exactly what was redrawn, with no extra elements that would themselves be damage. |
| Commit-counter bookkeeping inside `RenderCache` | Generic `locus_render::Cache` (pure, unit-tested) used by `RenderCache` for borders, solids and clips | Tests the bump/sweep rules without a GPU. |

## Status

Done, except the phase E checklist with real clients (see below).

Natively: `cargo fmt --check`, clippy `-D warnings --workspace
--all-targets --all-features`, `cargo xtask deps` (only the `render → wm`
edge added; `locus-render` without `gles` has no Smithay) are green;
`cargo test --workspace` 363 passed, 0 failed, both with `--all-features`
and `--no-default-features` (doctests included). `cargo xtask ci` stops
at its nextest step here because `cargo-nextest` is not installed; `make
ci` in the dev container not rerun.

`locus-render`: 7 unit tests (`Cache` bump/sweep rules, shader sources
declare their uniforms and Smithay's) and 19 in `tests/plan.rs` (`insta`
layer lists for scroll, stack, grid, dialog with scrim, open scratchpad,
urgent tile; border colours; radius clamping; no border/square corners;
transparent scrim off; animation mid-flight and settled; hidden
scratchpad as a ghost until its slide ends; fresh planner draws no ghost;
overlapping ghosts keep order). `locus-compositor`: 47 headless tests,
new `animate.rs` 9 (focus pan halfway then exact, output stops rendering
when nothing moves, key repeat retargets without a jump, disabled
animations land on the first frame, workspace switch drops the old
workspace mid-slide, window closing mid-slide disappears, resize,
reorder, neighbour close) and `decor.rs` 5 (tiles configured inside the
border, borders follow focus, dialog bordered around its size with the
scrim below, transparent scrim, square corners and no border). Every
`Layer` variant is produced by tests. Error codes: `shader` maps from
`RenderError` and needs a GPU to trigger, like `renderer`. No `unsafe` in
`locus-render` or `locus-compositor`.

Manual (winit nested in the host session): the shaders compile on the
host GPU at startup; with `RUST_LOG=locus_compositor=trace` an idle
session rendered 2 frames at start-up and none afterwards. The visual
checklist (rounded corners and borders, `corner_radius = 0`, `width = 0`,
animations and retargeting, scratchpad slide, dialog with scrim,
`LOCUS_DEBUG_DAMAGE=1` damage extents) plus step 8's `foot` + GTK
checklist is **not done**: no Wayland client application is installed on
the machine it was implemented on. Run `cargo xtask run-nested` with
`foot` and a GTK app before relying on the winit path. The urgent border
needs `xdg_activation` (step 14) and is covered by tests only.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
