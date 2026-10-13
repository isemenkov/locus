# Wallpaper (`locus-wallpaper`)

**Decision:** a first-party separate process like the bar ([bar](bar.md)), so
decoding large or untrusted image files never runs on the compositor's
thread. Layer shell already places it (`ShellLevel::Background`); the
compositor has no wallpaper code beyond the supervisor.

```
locus-wallpaper/src/
  main.rs        stdin hand-off or --config FILE → run → exit code
  lib.rs         read_handoff / parse_handoff (protocol check)
  error.rs       WallpaperError: wallpaper_config, wallpaper_incompatible, wayland, io
  choice.rs      (config, outputs' active workspaces) → image per output
  image.rs       `~/` expansion, decode (image: JPEG, PNG, WebP), Sources: one decode per path
  compose.rs     Placement per WallpaperMode, compose to a buffer-sized pixmap, Recent (LRU)
  ipc.rs         subscribe [workspace, focus, outputs] + state; events trigger a state request
  transport.rs   SCTK: a layer surface per output, shm buffers, fractional scale + viewport
```

- **Surfaces.** Per `wl_output` whose image is set: layer `background`,
  namespace `locus-wallpaper`, anchored to all edges with size `0×0`,
  `exclusive_zone = -1`, no keyboard, an empty input region, opaque
  region over the whole surface, `XRGB8888` buffers. Created only for
  outputs with an image and destroyed when the image goes, so
  `appearance.background` stays the fallback. Outputs are matched to the
  snapshot by `wl_output` name (v4).
- **Choice.** An output shows the image of its active workspace, else
  the default; workspace numbers are per output, so an image for
  workspace 3 shows on every output whose active workspace is 3. Until
  the first snapshot nothing is shown; without `LOCUS_SOCKET` (a manual
  run) every output shows the default.
- **Scale.** With `wp_fractional_scale_v1` and `wp_viewporter` the buffer
  is `round(logical × preferred / 120)` and the viewport destination the
  logical size; otherwise the integer buffer scale.
- **Scaling.** `Fill` covers and crops centred, `Fit` letterboxes,
  `Stretch` distorts, `Center` is 1:1 in physical pixels, `Tile` repeats
  from the top-left (swaybg's modes). The cropped source is resized by
  `image::imageops::resize` (Catmull-Rom, its support widened when
  downscaling, so a 6000-pixel photo does not alias) and drawn over the
  image's colour, else `appearance.background`, with tiny-skia.
- **Caches.** Decoded images by path, decoded on first use and kept; a
  path that failed is warned about once and shows the colour. Per
  surface, the last 3 composed buffers by (image, physical size, scale),
  so flipping between two workspaces does not scale again. A surface
  commits only when that key changes: an idle session, or a switch to a
  workspace with the same image, commits nothing.
- **Hand-off.** `WallpaperHandoff { locus, protocol, wallpaper,
  background }`; another protocol exits 3 (not restarted), another crate
  version warns.
