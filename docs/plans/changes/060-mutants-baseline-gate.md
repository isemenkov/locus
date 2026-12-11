# Change 060 Implementation Plan — Mutation runs start a server only for a commit that passed CI, and CI keeps tests within the mutants limits

Change request: carry Glyph's change 221 over to Locus. Glyph's
`Mutants` run 46409553631 (2026-11-30, same `ci/hetzner.sh` and
workflow shape) rented a server, built the dev image and stopped in
cargo-mutants' baseline: one test exceeded the `mutants` nextest
profile's 5 s limit, which no CI step checks. Nothing was tested and
the server's started hour was paid.

Locus today:

- The latest `CI` run's slowest pure-crate tests are well inside the
  limits: `locus-rules::prefilter` 1.2 s (limit 5 s) and
  `locus-wm::invariants random_event_sequences_keep_the_model_consistent`
  10.3 s (override: 60 s). So no test change and no limit change here.
- The same two gaps as Glyph: nothing fails CI when a pure-crate test
  grows towards its mutants limit, and `mutants.yml` creates the
  server without looking at the commit's `CI` result.
- Recent failed `Mutants` runs (46270622147, 46271913650) failed in
  `up` on `resource_unavailable` before a server existed; no cost, out
  of scope.

Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing) and
[change 055](055-cloud-ci.md).

## Scope recap

- `ci/hetzner.sh ci-passed <sha>`, run by a new `ci-passed` job in
  `mutants.yml` that `up` needs: the newest `CI` run of the commit
  succeeded → go on; queued or in progress → wait (up to 45 min,
  polled every 30 s); failed, cancelled or none → fail naming the
  commit and run. No server exists before it passes. The job uses the
  workflow's own token with `actions: read` (the `RUNNER_TOKEN` is
  scoped to runners) and a 50 min timeout (`up` keeps its 20 min);
  `down` is skipped when `up` never ran.
- `cargo xtask slow-tests <junit>`: fails when a test of a pure crate
  took more than half its `mutants` profile limit, naming each test,
  its time and the limit. The limits come from `.config/nextest.toml`
  (`[profile.mutants]` slow-timeout and its `package(..)` /
  `binary(..)` overrides; any other filter form is an error, so the
  check never silently drifts from the config).
- The `ci` nextest profile writes JUnit; `cargo xtask ci` runs
  `slow-tests` on it after the tests.
- `testing.md`: the gate and the CI check.

Out of scope:

- The profiling run: Glyph's change 222 (a shell `sort | head` killed
  by SIGPIPE) has no Locus counterpart; `xtask profile` builds its hot
  table in Rust. Not gating it on `CI`: profiling a commit whose tests
  fail is a valid use.
- Placement retries (`resource_unavailable`): already handled by
  change 055's retry; the runs that failed found no type at the cap.

## Sources of truth

- Glyph run 46409553631 and Glyph change 221.
- Locus CI run timings (latest `CI` on `master`).
- nextest: profiles, overrides, JUnit output (`[profile.ci.junit]`).
- `gh run list --workflow CI --commit <sha> --json status,conclusion`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Gate on CI | `up` waits for `CI` on the commit and goes on only when it succeeded | A failing commit also fails the baseline; waiting lets a run be dispatched right after a push; an older passed commit stays dispatchable |
| Gate job | Separate `ci-passed` job before `up`, workflow token, `actions: read` | Glyph change 221 planned it inside `up` and had to move it: `up`'s 20 min timeout cannot hold a 45 min wait, and `RUNNER_TOKEN` cannot read Actions runs |
| Budget | Half of each test's mutants limit, overrides honoured | CI runners are faster than the mutants server (Glyph: 7.0 s on CI, over 5 s on the server for one test); half keeps margin |
| Where the check lives | `cargo xtask slow-tests`, Rust, unit tests in `xtask` | Locus tooling is in `xtask`, not shell |
| Parsing | `toml` for `.config/nextest.toml`, `roxmltree` for JUnit, both new `[workspace.dependencies]` used by `xtask` only | Real parsers over string scanning: the config and the report are the contract; both crates are small, no `unsafe` beyond std, licences MIT/Apache. Cost: two new dependencies in a dev tool, not in the compositor |
| Limits | Unchanged (5 s, override 60 s) | Every pure-crate test is under half of them today |
| Version bump | Next patch, untagged | Tooling |

## Files created / modified

- `ci/hetzner.sh`, `.github/workflows/mutants.yml`,
  `.config/nextest.toml` (JUnit for `ci`).
- `xtask/src/slow_tests.rs` (new), `xtask/src/main.rs`,
  `xtask/Cargo.toml`, root `Cargo.toml` (`[workspace.dependencies]`,
  version), `Cargo.lock`.
- `docs/architecture/testing.md`, `docs/architecture/workspace.md`
  (why the two crates), `docs/roadmap.md`, `CHANGELOG.md`.

## Phase A — Gate

`ci-passed` in `ci/hetzner.sh`; the `ci-passed` job runs it, `up`
needs it, `down` skips when `up` did not run.

## Phase B — CI check

`slow-tests` with unit tests (over budget, under, override applied,
non-pure crate ignored, unknown filter form rejected); JUnit in the
`ci` profile; `xtask ci` runs it.

## Tests

- `cargo nextest run -p xtask` in the dev container; `cargo deny`;
  shellcheck of `ci/hetzner.sh` (`xtask lint`). Locus has no shell
  test harness, so `ci-passed` is checked by hand with `gh` against a
  green, a failed and an unknown commit.
- After the maintainer commits and pushes: `CI` passes with the new
  check; a `Mutants` dispatch waits for and then passes the gate; a
  dispatch on a commit without a green `CI` stops before a server
  exists.
- Full check left to CI.

## Definition of done

- No server starts for a commit without a green `CI`; CI fails on a
  pure-crate test over half its mutants limit.
- Root `Cargo.toml` at the next patch; `CHANGELOG.md` `(untagged)`
  heading with a Fixed entry; roadmap row updated.

## Open risks to watch during implementation

- A `CI` run longer than 45 min fails the gate; the wait is an
  argument of `ci-passed`.
- `locus-wm::invariants` at 10.3 s against a 30 s budget: fine now, the
  first to watch.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `xtask ci` runs `slow-tests` after the tests | Only when `NEXTEST_PROFILE=ci`, on `target/nextest/ci/junit.xml` under the workspace root | Only the `ci` profile writes JUnit; nextest's store dir is `target/nextest` under the workspace root, not `CARGO_TARGET_DIR`, and a local run with the default profile would read a stale report |
| Any filter form other than `package(..)` / `binary(..)` is an error | Also an error: a `mutants` override with `slow-timeout` and a `platform` key; overrides without `slow-timeout` are ignored | nextest applies the first override that sets the setting; a platform filter cannot be evaluated from the report |

## Status

Implemented, version 0.6.13 (untagged). Checked in the dev container:
`cargo nextest run -p xtask` (82 passed), `cargo clippy -p xtask
--all-targets -D warnings`, `cargo deny check`, shellcheck of
`ci/hetzner.sh`; `slow-tests` on a real `ci`-profile JUnit report of
`locus-rules` and `locus-wm` (257 tests pass; with every time set to
31 s each fails, the `invariants` binary against its 60 s limit; at
29 s the `invariants` binary passes). `ci-passed` checked by hand with
`gh`: green commit 15d0924 passes, failed commit ad761af and an unknown
commit fail; the waiting path was not exercised (no `CI` run was in
progress). Full check left to CI. The `Mutants` run 48779281671 of
2026-12-11 passed the gate on the green commit `3dc6066`; waiting for a
running `CI` and refusing a commit without a green one have not been
seen in the workflow yet.

| Deferred | Why | Where it would go |
|---|---|---|
