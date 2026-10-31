# Change 015 Implementation Plan — Mutation testing

Change request: add mutation testing to find code whose tests still pass
when its logic is broken (wrong comparison, dropped branch, constant
return), which the existing snapshots and invariants can miss. Run it on
the pure crates only, locally: over the changed code before a push, in
full by hand (no GitHub CI since change 019). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md).

## Scope recap

- `cargo-mutants` in the dev image, pinned like `cargo-nextest`.
- `cargo xtask mutants [args...]`: runs `cargo mutants` over the
  mutated crates with nextest; extra args pass through (`--in-diff`,
  `--shard`, `--file`, `--list`). Not part of `xtask ci`.
- `.cargo/mutants.toml`: test tool, mutated crates, excludes.
- Mutated crates: `locus-core`, `locus-layout`, `locus-rules`,
  `locus-anim`, `locus-wm`, `locus-ipc`, `locus-config` (about 13k
  lines of the 37k in `crates/*/src`).
- Local runs only: `cargo xtask mutants --in-diff <diff>` over the
  changes against `master`, and a full run split with `--shard k/n`
  when one sitting is too long.
- `testing.md` gains a mutation testing section: crates, how to run
  (diff and sharded full run), how to read `mutants.out`, how to
  exclude an equivalent mutant.

Out of scope:

- `locus-compositor`, `locus-render`, `locus-bar`, `locus-wallpaper`,
  `locusctl`, `locus`: Wayland, GPU, D-Bus, sysfs and pixel output,
  where survivors mostly mean "not observable by a test", not "weak
  test".
- Fixing the tests behind surviving mutants. The first full run's
  survivors are triaged in the Status table and fixed in follow-up
  changes with a phase per crate (020 for `locus-anim`,
  `locus-config`, `locus-core`), so this change stays tooling.
- Making mutation runs part of `make ci`. Decided after a few weeks of
  reports.

## Sources of truth

- `cargo-mutants` book: configuration (`.cargo/mutants.toml`),
  `--in-diff`, `--shard`, `test_tool = "nextest"`, `test_workspace`.
- `xtask/src/main.rs` (`bench`, `snap`, `require`): the subcommand
  shape to copy.
- `docker/dev/Dockerfile`: the `cargo binstall` line with pinned tools.
- `.gitignore` already ignores `**/mutants.out*/`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Tool | `cargo-mutants`, exact version pinned in the dev image | The maintained Rust mutation tool; works on stable, no source annotations needed, supports nextest, diffs and shards. |
| Crates | The seven pure crates listed above, via `-p` from xtask | Deterministic logic with fast tests; the rest is I/O and pixels, see out of scope. |
| Tests run per mutant | `test_workspace = false`: only the mutated crate's own tests | A pure crate's behaviour should be pinned by its own tests; running compositor suites per mutant would multiply time for coverage we do not want to count. |
| Test tool | `test_tool = "nextest"` | Same runner as `xtask test`; per-test timeouts from `.config/nextest.toml`. |
| Excluding equivalent mutants | `exclude_re` / `exclude_globs` in `.cargo/mutants.toml`, each with a short reason | `#[mutants::skip]` would add a dependency to library crates; one file keeps the list reviewable. Initial excludes: `Debug`/`Display` impls, `tests/` helpers. |
| Diff run | `git diff master... > mutants.diff`, then `cargo xtask mutants --in-diff mutants.diff`, by hand before a push | Small diffs mutate a handful of functions, minutes not hours; advisory until the noise level is known. No GitHub CI (change 019). |
| Full run | By hand, whole or split with `--shard k/n` over several sittings | A full run can take hours; shards let it run in parts on the dev machine. |
| `xtask ci` | Unchanged | `make ci` must stay fast. |
| Version | `0.5.2`, patch; untagged; template stays on the last tag | Tooling change: no config API, CLI, IPC or behaviour change. |

## Files created / modified

- `docker/dev/Dockerfile`: `cargo-mutants@<version>` on the binstall
  line.
- `xtask/src/main.rs`: `mutants` subcommand and usage line.
- `.cargo/mutants.toml`: new.
- `docs/architecture/testing.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml`.

## Phase A — Tool and xtask

Pin `cargo-mutants` in the dev image. `cargo xtask mutants` checks the
tool with `require`, runs `cargo mutants -p <crate>...` with extra args
appended. `.cargo/mutants.toml` with test tool, `test_workspace`,
initial excludes. Check with `cargo xtask mutants --list` (mutant
count per crate) and a run on `locus-layout` alone.

## Phase B — Local diff and sharded runs

Check `--in-diff` with a diff against `master` from the host checkout
(paths relative to the repo root) and `--shard 1/4` on the full set;
document both commands in `testing.md`.

## Phase C — First full run and docs

One full run (locally, sharded if needed); record per-crate counts (caught,
missed, timeout, unviable) and wall time in Status. Add excludes only
for mutants confirmed equivalent. Missed mutants go to the deferral
table by crate. `testing.md` section; version and changelog.

## Tests

- `cargo xtask mutants --list` lists mutants from the seven crates and
  none from the excluded ones.
- Planting a weak spot: temporarily deleting one `locus-layout`
  assertion makes the matching mutant `MISSED`; restoring it makes it
  `CAUGHT` (checked by hand, not committed).
- A diff run on this change (touches no mutated crate, so nothing is
  mutated) and on a throwaway branch editing `locus-layout`.
- `make ci` green; `xtask` lint covers the new code.

## Definition of done

- `make ci` green; one diff run and one full (sharded) run complete.
- `Cargo.toml` at `0.5.2`; `CHANGELOG.md` `## [0.5.2] - <date>
  (untagged)` with `### Added` (mutation testing: `cargo xtask mutants`,
  run locally over a diff or in shards).
- `testing.md` updated; roadmap row `done`; Status has the first run's
  numbers and the triage table.

## Open risks to watch during implementation

- Wall time: `locus-wm` and `locus-config` proptests run per mutant;
  if a shard takes too long, raise shard count or lower proptest cases
  under an env var for mutant runs.
- Disk: each mutant build reuses one copied target dir, but the copy of
  the tree plus `target` adds to the dev container's volumes.
- Timeouts from mutants that loop forever (`while` conditions in
  layout/anim): rely on `cargo-mutants`' auto timeout; record them as
  `TIMEOUT`, which counts as caught.
- `--in-diff` needs the diff relative to the repo root and matching
  paths in the copied tree; verify on the throwaway branch.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Not planned: where mutant builds go | First built into a shared `$CARGO_TARGET_DIR/mutants`; now `CARGO_TARGET_DIR` is unset, so each worker builds in its own copy of the tree | The 2026-10-31 full run (4 workers) tested 604 of 1420 mutants without rebuilding them: workers ran each other's binaries (`solve_t` returning `0.0` passed `css_ease_reference_values`). That run's results are void; the full run is repeated. |
| Version `0.5.2` | Landed as `0.5.6` (untagged) | `0.5.2` to `0.5.5` went to changes 016 to 019, implemented first. |
| `mutants` subcommand in `xtask/src/main.rs` | Its own module, `xtask/src/mutants.rs` | Grew with change 024 (memory limit, worker sizing, killed-process report). |
| Run with `cargo xtask mutants` in the dev service | `make mutants` in its own `mutants` compose service, memory capped | Change 024: the repeated full run ran the host out of memory. |
| Initial excludes: `Debug`/`Display` impls, `tests/` helpers | `Debug` impls plus equivalent mutants, each with a reason | No `Display` or `tests/` helper mutant turned out equivalent; equivalent ones came from changes 020, 023, 027. |

## Status

Done. Implemented 2026-10-30 as `0.5.6` (untagged): `cargo-mutants`
27.1.0 in the dev image, `cargo xtask mutants`, `.cargo/mutants.toml`,
the `testing.md` section. A sharded run is recorded in change 024
(`locus-wm --shard 1/8`); no `--in-diff` run is recorded.

Repeated full run, 2026-10-31 (one worker, each in its own copy of the
tree; 8305 s): 1420 mutants, 1010 caught, 126 missed, 14 timeouts, 270
unviable. `solve_t` returning `0.0`, missed by the void run, is caught.
Missed per crate: `locus-anim` 32, `locus-config` 38, `locus-core` 6
(change 020), `locus-ipc` 2, `locus-layout` 8, `locus-rules` 7,
`locus-wm` 33 (change 023). During the run the host ran out of memory
and swapped while `locus-ipc` mutants timed out; change 024 caps the
run's memory.

| Deferred | Why | Where it would go |
|---|---|---|
| Mutation runs on `locus-bar` format/model/layout | Pure parts sit beside I/O in one crate; needs file globs worked out | `.cargo/mutants.toml` `examine_globs` |
| Mutation runs in `make ci` | Noise level unknown until reports accumulate | `xtask ci` |
