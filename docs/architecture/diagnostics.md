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
  not an error.
  Protocol mistakes of clients (a screencopy buffer of the wrong size, a
  power mode for a gone output) are per-request protocol events plus a
  `debug!`, never a `CompositorError`.
  `locus-ipc`: `ErrorCode` on the wire ([IPC](ipc.md)), `ClientError::code()` on the
  client side, printed by `locusctl` as `error[code]: message`.
- Binaries (`locus`, `locusctl`, `locus-bar`, `locus-wallpaper`, `xtask`): `anyhow` for
  propagation. `ConfigError` renders with rule/binding names so a failed
  `validate` reads like a compiler error.
- `tracing` everywhere. Spans: `event{kind}` around each `State::handle`,
  `frame{output}` around each render. `RUST_LOG`-style filtering through
  `tracing-subscriber`, with journald output under a session.
- `unwrap`/`expect` are denied by lint outside tests. Invariant breaks use
  `debug_assert!` in pure crates. In release, the compositor logs and
  degrades (e.g. re-runs layout) rather than aborting the session.
