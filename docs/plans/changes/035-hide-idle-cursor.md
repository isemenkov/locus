# Change 035 Implementation Plan — Hide the cursor when idle

Change request: like sway's `seat * hide_cursor <timeout>`, the cursor
disappears after the pointer has not moved for a configured time and
comes back on the next pointer input. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (cursor, pointer) and
[config.md](../../architecture/config.md) (input).

## Scope recap

- `InputConfig.cursor: CursorConfig { hide_after_ms: u32 }`; `0` (the
  default) never hides, as in sway.
- Pointer input of any kind (motion, relative, absolute, button, axis)
  records the time and, when the cursor is hidden, shows it again.
  Keyboard input does not.
- After `hide_after_ms` without pointer input, the cursor is hidden:
  not drawn on any output, and the pointer focus is cleared so the
  client under it gets `wl_pointer.leave` (hover effects and tooltips
  end), as sway does. The cursor position is kept.
- On the next pointer input the cursor is drawn again and the surface
  under it re-entered (the normal motion path does this).
- A button press while hidden reaches the client as usual (the motion
  re-enter runs first).
- While a grab is active (button held, drag, move/resize) the cursor is
  not hidden; the check waits for the grab to end.
- Template and maintainer config: left at `0`; the maintainer sets a
  value when wanted (config-only, not built).

Out of scope: sway's `hide_cursor when-typing` (hide on keyboard input),
hiding on touch, per-seat settings, runtime config reload (deferred
project-wide).

## Sources of truth

- sway `seat <name> hide_cursor <timeout>` (sway-input(5)) and
  `sway/input/cursor.c` (`cursor_hide`: unset image, clear pointer
  focus; `cursor_unhide`: rebase).
- `crates/locus-config/src/input.rs`, `crates/locus-compositor/src/
  {pointer,frame,state,lib}.rs`, `tests/cursor.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where | `input.cursor.hide_after_ms` in `InputConfig` | Input settings already live there; sway puts it on the seat. No builder method: `.input(InputConfig { .. })` already covers it |
| Unit | milliseconds, `u32`, `0` = off | Matches sway's `<timeout>` in ms and the existing `repeat_delay_ms` |
| Hidden means | Not drawn and pointer focus cleared | Same as sway; a hidden cursor that still hovers leaves tooltips up |
| Timer | One calloop `Timer` armed at start when the timeout is non-zero; the callback compares `clock.now()` with the last pointer input and re-arms for the remainder. `tick()` runs the same check | Exact timing without a timer per motion event; the check reads the injectable clock so tests drive it with `ManualClock` + `tick()` |
| Grab | No hide while `pointer.is_grabbed()` | Hiding mid-drag would drop the grab's focus |
| Screencopy | A hidden cursor is not in captures either | Follows from it not being in the frame |
| Validation | none | Every `u32` is meaningful |
| Wire formats | no bump | Config only; IPC and event log untouched |
| Version | patch, `0.5.21` (untagged) | New backwards-compatible feature, off by default |
| Tag | due, not new (template already needs options newer than the last tag) | Rule 4 |

## Files created / modified

- `crates/locus-config/src/{input,lib}.rs` (+ tests)
- `crates/locus-compositor/src/{state,pointer,frame,lib}.rs`
- `crates/locus-compositor/tests/cursor.rs`
- `docs/architecture/{compositor,config}.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Config

`CursorConfig` with `hide_after_ms`, `Default` 0, serde default,
exported; field on `InputConfig`.

## Phase B — Compositor

`LocusState` gains `pointer_seen: Instant` and `cursor_hidden: bool`.
`pointer_input` sets `pointer_seen`; if hidden, clears the flag and
schedules the cursor frame before handling the event. `hide_check()`
hides when the timeout passed and no grab is active: sets the flag,
sends motion with no focus, schedules the cursor frame; returns the
time until the next check. `frame.rs::cursor` returns `None` while
hidden. Timer registered in `Compositor::new`, `tick()` calls the
check.

## Phase C — Docs

`compositor.md` cursor paragraph, `config.md` input line, changelog,
version, roadmap row, status.

## Tests

- Timeout 1000: pointer at a window, advance 999 ms → drawn; 1000 ms →
  `cursor_shown` is `None` and the client got `leave`.
- Motion after hiding → drawn again at the new position, client got
  `enter`.
- Timeout 0: advance an hour → still drawn.
- Button held (grab) past the timeout → still drawn; released, then
  timeout → hidden.
- Keyboard input does not show a hidden cursor.
- Config: serde round trip, default 0.

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at `0.5.21`; `CHANGELOG.md` `## [0.5.21] - <date>
  (untagged)`, Added: the setting.
- Roadmap row 035 `done`; status filled.

## Open risks to watch during implementation

- Plan 034 is `planned`; if it lands first it takes `0.5.21` and this
  change moves to the next patch.
- Clearing focus via a focus-less motion may reset the cursor image to
  `default`; on show, the client's image comes back only when it sets
  it again on `enter` (clients do). Check the existing test expectations.
- Pointer constraints: a locked pointer has no motion; the hide still
  applies (as sway); unlock/relative motion shows it.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Template and maintainer config left at `0` | Both set `hide_after_ms: 5000` | Maintainer asked for the value of their sway config (`seat * hide_cursor 5000`) |
| `cursor_hidden: bool` and `pointer_seen: Instant` on `LocusState` | One `pointer_idle: CursorIdle { Since(Instant), Hidden }` | Clippy's bool limit on the struct; one field cannot disagree with itself |
| Files list | Also `crates/locus/src/prelude.rs` (`CursorConfig`) and the default config wire-format snapshot | Config crates reach the type through the prelude; the snapshot gains `input.cursor` |
| Not planned | `pointer_refresh` does nothing while hidden | Otherwise a window mapping or moving under the hidden cursor would re-enter it, unlike sway |

## Status

done in 0.5.21 (untagged). Phases A–C landed; `make ci` green.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| `hide when typing` | Not requested | `CursorConfig` flag, keyboard path |
