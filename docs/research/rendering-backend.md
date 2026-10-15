# Rendering backend: CPU, GPU, Vulkan

As of 2026-10-15, workspace version 0.5.0.

Why the system GUI keeps painting on the CPU and why neither the clients
nor the compositor take Vulkan now. It adds the reasoning behind the
"no toolkit, own CPU engine" verdict of
[system-gui-review.md](system-gui-review.md), which argues it only as
avoiding a new dependency stack. Input for the plan of the review's
phase 1 (widget layer and popup host), not a plan.

## Clients paint on the CPU

`locus-widgets` paints with `tiny-skia` into shm buffers, as the bar
does. The reasons follow from what these surfaces are: small, rarely
redrawn and already composited on the GPU by `locus-render`.

- Pixel counts are small: a 2560×28 bar is about 287 KB per frame, a
  400×500 panel at scale 2 about 3.2 MB. `tiny-skia` paints either in
  around a millisecond or less (estimate, to be measured in phase 1),
  and an idle session redraws only on clock ticks.
- A GPU context is a fixed cost per process: loading the driver,
  compiling shaders and driver memory, typically tens of MB resident
  and tens of ms at start. The bar, `locus-wallpaper` and
  `locus-notify` would each pay it, against the idle-cost rule.
- The compositor already composites on the GPU; a GPU client would
  mainly save the shm texture upload, which is cheap at these sizes.
- `tiny-skia` output is identical on every machine, so the `insta` PNG
  snapshots stay stable. GPU output differs between drivers in
  antialiasing and rounding, and CI would need llvmpipe or lavapipe.
- No GPU resets, no device choice on hybrid laptops, no cross-GPU
  copies; nested, headless and VM sessions behave the same.
- Waking the GPU for a small redraw every few seconds can cost more
  power than a short CPU burst.
- Glyphs are rasterized on the CPU either way: GPU toolkits upload
  swash-style rasterized glyphs into an atlas, so text quality is equal.
- `wgpu` and its tree (naga, ash and others) add build time and binary
  size for none of the above.

## Where GPU would win

Continuous animation of large surfaces (a full-screen 4K overlay at
120 Hz is about 33 MB per frame), large blurs and shadows, and video.
None is in scope: animations are 100–200 ms and functional, panels are
small. Blur belongs in the compositor through a background effect
protocol rather than in each client.

Painting stays behind the engine's pixmap boundary, so a GPU backend
could be added later without touching widgets. Rendering is
re-evaluated if a panel animation at scale 2 takes more than 4 ms per
frame, or blur becomes a requirement.

## Gaps to close in phase 1

Before panels animate:

- The whole surface is damaged on every redraw. `locus-widgets` tracks
  damage per widget so an animated panel uploads only what changed.
- Buffers come from a reused shm pool, not a new allocation per frame.

## No Vulkan

Neither in clients nor in the compositor.

- In clients it adds the GPU costs above and more: a Vulkan context per
  process, swapchain, sync and dmabuf handling of its own. Raw `ash` is
  unsafe throughout, which `unsafe_code = "deny"` rules out, so it would
  come through `wgpu` or `vulkano` and their trees.
- In `locus-render` it stays deferred on the existing terms of
  [deferred.md](../architecture/deferred.md) ("GLES is enough for 2D").
  Vulkan's gains (lower per-draw CPU cost, explicit sync, finer
  multi-GPU control over modifiers and imports) are noise for a few
  dozen textured quads, borders and rounded clips per frame. Smithay's
  renderer is GLES-first; its Vulkan support covers allocation and
  devices rather than a full drawing renderer (to be checked against
  the current release), so a Vulkan backend means writing one. Old GPUs
  and VMs (virgl) lack usable Vulkan drivers, so GLES would stay as a
  fallback and Locus would maintain two renderers.
- A swap stays cheap: all GPU code is in `locus-render`
  ([render.md](../architecture/render.md)) and the draw plan is pure, so
  Vulkan would be a new elements layer, not a rewrite. It is revisited
  when an effect GLES cannot do well is needed (compute blur at high
  resolution), explicit sync on NVIDIA proves a real problem under
  GLES, or profiling shows renderer CPU time matters.
