# Change 053 Implementation Plan — Preset apps on hidden workspaces

Change request: the live check of change 052 with the maintainer's
`work` preset found three failures. KeePassXC (workspace 8) showed no
window until its workspace was opened, so the bar showed workspace 8
empty; Spotify (workspace 9) never showed at all, and the preset queue
stalled behind it for the rest of the session; Telegram (workspace 4)
opened on workspace 3. The journal of both sessions on 2026-11-27 shows
the cause of each:

- A pending window is configured `visible: false` when it would land on
  a hidden workspace, which the compositor sends as
  `xdg_toplevel.suspended`. Qt 6.12 (KeePassXC) and Chromium (Spotify)
  draw nothing while suspended, so the window never gets its first
  buffer and never maps. GTK clients (ghostty, Firefox) draw anyway,
  which is why workspaces 2, 3, 6 and 7 worked.
- A waiting app does not give up while a pending window would claim it,
  without a limit: KeePassXC waited 5 min and 28 s in the two sessions
  (until the maintainer opened workspace 8), Spotify 81 min (until the
  session ended), and nothing after it could launch.
- Telegram's cold start at login takes over the 10 s `preset_timeout`
  (`preset app showed no matching window in time` both times; a warm
  start shows its window in about 5 s). Once an app gave up, its window
  is an ordinary window and lands on the active workspace.

Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
change 052 and the pending-window and preset sections of
[wm.md](../../architecture/wm.md).

## Scope recap

- **No suspended before the first buffer.** A pending window is always
  configured `visible: true`, at the size and fullscreen state it will
  map with. Once it maps on a hidden workspace, the usual configure
  with `visible: false` follows. Applies to every pending window: tiles,
  dialogs and scratchpad windows alike.
- **Bounded hold.** A pending window that would claim the waiting app
  holds off its give-up by at most one more `preset_timeout`: the app
  gives up once `2 × preset_timeout` have passed since launch, whatever
  is pending.
- **Late claim.** An app that gave up is *late* for 60 s
  (`PRESET_LATE_CLAIM`): the first non-dialog window that maps in that
  time and matches its rule is still its own and lands where the preset
  says, as if it had come in time. Waiting apps claim first; among late
  apps the first in preset and app order. A `RunPreset` treats a late
  app as idle (it is queued and launched again).

Out of scope:

- Making the late period or the hold configurable (no evidence a fixed
  value is wrong; adds config surface).
- Frame callbacks for hidden windows; suspended windows stay suspended
  once mapped.
- Raising the default `preset_timeout`; with late claims a slow app
  still lands right, only the next app starts earlier.
- Change 052's own record (its row stays as it is; this change is the
  fix found by its live check).

## Sources of truth

- xdg-shell `xdg_toplevel.state.suspended` (since version 6): "the
  surface is not visible … the client should not commit new buffers".
  Valid for a hidden mapped window, wrong for one that has not drawn:
  without a buffer it can never map.
- Journal of 2026-11-27, boots `9045a693…` and `a36c1f9e…`: spawn and
  `PresetGaveUp` timestamps above.
- `crates/locus-wm/src/place.rs` (`landing`, `map_window`),
  `src/preset.rs` (`advance_presets`, `preset_claim`, `run_preset`),
  `src/model.rs` (`AppState`, `Landing`), `src/invariants.rs`
  (`check_presets`), `crates/locus-compositor/src/effects.rs`
  (`configure`).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where the suspended fix lives | WM: `landing()` sets `configured.visible = true`; the compositor still maps `visible` to `Suspended` | The WM owns configures and is what the tests see; the compositor stays a plain translator |
| Configure after a hidden pending window maps | A new `Configure` with `visible: false` (same size) | Hidden mapped windows should stop drawing; the diff already emits it as the value changed |
| Hold limit | `2 × preset_timeout` since launch | One more timeout covers a window that is just drawing; no new option. With the late claim, giving up while a window is pending loses nothing |
| Late period | Constant `PRESET_LATE_CLAIM = 60 s` in `locus-wm` | Covers cold starts several times the timeout; short enough that a window opened by hand much later is not taken |
| New app state | `AppState::Late { since }` (instead of `Idle` on give-up) | Keeps "at most one waits" intact: a late app does not wait, the queue moves on |
| Claim order | Waiting app first, then late apps in preset and app order | Deterministic; a window that matches the waiting app is the one just launched |
| `RunPreset` on a late app | Queued again like an idle one | A crashed slow app can be retried at once; a single-instance app relaunched just focuses its running window |
| Version bump | Patch, `0.6.5` → `0.6.6`, untagged | Fix of an untagged feature; no config API, IPC or event log format change |
| Event log | Format version unchanged | `AppState` is not logged; only `Configure` values of pending windows change, the format does not |

## Files created / modified

- `crates/locus-wm/src/place.rs`: `landing()` forces `visible: true`;
  `map_window` claims a waiting, else a late app.
- `crates/locus-wm/src/preset.rs`: give-up at `2 × preset_timeout`
  regardless of pending windows; give-up sets `Late { since: now }`;
  late apps older than `PRESET_LATE_CLAIM` become `Idle`; `run_preset`
  queues late apps; claim lookup over late apps.
- `crates/locus-wm/src/model.rs`: `AppState::Late`.
- `crates/locus-wm/src/invariants.rs`: late apps are neither queued nor
  holding a window.
- `crates/locus-wm/src/effect.rs`: `Configure` docs (pending windows are
  never configured hidden).
- `crates/locus-wm/tests/presets.rs`, `tests/pending.rs`: tests below;
  `a_pending_claiming_window_is_configured_where_it_will_map` and
  `a_pending_window_that_would_claim_holds_off_the_timeout` change
  their expectations (they encode the bug).
- `crates/locus-wm/tests/snapshots/`, `tests/logs/`: replay snapshots
  that contain a hidden pending window's configure, if any.
- `docs/architecture/wm.md` (pending windows, presets),
  `docs/architecture/config.md` (`preset_timeout` meaning),
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version).

## Phase A — Pending windows are never suspended

`landing()` returns `configured` with `visible: true`. Update the
`Configure` doc and `wm.md`. Tests first: a pending window landing on a
hidden workspace is configured visible; mapping it emits a hidden
configure at the same size.

## Phase B — Bounded hold and late claim

`AppState::Late`, give-up rule, late expiry, claim order, `run_preset`,
invariants. Tests first (below).

## Phase C — Docs, version, changelog

`wm.md`, `config.md`, roadmap row, `CHANGELOG.md` `## [0.6.6]`,
workspace version.

## Tests

`crates/locus-wm/tests/pending.rs`:

- `a_pending_window_on_a_hidden_workspace_is_configured_visible`: rule
  to workspace 5 while 1 is active; the pending configure is
  `visible: true`; after `map`, a `Configure` for it with
  `visible: false` and the same size.
- `a_pending_window_on_the_active_workspace_gets_no_second_configure`:
  unchanged behaviour on the visible workspace.

`crates/locus-wm/tests/presets.rs`:

- `a_pending_claiming_window_is_configured_where_it_will_map`: now
  expects `visible: true` before the map and a hidden configure after.
- `a_pending_window_holds_off_the_timeout_once`: pending at 1 s, no
  give-up at 19.999 s, give-up and next spawn at 20 s; mapping the
  pending window then claims it late and it lands on workspace 6.
- `a_late_window_lands_where_the_preset_says`: no window for 10 s,
  give-up, next app spawned; a matching window at 15 s goes to the
  late app's workspace and slot, not the active one.
- `a_late_app_stops_claiming_after_the_late_period`: matching window
  at give-up + 60 s is an ordinary window.
- `the_waiting_app_claims_before_a_late_one`: both match; the waiting
  app takes the window, the late one stays late.
- `running_again_relaunches_a_late_app`.
- `a_preset_run_replays_from_its_log`: still replays (late states are
  rebuilt from ticks).
- Invariant checks run in every test (debug builds).

Mutation: diff run on `locus-wm` after the change (`make mutants
ARGS="--in-diff mutants.diff"`), on approval.

## Definition of done

- [x] Phases A–C implemented; `make ci` green.
- [x] Root `Cargo.toml` version `0.6.6`; `CHANGELOG.md` has
  `## [0.6.6] - YYYY-MM-DD (untagged)` with `### Fixed` entries for the
  hidden-workspace map, the stalled queue and the slow-app landing.
- [x] `wm.md`, `config.md` and the roadmap row updated.
- [ ] Installed locally, `work` preset checked live at login: KeePassXC
  on 8, Spotify on 9, Telegram on 4.
- [ ] Incremental cache cleared.

## Open risks to watch during implementation

- A client that reads the first configure's `visible: true` as "focus
  me" or starts animations; xdg-shell gives `suspended` no such
  meaning, watch Firefox and ghostty on hidden workspaces.
- The hidden configure right after map may race the client's first
  frames; it is an ordinary configure, the client acks it as usual.
- Replay logs recorded before this change replay to different
  configures for hidden pending windows; snapshot diffs must show only
  that.
- A late claim could take a window the maintainer opened by hand
  within 60 s of a give-up; accepted, it is the app the preset wanted.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Tests list in `pending.rs` | Also updated `a_window_bound_for_a_hidden_workspace_lands_on_its_output` and renamed `a_rule_elsewhere_predicts_hidden_and_props_changes_re_predict` to `props_changes_re_predict_a_pending_window`; added `a_pending_window_for_a_hidden_pad_is_configured_visible` | Both encoded the hidden pending configure; the pad case covers the "dialogs and scratchpad windows alike" scope item |
| Late expiry | Checked at the end of `handle`, like the pending-pad timeout: a matching window mapping after 60 s but before the next event (at most the 1 s `Tick`) still claims | Same pattern as `expire_pending`; `map_window` has no clock, and predictions use it |
| Files modified | `config-template/src/main.rs`: rustfmt layout of `claude()` | `make ci` failed its template fmt check on that function from commit 2462a92; layout only, no value change |

## Status

Implemented 2026-11-28 as 0.6.6 (untagged); `make ci` green. Live
check of the `work` preset at login pending.

| Deferred | Why | Where it would go |
|---|---|---|
| Configurable late period and hold | No evidence the fixed values are wrong | A follow-up change if a slow app needs more |
