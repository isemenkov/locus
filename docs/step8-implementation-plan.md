# Step 8 Implementation Plan — Compositor bring-up (winit)

Detailed plan for `locus-compositor` (winit + headless backends) and the
`locus` composition root per [implementation-plan.md](implementation-plan.md).
Builds on [step 7](step7-implementation-plan.md) (its deviations table is
the baseline). Background: [ARCHITECTURE.md](ARCHITECTURE.md) sections 2
(DAG, purity rules), 6 (`Event`/`Effect` contract, effect order, focus
stack, configure carries size only), 8 (key binding contract,
`ValidConfig::into_parts`, `run`), 9 (compositor shell layout), 13
(errors, `tracing`) and 14 (compositor integration tests).

## Scope recap

Step 8 is the first impure step: real Wayland clients drive `wm::State`
inside a nested compositor. Covered:

- **Event loop:** calloop owns `LocusState` (`wm::State` + Smithay
  protocol states + window map); one thread, no locks.
- **Backends:** `Backend` trait with `winit` (nested, GLES) and
  `headless` (no GPU, for tests and CI). `udev` stays step 13.
- **Protocols:** `wl_compositor`, `wl_subcompositor`, `wl_shm`,
  `xdg_shell` (toplevels + popups), `wl_seat` (keyboard only),
  `wl_output` + `xdg_output`. Nothing from step 14.
- **Translation:** handlers turn protocol traffic into `wm::Event`
  (map, unmap, props, size, outputs); `input.rs` turns key presses into
  `Action` through `bindings.rs`.
- **Effects executor** for every `wm::Effect`: configure, keyboard focus,
  close, spawn, redraw, exit. `Broadcast` is traced and dropped until
  step 10; `StartAnimation` is stored but drawn settled until step 9.
- **Drawing:** first solid rects per scene tile (proves placement without
  client buffers), then real client surfaces with Smithay's built-in
  elements. No borders, corners, shaders or damage work (step 9).
- **`locus` crate:** `run(Config)` validates, builds the compositor,
  runs it, exits with its result; autostart; `tracing` subscriber.
- **Tests:** in-process `wayland-client` test clients against the
  headless backend.

Out of scope: pointer input, pointer focus, cursor (step 13 brings
libinput; winit pointer events are ignored). IPC server and bar
supervisor (steps 10–11). Layer-shell, decorations, activation, dmabuf
and every other step 14 protocol. XWayland (step 15). Custom render
elements, damage tracking, animated drawing (step 9). Multiple winit
windows / outputs (the headless backend covers multi-output in tests).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Dependencies | `smithay` (latest release, pinned at implementation; git rev only if a needed fix is unreleased) with `wayland_frontend`, `desktop`, `renderer_gl`, `backend_winit` behind `locus-compositor`'s `winit` feature; `tracing`, `tracing-subscriber` (`env-filter`); dev-deps `wayland-client` + `wayland-protocols` (`client`, `staging` off). calloop comes through `smithay::reexports`, not a direct dep. All in `[workspace.dependencies]`. | One Smithay version decides the calloop/wayland-server versions; a second direct dep would only invite duplicate versions in `deny`. |
| Features | `locus-compositor`: `default = ["winit"]`, `winit`, (`udev` reserved). `headless` is always compiled (no extra deps, needed by tests). `locus` forwards `winit`. | Tests and CI never need a display server; `cargo test --no-default-features` still exercises everything but the winit window. |
| DAG | Unchanged. `locus-render` stays a dependency but unused until step 9; step 8's drawing uses Smithay's `SolidColorRenderElement` and `WaylandSurfaceRenderElement` from `frame.rs`. | §2 says only `locus-render` contains GPU code; Smithay's stock elements are not Locus GPU code, and step 9 replaces them in one place. |
| `Backend` trait | `trait Backend { fn outputs(&self) -> &[OutputInfo]; fn render(&mut self, output, &[Element]) -> Result<RenderOutcome>; fn kind(&self) -> &'static str; }`, enum-dispatched `AnyBackend { Winit, Headless }` (no `dyn`, matching `layout`'s style). Backends push input and output changes into `LocusState` through calloop sources, not through the trait. | Event sources are inherently calloop-shaped; the trait only covers what `frame.rs` and startup need. |
| Headless backend | No renderer: `render` records the element list (window ids + rects + solid colours) per output and sends frame callbacks. Outputs created from a test-supplied list; `add_output` / `remove_output` / `press(mods, key)` helpers for tests. | Lets tests assert what *would* be drawn without a GPU; a pixman renderer can be added later if pixel tests are wanted. |
| Winit output | One output named `winit`, area = window size in logical px (scale from winit's scale factor, rounded to 1 / 120), position `0,0`. Resize → `OutputChanged`; close request → `Action::Quit`. | Matches what `wm` expects from a real output; quitting via the window close keeps a nested session easy to leave. |
| Window identity | `windows.rs`: `WindowId` from a monotonic `NonZeroU64` counter, bidirectional `HashMap<WindowId, Window>` / surface → id. Ids are never reused. | `wm` and later IPC treat ids as stable; reuse would alias a closed window with a new one in event logs. |
| What "mapped" means | `WindowMapped` on the toplevel's **initial commit** (before any buffer), with props read from `xdg_toplevel` state; the initial configure is sent after `handle` returns, with the size from the `Configure` effect. The window is drawn once it has a buffer. `WindowUnmapped` on toplevel destroy or a null-buffer commit. | Clients set `app_id`/`title` before the initial commit; mapping then means the first configure already carries the tile size, so no resize flash. Placement is decided once (rules at map only). |
| Props mapping | `app_id`, `title` → `WindowProps`; `parent` from `xdg_toplevel.set_parent` (resolved to `WindowId`); `min_size`/`max_size` from the committed toplevel state (0 = unset); role `Toplevel`. Later `set_title` / `set_app_id` / `set_parent` → `WindowPropsChanged`; every commit with a changed geometry size → `WindowSizeChanged`. | `wm`'s dialog detection needs parent and fixed size; it ignores sizes for tiles itself, so the shell need not filter. |
| Popups | Tracked with Smithay's `PopupManager`, positioned by the client-requested positioner, constrained to the output; never reach `wm`. | Popups are part of their parent's surface tree, not windows. |
| Configure executor | `Configure { size, visible }` → `toplevel.with_pending_state(size)`, plus `xdg_toplevel` `suspended` state when `!visible` (if the client's version supports it), then `send_pending_configure()` once per window per `handle` batch. States `tiled_left/right/top/bottom` always set; `activated` follows keyboard focus. | Tiles are always tiled; `suspended` lets hidden clients stop rendering; batching avoids two configures when size and activation change together. |
| Keyboard focus | `SetKeyboardFocus(id)` → `keyboard.set_focus(surface)`; `None` → no focus. Activation states updated on old and new window. | Focus is derived by `wm` (§6 focus stack); the shell only applies it. |
| Close | `RequestClose(id)` → `toplevel.send_close()`. No kill timeout. | §6 "close is a request"; force-kill is a later decision with a binding of its own. |
| Spawn | `std::process::Command` with `process_group(0)`, `WAYLAND_DISPLAY` set to Locus's socket, stdin null, stdout/stderr inherited; children kept and reaped by `try_wait` on a 1 s calloop timer (the same timer drives `Event::Tick`). Spawn failure logs `error!` with the argv. | No `unsafe` (`pre_exec`), no `nix`; a 1 s tick is well inside `scratchpad_timeout` granularity. |
| Exit | `Exit` → `LoopSignal::stop()`; `run` returns `Ok(())`. Live children are left running (they lose their display and exit). | Matches every Wayland compositor; killing the user's processes is surprising. |
| Redraw | `Redraw(output)` marks the output dirty; dirty outputs render on the next loop idle; winit renders on its own redraw request too. One frame per dirty output per loop turn. | No frame pacing work before step 9; idle rendering coalesces bursts of effects. |
| Drawing order | Background solid colour (`appearance.background`), then the scene's tiles, then overlays bottom to top, each window's popups above it. Phase D draws each tile as a solid rect (`border.active` for focus, `border.inactive` otherwise); phase E replaces the rect with the client surface, keeping the rect for windows without a buffer yet. Positions from `State::scene`, never from configure sizes. | §6 "configure carries size only"; solid rects let placement bugs be seen before buffers complicate things. |
| Bindings | `bindings.rs`: `Keymap { HashMap<(Modifiers, Keysym), Action> }` built once from `ShellConfig::bindings`, keysym folded to lower case exactly as `Binding::chord` (§8). Lookup per §8 contract: every held modifier (`SUPER`, `ALT`, `CTRL`, `SHIFT` from xkb's effective mods, ignoring Lock/NumLock) + the key's level-1 keysym in the active layout, lowercased. | Same normalisation on both sides is the only way `SUPER+SHIFT+1` and `SUPER+SHIFT+a` match. |
| Key handling | In Smithay's keyboard `input` filter: a press that matches → `Event::Action`, `FilterResult::Intercept`, and the keycode is remembered so its release is intercepted too; non-matching keys go to the focused client. Repeat of an intercepted key re-runs the action (needed for `ResizeColumn`). | A client never sees half a chord; repeat follows the user's xkb repeat settings. |
| xkb config | Keymap from `KeyboardConfig` (RMLVO, empty = default); repeat from `repeat_rate`/`repeat_delay_ms`. Failure → `CompositorError::Keymap { layout, variant, options, model }`, so startup names the offending fields. | Closes the step 7 deferral "unknown xkb names fail startup naming the field". |
| Clock | `SystemClock` for `handle`; tests use `FakeClock` through a `Compositor::with_clock` constructor. | Deterministic scratchpad-timeout tests through the real shell. |
| Errors | `locus-compositor`: `CompositorError` (`thiserror`, stable `code()`: `socket`, `backend`, `keymap`, `renderer`, `event_loop`). `locus` binary uses `anyhow` for context and prints `error[code]: …`. | §13. |
| Logging | `tracing` spans `event{kind}` around each `handle` (wm's `Event::kind`, made `pub`), `frame{output}` around each render; `locus::run` installs `tracing-subscriber` with `RUST_LOG`, default `locus=info`. | §13; `Event::kind` is currently `pub(crate)`, exposing it is the only wm change. |
| Public API | `Compositor::new(ValidConfig, BackendChoice) -> Result<Self, CompositorError>`, `run(self) -> Result<(), CompositorError>`; `BackendChoice::{Winit, Headless(HeadlessSpec)}`. Test-only (`#[doc(hidden)]`, behind a `test-support` feature): `dispatch(Duration)`, `insert_client(UnixStream)`, `headless()` handle, `wm()`. | `locus::run` stays the user-facing entry; tests need to step the loop instead of blocking in `run`. |
| `locus::run` | Validate (unchanged error output) → init tracing → `Compositor::new(valid, Winit)` → spawn autostart → `run()`; `ExitCode::SUCCESS` on clean quit. `LOCUS_BACKEND=headless` env override for smoke runs. | §8; the step 7 "not implemented yet" stub goes away. |

## Files created / modified

```
crates/locus-compositor/
  Cargo.toml       smithay, tracing; features winit (default), test-support
  src/lib.rs       Compositor, BackendChoice, crate docs
  src/error.rs     CompositorError + code()
  src/state.rs     LocusState: wm::State, Smithay states, windows, keymap, dirty outputs
  src/windows.rs   WindowId ↔ Window map, props extraction
  src/handlers/    compositor.rs, xdg_shell.rs, seat.rs, output.rs, shm.rs, mod.rs
  src/input.rs     key filter → Keymap lookup → Event::Action
  src/bindings.rs  Keymap build + normalised lookup
  src/effects.rs   Effect executor
  src/spawn.rs     Spawn + child reaping
  src/frame.rs     scene → Smithay render elements per output
  src/backend/     mod.rs (Backend, AnyBackend), winit.rs, headless.rs
crates/locus-compositor/tests/
  common/mod.rs    TestClient (wayland-client + xdg_shell), harness stepping the loop
  map.rs           map/configure sizes, append order, unmap slides
  keys.rs          bindings → actions, shift contract, interception, repeat
  outputs.rs       headless add/remove/resize → wm outputs, scene per output
  dialogs.rs       parent / fixed-size → overlay, 0×0 then client size
  scratchpads.rs   toggle spawns, claim on map, timeout via FakeClock
  lifecycle.rs     spawn, close request, quit, bad xkb names
crates/locus-wm/src/event.rs     Event::kind made pub
crates/locus/src/lib.rs          run wires the compositor, tracing, autostart
crates/locus/tests/              run fails on invalid config (kept), headless smoke
Cargo.toml                       smithay, tracing, tracing-subscriber, wayland-client, wayland-protocols
deny.toml                        new licenses / duplicate-version skips if any
xtask/src/main.rs                `run-nested` (cargo run with winit backend)
```

Modified docs: `ARCHITECTURE.md` §9 (actual module list, backend trait,
headless backend, map-on-initial-commit), §13 (`CompositorError` codes),
§14 (compositor test harness); `implementation-plan.md` (step 8 status).

---

## Phase A — Skeleton and headless loop

Workspace deps, features, `CompositorError`, `LocusState`, calloop loop,
listening socket, `Compositor::new/run`, headless backend with one fixed
output → `OutputAdded`. `locus::run` wired, tracing installed. Test: the
loop starts, a raw `wayland-client` connection lists `wl_compositor`,
`xdg_wm_base`, `wl_seat`, `wl_output`; `Action::Quit` stops the loop.

## Phase B — xdg_shell → wm events

`windows.rs`, compositor/xdg_shell/shm handlers, initial-commit mapping,
props/size updates, unmap, popups. Effects executor for `Configure`,
`SetKeyboardFocus`, `RequestClose`, `Exit`. Tests (`map.rs`,
`dialogs.rs`): first toplevel configured to the output area width,
second to the default width and appended; destroy → neighbour focused;
`set_parent` → overlay configured `0×0`, then its committed size.

## Phase C — Keyboard and bindings

Seat, xkb from `KeyboardConfig`, `bindings.rs`, key filter with
press/release interception and repeat. Headless `press` injects
keycodes through the same filter. Tests (`keys.rs`): `SUPER+l` focuses
next; `SUPER+SHIFT+1` matches although xkb reports `exclam`;
unbound keys reach the focused client; release of an intercepted key is
not delivered; bad layout name fails `new` with `keymap` naming it.

## Phase D — Spawn, tick, solid-rect frames

`spawn.rs`, 1 s timer → `Event::Tick` + reaping, `Redraw` dirty
tracking, `frame.rs` producing solid rects from `State::scene`.
Headless records them. Tests (`scratchpads.rs`, `lifecycle.rs`,
`outputs.rs`): toggling an unspawned pad spawns its command (a test
script writing a marker file); a test client with the pad's app id is
claimed and drawn as the overlay; the pending pad expires with the fake
clock; two headless outputs draw their own scenes; removing one moves
its windows to the primary.

## Phase E — Winit backend and client surfaces

`backend/winit.rs` (GLES renderer, resize, close), `frame.rs` switched to
`WaylandSurfaceRenderElement` + popups with the rect fallback, frame
callbacks, `xtask run-nested`. Manual check in `make gui-shell`: `foot`
and a GTK app tile, focus/move/resize/workspace/layout bindings work,
dialog centres, scratchpad toggles, window close quits cleanly. Headless
tests assert elements carry the client surface once a buffer is
committed.

## Phase F — Docs

ARCHITECTURE.md and implementation-plan.md updates, deviations table,
status with measured test counts.

---

## Tests

- Every test runs the headless backend in-process: the harness owns the
  `Compositor` and one or more `TestClient`s on `UnixStream::pair`
  sockets, and alternates `compositor.dispatch(0)` with client
  roundtrips until both are idle — no threads, no sleeps, no display.
- Assertions go through three views: what clients received (configure
  sizes, states, `close`, focus `enter`/`leave`), `wm().snapshot()`, and
  the headless backend's recorded frame (ids + rects in draw order).
- Failing tests print the wm snapshot and the recorded frame.
- Winit is not run in CI; it is covered by phase E's manual checklist,
  recorded in the status section.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container,
  with compositor integration tests running headless; deps DAG check
  unchanged, pure crates still free of Smithay.
- `cargo run -p locus` in `make gui-shell` opens a nested session that
  passes phase E's checklist with the default config.
- Every `wm::Effect` variant has an executor arm with a test (or, for
  `Broadcast`/`StartAnimation`, a test that it is accepted and ignored).
- Every `CompositorError` code has a test or a documented reason it
  cannot be triggered headless (`renderer`).
- `unsafe` absent from `locus-compositor`, or each use `#[allow]`ed with
  a `// SAFETY:` note.
- ARCHITECTURE.md §9, §13, §14 and implementation-plan.md updated;
  deviations recorded below.

## Open risks to watch during implementation

- **Smithay version churn:** Smithay's API moves between releases;
  pin exactly and keep Smithay types inside `handlers/`, `windows.rs`,
  `backend/` and `frame.rs` so an upgrade touches only those.
- **`deny` duplicates and licences:** winit and Smithay pull many crates
  (possibly duplicate `bitflags`, `wayland-*`, `rustix` versions, and
  licences like `MPL-2.0` or `BSL-1.0`). `multiple-versions` is `warn`;
  a new licence needs an explicit allow with a reason, not a blanket one.
- **Map on initial commit:** a client that sets `app_id` *after* its
  initial commit is placed by an app-id-less rule match. Log it at
  `debug`; if real apps do this, delay `WindowMapped` to the first buffer
  and send a provisional configure from a dry-run placement.
- **Level-1 keysym lookup:** with several layouts the "active layout"
  may not contain Latin letters (e.g. Cyrillic). Bindings would then miss;
  niri falls back to the first Latin layout. Decide when it bites; note
  it in §8.
- **`suspended` state support** depends on the client's `xdg_wm_base`
  version (≥ 6); older clients just keep rendering when hidden.
- **Headless vs real behaviour drift:** headless skips rendering, so
  frame-callback and buffer-release bugs only show in winit. Phase E's
  manual checklist is the guard until step 9 adds damage tests.
- **Reaping via polling** leaves zombies for up to 1 s; acceptable.
  A SIGCHLD calloop source is the upgrade if it ever matters.
- **Spawned clients and test isolation:** tests must not inherit the
  developer's `WAYLAND_DISPLAY`; the harness clears it and uses a
  per-test `XDG_RUNTIME_DIR` under the target dir.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Smithay "latest release, pinned" | `smithay = "=0.7.0"`, `default-features = false`; `locus-compositor` enables `wayland_frontend`, `desktop`, and `backend_winit` + `renderer_gl` under `winit`. Test deps `wayland-client` 0.31, `wayland-protocols` 0.32 (`client`), `tempfile`. | 0.7.0 is the newest release; nothing needed an unreleased fix. |
| `Exit` → `LoopSignal::stop()` | `Exit` clears `LocusState::running`; `run` turns the loop while it is set. | The `Display` stays outside calloop (its poll fd is a `Generic` source with a no-op callback, `dispatch_clients` runs after each turn), which avoids the `unsafe` `Generic::get_mut` every Smithay example uses. A flag is all that loop needs. |
| `Backend { outputs, render, kind }` | `Backend { kind, render(id, output, rect, elements), output_removed }`; startup outputs come from `HeadlessSpec` or `winit::init`'s `OutputSpec`. | Outputs live in `LocusState` (Smithay `Output`, global, wm id, dirty flag); the backend only needs them to draw. |
| Per-test `XDG_RUNTIME_DIR`, harness clears `WAYLAND_DISPLAY` | `HeadlessSpec::socket: SocketSpec { None, Auto, Path }`; tests use `None` (clients via `insert_client`) or an absolute path in a temp dir. `Spawn` removes `WAYLAND_DISPLAY` when Locus listens on no socket. | `std::env::set_var` is `unsafe` in edition 2024 and racy across test threads; an explicit socket choice needs no environment. |
| Headless `press(mods, key)` / `headless()` handle | `Compositor::key(evdev, pressed)` through the real keyboard filter (harness `press(&[codes])` presses in order, releases in reverse), plus `frame`, `renders`, `add_output`/`change_output`/`remove_output`, `tick`, `window(app_id)`, `output_id`, `is_running`, `wm`, `dispatch`, `insert_client`, all behind `test-support`. | Real keycodes exercise xkb (modifier state, level-1 lookup) instead of bypassing it. |
| Repeat of an intercepted key re-runs the action | Repeats at the configured delay/rate except `Spawn`, `Close`, `Quit`, `ToggleScratchpad`. | Holding `SUPER+Return` would open a terminal per repeat; toggling would flicker. |
| Phases D and E separate | One `frame.rs`: `Fill::Surface` once a window has a buffer, else `Fill::Solid` in `border.active`/`inactive`; background as the first `DrawItem` (winit uses it as the clear colour). `DrawItem`/`Fill` are public. | The rect fallback stays useful for windows still waiting on their first buffer; tests assert both. |
| — | `convert.rs` for f64 → i32 geometry (`#[expect(cast_possible_truncation)]` in one place); `spawn.rs` as planned. | Keeps the lint exception to one helper. |
| `locus` binary uses `anyhow`, prints `error[code]` | `locus::run` prints `error[{code}]: {err}` from `CompositorError` directly; no `anyhow`. | `locus` is a library (§13: no `anyhow` in libraries) and context wrapping would hide `code()`. |
| `locus::run` spawns autostart | `Compositor::autostart()` (public), called by `run` between `new` and `run`. | Tests construct compositors without autostart side effects. |
| `locus` forwards `winit` | Workspace dep `locus-compositor` has `default-features = false`; `locus` has `default = ["winit"]` forwarding it; without `winit` (or with `LOCUS_BACKEND=headless`) it runs headless on one 1920×1080 output with an auto socket. | Workspace-inherited deps can only turn default features off at the workspace entry. |
| Props min/max "0 = unset" | A bound counts only when both dimensions are > 0. | `wm`'s fixed-size test compares whole sizes. |
| Window close on winit | As planned; `wl_surface.enter` is sent the first time a window is drawn on an output and `leave` when that output is removed. | Clients like foot pick their scale from `enter`. |
| `deny.toml` changes if needed | `[graph] targets` limited to x86_64/aarch64 Linux; advisory `RUSTSEC-2026-0196` (cgmath unmaintained) ignored with a reason. No new licences; duplicates (`calloop` 0.13/0.14, `thiserror` 1/2, `rustix`, …) stay `warn`. | winit pulls `tokio` only through its wasm target, which Locus never builds; cgmath is Smithay 0.7.0's own dependency with no fixed release. |

## Status

Done, except phase E's manual checklist with real clients (see below).
`make ci` in the dev container: fmt, clippy `-D warnings --all-features`,
deps DAG unchanged (pure crates still free of Smithay), nextest 311/311 +
doctests, template ok; `deny` green after the `deny.toml` change above.
Natively `cargo test --workspace` 313 passed (nextest/deny not installed).

`locus-compositor`: 1 unit test (keymap folding) and 32 headless
integration tests: `map.rs` 8 (globals, first configure = tile size with
tiled/activated states and one configure per batch, append + focus,
rect-then-surface drawing, destroy → neighbour focus, null-buffer unmap
and remap under a new id, title change, popup constrained to the output),
`dialogs.rs` 3 (parent → overlay configured 0×0 then its 400×300 centred
on the parent, fixed size → dialog, focus back to parent), `keys.rs` 6
(binding runs, `SUPER+SHIFT+1` matches, unbound keys delivered, intercepted
press/release never delivered, held binding repeats and stops on release,
bad layout → `keymap` naming it), `outputs.rs` 5 (connection order and
areas, a scene per output, removal moves windows to the primary, resize
reconfigures, hot-plug draws), `scratchpads.rs` 3 (toggle spawns the pad
command, claim + draw on top + `suspended` when hidden, pending expiry
with `ManualClock`), `lifecycle.rs` 7 (spawn without a display, children
see the socket path, close request, quit, `StartAnimation`/`Broadcast`
accepted and drawn settled, `socket` error code, idle dispatch). `locus`:
`headless.rs` starts the binary with `LOCUS_BACKEND=headless` and connects
to its socket.

Effect coverage: every `wm::Effect` arm is exercised (`Configure`,
`SetKeyboardFocus`, `RequestClose`, `Spawn`, `Redraw`, `Exit`, and
`StartAnimation`/`Broadcast` accepted). Error codes: `socket`, `keymap`
tested; `backend` and `renderer` need a winit window/GPU and are not
triggered headless; `event_loop` would need calloop or epoll to fail.
`unsafe` is absent from `locus-compositor`.

Phase E manual check: `cargo run -p locus` nested in the host Wayland
session opens the winit window, listens on `wayland-2` and runs without
errors until stopped. The checklist with `foot` and a GTK app (tiling,
bindings, dialog centring, scratchpad, clean quit) is **not done yet**: no
Wayland terminal is installed on the machine it was implemented on. Run
`cargo xtask run-nested` (or `make gui-shell`) with `foot` before relying
on the winit path.
