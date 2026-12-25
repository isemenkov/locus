# Change 074 Implementation Plan — Live display scale

Change request: a display scale option that works in the running session.
Today a display's scale is only read from the config
(`Output::new("eDP-1").scale(1.5)`), so trying another value takes a
rebuild and a new login. A new action, `Action::ScaleOutput`, sets, steps
or resets the scale of a display from a key binding or `locusctl`. Listed
in [roadmap.md](../../roadmap.md#change-requests). Builds on
[config.md](../../architecture/config.md) (outputs),
[compositor.md](../../architecture/compositor.md) (udev, output changes)
and [wm.md](../../architecture/wm.md) (actions, effects).

## Scope recap

In scope:

- `Action::ScaleOutput { output, change }`: `output` is a connector name,
  or none for the focused display; `change` sets a scale, steps it, or
  goes back to the configured one.
- `locusctl action scale-output 1.5`, `+0.25`, `-0.25`, `reset`, each with
  an optional `--output DP-1`.
- The scale lasts for the session. A display unplugged and plugged in
  again keeps it.
- Displays without a configured position move so they still touch.
- README: scale in the config, scale at run time. Neither is described
  there today.

Out of scope, in the deferral table: remembering the scale after a
restart, a default or DPI-based scale, live mode and position changes,
`wlr-output-management`, the scale in `locusctl state` and in the bar.

## Sources of truth

- `crates/locus-compositor/src/state.rs` `change_output`: already applies
  a new scale to a live output (`wl_output`, layer surfaces, `wm`, lock
  surfaces), but only winit resizes, udev moves and tests call it.
- `crates/locus-compositor/src/outputs.rs`: `configured`, `logical_size`,
  `arrange`; `backend/udev/device.rs`: `udev_plan`, `udev_arrange`.
- `crates/locus-config/src/validate.rs`: range `0.25..=8`, multiples of
  1/120 (`wp_fractional_scale_v1`).
- Change 072, for everywhere a new action has to be listed.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Shape | `ScaleOutput { output: Option<OutputName>, change: ScaleChange }`, `ScaleChange::{Set(f64), By(f64), Reset}` | One action for bindings and IPC. `OutputRef` has no "focused", and scaling "the display to the left" is not needed |
| Who resolves it | `wm` turns the name or the focused output into `Effect::ScaleOutput { id, change }`; its own scale changes with the `OutputChanged` that follows | `wm` knows the focus. The compositor owns the physical size and placement |
| When it applies | The effect only queues the change; it applies after the effects of the current event | `change_output` feeds a new event to `wm`. Run inside the effect loop, the older `Configure`s left in it would overwrite the new sizes |
| Allowed values | `0.25..=8`, rounded to 1/120; a step stops at the ends. `locusctl` and config validation reject a `Set` out of range; the compositor clamps what arrives as raw JSON | Same limits as the config. The range moves to `locus-core`, so there is one copy |
| Where it is kept | A map from connector name to scale in the compositor, over the configured scale | Survives hotplug, and `Reset` only removes the entry. The config is compiled, so nothing can be written back |
| `Reset` | The configured scale, else 1 (winit: the window's own) | What the session started with |
| Placement | udev stores the new logical size and runs `arrange`; configured positions stay. A configured display that now overlaps another gets a `warn!` | A lower scale makes a display larger in logical pixels. A position the user wrote is not changed silently |
| Cursor | Stays at the same physical spot when it is on the scaled display | Otherwise it jumps, or lands on the neighbour |
| Unknown name | Nothing happens, as with `FocusOutput` | Same rule for every action that names an output |
| While locked | Refused, as other actions are | Nothing acts behind the lock |
| Key repeat | None | Each step resizes every window on the display |
| Default bindings | None, neither built in nor in `config-template/` | No default key changes meaning, and the template is pinned to a tag without the action. README shows an example |
| Seeing the value | An `info!` line with the output and the new scale | Enough to copy the value into the config |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` stay | Kept until 1.0.0 |
| Version | minor, `0.8.1` → `0.9.0` (untagged) | Breaking: a new `Action` variant breaks an exhaustive `match`. A tag is due (it already was); it waits for the maintainer |

## Files created / modified

- `crates/locus-core/src/{action,geometry,lib}.rs`: the variant,
  `ScaleChange`, the range and rounding; `tests/action_wire.rs`
- `crates/locus-wm/src/{state,output,effect}.rs`; tests
- `crates/locus-config/src/validate.rs`: the shared range, `Set` and `By`
  in bindings; `src/lib.rs` if `ScaleChange` needs re-exporting; tests
- `crates/locus-compositor/src/{state,effects,outputs,input,ipc_server}.rs`,
  `src/backend/mod.rs`, `src/backend/udev/{mod,device}.rs`; tests
- `crates/locusctl/src/{action,tests}.rs`
- `crates/locus-ipc/tests/`, `crates/locus/tests/default_config.rs`: the
  variant in their lists
- `Cargo.toml`, `Cargo.lock` (version), `CHANGELOG.md`, `README.md`,
  `docs/architecture/{core,wm,config,compositor,ipc}.md`,
  `docs/roadmap.md`

## Phase A — Action

`ScaleChange` and a pure function from the current scale and a change to
the new scale, in `locus-core`. The `wm` effect, config validation,
`locusctl` parsing. The compositor ignores the effect until phase B.

## Phase B — Compositor

The queue, the map of session scales and the headless and winit path
through `outputs::configured`. An unchanged scale does nothing. Cursor
position, and the action in the no-repeat list.

## Phase C — udev

`udev_plan` uses the session scale for a display plugged in again. A
backend hook stores the new scale and logical size in the surface's spec;
then `udev_arrange` moves the neighbours. The DRM mode is not touched, so
there is no modeset and no black screen.

## Phase D — Docs

README section "Display scale": the config line, `locusctl`, an example
binding pair. Architecture files, changelog.

## Tests

- `locus-core`: table for set, step, reset, both ends and rounding;
  proptest that the result is always finite, in range and a multiple of
  1/120; JSON round trip.
- `locus-wm`: focused output, named output, unknown name, no output.
- `locus-config`: a binding with `Set(0.0)`, `Set(9.0)`, `By(NaN)` is an
  error that names the binding.
- `locusctl`: `1.5`, `+0.25`, `-0.25` (not taken for a flag), `reset`,
  `9`, `abc`, with and without `--output`.
- Headless compositor: the client gets the new preferred scale and one
  configure with the right size; the `wl_output` mode stays; bar and
  wallpaper surfaces are resized; step then reset returns to the
  configured scale; a removed and re-added output keeps the session
  scale; a capture in progress gets new constraints; the cursor keeps its
  spot; refused while locked.
- `outputs.rs`: neighbours after a scale up and a scale down, with and
  without configured positions; the overlap check.
- By hand, by the maintainer, on a TTY: step up and down on one and two
  displays, an X11 app, the bar and wallpaper stay sharp, unplug and plug
  in again, lock and unlock after a change.

## Definition of done

- Phases A–D landed; tests and clippy of the touched crates pass in the
  dev container; the full check is left to CI.
- `Cargo.toml` at `0.9.0`; `CHANGELOG.md` has its `(untagged)` section:
  Added (the action, `locusctl action scale-output`), Changed
  (**Breaking:** the variant).
- README and architecture files updated; roadmap row and Status filled.
  The row is `done` after the hand check.

## Open risks to watch during implementation

- **udev has no automated test.** Its pure parts are tested in
  `outputs.rs`; the rest is the hand check.
- **Fixed column widths.** `ColumnWidth::Fixed` is in logical pixels, so
  such a column can become wider than the display after a scale up. Check
  that `layout` clamps it as it does after a mode change.
- **X11 apps** may keep their old scale until restarted;
  `xwayland-satellite` decides that. README says so if it is the case.
- **A very low scale** makes text unreadable. `reset` from a binding or
  another console brings it back.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| A backend hook stores the new scale and logical size in the udev surface's spec | The spec moved from the udev surface to `OutputEntry` (every backend); placements read the resolved size from it. The hook, `Backend::output_changed`, only makes winit drop its damage tracker | One copy instead of two that can differ; `Reset` needs the backend's own scale on headless and winit too. winit's tracker is made for one scale |
| A capture in progress gets new constraints | It goes on undisturbed, and the test checks that | An output capture is as large as the mode, which a scale change does not touch |
| Cursor kept on the scaled display | Also when it is on a display that moves because of the change | Same jump otherwise |
| Not mentioned | `change_output` asks for a frame through `schedule_frame` instead of marking the output dirty | A display that is off, or on udev waiting for a vblank, would have been rendered at once |
| Not mentioned | The physical pixels are fixed before rescaling an output that gives none (headless, winit) | Rounding the logical size and back changed the mode at large scales |
| Not mentioned | `locus-core` has `proptest` as a dev-dependency | For the planned proptest; already a workspace dependency |

## Status

Implemented in 0.9.0 (untagged); the hand check on a TTY and the full CI
run are pending. A tag is due (breaking change); it waits for the
maintainer. `layout` clamps a fixed column to the usable width, so that
risk is closed; X11 apps are part of the hand check.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Remembering the scale after a restart | Needs a state file that competes with the config | Own change, if the config line is not enough |
| Default or DPI-based scale | The compositor deliberately does not guess; a separate decision | Own change |
| Live mode, position, on/off per display | Need modesets and a way back from a black screen | Own change |
| `wlr-output-management` (`wlr-randr`, `kanshi`) | Covers mode and position too | With the change above |
| Scale in `locusctl state` and the bar | Changes `OutputInfo` and the snapshots; the log line is enough to start | Own change |
