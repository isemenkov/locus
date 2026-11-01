# Change 041 Implementation Plan — Early fullscreen request

Change request: clicking Flameshot's tray icon does nothing. Flameshot
captures through the screenshot portal (that works), then opens a
fullscreen overlay window that Locus never shows. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (windows: pending on
the initial commit, mapped on the first buffer).

## Scope recap

Flameshot calls `xdg_toplevel.set_fullscreen(output)` before its
initial commit. Locus does not implement `fullscreen_request`, so
Smithay 0.7's default runs: `surface.send_configure()`. That sends the
initial configure (`0×0`) before Locus has seen the toplevel commit.
`toplevel_commit` then finds an entry without an id whose initial
configure is already sent and returns early, on that commit and every
later one: the window is never announced (`WindowPending`), never mapped
(`WindowMapped`), never drawn and gets no frame callbacks. Nothing is
logged. `maximize_request` has the same default and the same fault.
Reproduced headless: a toplevel calling `set_fullscreen` before its
first commit is placed nowhere.

Fix both ends:

- **Requests.** Implement `fullscreen_request` and `maximize_request`:
  they never send a configure before the initial commit; afterwards
  they send the pending configure only if the WM state changed it, which
  today it never does (Locus has no fullscreen or maximize), so they are
  answered by the configures the WM already sends. `unfullscreen` and
  `unmaximize` keep Smithay's no-op defaults.
- **Commit.** A commit of a toplevel without an id announces it whether
  or not its initial configure was already sent (by Smithay or anything
  else); the initial configure is sent only if it was not. If that
  commit already carries a buffer, the window maps on the same commit.

Result for Flameshot: the overlay opens as a tile on the focused
workspace (the WM's configure gives it the tile size) instead of not at
all.

Out of scope: real fullscreen and maximize states (a WM feature with
its own plan), the debug tools that would have shown this fault (change
042).

## Sources of truth

- Smithay 0.7.0 `wayland/shell/xdg/mod.rs`: `XdgShellHandler`
  defaults (`maximize_request`, `fullscreen_request` call
  `send_configure`), `ToplevelSurface::is_initial_configure_sent`.
- `xdg_shell` spec: the client must not attach a buffer before acking
  the initial configure; a compositor may ignore `set_fullscreen`
  and `set_maximized` and keep configuring as before.
- `crates/locus-compositor/src/handlers/xdg_shell.rs`
  (`toplevel_commit`, `first_buffer`).
- Flameshot 14.0.0 `WAYLAND_DEBUG=1` trace on this session.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Early requests | `fullscreen_request` / `maximize_request` do nothing before the initial configure; after it, `send_pending_configure` (no-op when nothing changed) | Smithay's default skips Locus's announce path |
| Commit guard | Drop the `is_initial_configure_sent` early return for id-less toplevels; send the initial configure only if unsent | Any other early configure (future handler, Smithay change) must not silently lose a window |
| Buffer on the announcing commit | Announce, then run the mapped path in the same commit | A client that drew after an early configure maps without waiting for another commit |
| Fullscreen semantics | None: the window tiles like any other | Locus has no fullscreen state; adding it is a separate feature |
| Wire formats | no bump | No IPC or event log change |
| Version | patch `0.5.25` (next free if 037/038 land first) (untagged) | Bug fix |
| Tag | due, not new (template already needs options newer than the last tag) | As in 040 |

## Files created / modified

- `crates/locus-compositor/src/handlers/xdg_shell.rs`
- `crates/locus-compositor/tests/map.rs`
- `docs/architecture/compositor.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Requests

`XdgShellHandler` for `LocusState`: `fullscreen_request(surface, _)` and
`maximize_request(surface)` return when `!is_initial_configure_sent()`,
else `send_pending_configure()`.

## Phase B — Commit

`toplevel_commit`, `entry.id == None` branch: no early return on a sent
initial configure; map and `WindowPending` as today; `send_configure`
only when unsent; when the commit has a buffer, continue into the
mapped branch (first buffer, size, frames) for the new id.

## Phase C — Docs

`compositor.md` windows paragraph: fullscreen and maximize requests are
ignored (the window tiles), and a toplevel is announced on its first
commit even if a configure went out before it. Changelog, version,
roadmap row, status.

## Tests

- Toplevel with `set_fullscreen(output)` before its initial commit:
  first configure carries the tile size, drawing it places it as a
  tile, focused.
- Same with `set_maximized()`.
- Same with `set_fullscreen` after mapping: no extra configure, tile
  unchanged.
- Existing `map.rs`, `dialogs.rs`, `activation.rs` tests stay green
  (first configure still carries the tile size; activation before the
  first buffer still runs).

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)`, Fixed: windows that ask for fullscreen or maximize
  before they first draw (Flameshot's capture overlay) open as tiles
  instead of never showing.
- Roadmap row 041 `done`; status filled.

## Open risks to watch during implementation

- Flameshot as a tile: it draws a 1920×1080 buffer with a viewport
  destination of the output size and may ignore the tile size, so the
  overlay can be clipped by the column or offset by the bar; the
  selection may not line up with the screen. That is the fullscreen
  feature's job; if it is unusable, say so and propose that feature.
- Smithay may call `send_configure` from other defaults
  (`show_window_menu`, `move_request`); Phase B covers them, but list
  any found.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |

## Status

done, 0.5.25 (untagged). Requests and commit fixed as planned; the
three new `map.rs` tests fail on the old handler and pass now. Smithay
0.7.0's other `XdgShellHandler` defaults send no configure (only
`maximize_request` and `fullscreen_request` did). Flameshot as a tile
not checked live in a session.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Fullscreen and maximize states | WM feature, not a fix | Own change plan |
