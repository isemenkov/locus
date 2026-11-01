# Change 036 Implementation Plan — Wheel bindings and focus follows mouse

Change request: besides key chords, a binding can be a modifier set plus
a mouse wheel direction, so `SUPER+wheel` changes the active window as
the keyboard does; and a new option focuses the window the pointer moves
onto, as sway's `focus_follows_mouse yes`. The template uses both.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[config.md](../../architecture/config.md) (bindings, input) and
[compositor.md](../../architecture/compositor.md) (pointer, focus).

## Scope recap

- `Wheel { Up, Down, Left, Right }` and `WheelBinding { mods, wheel,
  action }` in `locus-config`; `Config.wheel_bindings: Vec<WheelBinding>`;
  builder `.bind_wheel(mods, Wheel::Down, action)`. Key bindings and
  `.bind` are unchanged.
- Validation as for key bindings: no two with the same `(mods, wheel)`,
  same workspace / scratchpad / command checks on the action.
- Compositor: an axis event from a wheel (`AxisSource::Wheel` or
  `WheelTilt`) with held modifiers matching a wheel binding runs its
  action and is not sent to the client. One action per detent: the
  `v120` steps are accumulated per axis and one action fires per 120
  (high-resolution wheels send fractions). No binding matched → the
  event goes to the client as today. No wheel binding runs while the
  session is locked.
- `input.focus_follows_mouse: bool`, default `false` (today's
  behaviour). On: pointer input that moves the cursor onto a different
  window than the one it was over runs `Action::FocusWindow` through
  `wm`, as a click does. Not while a grab is active, not while locked,
  not for layer surfaces, not when the window under a still cursor
  changes (map, scroll, animation), as sway's `yes`.
- `config-template/src/main.rs`: `SUPER+wheel down/up` →
  `FocusNext`/`FocusPrev`, `focus_follows_mouse: true`. Built-in
  defaults (`crates/locus/src/default.rs`) gain the same two wheel
  bindings; their `focus_follows_mouse` stays `false`.

Out of scope: touchpad (finger / continuous) scroll as a binding
trigger, mouse button bindings, sway's `focus_follows_mouse always`,
`mouse_warping`, IPC/`locusctl` listing of bindings.

## Sources of truth

- sway-input(5)/sway(5): `bindsym <mods>+button4|button5|button6|button7`,
  `focus_follows_mouse yes|no|always`; `sway/input/cursor.c`
  (`dispatch_cursor_axis`, `handle_pointer_motion` → `seat_set_focus` on
  entering a new container).
- `crates/locus-config/src/{keys,config,builder,validate,input,lib}.rs`,
  `crates/locus-compositor/src/{bindings,pointer,state}.rs`,
  `crates/locus/src/{prelude,default}.rs`, `config-template/src/main.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Model | Separate `WheelBinding` + `Config.wheel_bindings`, not a `Trigger` enum inside `Binding` | `Binding`'s fields and `.bind` stay as they are: no breaking change for config crates |
| Builder | `.bind_wheel(mods, Wheel, Action)` | Mirrors `.bind`; `#[track_caller]` for error locations |
| Direction | After libinput's `natural_scroll` | What the user sees the content do; sway does the same |
| Trigger source | Wheel and wheel tilt only | A touchpad sends a stream of continuous events; firing per event would switch dozens of windows per swipe |
| Detent | Accumulate `v120` per axis, fire per ±120, reset on modifier change | High-resolution mice send 15–60 per event |
| Repeat | none | Each detent is one action |
| Focus follows mouse where | `input.focus_follows_mouse` | Pointer behaviour beside `input.cursor`; no builder method, `.input(..)` covers it |
| Focus follows mouse trigger | Window under the cursor changed **because of pointer input** | sway's `yes`; avoids focus jumping when the scroll layout moves windows under a still cursor (which would loop: focus scrolls view, view brings another window) |
| Default | `false`; template `true` | Not breaking for existing configs; maintainer asked for it in the template |
| Wire formats | no bump | Config only; IPC and event log untouched |
| Version | patch, `0.5.22` (untagged) | New backwards-compatible feature |
| Tag | due, not new (template already needs options newer than the last tag) | Rule 4 |

## Files created / modified

- `crates/locus-config/src/{keys,config,builder,validate,input,lib}.rs`
  (+ tests), default config wire-format snapshot
- `crates/locus-compositor/src/{bindings,pointer,state,lib}.rs`
- `crates/locus-compositor/tests/` new `wheel_bindings.rs`,
  `focus_follows_mouse.rs`
- `crates/locus/src/{prelude,default}.rs`
- `config-template/src/main.rs`
- `docs/architecture/{compositor,config}.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Config

`Wheel`, `WheelBinding` (with `chord()`, `Display` as
`SUPER+WheelDown`), `wheel_bindings` field with origins, `.bind_wheel`,
validation (duplicates, action checks shared with key bindings),
`InputConfig.focus_follows_mouse`. Prelude exports `Wheel`.

## Phase B — Compositor

`Keymap` gains a `(Modifiers, Wheel)` map. `pointer_input` axis branch:
if the source is a wheel and not locked, look up each axis direction
with the keyboard's current modifiers; matched axes add their `v120`
to an accumulator and fire per 120; the matched axis is removed from
the frame sent to the client (frame dropped when empty). Focus follows
mouse: after motion from pointer input, compare the hit window with the
last hovered window; changed, enabled, not grabbed, not locked, and not
already focused → `Action::FocusWindow`.

## Phase C — Defaults, template, docs

Default and template bindings, template `focus_follows_mouse: true`;
`compositor.md` (pointer module doc too: "There is no
focus-follows-mouse" goes), `config.md`, changelog, version, roadmap
row, status.

## Tests

- Config: `.bind_wheel` round trip through serde; duplicate wheel
  binding is an error with both locations; a wheel and a key binding
  with the same mods do not clash; default `focus_follows_mouse` false.
- Wheel: `SUPER` held, one wheel detent down (`v120 = 120`) →
  `FocusNext` ran, client got no axis; two half-detents (60 + 60) →
  one action; no `SUPER` → client got the axis, no action; finger
  source with `SUPER` → client got it; locked → no action.
- Focus follows mouse: on, motion from window A onto B → B focused;
  motion inside B → no further action; off → focus stays; button held
  (grab) across the edge → no change; window mapped under a still
  cursor → no change; motion onto a layer surface → no change.

## Definition of done

- Phases A–C landed; `make ci` green.
- `Cargo.toml` at `0.5.22`; `CHANGELOG.md` `## [0.5.22] - <date>
  (untagged)`, Added: wheel bindings, `input.focus_follows_mouse`,
  default `SUPER+wheel` bindings.
- Roadmap row 036 `done`; status filled.

## Open risks to watch during implementation

- Plan 034 is `planned`; if it lands first it takes `0.5.22` and this
  change moves to the next patch.
- Scroll layout: focusing the hovered column scrolls the view, which
  can move another column under the cursor; only pointer-driven
  changes focus, so this does not loop, but a slow drag across the
  column edge mid-animation may flip focus twice. Check feel in the
  nested winit session.
- Smithay may require an axis frame to carry a `stop` per axis; a
  dropped axis must not leave the client with a scroll that never
  stops.
- Default config wire-format snapshot changes (new fields).

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Duplicate wheel bindings reported like key bindings | Own error kind `duplicate_wheel_binding` ("wheel binding 2 … repeats wheel binding 1") | Key and wheel bindings are numbered in separate lists; `duplicate_binding`'s indices would point at the wrong list |
| Test "window mapped under a still cursor → no change" | Tested with a window scrolled under a still cursor | A newly mapped window takes the focus from `wm` anyway, so mapping cannot show the difference; scrolling can |
| Locked wheel test in `wheel_bindings.rs` | In `session_lock.rs` | The locker client helpers live there |
| — | `on_demand` layer surface keeps the keyboard under focus follows mouse | Only a click takes it back, as before; noted in `compositor.md` |

## Status

done, 0.5.22 (untagged; tag due, as before).

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Touchpad scroll as trigger | Continuous source needs thresholds | `Keymap` axis lookup, distance accumulator |
| Mouse button bindings | Not requested | `WheelBinding` → `PointerBinding` |
| `focus_follows_mouse always` | Not requested | `InputConfig` enum |
