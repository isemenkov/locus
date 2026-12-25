# Errors, logging, diagnostics

- Library crates: one `thiserror` enum per crate (`LayoutError`,
  `RuleError`, `ConfigError`, `IpcError`, ...), each variant with a stable
  `code()`. No `anyhow` in libraries. `CompositorError` codes: `socket`
  (cannot listen), `backend` (winit window or event source), `keymap`
  (xkb rejects the RMLVO names, all four named), `renderer` (a frame
  failed; logged, the session continues), `shader` (a shader failed to
  compile at renderer init, the file named; startup stops),
  `event_loop` (calloop or the display failed), `ipc` (the IPC socket's
  directory cannot be created or is unsafe, the socket is held by a live
  Locus, or binding failed; per-connection I/O errors are logged, never
  fatal), `session` (no seat: libseat found neither seatd nor logind, or
  the seat is taken; the message says to start from a TTY with one of
  them). udev failures use `backend` with `backend: "udev"` (no GPU, a
  GPU that cannot be opened is logged with its path and skipped, the
  primary GPU removed); a failed `render_frame`/`queue_frame` is
  `renderer` naming the connector, logged, retried on the next frame.
  `locus-render`'s `RenderError` has `shader` and maps to it.
  `locus_wm::log::ReplayError` codes: `log_version` (no header, or a `v`
  this build cannot read), `log_parse` (a line that is not a log line,
  with its number, or a checkpoint out of place), `log_rules` (the
  header's rules no longer compile), `diverged` (checkpoint `n`, with a
  line diff of the recorded and replayed snapshots), `invariant` (after
  event `n`). `cargo xtask replay` prints them as `error[code]: message`.
  `LOCUS_RECORD` that cannot be opened is a warning, not an error.
  `ConfigErrorKind::InvalidOutput` (`output`, naming output, field, value
  and what was expected) and `InvalidInput` (`input`).
  `ConfigErrorKind::InvalidBarStyle` (`bar_style`): non-finite or
  negative bar paddings and radii, title `max_chars == 0`.
  `ConfigErrorKind::InvalidWidget` (`bar_widget`, naming widget, field,
  value and what was expected): unknown placeholder, unbalanced brace, a
  clock format `jiff` cannot format, an empty or malformed-offset time
  zone, empty icon list, battery `warning < critical`, temperature
  `warning > critical`, volume or microphone `step == 0` or `max < step`,
  mpris `max_chars == 0`, script or polled widget `interval_ms == 0`, a
  `net_speed` interface that is empty or holds `/`,
  `ipc_text` names not `[a-z0-9_-]{1,64}` or repeated in one bar. `BarError`:
  `bar_config`, `bar_incompatible`, `wayland`, `font`, `io`, printed by
  `locus-bar` as `error[code]: message`. `wallpaper` for a wallpaper
  path that is empty or neither absolute nor `~/`. `WallpaperError`:
  `wallpaper_config`, `wallpaper_incompatible`, `wayland`, `io`, printed
  by `locus-wallpaper` the same way; an unreadable image is a `warn!`,
  not an error. `polkit` for a polkit `dim` outside `0..=1` or an empty
  set font stack. `PolkitError`: `polkit_config`, `polkit_incompatible`,
  `polkit_agent_exists`, `polkit_no_session`, `polkit_authority_gone`,
  `dbus`, `wayland`, `io`, printed by `locus-polkit` the same way
  ([polkit](polkit.md) for the exit codes). `GreeterError`:
  `greeter_config`, `greeter_incompatible`, `greeter_no_greetd`,
  `greeter_no_users`, `greeter_session_path`, `greeter_greetd_gone`,
  `wayland`, `io`, printed by `locus-greeter`; the compositor's
  `greeter` when the login screen cannot run
  ([login screen](greeter.md#supervision)). `LockError`: `lock_config`,
  `lock_incompatible`, `lock_no_user`, `lock_pam`, `lock_no_check`,
  `lock_refused`, `wayland`, `io`, printed by `locus-lock`
  ([lock screen](lock.md)); `locusctl lock` adds `not_locked`.
  Protocol mistakes of clients (a screencopy buffer of the wrong size, a
  power mode for a gone output) are per-request protocol events plus a
  `debug!`, never a `CompositorError`.
  `locus-ipc`: `ErrorCode` on the wire ([IPC](ipc.md)), `ClientError::code()` on the
  client side, printed by `locusctl` as `error[code]: message`.
- Binaries (`locus`, `locusctl`, `locus-bar`, `locus-wallpaper`, `locus-polkit`, `locus-greeter`, `locus-lock`, `xtask`): `anyhow` for
  propagation. `ConfigError` renders with rule/binding names so a failed
  `validate` reads like a compiler error.
- `tracing` everywhere. Spans: `event{kind}` around each `State::handle`,
  `frame{output}` around each render. `RUST_LOG`-style filtering through
  `tracing-subscriber`, with journald output under a session. `locus::run`
  installs the filter behind a `reload` layer and hands the compositor a
  `LogControl`, so `locusctl debug log [FILTER]` reads and replaces it
  until exit (change 042). The reload layer takes an uncontended read
  lock only for events the filter lets through; disabled call sites stay
  cached as never-enabled, rebuilt on each reload.
- `unwrap`/`expect` are denied by lint outside tests. Invariant breaks use
  `debug_assert!` in pure crates. In release, the compositor logs and
  degrades (e.g. re-runs layout) rather than aborting the session.

## Debugging a client

A window that misbehaves under Locus, in the order to try:

1. `locusctl debug state`: `toplevels` lists every `xdg_toplevel`,
   placed or not, with `window` (id or `null`), `app_id`, `title`,
   `pid` (satellite's for X11 windows), `configured` (initial configure
   sent), `buffer` (the last commit had one) and `status`:
   `unannounced` (window management never heard of it: before its
   initial commit was handled, or after a null-buffer unmap),
   `pending` (announced, waiting for its first buffer), `mapped`.
   A window that never shows is usually `unannounced` with a buffer, or
   `pending` with `configured: false`.
2. `locusctl debug log locus=info,locus_compositor=debug`: requests
   Locus does not act on (`set_maximized`, `unset_maximized`,
   `set_minimized`, `show_window_menu`) log `window request ignored` with the request and
   app id. A buffer drawn by an unannounced toplevel logs a `warn` once
   per toplevel at the default filter. `locusctl debug log` alone prints
   the filter; it lasts until Locus exits, `RUST_LOG` sets the start.
3. `WAYLAND_DEBUG=1 <client>`: the client's side of the protocol on its
   stderr. Locus has no server-side protocol trace.
4. `LOCUS_RECORD=<path>` for the session: every window-management event,
   replayable with `cargo xtask replay` when the fault is in placement
   rather than the protocol.
