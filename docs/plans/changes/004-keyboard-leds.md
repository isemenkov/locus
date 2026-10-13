# Change 004 Implementation Plan — Keyboard LEDs and Num Lock at start

Change request: on the udev backend the Num Lock, Caps Lock and Scroll
Lock LEDs never light. Make them follow the lock state, and add a
keyboard setting that turns Num Lock on when the compositor starts.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (input, seat) and
[config.md](../../architecture/config.md) (`KeyboardConfig`).

## Scope recap

xkb already tracks the locks: smithay's `KeyboardHandle` updates its
`LedState` on every key and calls `SeatHandler::led_state_changed` when
it changes. Locus keeps the default (empty) callback and does not keep
the libinput devices it is given, so nothing reaches the hardware.

- **LEDs**: keep every libinput device with the keyboard capability;
  implement `led_state_changed` to send the state to all of them with
  `Device::led_update`. A device added later and a session resumed
  after a VT switch get the current `KeyboardHandle::led_state()`.
- **Num Lock at start**: `KeyboardConfig::numlock: bool`, default
  `false` (today's behaviour). When `true`, the compositor locks the
  `NumLock` modifier on the seat keyboard right after creating it, so
  clients and the LEDs see it from the first key.

Out of scope: Caps/Scroll Lock at start, changing locks over IPC or
through bindings, a bar indicator widget, LEDs on the winit and
headless backends (the host or nothing owns the keyboard there).

## Sources of truth

- smithay 0.7.0 `input/keyboard/mod.rs`: `LedState`,
  `KeyboardHandle::{led_state, modifier_state, set_modifier_state}`;
  `input/mod.rs`: `SeatHandler::led_state_changed`.
  `set_modifier_state` updates `led_state` but does not call
  `led_state_changed`, so the start-up push is ours.
- `input` 0.9.1 `Device::led_update(Led)`, `Led::{NUMLOCK, CAPSLOCK,
  SCROLLLOCK}`.
- `crates/locus-compositor/src/backend/udev/{mod.rs,input.rs}`,
  `handlers/seat.rs`, `state.rs` (`add_keyboard`).
- `crates/locus-config/src/config.rs` `KeyboardConfig`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Device list | `Vec<libinput::Device>` of keyboards in the udev backend state; added on `DeviceAdded` with `DeviceCapability::Keyboard`, removed on `DeviceRemoved` | Only the udev backend has devices; `Device` is a refcounted handle, comparing by `==` is fine. |
| LED push | `LocusState::set_leds(LedState)` calls a backend method; a no-op off udev | `led_state_changed` is backend-independent; the backend enum already dispatches like `change_vt`. |
| `LedState` → `Led` | `None` fields count as off | `None` means the keymap has no such LED; leaving it lit would be wrong. |
| Resume / hotplug | Push `keyboard.led_state()` on `ActivateSession` and to each new keyboard device | The kernel resets LEDs per VT; new devices start dark. |
| Setting name and type | `numlock: bool`, `#[serde(default)]` via the struct's `Default` | Matches `KeyboardConfig`'s flat xkb-ish names; old serialized configs still load. |
| Applying Num Lock | `let mut m = keyboard.modifier_state(); m.num_lock = true; keyboard.set_modifier_state(m);` after `add_keyboard`, then `set_leds(keyboard.led_state())` once the backend exists | No client has focus yet, so no `wl_keyboard.modifiers` is owed; smithay sends the state on first focus. |
| Version | No bump: `0.1.1` is already a patch ahead of `v0.1.0`; a new backwards-compatible feature and a fix are both patches. `CHANGELOG.md` `## [Unreleased]` → Added (setting), Fixed (LEDs) | Process rules. |

## Files created / modified

- `crates/locus-config/src/config.rs`: `KeyboardConfig::numlock`.
- `crates/locus/tests/snapshots/default_config__default_config_wire_format.snap`:
  the new field.
- `crates/locus-compositor/src/state.rs`: lock Num Lock after
  `add_keyboard`; `set_leds`.
- `crates/locus-compositor/src/handlers/seat.rs`: `led_state_changed`.
- `crates/locus-compositor/src/backend/mod.rs` (or wherever the backend
  enum dispatches): `set_leds` per backend.
- `crates/locus-compositor/src/backend/udev/{mod.rs,input.rs}`: keyboard
  device list, push on add and resume.
- `crates/locus-compositor/tests/keys.rs`: Num Lock tests.
- `docs/architecture/compositor.md` (input), `docs/architecture/config.md`
  (keyboard), `CHANGELOG.md`, `docs/roadmap.md`, this plan.

## Phase A — LEDs follow the lock state

Device list in the udev backend, `set_leds` dispatch,
`led_state_changed`, push on device add and session resume.

## Phase B — `numlock` setting

Config field, snapshot, lock after `add_keyboard`, initial LED push,
docs.

## Tests

- `keys.rs`: with `numlock: true` the seat keyboard's
  `modifier_state().num_lock` is set before any key, and a client
  focused afterwards receives `wl_keyboard.modifiers` with the Mod2
  bit locked; with the default it is clear.
- `keys.rs`: pressing `KEY_NUMLOCK` twice toggles `num_lock` on and off
  (guards against the binding filter swallowing it).
- `LedState` → `Led` conversion: table test (all `None`, mixed,
  all on).
- Config serde: a config without `numlock` deserializes to `false`;
  wire-format snapshot updated.
- Manual on hardware (udev): Num/Caps/Scroll Lock LEDs toggle with the
  keys; `numlock: true` lights Num Lock at start; a VT switch away and
  back restores the LEDs; a USB keyboard plugged in later shows the
  current state.
- `make ci` green.

## Definition of done

- LEDs follow the locks on the udev backend; `numlock` works as above.
- Tests above pass; `make ci` green.
- Version stays `0.1.1`; changelog Added (`keyboard.numlock`) and Fixed
  (lock LEDs) lines.
- Architecture docs and roadmap row updated.

## Open risks to watch during implementation

- `led_state_changed` may fire inside `keyboard.input` while the
  keyboard lock is held; calling back into the keyboard handle there
  could deadlock. Use only the `LedState` argument.
- The backend may not exist yet when `add_keyboard` runs in
  `LocusState::new`; the start-up push then has to happen after the
  udev backend starts (`udev_start`), not in `new`.
- `set_modifier_state` with `serialize_back` might not lock Num Lock if
  the keymap has no `NumLock` modifier mapping; then fall back to
  locking the `Mod2` mask through the xkb state.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Own `LedState` → `Led` conversion with a table test | smithay's `From<LedState> for libinput::Led` | Upstream already maps `Some(true)` to on and everything else to off. |
| Explicit LED push on `ActivateSession` and after `udev_start` | Only on `DeviceAdded` | libinput removes every device on suspend and re-adds them on resume; devices are first added from the event loop, after `numlock` was applied, so `DeviceAdded` covers start, hotplug and resume. |
| `backend/mod.rs` dispatch "or wherever" | `Backend::set_leds`, default no-op, udev overrides | Same shape as `change_vt`. |
| Client receives Mod2 with `numlock` | Test client records `mods_locked` of `wl_keyboard.modifiers`; tests check the Mod2 bit (`1 << 4` in the `us` keymap) | Observes what clients see rather than smithay internals. |

## Status

Implemented 2026-10-13. `make ci` green in the dev container: fmt,
clippy, 832 nextest tests (new `numlock_setting_locks_num_lock_before_any_key`,
`num_lock_is_off_by_default`, `num_lock_key_toggles_the_lock`; serde
`partial_input_takes_defaults` checks `numlock` defaults to off),
doctests, `cargo deny`, template. A first run failed once in
`locus-bar::session scripts_and_ipc_text_redraw_the_bar_and_click_commands_spawn`
(`Broken pipe` after 26 s under full-suite load); it passed 3/3 alone
and in the next full run. Version stays `0.1.1`.

| Deferred | Why | Where it would go |
|---|---|---|
| Manual hardware checks: LEDs toggle, `numlock` lit at start, VT switch restores, hotplugged keyboard matches | Needs a real seat and keyboard | This plan's status, once checked |
| `locus-bar` session test flaking under load | Unrelated to this change; seen once | A fix change request if it recurs |
