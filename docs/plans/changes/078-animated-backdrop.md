# Change 078 Implementation Plan — Animated backdrop

Change request: a moving background on the login screen and the lock
screen, in the spirit of xscreensaver's `maze`. Two modes: animated, the
default, and hidden, today's plain background. A key switches between them
on each of the two screens. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[lock.md](../../architecture/lock.md),
[greeter.md](../../architecture/greeter.md),
[polkit.md](../../architecture/polkit.md) (the shared prompt) and
[config.md](../../architecture/config.md).

## Scope recap

In scope:

- A maze that grows, is solved, rests, dissolves and starts again, on
  every display, behind the clock and the field (lock screen) or around
  the card (login screen). It never runs under text: the middle is kept
  clear.
- Each maze grows in one of three ways, picked at random: one winding
  branch (recursive backtracker), many fronts at once (Prim with several
  seeds), or wandering paths that erase their loops (Wilson).
- Modes `Animated` and `Hidden`. `F2` switches all displays of the
  screen it is pressed on. The config sets the mode each screen starts in
  and the key:

  ```rust
  .backdrop(
      Backdrop::new()
          .login(BackdropMode::Animated)
          .lock(BackdropMode::Hidden)
          .toggle(Modifiers::empty(), Key::F2),
  )
  ```

- The animation comes to rest without input and costs nothing while the
  displays are off.

Out of scope, in the deferral table: other scenes, remembering the
switched mode, switching one display alone, colour and speed options, the
polkit and keyring prompts.

## Sources of truth

- `docs/research/algorithmic-backgrounds-for-a-wayland-lock-screen-deep-research-report.md`
  and `docs/research/deep-research-report.md`, unverified input. Taken
  from them: the maze as the main scene, the grow, solve, rest cadence,
  frame callbacks for pacing, stopping instead of only slowing down. Not
  taken: see Decisions.
- `crates/locus-prompt/src/ui/{surface,paint,keys}.rs`: both screens are
  drawn here. Today every redraw paints the whole output and allocates a
  new buffer.
- `crates/locus-compositor/src/{present,frame}.rs`,
  `handlers/session_lock.rs`: lock surfaces get frame callbacks; the lock
  is confirmed by the first locked frame.
- `smithay-client-toolkit` 0.21.1 `shm/slot.rs`: `Buffer::canvas` is
  `None` until the compositor released the buffer, and its slice is rounded
  up to 64 bytes ([076](076-odd-buffer-sizes.md)).
- `ext-session-lock-v1`, `wl_surface.frame`, `wl_surface.damage_buffer`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Renderer | CPU, into the shm buffers the prompt already uses | Both reports recommend `wgpu`. A maze step changes a few dozen cells, so only those are written and damaged. `wgpu` would add a large dependency tree and a GPU driver inside the process that must not crash while locked, and [deferred.md](../../architecture/deferred.md) defers it. It is needed only for full-screen simulations such as reaction-diffusion |
| New crates | None. `rand`, `petgraph`, `pathfinding` and `noise` are not needed | The generators and the breadth-first solver are short; a small seeded generator in the module makes runs repeatable in tests. The seed comes from `std`'s `RandomState` |
| Where | `locus-prompt`: a pure `backdrop` module (state and cells, no Wayland) and its drawing in `ui` | One implementation for both screens |
| Several scenes behind a trait | No: one `Maze` type with three growth styles | An interface for one implementation. A second scene can introduce it |
| Clear area | The bounds of logo, clock, field or card plus a margin, reserved before the maze is laid out; cells in it do not exist | The text stays readable, and the maze never has to be blended with it. A note that wraps past the area is painted over the cells it covers |
| Base colour | Unchanged on both screens; the maze is drawn on it | Hidden mode is today's screen, pixel for pixel |
| Colours | Mixed from the prompt's background towards its accent: about 15 % for corridors, 35 % for the search, 60 % for the solution | Dim, and in the user's colours without new options |
| Cadence | Cells of 24 logical px. Grow about 40 s, solve 15 s, rest 8 s, dissolve cell by cell 3 s, whatever the display's size. At most 20 updates a second | No full-screen flash or fade. The speed follows from the cell count, so a 4K display takes as long as a laptop |
| Pacing | The next update is scheduled when the frame callback of the last one arrives | With a display off no callback comes, so there is no timer and no wake-up |
| Coming to rest | After 5 minutes without a key the current maze finishes and stays as a still picture; a key starts the next | Both reports ask for it. No wake-ups but the clock's |
| Idle inhibit | Not used | The second report suggests it. It would keep the displays on for as long as the session is locked |
| Switch key | `F2`, handled in the prompt. Not a compositor `Action` | It works without configuration and needs no IPC message. The compositor already passes other keys to both screens. `F2` is the same in every keyboard layout; a letter with Ctrl works only in layouts that have that letter |
| Refused keys | One that types text without Ctrl, or Enter, Esc, Tab, Backspace, Ctrl+U | They belong to the password field. Checked by `validate` |
| How long a switch lasts | Until that screen goes away; the next lock starts in the configured mode | The login screen's user has no place to keep it. The config is the lasting setting |
| Discoverability | `F2: background` in the login card's hints; the README for the lock screen, which has no hints | The lock screen stays as bare as in change 072 |
| First frame | The plain screen; the maze starts after it | Locking must not wait for the maze |
| Failure | A panic in the maze is caught, logged once, and the screen goes on in hidden mode | Decoration must not take the lock screen down. The session would stay locked, but the typed text would be lost |
| Privacy | The maze does not depend on what is typed | The field hides the number of characters; the background must not show it |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` stay. The hand-offs get a `backdrop` field | Kept until 1.0.0; the hand-off's programs come from the same build |
| Version | minor, `0.10.0` → `0.11.0` (untagged) | Breaking: a new public field on `Config`, and the default look changes. A tag is due (it already was); it waits for the maintainer |

## Files created / modified

- `crates/locus-prompt/src/backdrop/{mod,grid,grow,solve,rng}.rs` (new)
- `crates/locus-prompt/src/ui/surface.rs`: kept buffers, damage, pacing,
  the switch; `ui/paint.rs`: clear area, content painted alone;
  `ui/keys.rs`; `src/lib.rs`; `tests/`
- `crates/locus-config/src/backdrop.rs` (new: `BackdropConfig`,
  `BackdropMode`, the `Backdrop` builder); `builder.rs`, `config.rs`,
  `error.rs`, `validate.rs`, `greeter.rs`, `lock.rs`, `lib.rs`; tests
- `crates/locus/src/prelude.rs`
- `crates/locus-greeter/src/ui.rs`, `crates/locus-lock/src/ui.rs`; their
  `tests/`
- `crates/locus-polkit`, `crates/locus-secrets`: the new `Settings` field,
  off
- `docs/architecture/{lock,greeter,polkit,config}.md`, `docs/roadmap.md`,
  `README.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`

## Phase A — Damage in the prompt

No visible change. Each surface keeps two buffers instead of allocating
one per redraw, and each buffer knows the areas it is behind on. The
content (logo, clock, field, card) is painted into its own area, and only
that area is damaged. A key's pulse no longer repaints the whole output.

## Phase B — Maze

The pure module: grid with a clear area, the three generators, the solver,
the phases of a maze, coming to rest. One step returns the cells that
changed.

## Phase C — On screen

Cells to pixels, frame callbacks, scale and size changes (the maze starts
again), displays plugged in later, the switch, the panic guard.

## Phase D — Config and docs

`BackdropConfig` through builder, validation and both hand-offs;
`for_greeter` keeps it. README: what it is, `F2`, how to turn it off for
good. Architecture files.

## Tests

- Generators, by proptest over sizes, clear areas and seeds: every cell is
  reached, no loops, nothing in the clear area. A clear area that cuts the
  grid in two gives a maze on each side; a grid too small gives none.
- Solver: its path joins the two ends and is the only one.
- The same seed gives the same maze; every step's changed cells are
  exactly the ones that differ; each phase ends; rest after 5 minutes and
  start on a key, on a test clock.
- Drawing: after many steps, a buffer updated by damage equals one painted
  from scratch, with two buffers in turn, at scales 1, 1.4, 1.5 and 2 and
  at 1919×1079, whose buffer is padded.
- Snapshots: a grown and a solved maze on both screens. Existing snapshots
  stay byte for byte, which is hidden mode.
- Keys: `F2` never reaches the field and does not pulse; the refused keys
  fail validation with the call's location.
- End to end on the headless compositor, both screens: the picture changes
  while animated; `F2` stops it and restores the plain screen; no commits
  with the display off, and they resume when it is on; unlock and login
  work in both modes.
- By hand, by the maintainer: look, brightness and speed on both screens,
  two monitors, displays off and on, suspend; CPU of `locus-lock` and
  `locus` while animated and at rest.

Test binaries that do not depend on each other run in parallel. No
mutation run: `locus-prompt` is not one of the mutated crates.

## Definition of done

- Phases A to D landed; tests and clippy of the touched crates pass in the
  dev container; the full check is left to CI.
- At rest and in hidden mode the prompt wakes only for the clock.
- While animated at 1920×1080, `locus-lock` stays under 2 % of one core in
  a release build; the measured number is in Status.
- `Cargo.toml` at `0.11.0`; `CHANGELOG.md` has its `(untagged)` section:
  Added (the backdrop, its settings, `F2`), Changed (**Breaking:** the
  config field and the new default look).
- `~/.config/locus` still builds (on request, by the maintainer).
- The roadmap row and Status are filled; the row is `done` after the hand
  check.

## Open risks to watch during implementation

- **Phase A touches the password screens.** A wrong damage area leaves
  stale pixels. The from-scratch comparison covers it; Phase A is reviewed
  alone.
- **Compositor cost.** Up to 20 small updates a second keep the GPU from
  idling, and shm uploads must stay limited to the damage. Measured in
  Phase C; the rate is one constant.
- **Buffers held by the compositor.** When neither buffer is free the
  update waits for the next callback; a key press must still show.
- **Still picture on OLED.** A finished maze at rest is static, like the
  clock today. `swayidle` turning displays off remains the answer.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Files: the prompt, config, screens and docs | Also `locus-compositor/src/lib.rs`: `power_outputs` and `cover_pixels`, for tests only | The end-to-end tests have to read what a screen committed and turn a display off |
| A note past the clear area is painted over the cells | On the lock screen it also gets a plain plate behind it | Text on the 60 % solution colour is hard to read |
| Refused keys: text without Ctrl, and the field's own | Text with Alt or Super is allowed too; a modifier alone is refused | The field ignores text with Alt or Super. Shift alone would switch while typing |
| `F2: background` in the hints | The hint names the configured key | It can be another one |
| Phase A: no visible change | One more redraw after a pulse or a shake | The last frame was drawn just before the end, so the padlock could stay enlarged |
| Panic guard | No test | A test would need a way to make the maze panic in the shipped code |

## Status

Implemented as 0.11.0 (untagged, tag due). Tests and clippy of the
touched crates pass in the dev container; the full check is left to CI.
The hand check is pending.

Measured on the headless compositor, one 1920x1080 display, release
build of `locus-lock`, three runs over the growth and the search: 0.5 to
0.8 % of one core while animated. Hidden: under 0.1 %, one wake-up a
second for the clock. The compositor's own cost on a GPU is not measured;
it is part of the hand check.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Other scenes (Life, Langton's ant, flow fields) | One good scene first | Follow-up; cell-based ones fit the same drawing |
| Reaction-diffusion and other full-screen simulations | Need a GPU renderer in the client | With the deferred `wgpu` item |
| Remembering the switched mode | The config sets it | Follow-up, for the lock screen |
| Switching one display alone | Not wanted: `F2` switches them together | Not planned |
| Colour, speed and cell size options | Config fields are breaking; defaults first | After the hand check |
| Backdrop on the polkit and keyring prompts | They cover a session in use | Not planned |
