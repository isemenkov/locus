# Change 042 Implementation Plan — Client debug tools

Change request: add debug tools so a client that misbehaves under Locus
can be diagnosed from the running session. Prompted by change 041: a
Flameshot overlay was dropped silently, with nothing in the log, in
`locusctl windows` or in `locusctl debug state`; finding it took a
client-side `WAYLAND_DEBUG` trace and a headless reproduction. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[diagnostics.md](../../architecture/diagnostics.md),
[ipc.md](../../architecture/ipc.md) and
[compositor.md](../../architecture/compositor.md) (windows).

## Scope recap

Three tools, each aimed at a fault class we hit:

- **Every toplevel in `debug state`.** `locusctl debug state` shows only
  what `wm` placed. Add a `toplevels` list of every `xdg_toplevel` the
  compositor holds, placed or not: window id (or none), app id, title,
  client pid, status (`unannounced` before its initial commit was
  handled, `pending` before its first buffer, `mapped`), whether its
  initial configure was sent, whether it has a buffer. Flameshot would
  have shown as `unannounced`, configure sent, buffer attached.
- **Log what Locus ignores or drops.** `debug` lines for client requests
  Locus does not act on (`set_fullscreen`, `unset_fullscreen`,
  `set_maximized`, `unset_maximized`, `set_minimized`,
  `show_window_menu`), with app id. A `warn` once per toplevel when it
  commits a buffer while unannounced (unreachable after 041; it guards
  against the same fault coming back by another path).
- **Change the log filter without a restart.** Today the filter comes
  from `RUST_LOG` at start (default `locus=info`), so `debug` lines need
  a new session. `locusctl debug log` prints the current filter;
  `locusctl debug log <FILTER>` replaces it (same syntax as `RUST_LOG`)
  until Locus exits.

Plus a short "debugging a client" section in `diagnostics.md`: which of
these to use, `WAYLAND_DEBUG=1` on the client, and `LOCUS_RECORD` for an
event log.

Out of scope: a server-side Wayland protocol trace, per-client request
counters, layer surface and popup listings (add later the same way if a
fault needs them), `locus-bar` debug output.

## Sources of truth

- `tracing-subscriber` `reload::Layer` / `reload::Handle` and
  `EnvFilter::try_new` (the crate is already a dependency; `reload` is
  in its default `std` feature: verify, no new crate).
- `crates/locus/src/lib.rs` (`init_tracing`),
  `crates/locus-compositor/src/ipc_server.rs` (`State` reply),
  `src/windows.rs` (`WindowEntry`), `src/handlers/xdg_shell.rs`.
- `crates/locus-ipc/src/message.rs` (`Message::State`, `XwaylandStatus`
  as the model for an additive debug field), `src/request.rs`.
- `crates/locusctl/src/main.rs`, `src/print.rs` (`debug_state`).
- Wayland client credentials (`Client::get_credentials`) for the pid.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where toplevels go | New field `toplevels: Vec<ToplevelStatus>` on the `state` reply, `#[serde(default)]`; `debug state` prints it, `state` leaves it out | Same pattern as `xwayland`; old clients ignore it |
| Status values | `unannounced`, `pending`, `mapped` (snake_case enum) | The three points where a window can stall |
| Pid | `Option<u32>` from client credentials | Ties a stuck surface to a process; `None` if unavailable |
| Ignored requests | `debug!` with `app_id`, one line per request | Quiet by default, visible with `debug log locus_compositor=debug` |
| Unannounced buffer | `warn!` once per toplevel (flag on `WindowEntry`) | A dropped window must never be silent again; once avoids a flood |
| Log filter request | `Request::LogFilter { filter: Option<String> }` → `Message::LogFilter { filter }` (current filter after the request); invalid filter → `invalid_request` with the parser's message | One request reads and sets; no new error code |
| Reload seam | `locus` builds the subscriber with a `reload::Layer<EnvFilter>` and hands the compositor a boxed `LogControl` (get / set); headless and tests get one that stores the string | Compositor stays free of global subscriber setup |
| Filter lifetime | Until exit; `RUST_LOG` still sets the start value | No config field; a debug knob |
| Wire formats | IPC: additive request and reply, additive `state` field, `PROTOCOL_VERSION` stays 1; event log unchanged | Nothing renamed or removed |
| Version | patch `0.5.26` (next free after 041) (untagged) | New feature, backwards compatible, before 1.0 |
| Tag | due, not new (template already needs options newer than the last tag) | As in 040 |

## Files created / modified

- `crates/locus-ipc/src/message.rs`, `src/request.rs`, `src/lib.rs`
  (exports), `tests/codec.rs`
- `crates/locus-compositor/src/ipc_server.rs`, `src/windows.rs`,
  `src/handlers/xdg_shell.rs`, `src/state.rs` / `src/lib.rs`
  (`LogControl` seam), `tests/ipc.rs`, `tests/map.rs`
- `crates/locus/src/lib.rs`
- `crates/locusctl/src/main.rs`, `src/print.rs`, its tests
- `docs/architecture/diagnostics.md`, `ipc.md`, `compositor.md`,
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Toplevels in `debug state`

`locus-ipc`: `ToplevelStatus { window, app_id, title, pid, status,
configured, buffer }`, `ToplevelState` enum. Compositor fills it from
`Windows` entries (status from `id` and the WM's pending/mapped view,
`configured` from `is_initial_configure_sent`, `buffer` from
`has_buffer`). `locusctl debug state` prints it under `toplevels`.

## Phase B — Ignored requests and dropped windows

`XdgShellHandler`: the ignored requests log at `debug` (fullscreen and
maximize keep 041's behaviour). `toplevel_commit`: an id-less toplevel
committing a buffer after announcing failed logs `warn` once.

## Phase C — Runtime log filter

`locus::init_tracing` returns a reload handle; `LogControl` wraps it.
IPC `log_filter`; `locusctl debug log [FILTER]` prints the filter in
effect. `locusctl` exit code non-zero and the error on stderr for an
invalid filter.

## Phase D — Docs

`diagnostics.md` "Debugging a client": `debug state` toplevels and what
each status means, `debug log`, `WAYLAND_DEBUG=1 <client>`,
`LOCUS_RECORD`. `ipc.md`: new request, reply and field. Changelog,
version, roadmap row, status.

## Tests

- `locus-ipc` codec: `ToplevelStatus` and `log_filter` round-trip;
  a `state` reply without `toplevels` parses (empty).
- Compositor: a toplevel committed without a buffer is `pending` with
  `configured`; after drawing, `mapped` with `buffer`; destroyed, gone.
  Pid is the test process's.
- Compositor: `log_filter` with `None` returns the start filter; with a
  valid filter returns it; with `locus=nonsense[` returns
  `invalid_request` and the filter is unchanged.
- `locusctl`: `debug state` prints `toplevels`; `debug log` prints the
  reply's filter.
- Ignored-request logging: not asserted (log text), covered by review.

## Definition of done

- Phases A–D landed; `make ci` green; `cargo deny` passes (no new
  crate).
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)`, Added: `locusctl debug state` lists every toplevel with
  its map status, `locusctl debug log [FILTER]` reads and changes the
  log filter at runtime; ignored window requests log at debug level.
- Roadmap row 042 `done`; status filled.

## Open risks to watch during implementation

- `reload::Layer` with `EnvFilter` costs per-event dispatch through the
  reload lock; measure with `debug frames` that frame times do not move.
- Pid from credentials may be `None` under Xwayland satellite (all X11
  windows share its pid); document that the pid then names satellite.
- `WindowEntry` holds no status for windows `wm` has as pending vs
  mapped beyond `has_buffer`; if the two disagree, take `wm`'s view and
  note it.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Status from `id` and `wm`'s pending/mapped view | From `id` and `WindowEntry::has_buffer` | `wm` has no pending query; `has_buffer` is set on the same commit that sends `WindowMapped`, so the two cannot disagree |
| `buffer` from `has_buffer` | From the renderer surface state | `has_buffer` stays false for an unannounced toplevel, which would hide the Flameshot case |
| Headless and tests get a `LogControl` that stores the string; invalid filter tested in the compositor | Compositor default stores without validating; the compositor test installs a strict `LogControl`; real `EnvFilter` parsing tested in `locus` (`ReloadFilter`) | The compositor does not depend on `tracing-subscriber` |
| Tests in `tests/ipc.rs`, `tests/map.rs` | New `tests/ipc_debug.rs`; `locusctl` CLI tests in `tests/cli.rs` | Keeps the debug requests together; `cli.rs` already covers `debug state` end to end |
| `locusctl` print tests | Covered by CLI tests; one parse unit test for `debug log` | Same coverage with the real binary |
| `Request::LogFilter` and `Message::LogFilter` only | Also `log_control.rs` module (`LogControl` exported) | The seam the plan names needs a home |

## Status

done in 0.5.26 (untagged); `make ci` green (1084 tests, `cargo deny`
ok). Open: the frame-time check of the reload layer with
`locusctl debug frames` in a real session.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Server-side protocol trace | Large; client `WAYLAND_DEBUG` covers most cases | Own change if needed |
| Layer surfaces and popups in `debug state` | No fault needs them yet | Same field pattern, later change |
