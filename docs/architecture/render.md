# Rendering (`locus-render`)

Two halves, so the draw is tested without a GPU and a renderer swap
replaces one module.

- **`plan` (always compiled, pure).** `Planner::build(&Scene,
  &[LayerItem], &Appearance, &Live) -> Plan` (one `Planner` per output)
  returns the bottom-to-top `Layer`s: `Shell` items of the `background`
  and `bottom` layer-shell levels, the scene's layers, then `top` and
  `overlay`, except that a `Fullscreen` item and every scene item after
  it (its dialogs, an open scratchpad) go between `top` and `overlay`, so
  a fullscreen window covers the bar and notifications stay above
  (`LayerItem { surface: ShellSurfaceId, rect, level }`, from
  the compositor's `LayerMap`). `ShellLevel::Lock` never reaches the
  planner: a locked output's frame is built by the compositor as one
  `Shell` item of that level (its lock surface) over the background. The scene's layers are `Surface { window, content, clip_radius }`
  (or `Solid` in the border colour for a window without a buffer, a
  fallback the compositor never hits since windows map on their first
  buffer), then
  `Border { frame, width, radius, color }` per window; a fullscreen
  window is a black `Solid` over its frame, then its `Surface` at the
  scene's centred content with no clip and no border. One `Scrim`
  over the output area (and a fullscreen frame) right below the lowest dialog (`appearance.scrim`,
  alpha `0` disables it). Windows sit at their animated frame when their
  animation heads for the scene's frame; a window that left the scene
  with a live animation is drawn at the stack position of the previous
  frame until it ends or leaves the output. The planner walks the last
  frame against the scene in order and looks only out-of-order windows
  that still animate up in a set of the scene's ids, filled at most once
  per frame and reused across frames. Border colour: `urgent`,
  else `active` for the focus, else `inactive`. Radii are clamped to half
  the smaller side; the content clip radius is `corner_radius`, the
  border's outer radius `corner_radius + width`. `Plan::animating` tells
  the shell to schedule another frame.
- **`gles` (feature `gles`; `multi` adds the udev renderer).** The
  elements draw on any `GlesBacked` renderer (a small local trait:
  `GlesRenderer`, and `GbmMultiRenderer` = Smithay's `MultiRenderer` over
  `GbmGlesBackend<GlesRenderer, DrmDeviceFd>`, whose frames are GLES
  frames); `RoundedClip<R>` wraps `WaylandSurfaceRenderElement<R>`.
  Shaders belong to one EGL context, so the udev backend builds the cache
  on the primary GPU and draws only there. `RenderCache::new(&mut GlesRenderer)`
  compiles `shaders/border.frag` (pixel shader: rounded-rect SDF ring,
  one-pixel anti-aliasing) and `shaders/rounded_clip.frag` (Smithay's
  texture shader with a rounded-rect alpha mask, installed with
  `override_default_tex_program`). Both are `include_str!`ed; a compile
  failure stops startup with `shader` naming the file. Elements:
  `Border`, `RoundedClip` around Smithay's `WaylandSurfaceRenderElement`
  (falls back to an unclipped draw for transformed or solid-colour
  buffers; handles viewporter crops), and `SolidColorRenderElement` for
  solids and the scrim. All rects are rounded to physical pixels edge by
  edge, so borders, clips and solids meet without seams at fractional
  scales.
- **Damage.** Smithay's `OutputDamageTracker`. `RenderCache` keeps one id
  and commit counter per border and solid (by window, or the output for
  the scrim) and per clip (by surface element); a counter bumps only
  when size, radius, width or colour change, and a clip takes a new id
  when it moves relative to its surface. A move therefore damages old ∪
  new rects only. Entries not drawn in a frame are swept after it.
  `LOCUS_DEBUG_DAMAGE=1` (winit) turns on Smithay's tint debug flag so
  redrawn regions show.
- `wgpu` is deferred, not rejected (crate research, Phase 4). All GPU code
  is confined to this crate, so a renderer swap does not touch `wm`,
  `layout` or `compositor` logic.
