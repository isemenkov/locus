# Change 079 Implementation Plan — Touchpad scroll stop

Change request: touchpad scrolling works only some of the time on the
maintainer's laptop. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md).

## Scope recap

When the fingers lift, libinput sends a last scroll event with value 0.
`pointer_axis` skips zero values, so clients never get
`wl_pointer.axis_stop`, which the protocol requires for touchpads. Firefox
then takes every later scroll for a part of the first gesture, which stays
tied to the area where it began; over another area scrolling can do
nothing. The cause was read from the sources, not reproduced live.

In scope: `axis_stop` for touchpad scrolling. Out of scope: touchpad
gestures, mouse wheels, wheel bindings, the nested winit backend.

## Sources of truth

- Smithay 0.7.1: `src/backend/libinput/mod.rs` (`PointerAxisEvent`),
  `src/input/pointer/mod.rs` (`AxisFrame::stop`),
  `src/wayland/seat/pointer.rs`.
- Firefox release branch: `widget/gtk/nsWindow.cpp` (`mPanInProgress`),
  `gfx/layers/apz/src/InputQueue.cpp` (`ReceivePanGestureInput`).
- GTK 3.24: `gdk/wayland/gdkdevice-wayland.c` (`flush_scroll_event`).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Which events stop | `AxisSource::Finger` carrying the axis with value 0 | libinput's end of a finger scroll; an axis the event does not carry has not stopped |
| Other sources | No stop | Optional in the protocol; winit reports trackpads as `Continuous`, with 0 on an axis that did not move |
| Where | A `stop` flag per axis in `PointerInput::Axis` | Backends convert, `pointer_axis` routes |
| Version | patch, `0.11.0` → `0.11.1` (untagged) | A fix |

## Files created / modified

- `crates/locus-compositor/src/pointer.rs`, `src/lib.rs` (test support)
- `crates/locus-compositor/tests/pointer.rs`, `tests/wheel_bindings.rs`,
  `tests/common/mod.rs`
- `docs/architecture/compositor.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml`, `Cargo.lock` (version)

## Phase A — Send the stop

`axis` sets the flags, `pointer_axis` passes them to `AxisFrame::stop`.

## Phase B — Tests

The test client records `axis_stop`; the cases below.

## Tests

- Scroll then lift gives one stop per axis; one axis stops while the other
  moves; a wheel sends none; a lift with `SUPER` held still stops.
- Tests and clippy of `locus-compositor` in the dev container.
- By hand, by the maintainer: in Firefox scroll the page, a sidebar or
  inner list, then the page again, ten times; also a terminal and a GTK4
  app.

## Definition of done

- Phases A and B landed; the tests above pass, the full check is left to
  CI.
- `Cargo.toml` at `0.11.1`; `CHANGELOG.md` has its `(untagged)` section.
  `compositor.md` updated; roadmap row and Status filled.

## Open risks to watch during implementation

- **Momentum.** Apps that support it start momentum scrolling. Resting
  fingers do not halt it, a new scroll does.
- **Another cause.** libinput logged "Touch jump detected" once on the
  login screen, and `disable_while_typing` blocks the touchpad briefly. If
  scrolling still fails, capture it with `libinput record`.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| None | | |

## Status

Code and tests written on 2026-12-25 (`0.11.1`). Not built or tested yet:
Docker was not running. The hand check by the maintainer is pending.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| `zwp_pointer_gestures_v1`, with resting fingers to halt momentum | A new feature | Own change |
