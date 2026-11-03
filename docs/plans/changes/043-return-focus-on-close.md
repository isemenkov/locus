# Change 043 Implementation Plan — Return focus on close

Change request: on a workspace with Telegram and WhatsApp, opening an
image in Telegram opens the media viewer as a new window, which the
scroll layout appends at the end of the track, after WhatsApp. Closing
the viewer focuses WhatsApp (its left neighbour), not Telegram, the
window it was opened from. Locus should remember the window that was
focused when the new one took focus and return to it on close. Listed
in [roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md) (placement at map, close is a
request, focus stack).

## Scope recap

Today `Workspace::remove` gives the focus of a closed column to the
column that takes its index, else the one to its left. A new tile is
always appended at the end of the track (`map_window`), so a window
opened from a column in the middle closes onto the last-but-one column.

New rule: when a new tile takes the track focus at map, the workspace
records which column held the focus before (its *origin*). If that tile
is closed while it still holds the focus it got at map, and the origin
is still a column of the same workspace, the origin takes the focus;
otherwise the neighbour rule applies as today. Any other change of the
workspace's track focus forgets the origin.

Out of scope:

- Placing new tiles next to the focused column instead of at the end
  (a separate placement option if wanted).
- A focus history beyond one step (closing B after A→B by hand keeps
  the neighbour rule).
- Dialogs and scratchpads: dialogs already return the keyboard to their
  owner, scratchpads have no track.

## Sources of truth

- `crates/locus-wm/src/place.rs` (`map_window`), `src/model.rs`
  (`Workspace`, `Workspace::remove`), `src/track.rs` (`unmap_window`),
  `src/reconcile.rs` (`settle`).
- niri's behaviour (focus returns to the previously active column when
  a just-opened window closes), as the model.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where the origin lives | `Workspace.origin: Option<(WindowId, WindowId)>` (opened, origin) | The rule is per track; a workspace owns its focus |
| When it is set | `map_window` on a track when the new tile takes the focus (`focus` true) and the workspace had another focus before | Only windows that took focus from something have somewhere to return |
| When it is forgotten | In `settle`, after every event: dropped when `focus != Some(opened)`; also when the origin leaves the workspace | One check covers every focus change (keys, clicks, `FocusWindow`, moves to other workspaces) without touching each path |
| Closing | `Workspace::remove`: closed id is `opened` and still focused, origin is a column → origin focused; else neighbour rule | Falls back to today's behaviour in every other case |
| Snapshot and logs | Not in `StateSnapshot`; replay rebuilds it from the events, as `Pool::previous` | No snapshot or wire change |
| Option | None; always on | Matches how other scrollers behave; no user asked for the old behaviour |
| Wire formats | no bump | No IPC or event log format change |
| Version | patch `0.5.29` (untagged) | Fix of focus after closing a just-opened window; not a removed behaviour users rely on |
| Tag | not due by this change | No breaking, security, wire or template change |

## Files created / modified

- `crates/locus-wm/src/model.rs`, `src/place.rs`, `src/reconcile.rs`,
  `src/lib.rs` (crate docs on close focus)
- `crates/locus-wm/tests/track.rs` (new scenarios)
- `crates/locus-wm/tests/logs/*.jsonl` only if a seed log replay
  diverges (see risks)
- `docs/architecture/wm.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Origin

`Workspace.origin`; `map_window` sets it when the new tile takes the
focus from another column; `settle` drops it when the focus moved off
`opened` or the origin is no longer a column there; `Workspace::remove`
uses it for the closed `opened` column. Invariant check: an origin
names two distinct columns of its workspace and `opened` is the focus.

## Phase B — Docs

`wm.md` "Close is a request": the origin rule before the neighbour rule.
`lib.rs` crate docs the same. Changelog, version, roadmap row, status.

## Tests

- Track A, B, C, focus B; map D (appended, focused); unmap D → B
  focused, track slides to B.
- Same, but focus moves D → C → D before unmap → neighbour rule (C).
- Same, but B closes first → unmapping D uses the neighbour rule.
- Same, but B is sent to another workspace → neighbour rule.
- `focus_new = false`: D does not take focus, unmap D leaves focus on B.
- D mapped on an inactive workspace by rule: no origin.
- Unfocused column closed: focus unchanged (existing behaviour).
- Replay of the seed logs still passes.

## Definition of done

- Phases A–B landed; `make ci` green.
- `Cargo.toml` at `0.5.29`; `CHANGELOG.md` `## [0.5.29] - <date>
  (untagged)`, Fixed: closing a window right after it opened returns the
  focus to the window that was focused before it, not to its neighbour
  at the end of the track.
- Roadmap row 043 `done`; status filled.

## Open risks to watch during implementation

- Seed logs (`window-churn.jsonl`) may contain map-then-close sequences
  whose checkpoints now differ; if so, regenerate them in the same
  commit and say so in Deviations.
- Telegram's viewer may arrive as a dialog (parent set) on some
  versions; then this rule is not involved and focus already returns to
  the owner. Check with `locusctl debug state` while the viewer is open.
- Telegram's viewer asks for fullscreen; with change 044 it is drawn
  fullscreen, which does not change this rule (it stays a column).

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Origin used when the opened tile is closed | Also when it is sent to another workspace while focused | `transfer_column` removes through `Workspace::remove`, which refocuses the source "as on close"; returning to the origin there is the same rule |
| Origin pruned in `settle` | Also pruned inside `Workspace::remove`, and carried over when a removed output's workspace hands its focus to the primary's empty one | Keeps the invariant true at every step, not only after settle |
| Test bindings named `a`–`d` | Named `first`, `origin`, `third`, `opened` | Clippy `many_single_char_names` |
| Seed logs may need regenerating | Not needed; all replays pass unchanged | No seed log closes a just-opened window from the middle of a track |
| Telegram viewer check with `locusctl debug state` | Not done here | Needs a real session; the rule covers the tile case, a dialog already returns focus to its owner |

## Status

done. `make ci` green; version `0.5.29` (untagged).

| Deferred | Why | Where it would go |
| --- | --- | --- |
| New tiles placed right of the focused column | Different behaviour, not asked | Own change plan with a `WmConfig` option |
