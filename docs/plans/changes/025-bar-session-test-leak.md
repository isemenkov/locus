# Change 025 Implementation Plan — Bar scripts die with the bar

Change request: nextest marks
`locus-bar::session scripts_and_ipc_text_redraw_the_bar_and_click_commands_spawn`
and `locus-bar::script lines_read_together_show_the_last` leaky. The
cause is in `locus-bar`: `custom_script` children outlive the bar and
their own children outlive a kill. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) and
[testing.md](../../architecture/testing.md).

## Scope recap

- **What happens.** nextest reports a test leaky when its stdout or
  stderr stay open after the test returns. Two causes:
  - *Scripts are never killed.* In `providers/script.rs` each
    `Runner` holds a `LoopHandle` clone (an `Rc` to the loop's
    sources), and every source closure holds an `Rc<Runner>`. The
    cycle keeps both alive after `locus_bar::run` returns, so
    `ScriptRun::drop` never runs and the child keeps running. In the
    session test `sh -c "…; exec sleep 60"` holds the test's stderr
    for 60 s; measured: back-to-back runs of that test with output to
    a pipe close it about 61 s apart. On a real session every bar
    shutdown leaves its scripts running.
  - *A kill reaches only the direct child.* `sh -c "printf …; sleep
    0.2"` forks `sleep`; killing `sh` leaves `sleep` holding stderr.
- **Fix.**
  1. `script::start` returns a `Script` guard holding the only strong
     `Rc<Runner>`; loop closures hold `Weak` and stop when it is gone.
     `Bar` keeps the guards, so they drop when `run` returns.
  2. Each script starts in its own process group
     (`process_group(0)`); killing a run sends `SIGKILL` to the group,
     then reaps the child. The group is signalled only while the child
     is unreaped, so its id cannot have been reused.
  3. Test side: a `Bar` guard in `tests/session.rs` declared after
     `comp` waits up to 10 s for the bar to exit after the compositor
     drops, then kills and reaps it; every session test ends with the
     bar gone.
- A script that exits on its own may leave background children; they
  are its own and stay, as today.

Out of scope: the bar killed by a signal (its scripts are not told;
would need `PR_SET_PDEATHSIG` per script, a change of its own).

## Sources of truth

- nextest leak detection (`leak-timeout`, default 100 ms).
- calloop 0.14 `LoopHandle` (`Rc<LoopInner>` holding the sources).
- `crates/locus-bar/src/providers/script.rs` (`start`, `launch`,
  `reap`, `restart_later`, `ScriptRun`),
  `crates/locus-bar/src/transport/layer_shell.rs` (`Bar`,
  `start_providers`).
- `std::os::unix::process::CommandExt::process_group`; rustix 1.1
  `process::kill_process_group` (feature `process`).
- `crates/locus-compositor/src/spawn.rs`: click commands already run
  in their own process group.
- Rust reference: fields drop in declaration order after `Drop::drop`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Break the cycle | `Script` guard owns `Rc<Runner>`, closures `Weak` | Ownership follows the bar's state; no explicit shutdown call to forget. |
| Kill grandchildren | Own process group per run, `SIGKILL` the group | Shell scripts fork; killing the direct child alone leaves the rest. Same as the compositor's spawns. |
| Group kill | rustix `kill_process_group`, enabling its `process` feature | rustix is already a workspace dependency of `locus-bar`; std has no `killpg`, `unsafe_code` is denied. Feature recorded in `bar.md`. |
| When the group is signalled | Only before the run's child is reaped | An unreaped child pins the group id; after reaping it could name another group. |
| Test guard | `Bar(Child)` in `tests/session.rs` after `comp`, 10 s then kill | The tests stop leaking a live bar; `Session` keeps no `Drop`, so the click test can still take it apart. |
| Raising `leak-timeout` | No | Hides the leak instead of ending it. |
| Version | Patch `0.5.12`, untagged | Bug fix, no config, IPC or log change. No tag due: not a crash or data-loss fix. |

## Files created / modified

- `crates/locus-bar/src/providers/script.rs`: `Script` guard, `Weak`
  in closures, process group spawn and group kill.
- `crates/locus-bar/src/transport/layer_shell.rs`: `Bar.scripts`.
- `crates/locus-bar/tests/script.rs`: keep the guards; new tests.
- `crates/locus-bar/tests/session.rs`: `Bar` guard.
- `Cargo.toml`: rustix feature `process`; version `0.5.12`.
- `docs/architecture/bar.md`, `CHANGELOG.md`, `docs/roadmap.md`.

## Phase A — Scripts owned by the bar

`Script` guard, `Weak` closures, `Bar.scripts`, test call sites keep
the guard. `make test`.

## Phase B — Process groups

Spawn in a new group, kill the group before reaping (drop and the
reap deadline). rustix feature. `make test`.

## Phase C — Test guard and leak check

`Bar` guard in the session tests. `make test` three times: no `LEAK`
line.

## Tests

- New `locus-bar::script` tests:
  - dropping the `Script` while its loop lives kills the run: the
    script prints its pid, then sleeps; after the drop the pid is gone
    (no `/proc/<pid>` or a zombie no longer ours);
  - dropping it kills the run's children too: `sh -c 'sleep 30 & echo
    $!; wait'`, the printed pid is gone after the drop.
- Existing `locus-bar::script` and `locus-bar::session` tests pass and
  none is reported leaky.
- `make ci` green.

## Definition of done

- No leaky test in `make ci`, three `make test` runs.
- `Cargo.toml` at `0.5.12`; `CHANGELOG.md` `## [0.5.12] - <date>
  (untagged)` with `### Fixed` (scripts left running after the bar
  exits; a script's children left running when it is killed).
- `bar.md` scripts paragraph: process group, killed with the bar;
  rustix `process` feature and why.
- Roadmap row `done`.

## Open risks to watch during implementation

- A `Weak` closure that cannot upgrade must remove its source, or
  dead timers keep firing.
- In the container PID 1 may not reap orphans: a killed grandchild can
  stay a zombie, so the test checks the process state, not only
  `/proc/<pid>` existing.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `Script` guard | Plus a manual `Debug` (program, running) | The workspace denies `missing_debug_implementations`; `Runner` holds a `LoopHandle`, which has no `Debug`. |
| Three `make test` runs without `LEAK` | `make ci` and 15 nextest runs of the bar `dbus`, `session` and `script` tests: no `LEAK`; the second full `make test` hung in `locus-bar::dbus the_bar_serves_the_watcher_and_shows_items` after 1003 of 1004 tests passed, no `LEAK` before it | That test uses only the D-Bus thread, no scripts; 40 isolated runs and the 15 nextest runs passed. A rare hang under full-suite load, left to its own change. |

## Status

Done 2026-10-31. Rewritten the same day after the first plan (test-side
guard only) proved insufficient, then approved and implemented. `make
ci` green, 1004 tests, no leaky test.

| Deferred | Why | Where it would go |
|---|---|---|
| Scripts killed when the bar dies by a signal | Needs `PR_SET_PDEATHSIG` per script; separate behaviour change | Later change request |
| Intermittent hang of `locus-bar::dbus the_bar_serves_the_watcher_and_shows_items` | Not caused here, not reproduced in 55 runs; the test has unbounded `zbus::block_on` calls and drops | Later change request |
