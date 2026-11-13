# Change 048 Implementation Plan — async-executor 1.14.1

Change request: `make ci` fails at `cargo deny check` because
`async-executor 1.14.0`, which `locus-bar`'s D-Bus thread uses for its
`LocalExecutor`, was yanked on crates.io. Move the workspace to 1.14.1,
the next release and not yanked. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) (D-Bus thread) and
[workspace.md](../../architecture/workspace.md) (dependency rules).

## Scope recap

- `[workspace.dependencies] async-executor = "1.14.1"` and the lockfile
  entry; nothing else moves (`cargo update -p async-executor` changes
  only this crate).
- Out of scope: other dependency updates the dependency check reports;
  each gets its own change.

## Sources of truth

- crates.io index for `async-executor`: 1.14.0 yanked, 1.14.1 not
  (MSRV 1.63, within the workspace's 1.99).
- The crate's changelog / release notes for 1.14.1 (read before the bump:
  why 1.14.0 was yanked and whether 1.14.1 changes `LocalExecutor`).
- `crates/locus-bar/src/providers/dbus/mod.rs` (the only user).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Target | 1.14.1 | Next release, not yanked; a patch release of the same minor |
| Scope | `async-executor` alone (`cargo update -p async-executor`) | One change, one dependency; nothing else in the lockfile moves |
| Code | None expected | Same API; changed only if 1.14.1's notes say otherwise (recorded as a deviation) |
| Version | patch `0.6.0` → `0.6.1` (untagged) | Dependency bump |
| Tag | Already due from 0.6.0 (change 047); this adds nothing | Tag rules |

## Files created / modified

- `Cargo.toml` (workspace dependency version), `Cargo.lock`
- `CHANGELOG.md`, `docs/roadmap.md`, this plan
- `docs/architecture/workspace.md` only if the yank reason affects the
  dependency notes

## Phase A — Bump

Read the 1.14.1 release notes; set the workspace version; `cargo update
-p async-executor` in the dev container; check `git diff Cargo.lock`
touches only `async-executor`.

## Phase B — Verify and record

`make ci` (lint, tests including the bar's D-Bus tests against a private
`dbus-daemon`, `cargo deny`, template). Changelog, roadmap row, status.

## Tests

- No new tests: the bar's existing D-Bus thread tests (`tests/dbus.rs`:
  every step bounded, thread stops within 2 s with every service
  running) exercise the executor.
- `cargo deny check` passes.

## Definition of done

- `make ci` green.
- `Cargo.toml` at `0.6.1`; `CHANGELOG.md` `## [0.6.1] - <date>
  (untagged)` with `### Security` or `### Changed` (per the yank reason):
  `async-executor` 1.14.1, the yanked 1.14.0 replaced.
- Roadmap row 048 `done`; status filled.

## Open risks to watch during implementation

- **Yank reason.** If 1.14.0 was yanked for a soundness bug, the
  changelog entry goes under `### Security` and `make ci` will warn
  `tag due` for it.
- **Behaviour change in 1.14.1.** If `LocalExecutor` scheduling changed,
  the bar's D-Bus stop-time tests are the check; a failure means a code
  change and a deviation.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| 1.14.1 MSRV 1.63 | MSRV 1.65 | 1.14.0 raised it; still within the workspace's 1.99 |
| `### Security` or `### Changed` | `### Security` | 1.14.1 fixes a use-after-free in `Executor::drop` that 1.14.0 introduced (smol-rs/async-executor#164) |

## Status

done 2026-11-13: workspace at 0.6.1 (untagged), `async-executor` 1.14.1,
lockfile moved only that crate and the workspace's own versions, no code
change, `make ci` green (warns `tag due: 0.6.1: security fix`).

| Deferred | Why | Where it would go |
| --- | --- | --- |
