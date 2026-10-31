# Change 025 Implementation Plan — Bar session tests wait for the bar

Change request: nextest marks
`locus-bar::session scripts_and_ipc_text_redraw_the_bar_and_click_commands_spawn`
leaky. Listed in [roadmap.md](../../roadmap.md#change-requests).
Builds on [testing.md](../../architecture/testing.md).

## Scope recap

- **What happens.** `tests/session.rs` starts `locus-bar` as a child
  of the test with the test's stdout and stderr. `Session` has no
  teardown: when a test ends, the compositor is dropped and the bar
  notices the closed connection and exits on its own, killing and
  reaping its scripts on the way out. Nothing waits for that. nextest
  sees the test's output handles still open after the test returned
  and reports a leak; the test with a `custom_script` widget is the
  slow one, since the bar also stops its script.
- **Fix.** The bar child moves into a `Bar` guard declared after `comp`
  in `Session`. Fields drop in declaration order, so the compositor
  goes first and the guard's `Drop` then waits up to 10 s for the bar
  to exit through its normal shutdown path; after that it kills and
  reaps it. Every bar session test now ends with the bar and its
  scripts gone.
- No change to `locus-bar` itself: the bar already exits when the
  compositor goes away (the click test asserts its exit code 0) and
  its `ScriptRun` drop kills scripts.

Out of scope: the bar killed by a signal leaving scripts behind (a
process group per bar is a behaviour change of its own).

## Sources of truth

- nextest leak detection (`leak-timeout`, default 100 ms): a test
  leaks when its stdout or stderr stay open after it exits.
- `crates/locus-bar/tests/session.rs` (`Session`, `spawn_bar`, the
  click test's own wait for the bar's exit).
- `crates/locus-bar/src/providers/script.rs` (`ScriptRun` drop).
- Rust reference: fields drop in declaration order after `Drop::drop`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where | A `Bar(Child)` guard in the test, after `comp` | Uses the bar's real shutdown; no `Option<Compositor>` at 26 call sites, and `Session` keeps no `Drop` so the click test can still take it apart. |
| Wait | 10 s, then kill and reap | The click test already allows 10 s; a bar that hangs fails nothing silently, since that test asserts the exit. |
| Raising `leak-timeout` | No | Hides the race instead of ending it. |
| Version | Patch `0.5.12`, untagged | Test fix, no behaviour change. |

## Files created / modified

- `crates/locus-bar/tests/session.rs`: `Bar` guard, `Session.bar`
  through it.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version).

## Phases

1. Guard, then `make test`; no `LEAK` line in the nextest output for
   `locus-bar::session`, three runs.

## Tests

- Existing `locus-bar::session` tests pass unchanged and none is
  reported leaky.
- `make ci` green; test count unchanged.

## Definition of done

- No leaky test in `make ci`.
- `Cargo.toml` at `0.5.12`; `CHANGELOG.md` `## [0.5.12] - <date>
  (untagged)` with `### Fixed`.
- Roadmap row `done`.

## Open risks to watch during implementation

- A bar that takes long to exit makes every session test that long;
  the wait ends as soon as it exits, normally in milliseconds.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Approved 2026-10-31; implementation not started.

| Deferred | Why | Where it would go |
|---|---|---|
