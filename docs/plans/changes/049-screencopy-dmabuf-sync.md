# Change 049 Implementation Plan — Screencopy dmabuf sync

Change request: sharing the whole screen from Firefox (Google Meet,
"Use operating system settings") shows a black picture. The ScreenCast
portal (`xdg-desktop-portal-wlr` 0.8.4) negotiates a dmabuf stream
(BGRx, 1920×1080, implicit modifier) and runs without errors, so Locus
answers every `zwlr_screencopy_frame_v1.copy` with `ready`, but the
buffer holds no picture. The shm path (`grim`, `wf-recorder` with
libx264) captures correctly. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (Screencopy) and
[testing.md](../../architecture/testing.md).

## Scope recap

- A dmabuf capture sends `ready` only after the GPU has finished writing
  the buffer. Today `elements::capture` blits the offscreen render into
  the client's dmabuf with `Blit::blit` (Smithay 0.7: `glBlitFramebuffer`
  with no flush and no fence) and `run_captures` sends `ready` at once,
  so the consumer reads a buffer the blit has not reached yet: a fresh
  allocation, black. The shm path is not affected: `map_texture` waits
  for the read-back.
- The wait does not block the event loop: the capture returns a
  `SyncPoint`; `run_captures` sends `ready` when it is reached, through a
  calloop source on the exported fence fd. Without an exportable fence it
  waits on the `SyncPoint` in place; without fences at all Smithay already
  ends with `glFinish`.
- A frame destroyed while its fence is pending gets nothing; the source
  is removed. An output removed or a session locked meanwhile fails the
  frame like other waiting copies (`fail_captures`).
- Out of scope: window capture (`ext-foreign-toplevel-list` +
  `ext-image-copy-capture`, so the portal can offer single windows of any
  app); a portal config that skips the output chooser; explicit-sync
  screencopy (the wlr protocol has none).

## Sources of truth

- `wlr-screencopy-unstable-v1.xml` v3: `ready` means the buffer holds the
  frame and the client may read it.
- Smithay 0.7.0 `backend/renderer/gles/mod.rs`: `Blit::blit` issues
  `glBlitFramebuffer` and returns; `GlesFrame::finish_internal` creates an
  `EGLFence` (`Capability::ExportFence`) after `glFlush`, else
  `glFinish`s. `backend/renderer/sync/mod.rs`: `SyncPoint::{is_reached,
  wait, export}`.
- Evidence from the session that found it: `xdpw -l DEBUG` log (format
  negotiated, `streaming`, no frame errors), D-Bus trace of the portal
  `Start` (one monitor stream 1920×1080), Meet's black preview; GPU
  AMD Oland on `amdgpu`/radeonsi (implicit sync only covers submitted
  work).
- `crates/locus-compositor/src/backend/elements.rs` (`capture`),
  `src/handlers/screencopy.rs` (`run_captures`, `fail_captures`,
  `destroyed`), `src/backend/{mod,udev/mod,winit,headless}.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where the fence comes from | After the blit, a frame on the dmabuf target is finished (`Renderer::render` + `Frame::finish`), giving Smithay's `SyncPoint` | Smithay creates fences only in `Frame::finish`; a fence is ordered after every command already in the context, so it covers the blit; the `glFinish` fallback comes with it. No new GL or EGL code in Locus |
| How `ready` waits | `Backend::capture` returns `SyncPoint`; reached → `ready` now; exportable → calloop `Generic` source on the fd, `ready` when readable, source removed after; else `SyncPoint::wait` | Never blocks the loop on drivers with native fences (radeonsi, iris, NVIDIA ≥ 545); still correct elsewhere |
| shm captures | Return `SyncPoint::signaled()` | The read-back already waited |
| Frame gone while waiting | Pending fence entries keyed by frame id, dropped in `destroyed`; `is_alive` checked before `ready` | No events on a dead resource |
| Lock or output loss while waiting | `fail_captures` also fails frames waiting on a fence | Same rule as copies waiting for a frame |
| Testability | Headless backend, behind `test-support`, can return a test fence (a pipe fd, signalled by the test) for shm captures | Exercises deferral, destroy and fail paths without a GPU |
| Version | patch `0.6.1` → `0.6.2` (untagged) | Fix; no API, protocol or format change |
| Tag | Not due by the rules (no breaking, security, crash or data-loss entry, no wire format change) | Tag rules; the maintainer may still tag it for the fix |

## Files created / modified

- `crates/locus-compositor/src/backend/elements.rs` (`capture` returns
  the `SyncPoint`; dmabuf branch finishes a frame after the blit)
- `crates/locus-compositor/src/backend/{mod,udev/mod,winit,headless}.rs`
  (`capture` signature; headless test fence)
- `crates/locus-compositor/src/handlers/screencopy.rs` (fence-pending
  frames, calloop source, `destroyed`, `fail_captures`)
- `crates/locus-compositor/tests/screencopy.rs` (new cases)
- `docs/architecture/compositor.md` (Screencopy),
  `docs/architecture/testing.md` (screencopy suite)
- `Cargo.toml` (version), `CHANGELOG.md`, `docs/roadmap.md`, this plan

## Phase A — Sync point from the capture

`Backend::capture` → `Result<SyncPoint, CaptureError>`. In
`elements::capture`, after the blit into the dmabuf, render an empty
frame on the same bound target and return `finish()`'s `SyncPoint`
(check the Smithay call does not clear or change the target; if it does,
create the fence from an empty frame on the offscreen texture instead,
which is ordered after the blit in the same context). shm returns
`SyncPoint::signaled()`. winit and udev pass it through.

## Phase B — Deferred `ready`

In `run_captures`, success with a reached sync sends `ready` as now.
Otherwise export the fence fd and insert a oneshot calloop source that
sends `ready` (flags, damage, timestamp taken at capture) if the frame is
alive; store its `RegistrationToken` with the frame id. No fd →
`SyncPoint::wait()`, then `ready`. `destroyed` removes the source;
`fail_captures` fails and removes waiting ones too.

## Phase C — Tests, docs, record

Headless test fence and the tests below; `make ci`; manual check on the
maintainer's machine; compositor.md, testing.md, changelog, roadmap,
status.

## Tests

- Headless (`tests/screencopy.rs`), with the test fence:
  - `copy` with an unsignalled fence: no `ready` after several
    dispatches; signalled → exactly one `ready`, buffer filled.
  - Frame destroyed while waiting: no event, no panic, source removed
    (a second capture still works).
  - Lock while waiting → `failed`; output removed while waiting →
    `failed`.
  - Signalled before `run_captures` returns → `ready` in the same
    dispatch (current behaviour kept).
- Existing screencopy and `isolation.rs` ("mid capture") suites pass.
- By hand (udev, the maintainer's AMD machine): Meet in Firefox, whole
  screen through the portal shows the live screen; moving windows and
  switching workspaces updates it; stopping and restarting the share
  works; `grim` still correct.

## Definition of done

- `make ci` green; the manual Meet check shows the screen.
- `Cargo.toml` at `0.6.2`; `CHANGELOG.md` `## [0.6.2] - <date>
  (untagged)`, `### Fixed`: screen sharing through the portal (GPU
  buffers) no longer shows a black picture.
- compositor.md Screencopy says `ready` follows the GPU fence;
  testing.md lists the new cases.
- Roadmap row 049 `done`; status filled.

## Open risks to watch during implementation

- **Cause not proven yet.** The missing sync is the evident gap, but the
  black picture could also come from the import of the implicit-modifier
  dmabuf (tiling) or the `Abgr8888` → `Xrgb8888` blit. If the manual
  check is still black after Phase B: test the portal with
  `force_mod_linear=1` in its config, log the blit's GL error and the
  import, and record what the next cause is as a deviation before going
  on.
- **Empty frame side effects.** Smithay's `render` may set a viewport or
  clear; checked in Phase A (fallback named there).
- **Fence export unsupported** on some drivers: the blocking
  `SyncPoint::wait` path; measure its cost on the AMD machine at 60 fps.
- **Buffer reuse.** The portal re-queues buffers; a second `copy` into a
  buffer whose previous fence is pending is ordered by the same GL
  context, so no extra handling is planned.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |

## Status

done: live-checked by the maintainer in daily use, no bugs found
(2026-11-27).

implemented, live check pending (2026-11-24). Phases A
and B as planned: Smithay's `render` sets viewport, scissor and blend
and does not clear, so the empty frame on the dmabuf target is used.
Phase C: headless test fences (`Compositor::capture_fences`,
`signal_capture_fences`) and the five new `screencopy.rs` cases pass;
`make ci` green (1195 tests). A first run failed
`xwayland::xterm_maps_as_a_tile` and
`locus-bar::script::a_failing_continuous_script_is_restarted` on
timeouts under load; both pass alone and the rerun was green. The
manual Meet check is the maintainer's.

Correction 2026-12-10: portal 0.8.4, installed since 2026-11-08, stops
after one frame of `wlr-screencopy` whatever Locus sends, so a live check
with it cannot have shown the picture updating ("moving windows and
switching workspaces updates it"). The fence fix stands; updates come
with [064-image-copy-capture](064-image-copy-capture.md).

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Window capture (`ext-foreign-toplevel-list`, `ext-image-copy-capture`) | Feature, not this fix; the portal offers monitors only today | Own change |
| Portal config skipping the output chooser | Config-only, separate | `dist/` or user config, on request |
