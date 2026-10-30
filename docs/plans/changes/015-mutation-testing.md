# Change 015 Implementation Plan — Mutation testing

Change request: add mutation testing to find code whose tests still pass
when its logic is broken (wrong comparison, dropped branch, constant
return), which the existing snapshots and invariants can miss. Run it on
the pure crates only, advisory on pull requests for the changed code,
in full on a schedule. Listed in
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
- CI: a `mutants` job on pull requests over the PR's diff, advisory
  (`continue-on-error`); a weekly `mutants.yml` workflow (plus manual
  dispatch) running the full set in shards, outcomes uploaded as an
  artifact.
- `testing.md` gains a mutation testing section: crates, how to run,
  how to read `mutants.out`, how to exclude an equivalent mutant.

Out of scope:

- `locus-compositor`, `locus-render`, `locus-bar`, `locus-wallpaper`,
  `locusctl`, `locus`: Wayland, GPU, D-Bus, sysfs and pixel output,
  where survivors mostly mean "not observable by a test", not "weak
  test".
- Fixing the tests behind surviving mutants. The first full run's
  survivors are triaged in the Status table and fixed in follow-up
  changes, one per crate, so this change stays tooling.
- Making the PR job blocking. Decided after a few weeks of reports.

## Sources of truth

- `cargo-mutants` book: configuration (`.cargo/mutants.toml`),
  `--in-diff`, `--shard`, `test_tool = "nextest"`, `test_workspace`,
  CI recipes.
- `xtask/src/main.rs` (`bench`, `snap`, `require`): the subcommand
  shape to copy.
- `docker/dev/Dockerfile`: the `cargo binstall` line with pinned tools.
- `.github/workflows/ci.yml`: dev image build, disk freeing, env.
- `.gitignore` already ignores `**/mutants.out*/`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Tool | `cargo-mutants`, exact version pinned in the dev image | The maintained Rust mutation tool; works on stable, no source annotations needed, supports nextest, diffs and shards. |
| Crates | The seven pure crates listed above, via `-p` from xtask | Deterministic logic with fast tests; the rest is I/O and pixels, see out of scope. |
| Tests run per mutant | `test_workspace = false`: only the mutated crate's own tests | A pure crate's behaviour should be pinned by its own tests; running compositor suites per mutant would multiply time for coverage we do not want to count. |
| Test tool | `test_tool = "nextest"` | Same runner as `xtask test`; per-test timeouts from `.config/nextest.toml`. |
| Excluding equivalent mutants | `exclude_re` / `exclude_globs` in `.cargo/mutants.toml`, each with a short reason | `#[mutants::skip]` would add a dependency to library crates; one file keeps the list reviewable. Initial excludes: `Debug`/`Display` impls, `tests/` helpers. |
| PR job | `cargo xtask mutants --in-diff <diff vs base>`, `continue-on-error: true`, `mutants.out` uploaded | Small diffs mutate a handful of functions, minutes not hours; advisory until the noise level is known. |
| Full run | `.github/workflows/mutants.yml`, weekly cron + `workflow_dispatch`, matrix of 4 shards (`--shard k/4`) | A full run exceeds a reasonable single job; shards keep each under the 6 h job limit with room. |
| `xtask ci` | Unchanged | `make ci` must stay fast. |
| Version | `0.5.2`, patch; untagged; template stays on the last tag | Tooling change: no config API, CLI, IPC or behaviour change. |

## Files created / modified

- `docker/dev/Dockerfile`: `cargo-mutants@<version>` on the binstall
  line.
- `xtask/src/main.rs`: `mutants` subcommand and usage line.
- `.cargo/mutants.toml`: new.
- `.github/workflows/ci.yml`: `mutants` PR job.
- `.github/workflows/mutants.yml`: new.
- `docs/architecture/testing.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml`.

## Phase A — Tool and xtask

Pin `cargo-mutants` in the dev image. `cargo xtask mutants` checks the
tool with `require`, runs `cargo mutants -p <crate>...` with extra args
appended. `.cargo/mutants.toml` with test tool, `test_workspace`,
initial excludes. Check with `cargo xtask mutants --list` (mutant
count per crate) and a run on `locus-layout` alone.

## Phase B — CI

PR job in `ci.yml`: checkout with `fetch-depth: 0`, dev image, diff
against `origin/${{ github.base_ref }}`, `cargo xtask mutants
--in-diff`, upload `mutants.out`. Skipped when the diff touches none of
the mutated crates. `mutants.yml`: weekly, sharded, artifacts per shard.

## Phase C — First full run and docs

One full run (locally or by dispatch); record per-crate counts (caught,
missed, timeout, unviable) and wall time in Status. Add excludes only
for mutants confirmed equivalent. Missed mutants go to the deferral
table by crate. `testing.md` section; version and changelog.

## Tests

- `cargo xtask mutants --list` lists mutants from the seven crates and
  none from the excluded ones.
- Planting a weak spot: temporarily deleting one `locus-layout`
  assertion makes the matching mutant `MISSED`; restoring it makes it
  `CAUGHT` (checked by hand, not committed).
- PR job run on this change's own PR (diff touches no mutated crate,
  so it skips) and on a throwaway branch editing `locus-layout`.
- `make ci` green; `xtask` lint covers the new code.

## Definition of done

- `make ci` green; PR job and one dispatched weekly run complete.
- `Cargo.toml` at `0.5.2`; `CHANGELOG.md` `## [0.5.2] - <date>
  (untagged)` with `### Added` (mutation testing: `cargo xtask mutants`,
  PR and weekly CI jobs).
- `testing.md` updated; roadmap row `done`; Status has the first run's
  numbers and the triage table.

## Open risks to watch during implementation

- Wall time: `locus-wm` and `locus-config` proptests run per mutant;
  if a shard nears the job limit, raise shard count or lower proptest
  cases under an env var for mutant runs.
- Disk on the runner: each mutant build reuses one copied target dir,
  but the copy of the tree plus `target` may need the same disk freeing
  as `check`.
- Timeouts from mutants that loop forever (`while` conditions in
  layout/anim): rely on `cargo-mutants`' auto timeout; record them as
  `TIMEOUT`, which counts as caught.
- `--in-diff` needs the diff relative to the repo root and matching
  paths in the copied tree; verify on the throwaway branch.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Planned.

| Deferred | Why | Where it would go |
|---|---|---|
| Mutation runs on `locus-bar` format/model/layout | Pure parts sit beside I/O in one crate; needs file globs worked out | `.cargo/mutants.toml` `examine_globs` |
| Blocking PR job | Noise level unknown until reports accumulate | `ci.yml` `mutants` job |
