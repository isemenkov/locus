# Change 001 Implementation Plan — Wallpaper client (`locus-wallpaper`)

Change request: a first-party wallpaper tool: a new crate that draws the
background image, configurable in the config crate, with an independent
image per workspace. (Originally filed as "the background image is not
displayed"; swaybg now shows the image under Locus, so the request is
the tool itself, not a fix.) Listed in
[roadmap.md](../../roadmap.md#change-requests).
Baseline: [step 16](../steps/16-hardening.md) and its deviations.
Background: [README.md](../../architecture/README.md) sections 2 (crates and
DAG), 8 (config schema, builder, validation), 9 (bar supervisor,
`spawn.rs`, layer shell), 10 (draw plan: `Background` shell level), 11
(IPC state and events), 12 (the bar as the model for a supervised
first-party client) and 14 (testing).

## Scope recap

Today the template draws its wallpaper with
`.autostart(sh("exec swaybg -m fill -i ~/.config/wallpaper/wallpaper.jpg"))`,
and the image shows. There is no first-party way to set a wallpaper, it
lives outside the config schema, and there is no way to change it with
the workspace. This change adds:

- **`locus-wallpaper`**: a new workspace crate and binary, a
  `zwlr_layer_shell_v1` client on the `Background` layer, one surface per
  output, spawned and supervised by the compositor like `locus-bar`.
- **Config**: a default image and per-workspace images with a scaling
  mode, in `locus-config`, set from the builder, validated, handed to the
  client on stdin.
- **Per-workspace switching**: the client follows each output's active
  workspace over IPC and shows that workspace's image (or the default) on
  that output.
- **Template**: the swaybg autostart replaced by `.wallpaper(..)`.

Out of scope: animated transitions between images (crossfade, slide with
the workspace switch), per-output images, slideshows/timed rotation,
video or animated GIF/WebP wallpapers, runtime change over IPC
(`locusctl wallpaper set`), hot reload of the image file, colour
management, a lock-screen image (the lock client owns that).

## Sources of truth

- `zwlr_layer_shell_v1` (wlr-protocols): anchors, `exclusive_zone = -1`
  ("do not move for other surfaces' zones"), `size 0×0` with opposite
  anchors means "fill", configure before first buffer.
- `wp_fractional_scale_v1` + `wp_viewporter`: buffer in physical pixels,
  viewport destination in logical size (both already advertised,
  `state.rs`).
- swaybg 1.2 source: the behaviour the template relied on (`-m fill`),
  the reference for the five modes below.
- `crates/locus-bar/src/transport/layer_shell.rs` and
  `crates/locus-compositor/src/bar_supervisor.rs`: the patterns this
  client and its supervision copy.
- `locus_core::snapshot::OutputSnapshot.active_workspace`: the per-output
  workspace the image follows.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Process model | Separate first-party client `locus-wallpaper`, supervised by the compositor; not drawn inside the compositor. | Same reasoning as §12 for the bar: image decoding (large JPEGs, untrusted files) stays out of the compositor process and its one thread; a decoder crash or slow decode never stalls frames. Layer shell already places it right (`ShellLevel::Background`), so the compositor needs no render change. |
| Crate | `crates/locus-wallpaper/` (lib + `[[bin]] locus-wallpaper`), deps `locus-core`, `locus-config`, `locus-ipc` (same edge set as `locus-bar`), plus `smithay-client-toolkit`, `wayland-client`, `wayland-protocols` (`staging` for fractional scale, `viewporter`), `calloop`, `tiny-skia`, `image`, `rustix`, `tracing`, `anyhow`, `thiserror`, `serde_json`. Added to `xtask/src/deps.rs`. | Mirrors `locus-bar`; `cargo xtask deps` enforces the edges. Not pure, so not under the pure-crate rule. |
| Image decoding | `image = { version = "0.25", default-features = false, features = ["jpeg", "png", "webp"] }` in `[workspace.dependencies]`. `cargo deny` checked in phase B. | One maintained crate for the three formats people use for wallpapers; tiny-skia's `png-format` covers PNG only. No GIF/AVIF (no animation, AVIF pulls `dav1d`). |
| Scaling and composition | tiny-skia: decoded RGBA → `Pixmap` once per path; per surface, draw it into a buffer-sized pixmap with a transform per mode and `FilterQuality::Bicubic`, the uncovered area filled with the colour. Modes (`WallpaperMode`): `Fill` (cover, crop centred; default), `Fit` (contain, letterbox), `Stretch`, `Center` (1:1 physical, crop or pad), `Tile` (pattern from the top-left). | tiny-skia is already a workspace dependency (the bar); the five modes are swaybg's, so templates move over unchanged. |
| Caching | Decoded sources keyed by expanded path, decoded on first use and kept (distinct paths only; a path shared by 14 workspaces decodes once). Scaled buffers: per output, the last 3 `(path, mode, physical size)` kept, so flipping between two workspaces does not rescale. | A 4K RGBA source is ~33 MB; configs name a handful of distinct images. Rescaling a 4K image is tens of ms on a laptop, too slow to repeat on every workspace key press. |
| Buffers and scale | One `wl_shm` `SlotPool` per surface (as the bar). With `wp_fractional_scale_v1`: buffer at `round(logical × scale)`, `wp_viewport.set_destination(logical)`. Without it: integer `set_buffer_scale(ceil(scale))`. Buffer opaque (`XRGB8888`) and the whole surface set as opaque region. | Sharp images at 1.5 (the bar's integer scale would blur a photo once downsampled). Opaque region lets the compositor skip what is under it. |
| Surface setup | Per `wl_output`: layer `Background`, namespace `locus-wallpaper`, anchors all four edges, size `0×0`, `exclusive_zone = -1`, keyboard interactivity `None`, empty input region (clicks on the desktop reach nothing, as today). Created only for outputs whose resolved image is `Some`; destroyed when it becomes `None`. | Fills the output regardless of bar zones; never steals input or zones. No surface where there is no image, so the compositor's `appearance.background` stays the fallback without a duplicate fill. |
| Workspace tracking | `locus-ipc` client like the bar's provider: subscribe `all`, then `state`; events are triggers, each one asks for a fresh `state` once the previous is answered. Per `OutputSnapshot`: `name` → wl_output (matched by `wl_output.name`, v4), `active_workspace` → image. A surface commits only when its `(image, mode, size, scale)` changes. | Same model as §12; idle sessions commit nothing. The snapshot already carries the active workspace per output. |
| Image choice | `workspaces[active]` if set, else `default`, else none. Workspace numbers are per output (§3), so `workspace_wallpaper(3, …)` shows on any output whose active workspace is 3. | Matches "same labels on every output" for workspace definitions. Per-output images are deferred. |
| Switching | Instant: the new buffer is committed on the next state reply. | Simple and correct; crossfade needs two buffers and a timer and is deferred. |
| Config schema | `Config.wallpaper: WallpaperConfig { default: Option<Wallpaper>, workspaces: BTreeMap<WorkspaceNumber, Wallpaper> }`; `Wallpaper { path: String, mode: WallpaperMode, color: Option<Color> }` (`color` = letterbox/padding fill, `None` → `appearance.background`). `#[serde(default)]`, map keys as strings on the wire. Prelude exports `Wallpaper`, `WallpaperMode`. | Additive, defaults to "no wallpaper" so existing configs behave as now. `path` stays a string so `~/` survives serialization to the client. |
| Builder | `.wallpaper(path)` (default image, `Fill`), `.wallpaper_with(Wallpaper::new(path).mode(WallpaperMode::Fit).color("#000000"))`, `.workspace_wallpaper(n, path)`, `.workspace_wallpaper_with(n, Wallpaper)`. Bad colour or workspace `0` recorded with `#[track_caller]` like every builder input. | Same style as `.label`/`.icon` per workspace. |
| Validation | New code `wallpaper`: empty path; a path neither absolute nor starting with `~/`; a workspace number above the configured count; duplicate workspace entries cannot occur (map, last call wins, as `.label`). File existence is **not** checked (machine-specific, like output names). | Fail the build for what is always wrong; a missing file on another machine is a runtime warning. |
| Paths | The client expands a leading `~/` with `HOME` (unset → warning, image skipped). No other expansion (`$VAR`, `~user`). | What swaybg users get through the shell today, without running a shell. |
| Missing or broken image | `warn!(path, error)` once per path, the output shows the `color` (or `appearance.background`) as a solid buffer; the client keeps running. | A typo in one workspace's image must not take the others down or crash-loop the supervisor. |
| Hand-off | `WallpaperHandoff { locus, protocol, wallpaper: WallpaperConfig, background: Color }` as one JSON object on stdin (`locus_config::wallpaper`), protocol check as the bar: mismatch exits 3 (not restarted). `--config FILE` for manual runs. | Same contract as `BarHandoff`; one place to version. |
| Supervision | Generalise `bar_supervisor.rs` into `client_supervisor.rs`: `ClientSupervisor { name, env: &'static str, binary, handoff: Rc<[u8]>, … }` with the existing backoff (1 s doubling to 30 s, reset after 60 s, exit 3 stops). `BarSpec` becomes `ClientSpec { Disabled, Auto, Command }`; `HeadlessSpec` gains `wallpaper: ClientSpec` (default `Disabled`), winit/udev and `locus::run` use `Auto` (`LOCUS_WALLPAPER`, else `locus-wallpaper` beside the executable, else `PATH`). Not spawned when the config names no image. | Two copies of the same supervisor would drift; the bar's tests move with it and keep passing. |
| Ordering with autostart | The wallpaper client starts with the bar (before autostart). The template stops autostarting swaybg. | Wallpaper on screen before apps start. Two background clients would fight over the same layer; documented in the template README. |
| Install and dev | `xtask/src/install.rs` `BINARIES` gains `locus-wallpaper`; `cargo xtask run-nested` builds it and sets `LOCUS_WALLPAPER`; `dist-bin/`, `make install`, release notes list it; `CHANGELOG.md` notes "`locus-wallpaper` must come from the same tag" like the bar. | Without the binary installed beside `locus`, `Auto` finds nothing and the user sees the old symptom. |
| Version | Stays `0.1.0`. No `vX.Y.Z` tag existed, so the first release absorbs this feature; its entry went into the `## [0.1.0]` section of `CHANGELOG.md` (Added), not `## [Unreleased]`, which would place it after a release that had not happened. Released as `v0.1.0` on 2026-10-11. IPC `PROTOCOL_VERSION` and event-log `VERSION` unchanged (no wire format changes: the hand-off is new, the IPC messages are not). | CLAUDE.md versioning rule: a new backwards-compatible feature is a patch before 1.0, but with no tag the first release is still pending. |
| Testing split | Pure (client): mode geometry for each `WallpaperMode` (source/destination rects, odd sizes, portrait on landscape), choice resolution table, `~/` expansion, hand-off parse and protocol check, scaled-buffer cache eviction. PNG snapshots (`insta` binary) of each mode at scale 1 and 1.5 from small fixture images. Config: serde round trip, builder, validation errors. Compositor: supervisor tests carried over for both clients. End-to-end: the real binary against a headless compositor on real sockets, two outputs, solid-colour fixture JPEG/PNGs; asserts via a `test-support` accessor that reads the centre pixel of each `Background` shell surface's committed shm buffer. | Headless renders nothing, so the committed buffer is what the test can see. Same split as the bar's. |

## Files created / modified

```
Cargo.toml                                   member, image in workspace deps
crates/locus-config/
  src/wallpaper.rs                           WallpaperConfig, Wallpaper, WallpaperMode, WallpaperHandoff
  src/config.rs                              Config.wallpaper
  src/builder.rs                             wallpaper, wallpaper_with, workspace_wallpaper(_with)
  src/validate.rs                            wallpaper checks
  src/lib.rs                                 module + re-exports
  tests/{serde,builder,validate}.rs          new cases; default-config snapshot updated
crates/locus-wallpaper/                      NEW
  Cargo.toml
  src/main.rs                                stdin hand-off or --config FILE → run → exit code
  src/lib.rs                                 read_handoff / parse_handoff, run
  src/error.rs                               WallpaperError + code(): wallpaper_config, wallpaper_incompatible, wayland, io
  src/choice.rs                              (snapshot, config) → per-output Option<Wallpaper>
  src/image.rs                               path expansion, decode, source cache
  src/compose.rs                             mode geometry, tiny-skia composition, scaled cache
  src/ipc.rs                                 locus-ipc subscription → snapshot updates
  src/transport.rs                           SCTK layer surfaces per output, shm, fractional scale, viewport
  tests/{choice,compose,handoff}.rs          pure tests
  tests/snapshots/                           PNG snapshots per mode
  tests/fixtures/                            small solid and gradient JPEG/PNG/WebP
  tests/e2e.rs                               real binary against headless compositor
crates/locus-compositor/
  src/bar_supervisor.rs → src/client_supervisor.rs   generic supervisor, ClientSpec
  src/lib.rs                                 ClientSpec, HeadlessSpec.wallpaper, start order, test accessors
  src/state.rs                               wallpaper supervisor in LocusState, tick
  tests/bar_supervisor.rs → client_supervisor.rs     both clients
crates/locus/
  src/lib.rs                                 ClientSpec::Auto for the wallpaper, doc for LOCUS_WALLPAPER
  src/prelude.rs                             Wallpaper, WallpaperMode
xtask/src/deps.rs                            locus-wallpaper edges
xtask/src/install.rs                         BINARIES
xtask/src/main.rs                            run-nested builds and points LOCUS_WALLPAPER
deny.toml                                    only if image's tree needs an allowance
config-template/src/main.rs                  .wallpaper(WALLPAPER) replaces swaybg autostart
config-template/README.md                    wallpaper section, per-workspace example
CHANGELOG.md                                 Unreleased: Added / Fixed
```

Modified docs: `ARCHITECTURE.md` §2 (crate list, DAG, edge table), §8
(schema: `wallpaper`; validation order), §9 (`client_supervisor.rs`,
`LOCUS_WALLPAPER`), new §12a "Wallpaper (`locus-wallpaper`)", §13 (error
codes), §14 (test row); `implementation-plan.md` change table row.

---

## Phase A — Config

`wallpaper.rs` types, builder methods, validation, hand-off type,
prelude exports. Tests: default is empty and serializes to `{}`-like
defaults; builder sets default and per-workspace entries, last call wins;
`workspace_wallpaper(0, …)` and `(n > count)` and an empty or relative
path are reported with their call location; bad colour reported;
round trip through JSON; the default-config snapshot updated.

## Phase B — Client core (pure)

Crate skeleton, hand-off parsing and protocol check, `~/` expansion,
decoding and source cache, mode geometry and composition, scaled-buffer
cache, choice resolution. `cargo deny` with `image`. Tests: geometry
table per mode (including 1×1 and extreme aspect ratios, no division by
zero, no negative sizes); PNG snapshots per mode at scale 1 and 1.5;
choice table (workspace hit, default fallback, none); missing file and
corrupt file produce the solid colour and one warning; protocol mismatch
→ exit code 3.

## Phase C — Transport and IPC

SCTK layer surfaces per output, configure handling, fractional scale +
viewport (integer fallback), opaque region, empty input region, output
hotplug (surface created on new output, destroyed on removal), IPC
subscription and `state` refresh, commit only on change. Tests: e2e
against a headless compositor with two outputs: each output's
`Background` surface shows the default image's colour; `FocusWorkspace`
over IPC to a workspace with its own image changes only that output's
pixel; a workspace with no entry falls back to the default; removing all
images (config with only workspace entries, switching to an unlisted
workspace) destroys the surface; an output added later gets a surface;
an idle session commits nothing for 2 s.

## Phase D — Supervision and wiring

`client_supervisor.rs` from `bar_supervisor.rs`, `ClientSpec`,
`HeadlessSpec.wallpaper`, `locus::run`, discovery, not spawned without an
image, `run-nested`, install list, `dist-bin`. Tests: the bar supervisor
suite passes unchanged against the generic supervisor; the same backoff,
exit-3 and failed-spawn cases with a fake wallpaper script; config
without images spawns nothing.

## Phase E — Template, manual check, docs

Template: `WALLPAPER` const used by `.wallpaper(WALLPAPER)`, swaybg
autostart removed, an example `.workspace_wallpaper(SPOTIFY, …)` left
commented out in the README rather than in code. Manual, nested and on
hardware: image shows on boot, per-workspace switch on each output,
scale 1 and 1.5 sharp, portrait monitor with `Fill` and `Fit`, a missing
file shows the colour and logs once, `pkill locus-wallpaper` → back
within the backoff, a 6000×4000 JPEG decodes without stalling the bar or
the compositor, swaybg still works when started by hand with the
wallpaper client off. ARCHITECTURE.md,
implementation-plan.md, CHANGELOG.md, deviations, status with measured
test counts.

---

## Tests

- Pure first: geometry, choice, path expansion, caches, hand-off.
- PNG snapshots of composition with fixture images, no system fonts or
  files.
- Config: serde, builder, validation with call locations.
- Compositor: the supervisor suite for both clients.
- End-to-end: the real binary against a headless compositor on real
  sockets, asserting committed buffer pixels per output.
- By hand: nested and hardware checklist in phase E.

## Definition of done

- `.wallpaper(path)` in the template shows the image on every output on
  login, nested and on hardware; `.workspace_wallpaper(n, path)` switches
  the image on the output showing workspace `n`, other outputs untouched.
- A missing or corrupt image never stops the client or the session.
- `make ci` green (fmt, clippy `-D warnings` all features, tests,
  doctests, `cargo deny`, `cargo xtask deps`, template); no `unsafe`, no
  new threads in the compositor.
- ARCHITECTURE.md, implementation-plan.md, CHANGELOG.md and the template
  README updated; deviations recorded below.
- Version stays `0.1.0` (no tag yet); `CHANGELOG.md` `## [0.1.0]` lists
  the client, builder methods and template change under Added.

## Open risks to watch during implementation

- **Works nested, not on hardware:** swaybg shows on hardware today, so
  a client that shows nested but not on the udev backend points at the
  client (opaque region, viewport, fractional-scale buffer size), not the
  compositor; compare with `WAYLAND_DEBUG=1 swaybg` before touching
  `frame.rs`.
- **Memory:** many distinct 4K/5K images decode to 30–60 MB each; if a
  config with 14 distinct images is measured above ~400 MB RSS, decode
  lazily and evict sources not used by any output's last 3 buffers.
- **Decode latency on first switch:** the first visit to a workspace
  with an unseen large JPEG can take 100+ ms; the old image stays until
  the new one is ready (no blank frame). If it feels slow, decode every
  configured path at startup in the background of the client's loop.
- **`wl_output.name` (v4):** matching IPC output names to `wl_output`s
  needs v4; Smithay 0.7 advertises it. If not, fall back to
  `zxdg_output_v1.name`.
- **`image` dependency tree:** `jpeg-decoder`/`zune-jpeg` and
  `image-webp` versions may duplicate crates already in the tree;
  `deny.toml` duplicate checks may need a reviewed exception.
- **Workspace switch animation:** if workspaces later slide, an instant
  wallpaper swap will look disconnected; that is the crossfade deferral.
- **Two background clients:** a user who keeps swaybg in autostart gets
  two `Background` surfaces stacked in creation order; document, do not
  detect.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| One schema type `Wallpaper { path, mode, color }` with builder methods | Data `WallpaperImage { path, mode, color }`, builder input `Wallpaper` (`new`, `mode`, `color(&str)`) holding the recorded errors; prelude exports `Wallpaper`, `WallpaperMode` | A bad colour is recorded with its call site, which needs the builder to carry pending errors; the same split as `OutputConfig` / `Output`. |
| Workspace above the count reported under the new code `wallpaper` | `workspace_out_of_range` with context `wallpaper`, at the builder call | The same check and code bindings and rules already use; `wallpaper` keeps to path problems. |
| Scale with a tiny-skia transform and `FilterQuality::Bicubic` | Crop with `image::imageops::crop_imm`, resize with `imageops::resize` (Catmull-Rom), draw over the colour with tiny-skia at 1:1 | tiny-skia's bicubic samples without prefiltering, so downscaling a 6000-pixel photo to 1920 aliases; `imageops` widens the filter support when downscaling. tiny-skia still composes, tiles and fills. |
| IPC: subscribe `all` | Subscribe `[workspace, focus, outputs]` | Title, track and layout events cannot change an output's active workspace and would wake the client for a `state` request each. |
| `tests/fixtures/` with small JPEG/PNG/WebP files | Fixtures generated by the tests: gradients in memory for the PNG snapshots, solid JPEG/PNG/WebP files encoded into a tempdir for the end-to-end tests | No binary fixtures to keep in sync; the encoders are the same `image` crate the client decodes with. |
| No `unsafe` | Production code has none. The compositor's `test-support` accessor `background_pixel` copies 4 bytes out of the committed shm pool with one `#[allow(unsafe_code)]` block and a `// SAFETY:` note | Smithay hands out shm pool contents only as a raw pointer (as `capture.rs` already uses); the end-to-end tests need the pixels the client committed. Not compiled without `test-support`. |
| — | `ShellConfig.wallpaper`, `ValidConfig::wallpaper()`; `WallpaperConfig::{is_empty, for_workspace}` | The compositor reads the config through `ValidConfig`; the supervisor and `choice.rs` share the lookup. |
| — | `client_supervisor::Handoffs` builds both hand-offs before `into_parts` and both supervisors after the backend is chosen | Keeps `Compositor::build` under clippy's 100-line limit; one place pairs each client with its hand-off and "wanted" rule. |
| — | Test-support accessors `wallpaper_pid`, `wallpaper_spawns`, `wallpaper_restart_in`, `background_buffer_id`, `background_buffer_size`, `background_pixel` | The supervisor suite runs for both clients; the end-to-end tests assert the committed buffer. |
| — | Until the first snapshot the client shows nothing; with no `LOCUS_SOCKET` at all it shows the default image on every output | Not specified. Waiting avoids a flash of the default before a workspace's own image; a manual run under another compositor still shows something. |
| — | `locus-compositor` depends on `serde` | `ClientSupervisor::new` takes any `Serialize` hand-off. |
| Changelog entry under `## [Unreleased]` (CLAUDE.md) | Entry in the `## [0.1.0] - unreleased` section; `BarSpec` → `ClientSpec` not listed | 0.1.0 is not tagged, so this ships in it; a "Changed" against an unreleased version describes nothing users had. |
| `dist-bin/` lists the binary | Not changed | `dist-bin/` is a gitignored local output, not a tracked list; `cargo xtask install` (`BINARIES`) and `docker/dev/locus-session` (builds it, sets `LOCUS_WALLPAPER`) are. |

## Status

Implemented 2026-10-11, phases A–E in code and docs. Verified in the
dev container: `cargo fmt --check`, workspace `clippy --all-targets
--all-features -D warnings`, `locus-bar --no-default-features` clippy,
`cargo xtask deps` and the dist lint all pass; `locus-config` tests (new:
wire form, hand-off round trip, builder, validation with call sites),
`locus-wallpaper` 28 tests (4 unit, 2 choice, 13 compose incl. 7 PNG
snapshots, 3 hand-off, 6 end-to-end) and the compositor's
`client_supervisor` (7, every case for both clients) and `isolation`
(15) suites pass. Full `cargo xtask ci` green: 828 nextest tests
(the default-config wire snapshot updated for the `wallpaper` field),
doctests, `cargo deny` (advisories, bans, licenses, sources ok with
`image`'s tree; no `deny.toml` change) and `xtask template`. Released in
`v0.1.0` (2026-10-11). Pending:
the phase E manual checklist (nested, hardware, scale 1.5, portrait,
6000×4000 JPEG, `pkill locus-wallpaper`).

Revised 2026-10-11: swaybg displays the image
under Locus, so the swaybg diagnosis phase is dropped (no compositor
fault to fix) and the change is the first-party tool alone; phases
renumbered A–E.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| Crossfade / slide transition on workspace switch | Needs two buffers, a frame timer and alpha in the client; instant swap first | `compose.rs` + transport frame callbacks |
| Per-output images (`Output::new("DP-1").wallpaper(..)`) | Not asked; workspace images cover the request | `WallpaperConfig.outputs`, choice order output → workspace → default |
| Runtime change (`locusctl wallpaper set`) | Needs an IPC request and a channel to the client | `locus-ipc` request, client listens |
| Slideshow / timed rotation | Not asked | `Wallpaper` list + interval |
| Animated and video wallpapers | Heavy decoding, power cost | Out of the first-party client |
| Lock-screen image | The lock client owns its surface | — |
