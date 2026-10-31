# Change 024 Implementation Plan — Bounded and faster mutation runs

Change request: a mutation run may use at most 80% of the host's
memory, so a runaway mutant cannot push the host into swap or out of
memory, and a full run gets as fast as the host allows without
changing what it catches. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing) and plan
[015](015-mutation-testing.md).

## Scope recap

- **What happened.** The 2026-10-31 full run took 8305 s with one
  worker on a 20-core host. The host reached 425 MiB free of 31 GiB
  with 6.7 GiB in swap while `locus-ipc` mutants timed out after 113 s
  each; Claude Code killed the `docker compose run` client (the
  container kept running). Where the time went, from
  `mutants.out/outcomes.json`:

  | Crate | Mutants | Build | Test | Of which timeouts |
  |---|---|---|---|---|
  | `locus-wm` | 433 | 793 s | 4506 s | 578 s |
  | `locus-ipc` | 112 | 166 s | 1131 s | 925 s |
  | `locus-config` | 392 | 607 s | 209 s | 0 |
  | `locus-layout` | 174 | 125 s | 200 s | 114 s |
  | the other three | 309 | 257 s | 161 s | 0 |

  Tests are 76% of the time, timeouts a fifth of that; one worker uses
  one core for most of the run.
- **Memory cap.** `make mutants ARGS="..."` on the host runs `cargo
  xtask mutants $(ARGS)` in a new `mutants` compose service limited to
  80% of the host's `MemTotal` (computed when the target runs;
  `MUTANTS_MEM_PERCENT` overrides it), with no swap in the container: a
  mutant that reaches the limit is killed at once instead of swapping
  until it times out.
- **Guard.** `cargo xtask mutants` refuses to start without a cgroup
  memory limit and says to use `make mutants`; `--no-memory-limit`
  skips the check.
- **OOM report.** After the run the xtask reads `oom_kill` from
  `/sys/fs/cgroup/memory.events` and, when above zero, says how many
  processes the limit killed and that their mutants show as caught or
  unviable.
- **Parallel workers.** The xtask picks `--jobs` from the host: the
  smaller of `cpus / 4` and `memory limit / worker budget`, at least 1,
  at most 8, unless `--jobs` is given. Each worker keeps its own copy
  of the tree and target dir (015's fix). The worker budget is
  measured in Phase A, not guessed.
- **Bounded test processes.** A nextest `mutants` profile, selected by
  the xtask (`NEXTEST_PROFILE=mutants`): `test-threads` so that all
  workers together use about the host's cores, and a per-test
  `slow-timeout` that terminates a test running far past its baseline
  time. A hung or looping test then fails in seconds (counts as caught)
  instead of waiting out the whole-run timeout.
- **Run timeout.** `.cargo/mutants.toml` `timeout_multiplier` set from
  the measured baseline so cargo-mutants' own timeout stays a backstop
  above the per-test one, not a 113 s wait.
- **Find the memory culprit.** Phase A records memory per mutant for
  `locus-ipc` and finds which mutants grew. If a test helper is the
  cause (for example the scripted server or client in
  `locus-ipc/tests/client.rs` waiting forever), it gets a timeout in
  the test. If the library itself would loop or grow without bound on
  bad input, stop and ask: that is a behaviour change.
- **Measured options, adopted only if they pay.**
  - `PROPTEST_CASES` lower during mutation runs (the proptests use
    `ProptestConfig::default()`, which reads it), adopted only if a run
    of the affected crates catches the same mutants.
  - A `mutants` cargo profile with `opt-level = 1` (debug assertions
    and overflow checks kept on: `check_invariants` is a debug
    assertion), adopted only if build plus test time of a `locus-wm`
    sample run goes down.
- **Repeat runs.** Docs name `--iterate` (skip mutants caught by the
  previous run, retest the missed ones) for checking fixes such as
  changes 020 and 023.
- **Docs:** `testing.md` (how to run, what the settings do, measured
  numbers), `process.md` (diff-run command, run time) and its copy in
  `CLAUDE.md` name `make mutants`.

Out of scope:

- A memory limit or nextest profile for `make test`, `make ci` or other
  dev runs.
- Changing which crates are mutated or which tests run per mutant
  (`test_workspace = false` stays).
- Fixing missed mutants: changes 020 and 023.

## Sources of truth

- Docker Compose service reference: `mem_limit`, `memswap_limit`
  (cgroup v2 `memory.max`, `memory.swap.max`).
- Linux cgroup v2 `memory.max`, `memory.current`, `memory.peak`,
  `memory.events` (`oom_kill`), visible inside the container's cgroup
  namespace at `/sys/fs/cgroup/` (host: cgroup v2, memory controller
  on).
- `cargo mutants --help` (27.1.0): `--jobs`, `--jobserver`,
  `--timeout-multiplier`, `--minimum-test-timeout`, `--iterate`,
  `--profile`; `.cargo/mutants.toml` keys of the same names.
- nextest configuration: profiles, `test-threads`, `slow-timeout`
  (`period`, `terminate-after`), `NEXTEST_PROFILE`; existing
  `.config/nextest.toml` (`ci` profile).
- `proptest` `ProptestConfig::default()` reading `PROPTEST_CASES`.
- `docker-compose.yml` `profile` service (the `extends: dev`,
  `profiles: [...]` pattern), `Makefile` `profile` target,
  `xtask/src/main.rs` `mutants`.
- `mutants.out/outcomes.json` and `debug.log` of the 2026-10-31 run.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where the memory limit lives | Docker cgroup limit on a `mutants` service | Covers every process of the run with one number; `setrlimit(RLIMIT_AS)` limits address space, not memory, and breaks rustc and test binaries that reserve large mappings. |
| How 80% is computed | Makefile, from `/proc/meminfo` `MemTotal`, passed as `MUTANTS_MEM` (`<n>k`) | Compose cannot compute; only the host knows its total. |
| Compose default | `mem_limit: ${MUTANTS_MEM:-0}` | An unset variable must not break compose for the other services; `0` is no limit, which the guard refuses. |
| Swap in the container | None (`memswap_limit` = `mem_limit`) | Swapping made the 2026-10-31 timeouts slow and doubtful; a kill is fast and shows in `oom_kill`. |
| Run without a limit | Refused unless `--no-memory-limit` | The command the docs gave so far would otherwise run unlimited without notice. |
| OOM-killed mutants | Reported, not reclassified | cargo-mutants sees a failed test or build and cannot tell why. |
| Workers | `min(cpus / 4, limit / budget)`, clamped to 1..=8, `--jobs` overrides | Parallel workers are the largest gain (one core used today); four cores per worker leave room for rustc and nextest threads; the memory term keeps workers inside the cap. |
| Worker budget | Measured: peak `memory.current` of a one-worker `locus-wm` run (the largest crate) plus 25%; a constant in the xtask with the measurement in a comment | A guessed number either wastes the host or trips the cap. |
| Test threads | nextest `mutants` profile, `test-threads` = `max(1, cpus / jobs)`, passed by the xtask through `NEXTEST_TEST_THREADS` | Without it every worker's nextest starts one thread per core, `jobs × cpus` in all, and contention looks like timeouts. |
| Hung tests | nextest `mutants` profile `slow-timeout`, period and `terminate-after` from the slowest baseline test × 3 (measured) | Ends the hang of one test in seconds, for any crate, instead of the whole-run timeout; a terminated test is a failure, so the mutant is caught. |
| Run timeout | `timeout_multiplier` so the auto timeout is above the per-test limit times the tests' serial share | Stays a backstop for hangs outside a test (a build, nextest itself). |
| Proptest cases | `PROPTEST_CASES` set by the xtask only if Phase E shows the same caught set at the lower count | Fewer cases is the second-largest saving in `locus-wm`, but must not hide mutants only a rare case catches. |
| `opt-level = 1` profile | Adopted only if Phase E measures a net gain | Faster tests, slower builds; the sum decides. |
| Repeat runs | `--iterate` documented, no code | cargo-mutants already supports it. |
| Version | Patch, untagged: next free after the last landed change | Tooling: no config API, `locusctl`, IPC or behaviour change. |

## Files created / modified

- `docker-compose.yml`: `mutants` service (`extends: dev`,
  `profiles: [mutants]`, `mem_limit`, `memswap_limit`).
- `Makefile`: `mutants` target, `MUTANTS_MEM_PERCENT`, help line,
  `.PHONY`.
- `.config/nextest.toml`: `mutants` profile.
- `.cargo/mutants.toml`: `timeout_multiplier`; `profile = "mutants"`
  if Phase E adopts it.
- `.cargo/config.toml`: `[profile.mutants]`, if Phase E adopts it.
- `xtask/src/main.rs` (or a new `xtask/src/mutants.rs` if it outgrows
  `main.rs`): limit guard, `--no-memory-limit`, job count, nextest
  profile and thread env, `PROPTEST_CASES` if adopted, OOM report, help
  text; tests.
- `crates/locus-ipc/tests/client.rs` (or another test helper), if
  Phase A finds a helper that hangs or grows.
- `docs/architecture/testing.md`, `docs/process.md`, `CLAUDE.md`.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — Measure

By hand, in the dev container, before any setting is chosen:

- Baseline test durations per test (`cargo nextest run` over the seven
  crates, `--message-format libtest-json` or nextest's own timing
  output): the slowest test and the total.
- One worker over `crates/locus-wm/**` (a sample via `--shard 1/8`)
  with `memory.current` sampled every second: peak per worker.
- One worker over `crates/locus-ipc/**`, sampling `memory.current` and
  the largest process's RSS and command line every second beside
  `debug.log`'s mutant start lines: which mutants grow and how far.
- Results in Status (Measured).

## Phase B — Memory cap

- `mutants` service and `make mutants` (prints the limit in GiB).
- Check: `docker inspect` of the running container shows `Memory` and
  `MemorySwap` at 80% of `MemTotal`.

## Phase C — xtask

- `memory_limit(memory_max: &str) -> Option<u64>`,
  `oom_kills(memory_events: &str) -> u64`,
  `jobs(cpus, limit, budget) -> usize`.
- `mutants`: strip `--no-memory-limit`; refuse without a limit
  (`cargo xtask mutants runs only with a memory limit: run it with make
  mutants, or pass --no-memory-limit`); unless `--jobs`/`-j` is in the
  args, add `--jobs <n>`; set `NEXTEST_PROFILE=mutants` and
  `NEXTEST_TEST_THREADS`; print the limit, jobs and threads. After the
  run, print the OOM report when `oom_kill` > 0, then map the exit code
  as today.

## Phase D — Per-test and run timeouts

- nextest `mutants` profile: `slow-timeout` from Phase A,
  `fail-fast = true` (the first failing test is enough to catch a
  mutant).
- `.cargo/mutants.toml` `timeout_multiplier` from Phase A.
- The fix for the helper Phase A found, if any.
- Check: the 14 mutants that timed out on 2026-10-31 (`--file` on their
  files, `--re` on their names) now fail or time out within the new
  limits; none is missed.

## Phase E — Measured options

- `PROPTEST_CASES`: run `crates/locus-{wm,layout,rules,anim,ipc,config}/**`
  at the default and at a lower count (64, then 32 if 64 holds); adopt
  the lowest count whose caught set equals the default's.
- `opt-level = 1`: a `locus-wm` `--shard 1/8` run with and without
  `--profile mutants`; adopt if build plus test time is lower.
- Each result, adopted or not, in Status.

## Phase F — Full run and docs

- A full `make mutants` run: wall time, peak memory, OOM kills, missed
  count against the 2026-10-31 run (126 missed; any difference is
  explained or the change is not done).
- `testing.md`: `make mutants`, the cap, jobs and threads, the nextest
  profile, `--iterate`, measured run time. `process.md` and `CLAUDE.md`:
  `make mutants` in the commands, run time updated.

## Tests

- Unit (xtask): `memory_limit` on `max`, `max\n`, a number, an empty
  string; `oom_kills` with and without `oom_kill`, with `oom_kill 3`;
  `jobs` at 20 cpus / 25 GiB / budget from Phase A, at 2 cpus, with a
  limit below one budget (gives 1), with many cpus (capped at 8);
  arg handling: `--no-memory-limit` stripped, a user `--jobs 2` or
  `-j2` not overridden, other args kept in order.
- By hand: the guard refuses `docker compose run --rm dev cargo xtask
  mutants --list` and allows it with `--no-memory-limit`; `make mutants
  MUTANTS_MEM_PERCENT=1 ARGS="--file 'crates/locus-ipc/src/codec.rs'"`
  reports a non-zero kill count.
- `make ci` green.

## Definition of done

- Phase F's full run: no swap use in the container, no OOM kill at 80%,
  the same missed mutants as the 2026-10-31 run (or each difference
  explained), wall time recorded; target under 40 min on this host.
- `make ci` green; the by-hand checks done.
- `Cargo.toml` bumped one patch; `CHANGELOG.md` section `(untagged)`
  with `### Changed`: mutation runs go through `make mutants`, limited
  to 80% of the host's memory without swap, with parallel workers
  sized to the host and a per-test time limit; `cargo xtask mutants`
  refuses to run without a memory limit and reports processes the
  limit killed.
- `testing.md`, `process.md`, `CLAUDE.md` updated; roadmap row 024
  done.

## Open risks to watch during implementation

- **cgroup files inside the container.** With cgroup v2 and Docker's
  private cgroup namespace (the default), `/sys/fs/cgroup/memory.max`
  is the container's own limit. On a host cgroup namespace it shows the
  host's; then the guard refuses and `--no-memory-limit` is the way out.
  Check first in Phase A.
- **Disk.** Each worker copies the tree and builds its own target dir
  under the container's `/tmp`. Measure one worker's size in Phase A;
  with 5 workers it multiplies.
- **Timing under load.** Per-test limits measured on an idle host can
  trip when 5 workers share it, making slow tests look failed and
  mutants falsely caught. The `×3` margin and `test-threads` are meant
  to prevent that; Phase F's missed list checks it.
- **A kill of `cargo-mutants` itself.** The OOM killer normally picks
  the largest process, a test binary; if it picks `cargo-mutants`, the
  run stops and `mutants.out/` keeps what was done.
- **Jobserver.** cargo-mutants' jobserver (on by default, `NCPUS`
  tokens) caps cargo's build jobs across workers; nextest does not take
  tokens, which is why `test-threads` is set separately.
- **80% too tight on a small host.** The baseline build could be
  killed (exit 4); then `MUTANTS_MEM_PERCENT` goes up or the limit is
  revisited.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Not planned: disk | The xtask also bounds `--jobs` by free disk (1.6 GiB per worker), refuses to start without room for the jobs plus 2 GiB, and stops the run with SIGINT below 1 GiB free | Asked during implementation ("safety free space"): the host had 5 GiB free on `/`, where the container's `/tmp` holds every worker's copy. |
| `--list` checked like a run | `--list` and `--list-files` skip the disk check | They copy nothing; the memory guard still applies. |
| Code in `main.rs` or a new module | `xtask/src/mutants.rs`; `MUTATED` moved there | The guard, job sizing and disk watch outgrew `main.rs`. |
| One `slow-timeout` from the slowest test × 3 | 5 s for every test, 60 s (20 s × 3) for `locus-wm::invariants` by override | The proptest (19 s) is 14 times the next slowest test (1.3 s); one limit for both would wait a minute on every hang. |
| `timeout_multiplier` set from the baseline | Unchanged (default 5) | The auto timeout is about 110 s for a full run and at least 20 s; the per-test limits end hangs before it, so it is already the backstop. |
| Phase A samples through `make mutants` | `docker run --memory 26g` with the image and `cargo mutants -j1` directly, a sampler script in the scratchpad | The sampling ran before the service existed. Started without asking first, against `process.md`; later runs were asked. |
| Phase D: rerun the 14 timeouts; by-hand OOM check | Run after freeing 2.4 GiB of this project's own stale build output: `/home/dev/target/mutants` in the `target` volume (the shared dir the xtask built in before change 015's fix) and `config-template/target` (last built 2026-10-13) | With 3.3 GiB free the new guard refused a run (3.6 GiB needed); other projects' Docker data was left alone. |
| Phase E: `PROPTEST_CASES` and `opt-level = 1` runs | Not run, nothing adopted | Maintainer: no rerun of everything; three near-full runs for the proptest count, and disk as above for the opt-level sample. |
| Phase F: full run | Not run | Maintainer: no full rerun. |

## Status

Done, with Phases E and F deferred (see Deviations and the table
below). `make ci` fails in clippy on
`crates/locus-compositor/benches/frame.rs` (`expect()` on `Option` in
`tests/common/mod.rs`), change 022's uncommitted bench; every other
step of it passes (952 tests, deny, template, clippy without
`locus-compositor`). Version 0.5.8, the number change 022's plan also
names.

Measured (Phase A, 2026-10-31, 20 cpus, 31 GiB):

| What | Result |
|---|---|
| Baseline tests, seven crates | 389 tests, 19.5 s; slowest `locus-wm::invariants` proptest 19.2 s, next `locus-rules::prefilter` 1.3 s |
| One worker, `locus-wm --shard 1/8` | 55 mutants in 12 min (4 missed, 44 caught, 7 unviable); `memory.peak` 2.56 GiB |
| One worker, `locus-ipc` | 112 mutants in 7 min (2 missed, 75 caught, 25 unviable, 10 timeouts at 20 s); `memory.peak` 17.4 GiB |
| Memory culprit | `line_buffer_ignores_how_reads_split` (`tests/codec.rs`) at 17 GiB RSS under `LineBuffer::pop` returning `Ok(Some(vec![]))`, `vec![0]` or `vec![1]`: its `while let` loop collected lines forever. The other ipc timeouts were deadlocks: the client tests' server blocked on `read_line` |
| One worker's disk | 1.2 GiB target after building every mutated crate's tests, 6 MiB tree copy |
| Cap | `mutants` container: `memory.max` 26 776 944 640 (80%), `memory.swap.max` 0; `dev` unchanged (`max`) |
| Guard | `cargo xtask mutants --list` in `dev` refuses; `make mutants ARGS=--list` runs (24.9 GiB, 1 job at 3.3 GiB free); a real run refuses with 3.3 GiB free |

From these the xtask on this host would pick 5 jobs (cpus / 4) with
4 test threads each, given about 10 GiB of free disk.

Phase D (`make mutants`, 2 jobs at 5.4 GiB free, 10 test threads
each): the 14 mutants that timed out on 2026-10-31, plus 8 more the
`--re` matched, in 4 min: 21 caught, 1 missed (`log.rs:310` delete
field `border_width`, already in the 2026-10-31 missed list, change
023), no timeout, no OOM kill. The `locus-ipc` ones fail in 3.5 to
5.6 s (were 113 s each), the three `locus-wm` hangs at the 60 s
proptest limit (were 113 s).

By hand: `make mutants MUTANTS_MEM_PERCENT=1 ARGS="--file
crates/locus-ipc/src/codec.rs"` reports "the memory limit killed 10
processes" and fails the baseline (exit 4).

Not shown: the full-run time and missed count (Phase F, deferred).
`mutants.out/` holds the 2026-10-31 full run again, for change 023 and
`--iterate`.

| Deferred | Why | Where it would go |
|---|---|---|
| Phase E: `PROPTEST_CASES`, `opt-level = 1` | Near-full runs, not wanted now | A later change with its own runs |
| Phase F: full run under the cap, run time | No full rerun now | The next due full run reports it |
| Memory limit and nextest profile for other dev runs | Not asked; no runaway seen there | `docker-compose.yml` `dev` service, `.config/nextest.toml` |
| Per-mutant memory in the results | cargo-mutants has no hook per mutant; Phase A samples by hand once | Upstream cargo-mutants, if it gains one |
