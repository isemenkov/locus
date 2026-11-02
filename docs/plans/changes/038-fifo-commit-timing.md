# Change 038 Implementation Plan — FIFO and commit timing

Change request: Vulkan clients on Mesa (Glyph through `wgpu`, games,
other GPU apps) get the conformant FIFO present path. Since Mesa 24.3
the Wayland WSI implements `VK_PRESENT_MODE_FIFO_KHR` with `fifo-v1`
and `commit-timing-v1` when the compositor offers them; without them
it falls back to waiting on frame callbacks, which Locus sends only to
surfaces drawn in a frame, so a client on a hidden workspace can stall
in `vkQueuePresentKHR` until it is shown. Found in Glyph's research
("Frame pacing and keyboard input on Locus", Glyph `docs/research/`).
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (protocols, frame
pacing, `present.rs`).

## Scope recap

- Two globals, always on:
  - `wp_fifo_manager_v1`: a surface can set a FIFO barrier on a commit
    and wait for the previous barrier to clear before the next commit
    applies.
  - `wp_commit_timing_manager_v1`: a commit can carry a target
    presentation time; the compositor applies it no earlier than that.
- Barriers clear on the output refresh that presented the surface:
  udev on the flip's vblank (where `present.rs` holds feedback today),
  winit and headless when the frame is presented.
- Surfaces not drawn on any output (hidden workspace, scratchpad
  closed, fully off-screen) do not keep the client blocked: their FIFO
  barriers clear on each refresh of the output they were last on, or
  on a fixed fallback tick when they have none. This is what the
  protocol allows ("the compositor may clear barriers of surfaces that
  are not visible") and what stops the stall.
- Commit timing targets are applied on the first frame whose expected
  presentation time is at or after the target; a target in the past
  applies on the next frame.

Out of scope: `wp_tearing_control_v1` (no tearing in Locus),
`wp_linux_drm_syncobj_v1` (separate change; explicit sync), VRR, a
config switch for the globals, IPC or bar changes.

## Sources of truth

- `fifo-v1.xml`, `commit-timing-v1.xml` (wayland-protocols, staging).
- smithay 0.7.0: `wayland::fifo`, `wayland::commit_timing` and their
  blocker integration with `wayland::compositor` (commit blockers,
  `add_blocker`, `blocker_cleared`); anvil's wiring of both in its
  state and render loop.
- Mesa `src/vulkan/wsi/wsi_common_wayland.c` (how the client uses
  both: FIFO barrier per present, `set_timestamp` from the present
  time).
- `crates/locus-compositor/src/{state,present}.rs`,
  `handlers/{mod,compositor}.rs`, `backend/{udev,winit,headless}.rs`,
  the pacing in `compositor.md`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Globals | Both, always advertised | No security concern: they only delay the client's own commits. Mesa uses them only together for FIFO |
| Where barriers clear | Same point frame callbacks go out (`present.rs`), per output | One clock for feedback, callbacks and barriers |
| Hidden surfaces | Clear their barriers on every refresh of their last output; without an output, a 1 s fallback tick | Prevents the occluded-window stall; 1 s matches Mesa's own minimum-progress guarantee |
| Commit timing clock | `CLOCK_MONOTONIC`, the presentation clock `wp_presentation` already reports | Protocol requires the presentation clock |
| Lock | Lock surfaces handled like any other surface | Nothing special in the protocols |
| Dependencies | None new; smithay 0.7.0 has both modules; test clients use `wayland-protocols` `staging` (check the feature is on in dev-dependencies) | No `deny.toml` change |
| Wire formats | No IPC, event log or config change | Protocol support only |
| Version | patch, next after 037 (`0.5.24` if 037 lands first, else `0.5.23`) (untagged) | New backwards-compatible feature |
| Tag | Not made due by this change | No **Breaking:** entry, no wire format change |

## Files created / modified

- `crates/locus-compositor/src/state.rs` (both manager states)
- `crates/locus-compositor/src/handlers/{mod,fifo}.rs` (delegates,
  handler impls if smithay needs any)
- `crates/locus-compositor/src/present.rs` (clear FIFO barriers and
  release due commit timers with the frame callbacks)
- `crates/locus-compositor/src/frame.rs` or the event loop (fallback
  tick for surfaces without an output)
- `crates/locus-compositor/tests/fifo.rs`, `tests/common/mod.rs`
  (fifo and commit-timing test client)
- `docs/architecture/compositor.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Globals

`FifoManagerState` and `CommitTimingManagerState` created in
`LocusState::new`; delegate macros. A client can bind both and set a
barrier; nothing clears yet (test asserts the second commit is held).

## Phase B — Clearing on present

In `present.rs`, alongside `send_frames`, signal the FIFO barriers and
the due commit timers of every surface in the frame, for presented and
discarded frames alike. udev: at the vblank where feedback is
presented; winit and headless: when they present. `drop_frame` keeps
barriers for the next frame, as it keeps callbacks.

## Phase C — Hidden surfaces

Surfaces mapped but not in the frame: clear their barriers on each
refresh of the output they were last presented on (track it per
surface, smithay's surface primary output or Locus's own). Surfaces
with no output (never shown, or their output went away): a 1 s timer
clears barriers. No frame callbacks change: hidden surfaces still get
none.

## Phase D — Docs

`compositor.md` protocol list and a paragraph in frame pacing (where
barriers clear, hidden surfaces, the fallback tick), changelog,
version, roadmap row, status.

## Tests

- Both globals advertised.
- FIFO: a client commits with a barrier, then a second commit waiting
  on it; the second applies only after the next presented frame of the
  surface's output (headless backend, frames driven by the test).
- Discarded frame (no damage) still clears the barrier.
- Hidden surface: window moved to a hidden workspace, two FIFO commits;
  the second applies on the next refresh of its last output without
  the window being drawn, and the window gets no frame callback.
- Surface with no output: barrier clears after the fallback tick
  (time driven by the test clock if the loop allows, else bounded wait).
- Commit timing: a commit with a target 2 frames ahead applies on the
  frame at or after the target, not earlier; a past target applies on
  the next frame.
- Client destroys the surface while a commit is blocked: no panic, no
  leaked blocker.
- Manual (`make nested` and the maintainer's udev session): `vkcube`
  with FIFO and Glyph once it renders; move each to a hidden workspace
  and back, no stall; `WAYLAND_DEBUG=1` shows `wp_fifo_v1` in use.

## Definition of done

- Phases A–D landed; `make ci` green; manual `vkcube` check noted in
  status.
- `Cargo.toml` at the next patch version; `CHANGELOG.md`
  `## [x.y.z] - <date> (untagged)`, Added: `fifo-v1` and
  `commit-timing-v1` for Vulkan FIFO presentation.
- Roadmap row 038 `done`; status filled.

## Open risks to watch during implementation

- Change 036 is uncommitted and 037 planned at planning time; the
  version number follows whichever lands first.
- smithay's blocker model: a blocked commit holds later commits of the
  same surface and, through subsurface sync, its parent's. Check that a
  stuck barrier on a subsurface cannot freeze a whole window.
- Whether current Mesa without these protocols still stalls when
  occluded is not verified; check with `vkcube` on a hidden workspace
  before Phase B to have a baseline for the manual test.
- udev holds frames until vblank; barriers must not clear before the
  flip they belong to, or FIFO degrades to mailbox-like pacing.
- `make nested` (winit backend) presents at the host's pace; timing
  tests use headless.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Barriers signalled from the surface's current state at present | Taken at render with the presentation feedback, signalled at present or discard, given back on a dropped frame | On udev a commit applied between render and vblank would otherwise clear at a flip that does not show it (the open risk) |
| Hidden surfaces cleared on every refresh of their last output | A commit setting a barrier on a surface the output's latest frame did not draw arms a timer of that output's refresh interval (1 s without an output or a mode refresh); surfaces the previous frame drew and this one does not clear with this frame; power off and output removal clear their last frame's barriers | Locus renders on demand: an idle output has no refresh to hook. The timer gives the same pace without drawing |
| Commit timers released with the frame callbacks only | Also a pre-commit hook that arms a timer at the target; at present they clear up to `time + refresh` on vblank (udev), `time` on headless and winit | A timed commit is held, so its own commit never schedules a frame; on backends without vblank the next frame can follow at once |
| Phase A test that the held commit stays held | Holds asserted in the hidden, never-shown and commit-timing tests | Headless renders and presents in the same turn, so on a shown surface the barrier clears within the dispatch that set it |
| Test client in `tests/common/mod.rs` | All in `tests/fifo.rs`, plus `Compositor::monotonic()` in the test API | Nothing shared with other suites; tests need `CLOCK_MONOTONIC` for commit targets |
| `frame.rs` or the event loop for the fallback tick | calloop timers per commit in `handlers/fifo.rs` | No loop-wide tick needed |
| Version `0.5.23`/`0.5.24` | `0.5.28` | 036 and 037 landed first |

## Status

done in 0.5.28 (untagged); `make ci` green (`cargo deny` ok, 8 new
tests in `tests/fifo.rs`).
Not done: the manual `vkcube` and Glyph checks in `make nested` and on
the maintainer's udev session, and the pre-change baseline of a hidden
`vkcube` on current Mesa.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| `wp_tearing_control_v1` | Locus does not tear | Own change if a game needs it |
| `wp_linux_drm_syncobj_v1` (explicit sync) | Separate protocol with its own driver requirements | Own change |
| Per-client control of the globals | They only delay the client itself | Not needed |
