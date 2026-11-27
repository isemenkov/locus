# Change 052 Implementation Plan — App presets (claim on launch)

Change request: the maintainer opens the same apps on the same
workspaces in the same order every session, for example workspace 6
with a Firefox window and a Firefox private window on claude.ai. A
named preset in the config should open such a set at session start and
on demand, put every window where it belongs and open only the apps
that are not open yet. Rules cannot do this alone: both Firefox windows
(and the Jira one on workspace 2) share `app_id=firefox`, one process,
and a title that is still "Mozilla Firefox" when the window maps.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
change 051 (rule effect `slot`), the scratchpad claim in
[wm.md](../../architecture/wm.md), [config.md](../../architecture/config.md),
[ipc.md](../../architecture/ipc.md).

## Scope recap

- Builder: `Preset::new("claude")` with `.app(App)` entries,
  `.at_start(bool)` and `.key(mods, key)`; `ConfigBuilder::preset`.
  `App::new(command)` takes a matcher (`.app_id(..)`, or `.when(..)`
  with examples) and placement (`.workspace`, `.output`, `.slot`,
  `.width`, `.layout`, `.focus`).
- `Action::RunPreset(PresetName)` (key, `locusctl action run-preset
  NAME`, start). It queues every app of the preset that has no claimed
  window and is not already queued or waiting.
- **Claim on launch.** The WM launches queued apps one at a time: it
  spawns the head, marks it *waiting*, and the next non-dialog window
  that maps and matches that app's matcher is claimed by it and placed
  by its placement. Then the next app is spawned. A waiting app with no
  claim after `preset_timeout` gives up (warning log) and the queue
  moves on.
- An app counts as open while its claimed window is mapped; a window
  opened by hand never counts.
- At start, after the plain autostart commands, every `at_start` preset
  runs, in config order.

Out of scope:

- Saving the running session and restoring it (a window cannot be
  mapped back to its command reliably; the config is code, not state).
- Closing a preset's windows, or moving open windows back into place.
- Showing presets or the queue in IPC replies, snapshots or the bar.
- A preset in `config-template/` (decided at review; makes a tag due).

## Example

```rust
.preset(Preset::new("claude").at_start(true)
    .app(App::new(cmd(["firefox", "--new-window", "https://claude.ai/new"]))
        .app_id("firefox").workspace(6).slot(1))
    .app(App::new(cmd(["firefox", "--private-window", "https://claude.ai/new"]))
        .app_id("firefox").workspace(6).slot(2)))
```

## Sources of truth

- `crates/locus-wm/src/scratchpad.rs`, `src/place.rs` (`landing`,
  `map_window`), `src/model.rs` (`PadState::Pending`): the claim,
  pending prediction and timeout this change copies.
- `crates/locus-config/src/builder.rs` (`scratchpad`: generated rule
  with an example from an exact `app_id`), `src/validate.rs`.
- `crates/locus-core/src/action.rs`, `crates/locusctl/src/action.rs`.
- `crates/locus-compositor/src/lib.rs` (`autostart`).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Which window is whose | Claim on launch: the first matching window after the spawn | Rules cannot tell same-app windows apart at map; launch order can |
| Sequence | One global queue, one app waiting at a time, across all presets | Two presets waiting on Firefox at once would be ambiguous |
| Matcher | Each app is a `Rule` named `preset:<name>/<n>` compiled into a per-preset `RuleSet`, not the global one; exact `.app_id` generates its own example, `.when` needs `example_match` | Same matching, examples and errors as rules; preset matchers never place windows the preset did not launch |
| Placement | Global rules resolve as usual, then the app's effects override them; a claimed window is always a track tile | The preset says where its window goes |
| Dialogs | A dialog never claims | Firefox popups must not take a slot |
| Pending prediction | `landing` includes the claim, like a scratchpad claim | First configure is the mapped one by construction |
| Timeout | New `WmConfig.preset_timeout`, default 10 s, builder `.preset_timeout(Duration)`, same bounds check as `scratchpad_timeout` | Cold Firefox start is slower than a terminal |
| Give-up check | On `Tick` / unmap / props change, like `expire_pending`: expired and no pending window would claim | Same rule as scratchpads |
| Open check | App state `Idle`, `Queued`, `Waiting { since }`, `Claimed { window }`; unmap of the window → `Idle` | Re-running fills only the gaps; no duplicates on a quick second run |
| Start | `Compositor::autostart` spawns plain commands, then dispatches `RunPreset` per `at_start` preset | One path for start and on demand |
| Names | `PresetName` in `locus-core` (rules of `ScratchpadName`) | Validated once for action, config, CLI |
| Validation | Unique non-empty names, at least one app, non-empty commands, valid matcher and examples, binding / key naming a defined preset; errors carry the call site | Matches scratchpad checks |
| IPC | `Action` gains a variant; additive, `PROTOCOL_VERSION` stays 1 | Additive per ipc.md |
| Event log | `Action` variant additive; queue state rebuilt by replay from actions, maps and ticks; `log::VERSION` stays 1 | Older logs replay |
| Version | patch `0.6.5` (untagged) | New backwards-compatible feature, before 1.0 |
| Tag | not due unless the template gains a preset | Template change the last tag cannot build makes a tag due |

## Files created / modified

- `crates/locus-core/src/action.rs`, `PresetName` next to
  `ScratchpadName`
- `crates/locus-config/src/builder.rs` (`Preset`, `App`),
  `src/config.rs`, `src/validate.rs`, `src/error.rs`, tests, wire
  snapshot
- `crates/locus-wm/src/state.rs`, `src/place.rs`, `src/model.rs`, new
  `src/preset.rs`, new `tests/presets.rs`
- `crates/locus-compositor/src/lib.rs` (`autostart`)
- `crates/locusctl/src/action.rs`, `src/tests.rs`
- `docs/architecture/config.md`, `wm.md`, `rules.md`, `ipc.md`,
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Core and config

`PresetName`, `Action::RunPreset`; `Preset` and `App` builders,
`PresetDef { name, at_start, apps }`, `preset_timeout`; validation with
origins; builder, validation and snapshot tests.

## Phase B — WM queue and claim

`src/preset.rs`: app states and the queue; `RunPreset` enqueues and
spawns the head when nothing waits; claim in `landing` and
`map_window` (app effects over resolved rules, forced track tile);
unmap of a claimed window → `Idle`; expiry on tick, unmap and props
change, then the next spawn.

## Phase C — Start and CLI

`Compositor::autostart` dispatches `at_start` presets;
`locusctl action run-preset NAME`.

## Phase D — Docs

config.md (builders, checks, timeout), wm.md (preset claim next to
scratchpads), rules.md (preset matchers are not global rules), ipc.md
action list. Changelog, version, roadmap row, status.

## Tests

- Config: `Preset` builds a def with generated rules and examples;
  duplicate name, empty preset, empty command, `.when` without example,
  key on unknown preset, zero or too large timeout each fail with the
  call site.
- WM: `RunPreset` spawns only the first app; its window maps → claimed
  on workspace 6 slot 1, then the second spawns.
- WM: two apps with `app_id=firefox`; an unrelated Firefox window
  already on workspace 2 → both spawn (it does not count as open).
- WM: non-matching window while waiting places by rules and claims
  nothing; a matching dialog claims nothing.
- WM: second `RunPreset` while waiting adds nothing; after the first
  claimed window closes, `RunPreset` spawns only that app.
- WM: no window within `preset_timeout` → gives up on tick, next app
  spawns; a pending matching window holds off the give-up.
- WM: two presets queued → apps spawn in queue order, one at a time.
- WM: pending prediction of a claiming window equals its mapped
  placement.
- WM: event log replay of a preset run reproduces the final state.
- locusctl: `run-preset NAME` round-trips.
- Compositor: plain autostart before `at_start` presets (command list
  built without a session).

## Definition of done

- Phases A–D landed; `make ci` green.
- `Cargo.toml` at `0.6.5`; `CHANGELOG.md` `## [0.6.5] - <date>
  (untagged)`, Added: app presets: a named set of apps with workspace
  and order, opened one at a time at start or with `run-preset`; each
  takes the first matching window it opens and is opened again only
  once that window is closed.
- Roadmap row 052 `done`; status filled; the maintainer's workspace 6
  preset (Firefox and Firefox private) checked live in the user config.

## Open risks to watch during implementation

- Firefox session restore opens windows without a launch; the first of
  them claims the waiting app. The maintainer should turn off "Open
  previous windows and tabs" or start Firefox only through presets.
- A window opened by hand while an app waits and matching it is claimed
  instead of the launched one; accepted, documented.
- `firefox --private-window URL` on a cold start: check it opens only
  the private window (the sequence makes the first app start Firefox).
- Ten seconds per missing app can delay later apps at start; the
  timeout is configurable.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Give-up warning logged by the WM | `Effect::PresetGaveUp { preset, command }`, logged as a warning by the compositor | `locus-wm` is pure and has no logging; effects are how it asks for I/O |
| A per-preset `RuleSet` | One `RuleSet` per app, holding only that app's rule | A set over all apps of a preset folds the effects of every matching app; only the waiting app's rule may match |
| App placement optional | Placement must set at least one field (`no_effects`) | Each app is a rule checked by `RuleSet::compile`, which rejects a rule without effects; an app that places nothing has no reason to be in a preset |
| — | `preset_app_without_matcher` error for an `App` with neither `.app_id` nor `.when` | The builder takes the matcher by method, so it can be missing |
| A claimed window is always a track tile | Also when a global rule names a scratchpad; a window rules make a dialog (`as_dialog`) never claims | "A dialog never claims" is decided with the global `as_dialog`, as for any window |

## Status

implemented, live check pending: the maintainer's workspace 6 preset
(Firefox and Firefox private) in the user config. `make ci` green.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Presets and queue in IPC / bar | Not needed for the request | Later change |
