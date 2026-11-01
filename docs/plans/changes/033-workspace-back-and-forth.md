# Change 033 Implementation Plan — Previous workspace (back and forth)

Change request: like sway's `workspace back_and_forth`, one key switches
between the two most recently active workspaces. Bind it to `SUPER+Tab`;
layout cycling, now on `SUPER+Tab` in the template and the maintainer's
config, moves to another key. Listed in
[roadmap.md](../../roadmap.md#change-requests).

## Scope recap

- `WorkspaceRef::Last`: the workspace that was active on the focused
  output's pool before the current one. Usable wherever `WorkspaceRef`
  is: `FocusWorkspace(Last)` toggles between the two;
  `SendToWorkspace { target: Last, .. }` sends the column there (as
  sway's `move container to workspace back_and_forth`).
- `Pool` gains `previous: Option<usize>`. Every change of `active` goes
  through one helper that sets `previous` to the old index when the new
  one differs: `focus_workspace`, `send_to_workspace` with `follow`, and
  focusing a window on another workspace (`focus.rs`).
- No previous yet, or one past the pool's workspace count: no-op, as
  `Next` on the last workspace.
- `locusctl action focus-workspace last` / `send-to-workspace last`.
- Built-in defaults (`crates/locus/src/default.rs`): `SUPER+Tab` →
  `FocusWorkspace(Last)` (free there; `CycleLayout` stays on
  `SUPER+space`).
- Template and maintainer's config: `SUPER+Tab` → `FocusWorkspace(Last)`,
  `CycleLayout` → `SUPER+e` (free in both). Config not built.

Out of scope: a global (cross-output) history, more than one step back,
showing the previous workspace in the bar or IPC state.

## Sources of truth

- `crates/locus-core/src/action.rs` (`WorkspaceRef`).
- `crates/locus-wm/src/{model,workspace,focus}.rs`.
- `crates/locusctl/src/action.rs` (`parse_workspace`).
- `docs/architecture/wm.md`, `docs/architecture/ipc.md`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Name | `WorkspaceRef::Last`, CLI `last` (serde `"last"`) | Short, sits beside `next`/`prev`; `Prev` already means index − 1 |
| Scope of history | Per pool (output) | `active` is per pool and `FocusWorkspace` targets the focused pool; a global history would jump outputs |
| What counts | Any change of `active`, including focusing a window elsewhere | Matches sway: "the workspace you were just on" |
| Snapshot / IPC state | `previous` not exposed | Not needed by the bar; keeps `StateSnapshot` and checkpoints unchanged. Replay stays deterministic since `previous` derives from events |
| Wire formats | No bump of `PROTOCOL_VERSION` or log `VERSION` | Adding an enum variant breaks no existing message or log; precedent `NextKeyboardLayout` (0.3.0) |
| Layout key | `SUPER+e` in template and user config | Free in both; chosen by the maintainer (sway's layout key) |
| Version | patch, `0.5.20` (untagged) | New backwards-compatible feature; the default binding is new, no existing default key changes |
| Tag | due, not new (template already needs options newer than `v0.5.13`) | Rule 4 |

## Files created / modified

- `crates/locus-core/src/action.rs`
- `crates/locus-wm/src/{model,workspace,focus}.rs`, wm tests
- `crates/locusctl/src/action.rs` (+ its tests)
- `crates/locus/src/default.rs`
- `config-template/src/main.rs`, `~/.config/locus/src/main.rs`
- `docs/architecture/{wm,ipc}.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Core and wm

`Last` variant with doc comment; `Pool::previous`; `set_active` helper
used by all three paths; `resolve_workspace` maps `Last` to `previous`
filtered by count.

## Phase B — CLI and defaults

`parse_workspace` accepts `last` (error text lists it); default
binding.

## Phase C — Config, docs

Template and maintainer config keys; `wm.md`, `ipc.md`, changelog,
version, roadmap row, status.

## Tests

- wm: 1 → 3, `Last` → 1, `Last` → 3 (toggle).
- wm: `Last` with no history is a no-op.
- wm: `SendToWorkspace { Last, follow: true }` moves the column and
  then `Last` returns to the source.
- wm: focusing a window on workspace 2 from 1 records 1 as previous.
- wm: refocusing the active workspace does not overwrite `previous`.
- locusctl: `last` parses; error message lists it.
- serde: `WorkspaceRef::Last` round-trips as `"last"`.

## Definition of done

- `SUPER+Tab` toggles workspaces with built-in defaults; `make ci`
  passes.
- `0.5.20` in `Cargo.toml`, `## [0.5.20] - 2026-11-01 (untagged)` in
  `CHANGELOG.md`.
- `wm.md`, `ipc.md`, roadmap row, status filled.

## Open risks

- Template builds against its tag, which predates `Last`; it builds
  again once a tag at or after `0.5.20` exists.

## Deviations

- The new binding pushed `default_config` past clippy's 100-line limit;
  the number-key bindings moved into a helper, binding order unchanged.
  The `default_config` wire snapshot gains the `SUPER+Tab` entry.
- The locusctl and codec tests also spell `SendToWorkspace { Last, .. }`
  and `Last` in their every-action and strategy lists.

## Status

done. `make ci` passes; template and maintainer config edited, not
built. Tag due (unchanged reason: the template needs options newer than
`v0.5.13`).

| Deferred | Why | Where it would go |
| --- | --- | --- |
