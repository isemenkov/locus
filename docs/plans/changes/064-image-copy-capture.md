# Change 064 Implementation Plan — Image copy capture

Change request: sharing the screen in Google Meet (Firefox) shows a
still picture that never updates, and single windows cannot be chosen.
Add `ext-image-copy-capture-v1` with output and window sources, so
`xdg-desktop-portal-wlr` uses its working capture path and offers
windows. Listed in [roadmap.md](../../roadmap.md#change-requests).
Builds on [compositor.md](../../architecture/compositor.md) (Screencopy),
[testing.md](../../architecture/testing.md) and
[049-screencopy-dmabuf-sync](049-screencopy-dmabuf-sync.md).

## Cause

The still picture is a bug in `xdg-desktop-portal-wlr` 0.8.4 (Arch's
current package), not in Locus. The portal drives its PipeWire stream
itself and must call `pw_stream_trigger_process` after each frame. Its
`ext-image-copy-capture` backend does; its `wlr-screencopy` backend does
not, so it captures one frame and stops. Locus offers only
`wlr-screencopy`.

Measured on 2026-12-10 in the maintainer's session, with a second 0.8.4
portal on a private D-Bus and a counting PipeWire consumer (shm buffers):

| Run | Frames |
| --- | --- |
| `wf-recorder` on Locus directly, 6 s | 274 distinct |
| Portal 0.8.4, 10 s | 1, then 0; Locus sent `ready`, the portal sent no further request |
| Portal 0.8.4 with the missing call preloaded, 8 s | a new picture every second, up to 30 fps |
| PipeWire 1.6.10 instead of 1.6.12 | 1, then 0 |

Windows are missing because the portal offers them only to compositors
with `ext-image-copy-capture-v1` and
`ext_foreign_toplevel_image_capture_source_manager_v1`.

## Scope recap

- New globals, all version 1: `ext_image_copy_capture_manager_v1`,
  `ext_output_image_capture_source_manager_v1`,
  `ext_foreign_toplevel_list_v1`,
  `ext_foreign_toplevel_image_capture_source_manager_v1`.
- Output capture shows what `zwlr_screencopy_manager_v1` shows.
- Window capture shows one window's content without border, rounded
  corners, dimming or whatever covers it, also when it is on another
  workspace, scrolled away or in a hidden scratchpad.
- `zwlr_screencopy_manager_v1` stays as it is for its other clients.
- Out of scope: cursor capture sessions with content, partial damage,
  a Locus share picker, hiding chosen windows from capture, an indicator
  that a share is running, fixing or packaging the portal.

## Sources of truth

- `ext-image-copy-capture-v1.xml`, `ext-image-capture-source-v1.xml`,
  `ext-foreign-toplevel-list-v1.xml` in `wayland-protocols` 0.32.13.
- Smithay 0.7.0: `wayland/foreign_toplevel_list` exists; there is no
  image copy capture or capture source module.
- `xdg-desktop-portal-wlr` v0.8.4: `src/screencast/ext_image_copy.c`
  (session, failure handling), `wlr_screencast.c` (which globals select
  which backend), `chooser.c` (which chooser runs).
- Upstream: [issue 411](https://github.com/emersion/xdg-desktop-portal-wlr/issues/411),
  [PR 399](https://github.com/emersion/xdg-desktop-portal-wlr/pull/399)
  (the missing call). Another compositor took this
  route: [solium PR 388](https://github.com/Lilium-Linux/solium/pull/388).
- `crates/locus-compositor/src/handlers/screencopy.rs`, `capture.rs`,
  `backend/elements.rs` (`capture`), `frame.rs`, `present.rs`,
  `effects.rs` (`suspended`), `handlers/xdg_shell.rs` (map, unmap,
  properties).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Fix on our side | Add the protocol instead of waiting for a portal release | Windows need it anyway; works with the portal installed today. A newer portal alone would fix only the still picture |
| Implementation | Capture and source protocols on the generated server bindings, like `screencopy.rs`; toplevel list from Smithay | Smithay 0.7.0 has only the list. No new dependency: the bindings come through `smithay::reexports::wayland_protocols` |
| Shared code | Buffer check, fence wait and pending list move from `screencopy.rs` to a module both protocols use; each protocol keeps its own events | One capture path, one place for the GPU fence rules of change 049 |
| When a frame is captured | Each session keeps a `changed` flag, set at creation and by every change of its source, cleared by a capture. `capture` with the flag set is served at once, else it waits | The protocol wants the first frame at once. A change that happens between two captures must not be lost, or the last update before the screen goes idle never arrives |
| Damage | Always the whole buffer, client damage validated and otherwise ignored | Every capture copies everything, as today |
| Buffer constraints | shm `Xrgb8888` and `Argb8888`; with a GPU the primary render node and `Xrgb8888` with the modifiers it can both render to and import | The protocol needs explicit device and modifiers; `import_dmabuf` runs before the capture binds the buffer |
| Size or scale change | New constraints first, then `failed(buffer_constraints)` for a waiting frame | The portal renegotiates on new constraints; failing first would leave it without a new size |
| Locked session, output off, inactive VT | Frames wait, nothing is sent, `changed` is set on return | The protocol lets a frame wait. The portal ends the share on `failed(unknown)`. No lock screen or hidden content leaks |
| Source gone | `stopped` on the session, `failed(stopped)` for its frame, for a removed output or an unmapped window | As specified |
| Window picture | Window geometry × scale of its workspace's output; its surface tree and its popups cut to that size, on the background colour, no decorations | The protocol asks for the toplevel's content; independent of layout, animations and clipping |
| Hidden windows keep drawing | While a window session exists the window is not told `suspended`, and gets frame callbacks after each of its captures when no output draws it | Hidden windows get neither today, so browsers stop painting and the share would freeze on a workspace switch. The capture rate bounds the extra work |
| Cursor in window capture | With `paint_cursors`, drawn when the pointer is on that window; moving it sets `changed` | Same as output capture from the viewer's side |
| Cursor sessions | Accepted; their capture session gets `stopped` at once | The request must be answered; the portal does not use it |
| Listed windows | Every window from its first buffer until it unmaps, title and app id kept current | The moment `wm` places it. Pending windows have nothing to show |
| Who may use it | Every client | Same trust as screencopy, data control and IPC today |
| Choosing a source | Left to the portal | It runs `slurp` when an app asks for monitors only, else the first installed menu of `wmenu`, `wofi`, `rofi`, `bemenu`, `mew`, `fuzzel`. The template README names this |
| Version | Patch, `0.7.1` → `0.7.2`, untagged | Backwards compatible feature before 1.0; no config, IPC or event log change; no tag rule applies |

## Files created / modified

- `crates/locus-compositor/src/handlers/image_copy_capture.rs` (new):
  manager, session, frame, cursor session.
- `crates/locus-compositor/src/handlers/image_capture_source.rs` (new):
  output and window sources.
- `crates/locus-compositor/src/handlers/foreign_toplevel_list.rs` (new).
- `crates/locus-compositor/src/handlers/{mod,screencopy,session_lock,xdg_shell,compositor}.rs`.
- `crates/locus-compositor/src/capture.rs` (shared pending and fence
  code), `state.rs`, `windows.rs` (list handle), `effects.rs`
  (`suspended`), `pointer.rs` (cursor over a captured window).
- `crates/locus-compositor/src/backend/{mod,elements,headless,winit}.rs`,
  `backend/udev/{mod,device}.rs` (window capture, dmabuf constraints).
- `crates/locus-compositor/tests/image_copy_capture.rs`,
  `tests/foreign_toplevel_list.rs` (new); `tests/isolation.rs`.
- `docs/architecture/{compositor,testing,polkit}.md`,
  `config-template/README.md` (screen sharing), `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`, this plan.
- `docs/plans/changes/049-screencopy-dmabuf-sync.md` (status) and its
  roadmap row: see Phase E.

## Phase A — Shared capture code

Move the buffer check, the fence wait and the list of waiting captures
out of `screencopy.rs`, with the protocol's answer (`ready` or `failed`)
behind an enum. No behaviour change: the `screencopy` suite passes
unmodified.

## Phase B — Output capture

Output source manager, capture manager, session and frame. Constraints
are sent inside `create_session`, because the portal reads them after one
roundtrip. `render_dirty` marks the sessions of an output `changed` when
the frame had damage and serves waiting frames. Protocol errors:
`invalid_option`, `duplicate_frame`, `no_buffer`,
`invalid_buffer_damage`, `already_captured`, `duplicate_session`.
Phase B alone fixes the still picture.

## Phase C — Window list

`ForeignToplevelListState`: a handle on the first buffer, title and app
id with the property changes, removal on unmap.

## Phase D — Window capture

- Window source from a list handle; a handle already closed gives a
  source whose session is `stopped`.
- `Backend::capture_window`: draws the surface tree and popups offscreen
  at the window's size and copies it like `elements::capture`. Headless
  fills the background colour and records the window and size.
- A commit in the window's surface tree or popups sets `changed`.
  Waiting window captures run at the end of the loop turn, without an
  output frame.
- Frame callbacks after a capture and the withheld `suspended` state, as
  decided above; both end with the window's last session.

## Phase E — Docs and record

- compositor.md gets an "Image copy capture" entry; testing.md the new
  suites; polkit.md's note on capturing the overlay names both
  protocols.
- Template README: windows and monitors can be shared, and a menu
  program is needed for the choice.
- Change 049 is recorded as live-checked with the portal. Portal 0.8.4
  was already installed on that date and stops after one frame, so the
  check cannot have covered updates ("moving windows and switching
  workspaces updates it"). Its status and roadmap row get a line saying
  so and pointing here. Its fence fix stays valid.

## Tests

Headless, in the container:

- Output session: constraints in one batch ending with `done`; first
  capture served at once with full damage; second waits for a change; a
  change between captures is served at once; 10 captures in a row across
  10 changes (the reported bug, from the compositor's side).
- Buffer of the wrong size → `failed(buffer_constraints)`; mode or scale
  change → new constraints before the failure.
- Locked, powered off: the frame waits and is served afterwards. Output
  removed: `stopped` and `failed(stopped)`.
- Test fences of change 049: `ready` once and only after the signal;
  frame or session destroyed while waiting gets nothing.
- One test per protocol error; cursor session gets `stopped`.
- List: existing windows on bind, new, retitled and closed ones, no entry
  for a pending window.
- Window session: size from geometry × scale; a commit on a hidden
  workspace is captured; frame callbacks and no `suspended` while
  captured, both back to normal after; resize; unmap → `stopped`.
- `isolation.rs`: a client vanishing mid capture; capture requests join
  the random operations.

Commands: `cargo test -p locus-compositor`, `cargo clippy -p
locus-compositor --all-targets`. Full check left to CI.

By hand, after the maintainer rebuilds their config and restarts the
session (the portal must start after Locus to see the new globals):

1. The private portal run from "Cause" against portal 0.8.4: frames keep
   coming while the screen changes, for a monitor and for a window.
2. Firefox, Google Meet, "Use operating system settings", seen from a
   second participant: the monitor updates for 5 minutes, through moving
   windows and workspace switches; a window updates, also after switching
   to another workspace and after a resize; closing it ends the share.
3. Lock and unlock during a share: the picture holds, then continues.
4. `grim`, `flameshot` and `wf-recorder` still work.

## Definition of done

- The tests above and clippy pass; hand checks 1 to 4 pass with portal
  0.8.4.
- `zwlr_screencopy_manager_v1` tests pass unmodified.
- `Cargo.toml` at `0.7.2`; `CHANGELOG.md` has `## [0.7.2] - <date>
  (untagged)` with Added (window sharing, the protocols) and Fixed
  (shares through `xdg-desktop-portal-wlr` 0.8.4 no longer stop after the
  first frame).
- Docs of Phase E updated; roadmap row and status filled.

## Open risks to watch during implementation

- **The ext path of portal 0.8.4 is read, not yet run, against Locus.**
  Hand check 1 runs right after Phase B, before the window phases start.
  If it stalls too, stop and report.
- **Old GPU.** The maintainer's AMD Oland may offer only the implicit
  modifier. If the portal cannot allocate from it, offer linear as well
  or fall back to shm, and record it.
- **Resize.** On `failed(buffer_constraints)` portal 0.8.4 does not ask
  for another frame by itself; it must restart through the renegotiation
  the new constraints cause. Upstream
  [PR 407](https://github.com/emersion/xdg-desktop-portal-wlr/pull/407)
  reports freezes and disconnects on window resize. If it happens, record
  it as a portal limit, not with a workaround in Locus.
- **`grim` 1.5 may prefer the new protocol.** While locked it would then
  wait until unlock instead of failing at once.
- **Window titles** become readable by every Wayland client through the
  list; IPC already gives them to every local program.
- **Frame callbacks for hidden windows** must not reach windows no one
  captures, or idle cost returns; `damage.rs` guards it.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Frame callbacks for a hidden window after each of its captures | Also while a capture of it waits | A capture made just before the window hid left a callback that neither the output nor the next capture would send, and the share froze. Found by the portal run on the GPU; `a_window_hidden_before_its_frame_callback_keeps_drawing` covers it |
| A frame whose session is destroyed while it waits gets nothing | It is still served; only destroying the frame cancels it | The protocol: destroying a session does not affect its frames |
| While locked nothing is sent | A picture made before the lock still gets its `ready` when its fence signals | It shows nothing of the locked session |
| Hand check 1 in the maintainer's session with the installed portal | Portal 0.8.4 from the package cache, unpacked outside the system, against a headless Locus and against a release build nested in a headless weston on the Intel GPU | 0.8.2 has been installed since 2026-12-10 14:52. The udev backend and the AMD card were not run |
| `frame.rs` and `damage.rs` not listed as modified | `frame.rs` builds the window's picture; `damage.rs` guards that hidden windows no one captures get no callbacks; `tests/common/mod.rs` reads protocol errors | Needed by Phase D and the tests |

## Status

Implemented 2026-12-10 (`0.7.2`, untagged), hand checks pending. The
`locus-compositor` tests and clippy pass; the full check is left to CI.

Hand check 1, portal 0.8.4 at 30 fps for 10 s:

| Locus | Source | Buffers | Frames |
| --- | --- | --- | --- |
| Headless | monitor | shm | 286 |
| Headless | window, its workspace hidden after 5 s | shm | 298 |
| Nested, Intel GPU | the same | shm | 298, all different |
| Nested, Intel GPU | the same | dmabuf, linear | 298, all different |
| Nested, Intel GPU | monitor, an empty workspace shown after 5 s | dmabuf, linear | 117, then none as nothing changed |

Open: hand check 1 on the maintainer's session (udev, AMD) and hand
checks 2 to 4.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Cursor sessions with content | No client here uses them | Own change |
| Partial damage and partial copies | Optimisation; needs per-session damage history | Own change, if sharing costs too much |
| Sharing indicator in the bar, windows excluded from capture | Features beyond the request | Own changes |
