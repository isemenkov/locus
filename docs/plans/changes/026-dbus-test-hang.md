# Change 026 Implementation Plan — No D-Bus test or bar exit hangs

Change request: `locus-bar::dbus the_bar_serves_the_watcher_and_shows_items`
hung once for more than 600 s in a full `make test` (2026-10-31, after
1003 of 1004 tests passed), stalling the run. Find the step that hangs,
bound every wait in the D-Bus tests so a hang fails with the step's
name, and make the bar's D-Bus thread unable to block the bar's exit.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) and
[testing.md](../../architecture/testing.md); found during
[change 025](025-bar-session-test-leak.md).

## Scope recap

- **What is known.** The hang was not reproduced: 40 runs of the test
  alone and 15 nextest runs of the bar `dbus`, `session` and `script`
  tests passed. It needs the load of the full suite. Which step hung
  is unknown: nextest's default profile has no terminate timeout and
  the dev image has no `gdb`, so nothing recorded where it stopped.
- **Unbounded waits.** The test's own waits (`Bar::wait`,
  `wait_calls`, `wait_owner`) have 10 s deadlines. These do not:
  - *Test bus calls.* Every `zbus::block_on` in `tests/dbus.rs` (19)
    on a connection built without `method_timeout`; zbus 6.2 sets none
    by default (`Builder::method_timeout` is `Option`, `None` unless
    set). `item()` calls `RegisterStatusNotifierItem`, which the bar's
    watcher answers: a watcher that never replies blocks the test
    thread forever.
  - *`Daemon::start`* blocks on `read_line` until `dbus-daemon` prints
    its address.
  - *`DbusThread::drop`* sends `Stop` and `join`s with no limit. When
    a `Bar::wait` deadline panics, unwinding drops the thread and
    joins; a stuck thread turns the failure into a hang. The real bar
    has the same join on exit: a stuck D-Bus thread keeps the bar
    process alive after the compositor is gone.
  - *The bar's own bus calls* (`dbus::connect`) also have no method
    timeout: a tray item or player that never answers a `Get` stalls
    the service waiting on it.
- **Fix.**
  1. Find the step: a bounded run of the full suite under load (Phase
     A) with the timeouts below in place, so a recurrence names its
     step instead of hanging.
  2. Test side: one `Daemon::connect`-style builder for every fixture
     connection with `method_timeout(10 s)`, every `zbus::block_on`
     step raced against a 10 s zruntime `sleep` that panics with the
     step's name, `Daemon::start` reading the address on a helper
     thread with a 10 s `recv_timeout`.
  3. Product side: `DbusThread::stop(&mut self, limit) -> bool` sends
     `Stop` and waits up to `limit` for the thread (`is_finished`
     polling), then leaves it; `Drop` calls it with 2 s and warns when
     the thread did not stop. The test fixture's `Bar` stops it with
     10 s and asserts it did, unless already panicking.
  4. The bar's connections get `method_timeout(25 s)`, the D-Bus
     reference implementation's default reply timeout, so a peer that
     never answers fails that call instead of stalling a service.
  5. nextest's default profile terminates a test after 300 s, so no
     test can stall a whole run again.
- If Phase A finds a root cause beyond a missing timeout (a lost wakeup
  in zruntime, a deadlock on the thread), it is fixed here when small;
  otherwise it is recorded and deferred, with the bounds above keeping
  it from hanging anything.

Out of scope: per-call timeouts tuned per service; adding `gdb` to the
dev image (a config change of its own if Phase A needs it).

## Sources of truth

- `crates/locus-bar/tests/dbus.rs` (`Daemon`, `Bar`, `item`,
  `wait_owner`, the tray test).
- `crates/locus-bar/src/providers/dbus/mod.rs` (`DbusThread`, `run`,
  `connect`), `tray.rs` (the watcher's `register_status_notifier_item`).
- zbus 6.2 `connection::Builder::method_timeout` (default `None`;
  errors `InputOutput(TimedOut)`); zruntime 0.2.1
  `SharedRuntime::current`, `sleep`.
- `std::thread::JoinHandle::is_finished`.
- libdbus (the reference implementation): default method reply
  timeout 25 s (`DBUS_TIMEOUT_USE_DEFAULT`); to confirm in its source
  during Phase B.
- nextest `slow-timeout` (`period`, `terminate-after`);
  `.config/nextest.toml` (`mutants` profile already terminates).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Diagnose first | Bounded full-suite stress before the fix lands, with step timeouts in place | The hang is rare; a timeout that names the step is the only record we get without a debugger. |
| Test bus waits | `method_timeout(10 s)` on fixture connections plus a 10 s race per `block_on` step | `method_timeout` covers calls; the race also covers connection setup and signal emission. 10 s matches the existing deadlines. |
| Thread shutdown | `DbusThread::stop(limit) -> bool`; `Drop` uses 2 s and warns | Bar exit must not depend on the thread; the process ends it anyway. Tests assert the thread really stopped, so a stuck thread still fails. |
| Bar call timeout | 25 s on the bar's connections | The bus's own default; long enough for a slow app, ends a dead one. |
| Run-wide limit | Default nextest profile: `slow-timeout = { period = "60s", terminate-after = 5 }` | Slowest test is 19 s; 300 s stops a hang without touching normal runs. |
| Raising nothing else | No retries, no `#[ignore]` | Hides the hang instead of ending it. |
| Version | Patch `0.5.13`, untagged | Fix: the bar's exit and its D-Bus services no longer wait forever. No config, IPC or log change; no tag due. |

## Files created / modified

- `crates/locus-bar/src/providers/dbus/mod.rs`: `DbusThread::stop`,
  bounded `Drop`, `connect` with `method_timeout`.
- `crates/locus-bar/tests/dbus.rs`: bounded fixture steps, `Bar`
  fixture stop.
- `.config/nextest.toml`: default `slow-timeout`.
- `Cargo.toml`: version `0.5.13`.
- `docs/architecture/bar.md` (D-Bus thread paragraph),
  `docs/architecture/testing.md` (nextest limit), `CHANGELOG.md`,
  `docs/roadmap.md`.

## Phase A — Find the hanging step

nextest default `slow-timeout` and the test-side step timeouts (Phase
B's test half) first. Then up to 10 full `make test` runs, each under
`timeout 900`, with a CPU load alongside (a second `make test` of
another crate) to recreate the original conditions. On a hang or
timeout: record the failing step, and for the stuck process the
threads' `/proc/<pid>/task/*/{comm,wchan,syscall}`. Findings go into
`Deviations`.

## Phase B — Bounded waits

Test: shared fixture builder with `method_timeout`, `bounded(what,
future)`, `Daemon::start` address with `recv_timeout`, `Bar` fixture
`Drop` stopping the thread. Product: `DbusThread::stop`, bounded
`Drop`, `connect` timeout. `make test`.

## Phase C — Root cause

Fix what Phase A found if it is inside `locus-bar` and small; else a
deferral row naming it. `make ci`.

## Tests

- New in `tests/dbus.rs`:
  - `DbusThread::stop` returns `true` within 10 s for a running thread
    with network, Bluetooth, MPRIS and tray (all on the test bus);
  - a thread whose session bus peer never answers: an item that
    registers, then stops reading its connection (raw socket held, not
    served); the thread still stops within the limit and the tray
    keeps serving other items.
- Every existing `locus-bar::dbus` test passes unchanged in behaviour.
- `make ci` green; 10 full `make test` runs with no hang.

## Definition of done

- No step in `tests/dbus.rs` can wait more than 10 s; no test in the
  default nextest profile more than 300 s.
- The bar's exit waits at most 2 s for the D-Bus thread.
- `Cargo.toml` at `0.5.13`; `CHANGELOG.md` `## [0.5.13] - <date>
  (untagged)`, `### Fixed`: the bar's exit no longer waits forever for
  its D-Bus services; a tray item or player that never answers no
  longer stalls its widget.
- `bar.md` and `testing.md` updated; roadmap row `done`.

## Open risks to watch during implementation

- The hang may not recur in Phase A; then the change ships the bounds
  and records the cause as unknown, with the 300 s limit making any
  recurrence a failure that names its step.
- A 25 s method timeout fails a call that a very slow app would have
  answered; the service already handles call errors (logs, keeps
  running).
- A thread left behind by `stop` still holds its bus connections until
  the process exits; harmless for the bar, which is exiting, and the
  test asserts it does not happen.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Phase A before Phase B | Bounds, product changes and nextest limit first, then the stress runs | The fixture's thread stop needs `DbusThread::stop`; with every bound in place a hang still fails with its step. |
| Each `block_on` step raced against a zruntime `sleep` | `SharedRuntime::timeout` (`bounded(what, future)`) | zruntime's own timeout is that race. |
| `Daemon::start` reads the address on a helper thread with `recv_timeout` | The daemon listens on a known `unix:path` in the tempdir; the test connects to it until it accepts, bounded to 10 s, checking the daemon has not exited | The reader thread's `/proc/self/task` entry outlived its `join`, failing `the_dbus_thread_runs_its_buses_alone` in 5 of 20 full runs; no thread, no race. |
| Silent-peer test: thread stops, tray keeps serving other items | Two tests: `a_silent_tray_item_does_not_keep_the_thread_from_stopping` (stops within 2 s while the bar waits on the item's `GetAll`), `a_silent_tray_item_does_not_stall_the_tray` (a second item shows within 10 s); plus `the_dbus_thread_stops_with_every_service_running` | One test per property; the silent peer is a raw socket that authenticates, says `Hello`, registers `/Silent` and then reads only until the bar's `GetAll` arrives. |
| Root cause fixed only when small (Phase C) | Three tray fixes in `tray.rs`, approved by the maintainer during implementation: (1) the watcher object is served before its name is requested; (2) with the bar's own watcher, registrations come only over its channel, not also from its own `StatusNotifierItemRegistered` signals; (3) item reads run as tasks of their own, one per item, a read asked for during one makes it read again, a read of an item that went away is cancelled | Found by the silent-peer test. (1) A registration between the name request and the object failed with `UnknownObject` and was lost (the stall test missed `GetAll` once). (2) Every item was read twice. (3) Reads were serial, so with (2) one silent item stalled the whole tray for 2 × 25 s (measured: the test passed at 50.0 s); now it holds up only itself (0.04 s). |
| libdbus default reply timeout confirmed in its source | Not re-read; 25 s is `_DBUS_DEFAULT_TIMEOUT_VALUE` (`25 * 1000` ms) in `dbus-connection-internal.h` | The dev image ships no libdbus source; the value is the one the plan named. |

Phase A findings: the hang did not recur. 10 full `cargo nextest run
--workspace` runs (each under `timeout 900`, a looping `locus-wm` test
run alongside) on the first version of this change: no test over 25 s,
no hang; the only failures were the reader-thread race above. Its cause
stays unknown; the most likely candidates are the unbounded waits this
change bounds (a fixture call the watcher never answered, or the join
of a stuck D-Bus thread while unwinding). Any recurrence now fails
within 10 s naming its step, or at worst after 300 s.

## Status

Planned 2026-10-31; approved and implemented 2026-10-31. On the final code, 10 more loaded full runs: 1007 of 1007 passed each
time, 19-24 s per run, no hang, no failure. `make ci` green. Version
0.5.13, untagged; no tag due.

| Deferred | Why | Where it would go |
|---|---|---|
| Root cause of the 2026-10-31 hang | Not reproduced in 10 loaded full runs (plus 10 before the final fixes); every wait it could have been is now bounded and names its step | A new change if a step timeout or the 300 s limit ever fires |
