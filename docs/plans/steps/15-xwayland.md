# Step 15 Implementation Plan — XWayland

Detailed plan for X11 apps in a Locus session, per
[roadmap.md](../../roadmap.md). Builds on
[step 14](14-protocols.md) (its deviations table is the
baseline). Background: [README.md](../../architecture/README.md) sections 6
(dialog detection from parent and size hints), 9 (backend features,
`spawn.rs`, `bar_supervisor.rs`, the one-thread rule), 13 (error codes) and
14 (testing: headless first, hardware by hand).

## Scope recap

After step 14 every Wayland client a desktop needs works, but X11-only
apps (Steam, older Electron builds, JetBrains IDEs before their Wayland
toolkit, Wine games, `xterm`, Zoom) do not start: children get no
`DISPLAY` (step 8 strips the host's on purpose). Step 15 adds, in
`locus-compositor` unless noted:

- **Socket ownership**: Locus picks a free X display `:N`, takes its lock
  file and binds its sockets (`/tmp/.X11-unix/XN` and the abstract
  `@/tmp/.X11-unix/XN`), so `DISPLAY` is known at startup and stays the
  same across satellite restarts.
- **On-demand satellite**: the first connection to an X socket spawns
  `xwayland-satellite :N -listenfd <fd> -listenfd <fd>` (the Niri
  precedent); satellite starts Xwayland and accepts the pending
  connection itself. Locus stops watching the sockets while satellite
  runs, and watches again when it exits.
- **Environment**: spawned children (and the bar, autostart, activation
  environment on udev) get `DISPLAY=:N`.
- **Config**: `xwayland` on by default, can be switched off; satellite
  binary from `LOCUS_XWAYLAND_SATELLITE`, else `PATH`.
- **Check**: the protocol list step 14 advertises for satellite, and the
  dialog, popup and scale behaviour of real X11 apps, with a real
  satellite in the dev container.

Out of scope: X11 window management inside Locus (no `xwm`, no Smithay
`xwayland` feature), a `from_xwayland` rule matcher (ARCHITECTURE §9 keeps
the door open; nothing needs it yet), X11 ↔ Wayland drag-and-drop beyond
what satellite does, `xrandr` emulation tuning, per-app X11 scale
overrides, `Xft.dpi`/`xrdb` management, X11 keyboard layout sync beyond
satellite's own, multiple X displays, starting Xwayland without satellite.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Who owns the sockets | Locus. New `xwayland/sockets.rs`: from `:0` up, `O_CREAT\|O_EXCL` the lock file `/tmp/.X{N}-lock` (content: pid right-aligned in 10 chars + `\n`, as the X server writes it); an existing lock whose pid is dead (`kill(pid, 0)` → `ESRCH`) or unreadable is removed and retried once; then bind the abstract socket (`std::os::linux::net::SocketAddrExt::from_abstract_name`) and the path socket (`/tmp/.X11-unix` created `1777` if missing). Either bind failing → release and try `N+1`, up to `:32`. Both sockets non-blocking, `CLOEXEC` set. Drop removes the path socket and the lock. | `DISPLAY` must be in children's environment before any X client exists, and a satellite crash must not change it. Same steps as Xwayland's own `-displayfd` search and niri's `satellite.rs`. |
| When satellite starts | On demand: both listeners are calloop `Generic` sources (`Interest::READ`, level). Readable → remove both sources, spawn satellite with the two fds. Nothing is `accept`ed by Locus: the pending connection stays in the backlog for satellite. | No Xwayland process (≈ 40 MB, a GPU context) in sessions that never run an X app; the first X app waits ~200 ms once. |
| Passing the fds | `-listenfd` needs the fds inherited. With `process_group(0)` already set, clear `FD_CLOEXEC` on both listeners with `rustix::io::fcntl_setfd` right before `spawn()` and set it back right after (single thread: no other spawn can race). `rustix` from `smithay::reexports` (no new dependency). | `CommandExt::pre_exec` is `unsafe`; the toggle is safe and the compositor has no other threads (ARCHITECTURE §9). |
| Version check | At startup (only when enabled and the binary is found): run `xwayland-satellite --test-listenfd-support` synchronously with a 1 s timeout; exit 0 → supported. Anything else → `warn!("xwayland-satellite too old (needs ≥ 0.7 for -listenfd); no X11 apps")`, sockets released, no `DISPLAY`. | Without `-listenfd`, satellite would bind `:N` itself and fail because Locus holds it. No eager fallback mode: one code path. |
| Supervision | New `xwayland/mod.rs` `Xwayland` supervisor beside `BarSupervisor`, checked by the same 1 s tick (`try_wait`). Exit → `warn!` with status, sources re-inserted, next connection respawns. Satellite exiting within 5 s of its spawn 3 times in a row → stop watching (`error!` "xwayland-satellite keeps failing; no X11 apps this session"), `DISPLAY` stays set (X clients fail to connect, like no X server). Time from the compositor's `Clock`. | Same shape as the bar's supervision, but restart is lazy (a new connection), not timed. A crash-loop guard keeps a broken install from spawning on every `xterm` retry. |
| Spec plumbing | `XwaylandSpec { Disabled, Auto, Command(Command) }` like `BarSpec`; `HeadlessSpec.xwayland` (default `Disabled`) plus `socket_dir: Option<PathBuf>` override for tests (path sockets and locks in a tempdir, no abstract socket). winit/udev use `Auto`. `Auto` = `LOCUS_XWAYLAND_SATELLITE`, else `xwayland-satellite` on `PATH`; not found → `info!` (not warn: many users need no X11), no `DISPLAY`. | Mirrors step 11's bar discovery; tests stay out of `/tmp/.X11-unix` and the abstract namespace. |
| Feature | `xwayland` feature in `locus-compositor` (default off, like `udev`) and in `locus` (default on). No new dependency, so the feature only gates `xwayland/` and the spec variant. | ARCHITECTURE §9 names the feature; cheap compositor tests keep building nothing they do not test. |
| Config | `Config.xwayland: XwaylandConfig { enabled: bool }` (default `true`), builder `.xwayland(false)`. `enabled = false` → no sockets, no `DISPLAY`. Binary path stays an environment variable, not config. | A user without X11 apps can opt out of the socket; the binary location is a property of the install, not of the config crate. |
| Environment | `spawn::Session` gains `display: Option<&OsStr>`; `process` sets `DISPLAY` when present, else removes it (`HOST_ONLY` keeps only `WAYLAND_SOCKET`). `ACTIVATION_ENV` gains `DISPLAY` when present. Satellite itself gets the session minus `DISPLAY` (it must not connect to itself) and no activation token. | Every child path already goes through `process`; one place to add a variable. D-Bus-activated X apps need it too. |
| X11 windows in `wm` | Nothing new. Satellite maps `WM_CLASS` → `app_id`, `_NET_WM_NAME` → title, `WM_TRANSIENT_FOR` → `set_parent`, `WM_NORMAL_HINTS` min/max → `set_min_size`/`set_max_size`, override-redirect windows → `xdg_popup`s. The step 6 dialog detection (parent or fixed size) and step 14 popup constraint apply as is. Gaps found with real apps go in the deviations table, fixed in Locus only when the Wayland side is wrong. | ARCHITECTURE §9: no X11-specific role. |
| Satellite identity | Record satellite's `ClientId` when its Wayland connection arrives (match by pid via `SO_PEERCRED` / Smithay `Client::get_credentials`); exposed only in `debug state` as `xwayland: { display: ":N", running: bool, client_windows: n }`. | Makes "is this window X11?" answerable when debugging, without a rule matcher. |
| IPC | `debug state` gains the `xwayland` object above; no new request. Schema snapshot updated. | Read-only status is enough for `locusctl`. |
| Errors | No new `CompositorError`: every X11 failure (no free display, bind error, version too old, crash loop) is a `warn!`/`error!` and the session runs without X11. | X11 is optional; it must never stop the compositor from starting. |
| Testing split | Pure: lock file parse/stale detection, display search over a fake `taken` set, crash-loop counter. Headless with a fake satellite script (records argv, env and whether the fds are open listeners, then `accept`s once and exits): lazy start, `DISPLAY` in children, restart after exit, crash-loop stop, disabled config, missing binary. Real satellite: an `#[ignore]` test run in the gui container (`cargo xtask test-xwayland`) that starts a headless compositor on a real Wayland socket, spawns `xterm` and waits for a mapped window with `app_id = "XTerm"`. Hardware and nested by hand. | Same split as step 14; the ignored test is the automatic check of the protocol list against a pinned satellite. |

## Files created / modified

```
crates/locus-config/
  src/config.rs                     XwaylandConfig { enabled }, Config.xwayland
  src/builder.rs                    .xwayland(bool)
  tests/…                           default on, builder off
crates/locus-ipc/
  src/…                             debug state: xwayland status
  tests/snapshots/…                 schema snapshot updated
crates/locus-compositor/
  Cargo.toml                        feature xwayland
  src/lib.rs                        XwaylandSpec, HeadlessSpec.xwayland/socket_dir, startup order
  src/xwayland/mod.rs               Xwayland supervisor: spec, discovery, version check, spawn, tick
  src/xwayland/sockets.rs           display search, lock file, abstract + path listeners, Drop
  src/spawn.rs                      Session.display, DISPLAY set/removed, activation env
  src/bar_supervisor.rs             passes display through
  src/state.rs                      Xwayland in LocusState, satellite ClientId
  src/handlers/compositor.rs        client_connected: match satellite pid
  src/ipc_server.rs                 debug state xwayland object
  tests/xwayland.rs                 fake satellite suite + #[ignore] real satellite
  tests/common/fake-satellite.sh    records argv/env/fds, accepts once
crates/locus/
  Cargo.toml                        feature xwayland (default)
  src/lib.rs                        XwaylandSpec::Auto, doc for DISPLAY
xtask/src/…                         test-xwayland (runs the ignored test)
docker/dev/Dockerfile               gui: xterm, x11-apps, x11-utils
config-template/README.md           X11 apps, LOCUS_XWAYLAND_SATELLITE, opting out
```

Modified docs: `ARCHITECTURE.md` §9 (`xwayland/`, socket ownership,
lazy start, `DISPLAY` in `spawn.rs`), §11 (`debug state` field), §14 (new
suite, ignored real-satellite test); `implementation-plan.md` (step 15
status, protocol list confirmed or amended).

---

## Phase A — Sockets and lock

`xwayland/sockets.rs`: display search, lock files with stale-pid
recovery, abstract + path listeners, cleanup on drop, test override for
the directory. Tests: pure search skips taken displays and stops at
`:32`; lock content format; stale lock (dead pid) reclaimed, live lock
(own pid) skipped; in a tempdir: socket file exists while held and is
removed with the lock on drop; two `Sockets` in one process get different
displays.

## Phase B — Supervisor, lazy spawn, environment

`XwaylandSpec`, discovery, `--test-listenfd-support`, calloop sources,
CLOEXEC toggle, spawn, tick, crash-loop guard, `Session.display`,
activation env, config `xwayland`. Tests (headless, fake satellite):
no process before a connection; `connect()` to the path socket → satellite
spawned once with `:N -listenfd a -listenfd b`, both fds open listeners
in the child, `DISPLAY` absent in its env; the connection is accepted by
the fake (not by Locus); a `Spawn` child has `DISPLAY=:N`; satellite exit
→ next connection respawns; three quick exits → no further spawns and
`DISPLAY` still exported; `--test-listenfd-support` failing → no sockets,
no `DISPLAY`; `xwayland(false)` → same; missing binary → same with
`info!`. Unit: `children_never_reach_the_host_display` becomes "host
`DISPLAY` never leaks; session `DISPLAY` wins".

## Phase C — Identity and IPC

Satellite `ClientId` by pid, `debug state` `xwayland` object, schema
snapshot. Tests: fake satellite connecting a Wayland test client with its
own pid is recognised (`running: true`, windows counted); `debug state`
without the feature or disabled has `xwayland: null`.

## Phase D — Real satellite

Dev container: `xterm`, `x11-apps`, `x11-utils` in the gui image. The
`#[ignore]` test with satellite 0.8.3: `xterm` maps as a tile with
`app_id = "XTerm"`; an X11 client that sets `WM_TRANSIENT_FOR` (picked
in this phase from `x11-apps`/`x11-utils`, else a 20-line test helper)
maps as a dialog over it; `xterm`'s Ctrl+click menu is recorded as a popup above the tile; a missing
global makes satellite exit, which the test reports by name from its
stderr. Fix whatever it finds (missing globals, wrong popup parent
handling) in this phase.

## Phase E — Manual check and docs

Nested (`make nested`) and on hardware: `xterm`, `xeyes` (pointer
tracking across tiles), `xclock`; Steam (login dialog detected as a
dialog, tray icon and menu through SNI, game launch, fullscreen game with
pointer lock); a JetBrains IDE or `featherpad -platform xcb` (menus,
dialogs from `File > Open`, tooltips placed on the right output); copy
and paste and middle-click paste both ways between `foot` and `xterm`;
drag a file from `nautilus` into an X11 app (record whether satellite
supports it); scale 1.5 and 2: X11 apps sharp or uniformly blurred, not
mis-sized; two outputs: X11 popups appear on the window's output;
`pkill xwayland-satellite` → next `xterm` starts it again; Locus exit
leaves no `/tmp/.X*-lock`. ARCHITECTURE.md and implementation-plan.md
updates, deviations, status with measured test counts.

---

## Tests

- Pure first: display search, lock parsing and staleness, crash-loop
  counter, environment table.
- Headless with a fake satellite covers the lifecycle: lazy start, fd
  hand-off, restart, crash loop, opt-outs, environment.
- One ignored test drives a real satellite and Xwayland in the gui
  container; everything visual (scale, popups, DnD) is checked by hand.

## Definition of done

- `cargo xtask ci` green natively and `make ci` with `--all-features`;
  `cargo xtask test-xwayland` green in the gui container.
- `xterm` runs nested and on hardware from a `Spawn` binding with no
  manual `DISPLAY`.
- No X11 code and no Smithay `xwayland` feature in Locus; no `unsafe`,
  no extra threads, no `set_var`.
- A missing, old or crashing satellite never stops the compositor and
  never spawns in a loop.
- No lock file or socket left in `/tmp` after a clean exit.
- ARCHITECTURE.md §9, §11, §14 and implementation-plan.md updated;
  deviations recorded below; the step 14 protocol list confirmed against
  satellite 0.8.3 (or the missing globals added).

## Open risks to watch during implementation

- **Abstract socket collisions:** a host X server or another compositor
  in the same network namespace may hold `@/tmp/.X11-unix/XN` without a
  lock file in our `/tmp` (containers, nested sessions); the bind failure
  must move to `N+1`, never fail the session. Nested in the dev container
  this is the normal case.
- **Lock file races:** two compositors starting at once; `O_EXCL` makes
  the lock the arbiter, so check the lock before binding, never after.
- **CLOEXEC toggle:** if a later step adds a thread that spawns, the
  toggle races; note the invariant beside the code and in §9.
- **Satellite startup latency:** the first X client waits for Xwayland;
  clients with short connect timeouts (some launchers) may fail once.
  Measure; if it hurts, add an eager-start option (not a default).
- **Headless without GPU:** Xwayland falls back to shm when no render
  node is usable; the real-satellite test runs headless, so glamor paths
  are only checked nested and on hardware.
- **Props after first commit:** satellite may set `parent`/size hints
  after the first buffer for some apps; `WindowPropsChanged` does not
  re-run dialog detection. If real apps hit it, re-evaluate the role on
  the first props change before the window was shown, and record it.
- **Fractional scale:** satellite renders X11 at an integer scale and
  relies on viewporter; check that `wp_fractional_scale` + viewport sizes
  agree, else X11 apps are mis-sized at 1.5.
- **Pointer warps:** X11 apps warping the pointer go through
  `pointer_constraints` lock + hint in satellite; check games and
  `xdotool mousemove` do not fight Locus's cursor position.
- **Satellite versions:** pinned 0.8.3 in the container; distro builds
  differ (Arch is current, Debian trixie has none). Record the minimum
  version that passes the ignored test.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `HeadlessSpec.socket_dir` | `HeadlessSpec.x11_dir` | `socket` already names the Wayland socket; `x11_dir` says which one it moves. |
| `XwaylandSpec` gated with the feature | Always defined; without the feature every spec means no X display | One `HeadlessSpec` shape for every feature set; the feature gates only `xwayland/`. |
| Record satellite's `ClientId` in `client_connected` (pid match) | No stored id: `debug state` counts mapped windows whose client credentials carry satellite's pid when asked; `handlers/compositor.rs` untouched | Same answer without connection-time state that has to be cleared on exit. In-process test clients carry the test's pid, so tests use `pretend_satellite_pid` (test-support). |
| Crash loop: stop watching, `DISPLAY` stays | Also closes the listeners and removes the socket file; the lock is kept until exit | With a bound socket nobody accepts, X clients would hang in the backlog instead of failing like "no X server". |
| `debug state` gains an `xwayland` object | The IPC `state` reply gains `xwayland` (`null` when none; absent parses as `null`); `locusctl debug state` prints it beside the snapshot, `locusctl state` leaves it out | No new request; old servers' replies still parse. |
| Fake satellite `accept`s once (shell) | `fake-satellite.sh` accepts with `perl` (`IO::Select` + `accept`) | `sh` cannot accept on an inherited fd; `perl` is in the dev image and on hosts. Its fds are checked as listening via `/proc/net/unix`. |
| Missing binary → `info!` | `Auto` not found → `info!`; an explicit `Command` that cannot be started → `warn!` from the version check | A configured path that does not run is a mistake worth a warning. |
| Real satellite in an `#[ignore]` test, `cargo xtask test-xwayland` in the gui container | An ordinary test; `xwayland-satellite` 0.8.3, Xwayland and `xterm` moved into the dev image (`x11-apps`/`x11-utils` stay in gui); no `test-xwayland` command | `make ci` checks the protocol list against satellite on every run instead of when someone remembers. A native `cargo xtask ci` needs the three installed. |
| `Session.display` threaded through `bar_supervisor.rs` | `BarSupervisor::start`/`tick` take a `spawn::Session` | One argument instead of a growing list. |

## Status

Phases A–D implemented; phase E's manual checks pending.

- `make ci` green with `--all-features` clippy, doctests, `cargo deny`,
  template; nothing skipped. New: `tests/xwayland.rs` 11 headless tests
  + 1 real-satellite test;
  units: 6 in `xwayland/sockets.rs`, 1 crash-loop counter, 2 in
  `spawn.rs` (`DISPLAY` precedence, activation environment); config 2,
  IPC 1 (state without `xwayland` parses), `locusctl` 1; default-config
  and message wire-format snapshots updated.
- The real-satellite test (dev image): satellite 0.8.3
  (`b83eab9`) started Xwayland on `:0`, `xterm` mapped as the focused tile
  with `app_id = "XTerm"`, counted as one X11 window in `debug state`.
  Satellite reported no missing global: the step 14 protocol list holds.
  Xwayland fell back to software rendering (no GBM in the headless
  compositor), as expected.
- Not yet checked: the `WM_TRANSIENT_FOR` dialog and `xterm`'s Ctrl+click
  popup in the real-satellite test (phase D), nested and hardware runs (phase
  E): `xeyes`, Steam, JetBrains/featherpad over xcb, clipboard both ways,
  DnD, scale 1.5 and 2, two outputs, `pkill xwayland-satellite`, no lock
  left after exit.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
