# Change 066 Implementation Plan — Split the frame time, compare profiles

Change request: act on the profile run of 2026-12-11 (`Profile` workflow
run 48779170161, commit `3dc6066`, Hetzner `ccx23`). The benches leave
nothing worth optimizing, but a live session misses the frame budget
(p99 3.5 to 4.8 ms against 1 ms) and Locus cannot say where that time
goes; and the run compared `master` with itself, so it measured noise.
Make the frame statistics name the cause, and make a profile run compare
against the last profiled commit. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (frame statistics),
[ipc.md](../../architecture/ipc.md),
[testing.md](../../architecture/testing.md#cloud-runs) and
[change 058](058-settle-once.md).

## Results this plan starts from

Head medians of the 2026-11-30 run (46401821976, `db21ece`) and this
one, both on `ccx23` in `hel1`:

| Bench | 2026-11-30 | 2026-12-11 | Change | Budget |
|---|---|---|---|---|
| `handle` layout-animation (154 events) | 268.3 µs | 185.3 µs | −31 % | 1.2 µs per event of 20 |
| `handle` outputs-scratchpads-dialogs (122) | 315.8 µs | 271.7 µs | −14 % | 2.2 µs of 20 |
| `handle` window-churn (173) | 529.3 µs | 314.3 µs | −41 % | 1.8 µs of 20 |
| `handle` recorded, same logs | 379 / 417 / 690 µs | 300 / 375 / 464 µs | −21 / −10 / −33 % | — |
| `frame` 5 / 20 / 50 windows | 54.0 / 212.9 / 550.5 µs | 59.4 / 233.9 / 602.2 µs | +9 to +10 % | 1 ms at 20 |
| `arrange` 500, Grid / Scroll / Stack | 4.34 / 2.38 / 0.54 µs | 4.73 / 2.56 / 0.57 µs | +6 to +9 % | 50 µs |
| `resolve` 1000, unmatched / indexed | 0.21 / 0.26 µs | 0.23 / 0.26 µs | +10 / +2 % | 5 µs |
| `plan` build 100 / animating 100 | 1.53 / 2.83 µs | 1.50 / 2.98 µs | −2 / +5 % | part of frame |

- **Change 058 worked.** `handle` is 14 to 41 % faster although the
  machine was, if anything, slower.
- **`frame` +10 % is not shown to be a regression.** `arrange` and
  `resolve` slowed by up to 9 and 10 % with no source change in their
  crates, so the two servers differ by about that much. Changes 061, 063
  and 064 did touch the compositor, so it is not ruled out either; only
  a same-server run against `db21ece` decides it.
- **Noise inside one run**: base and head were both `3dc6066`, yet
  `grid/10` reads +49.9 % and `build_animating/100` −8.3 %. Medians over
  1 µs stay within about 2 %, apart from the latter.
- **Hot functions.** `frame`: 54 % of samples are under wayland client
  dispatch, upstream code; `render_dirty` itself fell from 9.6 to 6.3 %.
  `handle`: `observe` 15.6 % self, the per-event `tracks` map about 11 %
  built and dropped. At a tenth of its budget it is not worth a change.

The live session (udev, i3-6100T with 4 threads, HD 530, `powersave`,
load average 12 to 14 from builds and containers, 4 layers on `DP-2`),
six `locusctl debug frames` readings over about three minutes:

| | p50 | p95 | p99 | max |
|---|---|---|---|---|
| `cpu_us` | 542 to 793 | 2000 to 3267 | 3541 to 4796 | 5508 to 8283 |

- `cpu_us` is not CPU time. It is wall time (`Instant`, `state.rs:803`)
  around `frame::build` and `Backend::render`, so it includes GL calls,
  the KMS commit and any time the thread waits for a CPU. The budget is
  defined as plan plus element build, so it cannot be checked today.
- Over three 15 s windows `/proc/<pid>/task/<tid>/schedstat` gives the
  loop thread 338 / 573 / 481 ms on a CPU and 361 / 1066 / 871 ms
  runnable but waiting for one: 1.1 to 1.9 times its run time. This
  covers the whole loop, not frames alone, so it makes CPU contention
  the likely cause, not the proven one.

## Scope recap

- `frame_stats` and `locusctl debug frames` report, beside the total, the
  part the budget covers, the render and submit part, and the CPU time
  the thread really used.
- The `Profile` workflow compares against the last profiled commit by
  default and refuses to compare a commit with itself by default.
- One cloud run and one live measurement with the new numbers; budgets
  and their actuals move to a living document.

Out of scope:

- Optimizing `handle`, `arrange`, `resolve`, `plan`: 2 to 11 % of their
  budgets.
- The cure for the live p99 (scheduling priority, or the render path):
  its own change once phase C names the cause.
- GPU timer queries.
- The two mutants missed by the 2026-12-11 mutation run: a separate
  follow-up change.

## Sources of truth

- Artifact `profile` of runs 46401821976 and 48779170161.
- `crates/locus-compositor/src/state.rs` (`render_dirty`),
  `frame_stats.rs`, `backend/mod.rs` (`Rendered`), `backend/udev/mod.rs`,
  `backend/winit.rs`, `backend/headless.rs`.
- `crates/locus-ipc/src/message.rs` (`OutputFrameStats`),
  `crates/locusctl/src/print.rs`.
- `clock_gettime(2)` (`CLOCK_THREAD_CPUTIME_ID`),
  `Documentation/scheduler/sched-stats.rst` (schedstat).
- [Step 16 budgets](../steps/16-hardening.md#budgets);
  `.github/workflows/profile.yml`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| New fields per output | `build_us` (plan + element build: the budget), `render_us` (the rest: GL calls and submit), `busy_us` (thread CPU time of the whole frame) | `build_us` is checkable against 1 ms; `cpu_us` well over `busy_us` means waiting (for a CPU, the driver or the kernel), close to it means Locus is computing |
| Existing `cpu_us` | Keeps name and value; its doc comment and docs say wall time | Renaming breaks the IPC protocol for a wording fix |
| Wire format | New fields are `Option<Spread>`, missing reads as `None`; no `PROTOCOL_VERSION` bump | Additive; a new `locusctl` still reads an older compositor |
| Where the split is taken | `Rendered` gains the element build time, measured in the udev and winit `render`; headless reports zero. `render_dirty` times `frame::build` | Only the backend knows where element building ends |
| Thread CPU clock | `rustix::time::clock_gettime(ThreadCPUTime)` through `smithay::reexports::rustix`, as the crate already uses rustix. If its `time` feature is off there, enable it on the workspace `rustix` and record it in `workspace.md` | No new crate; two calls per frame |
| Profile base | Input `base` defaults to `last`: the commit of a new `Last profile: YYYY-MM-DD (<commit>)` line in `testing.md`, resolved in the `up` job. `last` equal to head fails before a server is created; a ref typed by hand is always accepted | Both successful runs so far compared `master` with itself. The line mirrors `Last run:` for mutants. Typing the same ref still allows a deliberate noise run |
| First value of the line | `2026-12-11 (3dc6066)` | The run this plan analyses |
| Budget actuals | A `Budgets` table in `testing.md`, linked from `compositor.md`; the step 16 table stays as it is | Step 16 is a landed record. Change 058 planned to edit it, against `process.md`; this corrects that |
| `.folded` in the artifact (deferred by 058) | Dropped | The SVGs already carry full stacks: caller shares above were read from them |
| Version | Patch, `0.7.3` → `0.7.4`, untagged | Backwards compatible feature; no wire format bump, so no tag due |

## Files created / modified

- `crates/locus-compositor/src/`: `state.rs`, `frame_stats.rs`,
  `backend/mod.rs`, `backend/udev/mod.rs`, `backend/winit.rs`,
  `backend/headless.rs`; `tests/damage.rs`.
- `crates/locus-ipc/src/message.rs`, `tests/common/mod.rs` and the
  snapshots that hold `frame_stats`.
- `crates/locusctl/src/print.rs`, `src/main.rs` (help text),
  `tests/cli.rs`.
- `.github/workflows/profile.yml`.
- `docs/architecture/testing.md`, `compositor.md`, `ipc.md`
  (`workspace.md` only if the `rustix` feature is needed).
- `docs/plans/changes/058-settle-once.md` (status only),
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`.

## Phase A — Split frame time

`Sample` and `Rendered` carry the parts, `summary` spreads them, IPC and
`locusctl debug frames` show `build_us`, `render_us` and `busy_us` under
`cpu_us`. A field the compositor did not send prints no line.

## Phase B — Profile base

`base: last` in `profile.yml`, resolved and checked in `up` (its sparse
checkout also takes `docs/architecture/testing.md`) and passed to the
`profile` job as an output; the `Last profile:` line; the `Budgets`
table.

## Phase C — Measure (needs approval, a commit and a push)

1. `Profile` dispatch, base `db21ece`, head this change, all benches
   (at most 0.15 EUR net). It settles the `frame` +10 % and is phase D
   of change 058 (same server for both sides).
2. Live session after a rebuild and restart by the maintainer:
   `locusctl debug frames --reset`, then 600 frames each with 20 windows,
   (a) machine quiet, (b) under a build; `schedstat` beside both.

Results go to `Budgets`, `Last profile:` and the status of 058 and this
plan.

## Phase D — Findings (checkpoint)

A table of cause and proposed follow-up, shown for approval:

| Phase C shows | Follow-up change |
|---|---|
| p99 fine when quiet; under load `cpu_us` far over `busy_us` | Raise the loop thread's scheduling priority (choices: `SCHED_RR` with reset-on-fork through `CAP_SYS_NICE`, or rtkit); children must not inherit it |
| `render_us` high when quiet | Render path: `perf` on a `make stage PROFILING=1` session |
| `build_us` over 1 ms when quiet | Element build, with a bench for it first |
| `frame` slower than `db21ece` on the same server | Bisect over 061, 063 and 064 |

## Tests

- `frame_stats.rs`: each part is spread on its own; the ring wraps and
  resets with them.
- `damage.rs`: over IPC, `build_us` and `busy_us` are above zero after a
  drawn frame, and `build_us` max is at most `cpu_us` max.
- `locus-ipc`: round trip with the new fields, and a reply without them
  decodes to `None`.
- `locusctl`: output with and without the new fields.
- Workflow: `actionlint` if the dev image has it, else by the phase C
  dispatch; one default dispatch at an unchanged head must fail in `up`
  with no server created.
- In the container: `cargo test` and `cargo clippy --all-targets` for
  `locus-ipc`, `locus-compositor` and `locusctl`. Full check left to CI.

## Definition of done

- `locusctl debug frames` shows the three parts on udev.
- A default `Profile` dispatch compares with the last profiled commit.
- `Budgets` holds bench and live actuals with run id and machine; the
  findings table is filled and a follow-up chosen.
- `Cargo.toml` at `0.7.4`; `CHANGELOG.md` has `## [0.7.4] - <date>
  (untagged)` with Added (frame time parts) and Changed (profile base).
- Roadmap rows of 058 and 066 updated.

## Open risks to watch during implementation

- Percentiles of the parts do not add up to those of the total: each is
  ranked on its own. The docs say so.
- `busy_us` includes driver work on the loop thread but not on Mesa's
  own threads.
- `cpu_us` minus `busy_us` mixes waiting for a CPU with blocking in the
  driver or the KMS commit; `schedstat` in phase C tells them apart.
- `db21ece` has `--hot` and `--timings` (its own run used them), but a
  later toolchain bump could stop an old base from building; then name a
  newer base.
- The live machine is not the reference machine of step 16, so its
  numbers are recorded with the machine's name, not compared with it.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Only `base` resolved in `up` and passed on | `base` and `head` both, to full commit ids through the GitHub API | `actions/checkout` does not take short ids such as `db21ece`, the base phase C names; a pinned head also cannot move between the check and the run |
| `up` also checks out `docs/architecture/testing.md` | The `docs/architecture` directory | Sparse checkout in cone mode takes directories only |
| `Sample` carries every part | Total, build and busy; `render_us` is derived per frame in `summary` | It is the difference of the first two |

## Status

Phases A and B implemented 2026-12-11. Phase C (commit, push, `Profile`
run, live measurement) and phase D are pending approval.

| Deferred | Why | Where it would go |
|---|---|---|
| Cure for the live p99 | Cause not proven yet | The follow-up phase D picks |
| `Observed.tracks` rebuilt per event (about 11 % of `handle`) | `handle` is at a tenth of its budget | A later `locus-wm` change, if the budget gets tight |
| Mutants missed on 2026-12-11: `reconcile.rs:244`, `workspace.rs:58` | Not a profiling matter | A follow-up change of their own |
