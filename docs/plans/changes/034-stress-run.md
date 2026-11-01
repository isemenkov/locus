# Change 034 Implementation Plan — Stress run under starved resources

Change request: see how Locus behaves when the host is overloaded and
Locus gets very little CPU and memory: does it keep drawing, answer
input and IPC, keep its bar and wallpaper alive, and how far do frame
times move from the unloaded budget. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md),
[compositor.md](../../architecture/compositor.md) (frame statistics,
client supervisor) and plan [024](024-mutants-memory-limit.md) (cgroup
limits through a compose service).

## Scope recap

- **`make stress`** on the host runs `cargo xtask stress $(ARGS)` in a
  new `stress` compose service (extends `gui`) with a CPU limit
  (`STRESS_CPUS`, default `0.5`) and a memory limit without swap
  (`STRESS_MEM`, default `512m`; `memswap_limit` equal, as for
  `mutants`). Everything the run starts — Locus, its bar and wallpaper,
  load clients, the load generator — shares that one cgroup, so Locus
  competes for the capped resources the way it would on a starved host.
- **`cargo xtask stress`**, two modes:
  - **headless** (default, unattended): builds `locus`, `locus-bar`,
    `locus-wallpaper`, `locusctl` in release; starts `locus` with
    `LOCUS_BACKEND=headless` and this checkout's bar and wallpaper;
    waits for its IPC; empties the frame record
    (`locusctl debug frames --reset`); spawns `--clients N` (default 8)
    `foot` windows each flooding output (`foot sh -c 'yes | tr …'`, a
    fully damaged surface every frame); starts `stress-ng` with
    `--load` (`cpu`, `vm`, `io`, comma list; default `cpu,vm`) sized to
    the limit; every second for `--duration` (default 60 s) times one
    `locusctl version` round trip; then reads
    `locusctl --json debug frames`, stops everything and prints the
    report.
  - **`--nested`**: the same limits and load around a winit session
    (`run-nested`'s setup) for hands-on checks of input lag and
    animations; the report is printed when Locus quits.
- **Report** (stdout, one table): per output frames and `cpu_us`
  p50/p95/p99/max next to the 1 ms p99 budget; IPC round trip p50/max
  and unanswered calls; whether Locus is alive at the end; bar and
  wallpaper restarts (counted from the supervisor's log lines); the
  cgroup's `oom_kill` (`memory.events`), `nr_throttled` and
  `throttled_usec` (`cpu.stat`), peak memory (`memory.peak`).
- **Exit status**: failure when Locus died, or an IPC call went
  unanswered for 5 s; frame times only reported, never a failure
  (machine dependent).
- **Guard**: like `mutants`, the xtask refuses to run without a cgroup
  CPU or memory limit and says to use `make stress`;
  `--no-limit` skips the check (for a host-wide load test from a real
  session).
- **Docs**: `testing.md` gains a `Stress runs` section (how to run, what
  each number means, how to load the host instead of the container,
  the real udev session variant with `systemd-run --user --scope -p
  CPUQuota=… -p MemoryMax=… locus`), with the first measured run.

Out of scope:

- Changing Locus behaviour from what the run finds (OOM score of the
  compositor, frame pacing under throttling, supervisor backoff tuning):
  each finding is a follow-up change.
- GPU contention and GL time (headless renders nothing; frame stats
  exclude GPU time). Nested mode shows it only by eye.
- A run in `make ci` (timing depends on the host).
- Input latency numbers: no injected input path in the binary; judged
  by hand in nested mode.

## Sources of truth

- cgroup v2: `cpu.max`, `cpu.stat`, `memory.max`, `memory.events`,
  `memory.peak` (kernel `Documentation/admin-guide/cgroup-v2.rst`).
- Compose `cpus`, `mem_limit`, `memswap_limit` (as used by the
  `mutants` service).
- `stress-ng` manual (`--cpu`, `--vm`, `--vm-bytes`, `--io`,
  `--timeout`), Debian trixie package.
- `xtask/src/mutants.rs` (`memory_limit`, `oom_kills`, the limit
  guard), `xtask/src/main.rs` (`run_nested`), `crates/locus/src/backend.rs`
  (headless choice), `locusctl --json debug frames` (`OutputFrameStats`).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where limits come from | A `stress` compose service with `cpus`/`mem_limit`/`memswap_limit` from env, set by `make stress` | Same pattern as `mutants`; no host tooling, no root, works from any session |
| Load inside or outside the cgroup | Inside, same cgroup as Locus | Models "Locus left very little": it fights for the capped share. Host-wide load is documented, not automated |
| Default mode | Headless, unattended, report | Repeatable, comparable between runs; nested only adds feel |
| Load clients | `foot` flooding output (already in the `gui` image) | Real Wayland client, full damage each frame, no new client to write |
| Load generator | `stress-ng` from apt in the `gui` stage | Covers CPU, memory and I/O in one tool; nothing in std does this |
| Swap | None (`memswap_limit = mem_limit`) | Memory pressure ends in OOM kills, which the report counts; swap would only hide it |
| Reading frame stats | `locusctl --json debug frames`, parsed with `serde_json` (already an xtask dependency) | No new IPC client in xtask; same numbers users see |
| Pass/fail | Fail only on a dead Locus or an unanswered IPC call | Frame times are host dependent; liveness is not |
| New crates | None | std + existing xtask deps |
| Version bump | Patch, `0.5.20` → `0.5.21`, untagged | Tooling change; no tag-due condition |

## Files created / modified

- `docs/plans/changes/034-stress-run.md` (this plan)
- `docs/roadmap.md` (row 034)
- `docker-compose.yml` (`stress` service)
- `docker/dev/Dockerfile` (`stress-ng` in the `gui` stage)
- `Makefile` (`stress` target, `STRESS_CPUS`, `STRESS_MEM`)
- `xtask/src/stress.rs` (new), `xtask/src/main.rs` (command, usage)
- `xtask/src/mutants.rs` (cgroup readers moved to a shared module if
  `stress.rs` reuses them; e.g. `xtask/src/cgroup.rs`)
- `docs/architecture/testing.md` (`Stress runs`)
- `docs/architecture/workspace.md` (xtask command list)
- `Cargo.toml` (version), `Cargo.lock`, `CHANGELOG.md`

## Phase A — Container and make target

- `stress-ng` in the `gui` image; `stress` service; `make stress`
  printing the limits it uses.
- Check: `make stress ARGS=--help` runs in a limited container
  (`cat /sys/fs/cgroup/cpu.max /sys/fs/cgroup/memory.max` show them).

## Phase B — Cgroup readers

- Move `memory_limit` and `oom_kills` from `mutants.rs` to
  `cgroup.rs`; add `cpu_limit` (`cpu.max`), `throttling` (`cpu.stat`),
  `memory_peak`. Unit tests on sample file contents.

## Phase C — Headless run

- `stress.rs`: argument parsing, limit guard, build, start Locus and
  wait for IPC, reset frames, spawn clients and `stress-ng`, IPC probe
  loop, collect, stop everything (process groups, `SIGTERM` then
  `SIGKILL` after 2 s), report, exit status.
- Report formatting as a pure function over a `Measured` struct, unit
  tested.

## Phase D — Nested mode

- `--nested`: `run-nested`'s environment with the same load; report on
  quit.

## Phase E — Docs and first run

- `testing.md` section; workspace.md command list; one run at defaults
  and one at `STRESS_CPUS=0.2 STRESS_MEM=256m` recorded in Status.

## Tests

- Unit: cgroup readers (`max` / numeric / missing files), `stress`
  argument parsing (defaults, bad `--load`, `--clients 0`), report
  rendering and exit decision table (alive/dead × answered/unanswered).
- `make ci` passes.
- Manual: `make stress` at defaults and starved; `make stress
  ARGS=--nested` by hand.

## Definition of done

- `make stress` runs unattended and prints the report; `--nested`
  works.
- Tests above pass, `make ci` green.
- `testing.md`, `workspace.md`, roadmap row updated.
- `Cargo.toml` at `0.5.21`; `CHANGELOG.md` has
  `## [0.5.21] - YYYY-MM-DD (untagged)` with an `### Added` entry for
  `make stress` / `cargo xtask stress`.

## Open risks to watch during implementation

- Headless may not produce frames at a steady rate (no vblank): frame
  count per second must be checked before trusting the numbers; if
  it renders only on demand, the report states frames per second too.
- `foot` under headless: needs a font and no GPU (shm path); if it
  refuses, fall back to a tiny shm client and stop and ask before
  writing one.
- `stress-ng --vm` at the memory limit may OOM-kill Locus first, which
  ends the run early; size `--vm-bytes` to a share of the limit and
  report it.
- Supervisor restart counting from log text is fragile; if the log line
  is not stable, ask whether to expose a counter instead (that is a
  compositor change, out of scope here).
- Docker `cpus` uses CFS quota; very low quotas (0.1) may make the
  build step itself too slow: build before applying load, or build in
  `dev` first.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

planned.

| Deferred | Why | Where it would go |
|---|---|---|
| GPU contention and GL time | Not visible headless; frame stats exclude GPU | Follow-up with GPU timer queries |
| Injected input latency | No input injection in the binary | Follow-up if hand checks show lag |
| Fixes for what the run finds | Behaviour changes | One change per finding |
