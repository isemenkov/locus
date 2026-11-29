# Change 055 Implementation Plan — Cloud CI, mutation and profiling runs

Change request: run `make ci` in the cloud on every push and pull
request, and run mutation testing and profiling on on-demand cloud
machines, at the lowest cost. CI runs on Ubicloud runners; mutation and
profiling runs on Hetzner Cloud servers created for one run and deleted
after it. This partly reverses [change 019](019-local-ci.md) (no GitHub
CI): checks run in the cloud again, releases stay local. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[process.md](../../process.md), [testing.md](../../architecture/testing.md)
and [workspace.md](../../architecture/workspace.md).

## Scope recap

- **CI (`.github/workflows/ci.yml`)** on push to `master` and on pull
  requests, on an Ubicloud runner: build the dev image (layer cache in
  the GitHub Actions cache), then `cargo xtask ci` (lint, tests with
  the `ci` nextest profile, deny, template) in it. Cargo registry and
  target dir cached between runs. No secrets in this job.
- **Mutation runs (`mutants.yml`)**, manual dispatch only, on a Hetzner
  server:
  - scope `changed` (default): full mutation of every pure crate with
    commits since the last recorded run;
  - scope `full`: all seven pure crates;
  - scope `diff`: `--in-diff` against a given base ref.
  `mutants.out/` is uploaded as an artifact; the job summary lists
  missed mutants per crate.
- **Due check (`mutants-due.yml`)**, weekly cron, runs nothing heavy: a
  run is due when the last one is 14 or more days old and a pure crate
  changed since its commit. It then opens (or updates) one GitHub issue
  "Mutation run due"; starting the run stays a manual dispatch.
- **Profiling (`profile.yml`)**, manual dispatch, on a dedicated-vCPU
  Hetzner server: for a base ref (default `master`) and a head ref, on
  the same server, every bench (or a chosen one) is run with divan and
  recorded with perf. Output, as an artifact and job summary:
  - a flamegraph per bench for head;
  - a differential flamegraph per bench (base → head);
  - a hot-function table per bench: top functions by self time with
    their share;
  - a divan timing table, base vs head, median and change.
- **Hetzner runner launcher**: our own script with the `hcloud` CLI,
  run on a GitHub-hosted 1-core runner. It creates a labelled server
  from Hetzner's Docker CE image with an inbound-deny firewall, passes
  a single-use just-in-time runner config in cloud-init, and always
  deletes the server after the job. A reaper workflow on a schedule
  deletes labelled servers older than the longest job timeout.
- **`deps-check`** reports pinned GitHub Actions again (the workflow
  scan change 019 removed), and the pinned `hcloud` CLI version.
- **Rules and docs**: the "no GitHub CI" lines in `CLAUDE.md` and
  `process.md` change to "cloud CI on Ubicloud, `make ci` stays the
  local check"; the mutation rule moves from "at least weekly" to "due
  every 14 days when a pure crate changed, run only after approval";
  `testing.md` records the last run's commit beside its date.

Out of scope:

- Releases: `make release` stays local, as in change 019.
- Mutation runs on pull requests (maintainer: manual only).
- Blocking pull requests on benchmark changes: cloud timings are not
  stable enough to gate on; the profiling run reports, it does not fail.
- glyph and zuno: same setup later, each its own change in its repo.

## Sources of truth

- Removed workflows: `git show 677adf2^:.github/workflows/ci.yml`
  (dev-image CI that worked, UID/GID handling, disk notes).
- `xtask/src/main.rs` (`ci`, `lint`, `test`), `xtask/src/mutants.rs`
  (`MUTATED`, job sizing), `xtask/src/profile.rs` (record, script,
  flamegraph), `xtask/src/deps_check.rs` at `677adf2^` (workflow pins).
- `.config/nextest.toml` (`ci`, `mutants` profiles),
  `.cargo/mutants.toml`, `docker-compose.yml` (`profile`, `mutants`
  services).
- Hetzner Cloud API and `hcloud` CLI docs (server types, labels,
  firewalls, user data, the `docker-ce` app image).
- GitHub REST: `POST /repos/{owner}/{repo}/actions/runners/generate-jitconfig`.
- Ubicloud runner docs (labels, cache).
- `inferno` 0.12.8 (`inferno-collapse-perf`, `inferno-diff-folded`,
  `inferno-flamegraph`), already in the dev image.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| CI runner | Ubicloud `ubicloud-standard-2`; Phase A measures `-4` too and keeps the cheaper per run | ~5x cheaper per minute than GitHub-hosted; per-minute price scales with size, so the faster-per-dollar size wins |
| Heavy runs | Hetzner Cloud server per run, deleted after | Billed by the hour only while it exists; no idle machine |
| Mutation server type | The x86 type with the lowest price per vCPU-hour and ≥ 1 GiB per vCPU, chosen from `hcloud server-type list` in Phase B; a workflow input overrides it | Maintainer: optimize cost. Total vCPU-hours are about the same at any size; the cheapest rate decides |
| Profiling server type | Smallest dedicated-vCPU x86 type with 4 vCPU, the same type for base and head | Shared vCPUs give noisy timings; base and head on one server makes the comparison fair |
| Architecture | x86 only | Dev image, tests and release tarball are x86_64; ARM types are cheaper but add an unverified platform |
| Launcher | Own script (`ci/hetzner.sh`) with the official `hcloud` CLI, pinned | No third-party action sees the Hetzner token or the runner token |
| Runner registration | Just-in-time runner config, one job, from a fine-grained token (Administration: write on `locus` only) | A JIT config registers one ephemeral runner and is useless after it; the long-lived token stays in GitHub secrets |
| Control jobs | GitHub-hosted `ubuntu-slim` (create, delete, reap, due check) | Seconds per run, inside the free minutes; the Hetzner token never reaches a third-party VM |
| Stray servers | `if: always()` delete step, `timeout-minutes` on each job, reaper every 3 h deleting `locus-ci` servers older than their `deadline` label | Hetzner bills a powered-off server; nothing may survive a failed delete |
| Dev image | Built with buildx, layer cache `type=gha`; no registry | GHCR storage for a multi-GB private image is billed; the Actions cache is free up to its limit |
| Mutants scope `changed` | Full runs of the changed pure crates (`--file 'crates/<c>/**'`), not `--in-diff` | `--in-diff` misses mutants that a removed or weakened test now lets through elsewhere in the crate |
| Last-run record | `Last run: YYYY-MM-DD (<commit>)` in `testing.md`, read by `cargo xtask mutants-due` | The due check and `changed` scope need the commit, not only the date |
| Due rule | 14 days since the last run and a pure crate changed since its commit; run only after approval | Maintainer's rule; replaces "at least weekly" |
| Profiling compare | Same server, base and head built and recorded back to back; divan medians and differential flamegraphs | Finds what to optimize (hot functions) and what got slower (diff), without a stored baseline |
| Version bump | Patch, `0.6.7` → `0.6.8`, untagged | Tooling; not in the breaking list |

## Files created / modified

- `.github/workflows/ci.yml`, `mutants.yml`, `mutants-due.yml`,
  `profile.yml`, `hetzner-reaper.yml`.
- `ci/hetzner.sh`: `up` (create server, wait for the runner) and `down`
  (delete by name), `reap`; shellchecked by `cargo xtask lint`.
- `xtask/src/mutants.rs`: `--changed-since <rev>` scope;
  `mutants-due` subcommand (reads `testing.md`, prints due or not and
  why, exit code for the workflow); summary of `mutants.out/` per crate.
- `xtask/src/profile.rs`: `--all` (every bench), `--hot` table from the
  collapsed stacks, `compare <base-dir> <head-dir>` (differential
  flamegraphs and divan table).
- `xtask/src/deps_check.rs`: workflow `uses:` pins and the `hcloud`
  pin, restored from `677adf2^` and extended.
- `xtask/src/main.rs`: usage text, new subcommands.
- `docker-compose.yml`: CI overrides only if needed (no named volumes
  in CI, so the target dir can be cached).
- `CLAUDE.md`, `docs/process.md`, `docs/architecture/testing.md`,
  `docs/architecture/workspace.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version).

## Phase A — CI on Ubicloud

`ci.yml`: checkout, buildx build of `dev` with the gha cache and the
runner's UID/GID, cache restore of the registry and target dir (bind
mounts instead of the named volumes), `cargo xtask ci` with
`NEXTEST_PROFILE=ci`. Concurrency cancels superseded pull-request runs.
Measure cold and warm run time on `standard-2` and `standard-4`; keep
the cheaper per run.

## Phase B — Hetzner launcher

`ci/hetzner.sh` and `hetzner-reaper.yml`. Server: labels `locus-ci`,
`run=<run id>`, `deadline=<epoch>`; firewall with no inbound rules; an
SSH key resource so Hetzner sends no root-password mail. Pick the
mutation and profiling server types from live prices and record them,
with their price, in `testing.md`. Check by a dispatch that only runs
`docker info` and is deleted after.

## Phase C — Mutation runs

`mutants-due` and `--changed-since` in xtask, `mutants.yml`,
`mutants-due.yml`. The job runs `make mutants` on the server, so the
80% memory cap and the disk checks apply unchanged. Artifact and
summary per crate.

## Phase D — Profiling runs

xtask `profile --all`, hot table and `compare`; `profile.yml` checks
out base and head into two trees on one server, profiles both through
the `profile` compose service with `kernel.perf_event_paranoid` lowered
on the server (it is ours and deleted after), then compares.

## Phase E — Rules, docs, deps-check

`deps-check` workflow pins; `CLAUDE.md`, `process.md`, `testing.md`,
`workspace.md`; version and changelog.

## Tests

- xtask unit tests: `testing.md` last-run parsing (date and commit,
  missing commit), due decision (age × changed crates), changed-crate
  mapping from paths, divan table parsing, hot-table aggregation from a
  collapsed-stack sample, workflow pin parsing.
- `make ci` green locally and in `ci.yml` on a pull request.
- One real dispatch of each Hetzner workflow: a `diff` mutation run and
  a single-bench profiling run; the server is gone afterwards (checked
  with `hcloud server list`), and a reaper dry run lists nothing.

## Definition of done

- [ ] Phases A–E implemented; `make ci` green locally and in CI.
- [ ] Each Hetzner workflow dispatched once; no server left.
- [ ] Root `Cargo.toml` version `0.6.8`; `CHANGELOG.md` has
  `## [0.6.8] - YYYY-MM-DD (untagged)` with `### Added` (cloud CI,
  mutation and profiling workflows, xtask subcommands) and
  `### Changed` (mutation due rule, deps-check reads workflows).
- [ ] `CLAUDE.md`, `process.md`, `testing.md`, `workspace.md` and the
  roadmap row updated.
- [ ] Incremental cache cleared.

## Open risks to watch during implementation

- **Secrets the maintainer adds**: `HCLOUD_TOKEN` (Hetzner project
  API token, read/write) and `RUNNER_TOKEN` (fine-grained,
  Administration: write on `locus`); the Ubicloud GitHub App installed
  for the repository. Nothing runs until they exist.
- Hetzner bills started hours; a run just past an hour costs one more.
  Job timeouts sit just under hour boundaries where it is cheap to.
- perf in a Hetzner VM may lack hardware PMU events; `perf record -F`
  then falls back to `cpu-clock`, which still samples. Check in Phase D.
- Actions cache limit (10 GB per repository): dev image layers and the
  target dir compete; trim the cached target to `deps/` if it evicts.
- The postponed GitHub fee for self-hosted runners ($0.002/min) may
  return; Hetzner runs would then pay it per minute on top.
- Ubicloud runner disk and memory differ from GitHub's; the old CI ran
  out of disk once ([4515e04](https://github.com/isemenkov/locus/commit/4515e04)).

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Mutation and profiling server types picked in Phase B and recorded with their price | Picked from live `hcloud server-type list` prices when each run starts (`ci/hetzner.sh types <kind>` lists them); each candidate tried per location until one is created | Prices changed in 2026 and CX types are often not orderable; a fixed type would fail or go stale |
| Mutation type: lowest price per vCPU-hour | Same, limited to 8 or more vCPUs, more vCPUs first on a tie | A 2-vCPU type at the same rate would not finish a run within the job timeouts |
| Scope `changed`: `--file 'crates/<c>/**'` | `-p` of the changed crates only, in place of the seven | Same mutants; `--file` with all seven `-p` still builds and baselines the unchanged ones |
| `profile --all`, `--hot` | Also `--timings` (divan run without perf); every recording keeps `.folded` | perf sampling skews divan times; `compare` and `--hot` need the collapsed stacks |
| Dev image cache `type=gha` | Two scopes: `locus-dev` (Ubicloud CI) and `locus-dev-hetzner` (Hetzner runs) | Ubicloud serves the Actions cache from its own storage, which Hetzner runners do not reach |
| Server type: cheapest candidate, falling back to the next | Only types and locations at or under `max-price` (0.05 EUR/h for mutants, 0.10 for profiling), in locations the type orders in; when all are sold out, 5 tries a minute apart, then fail with nothing created | The first dispatch found `cx53` and `cx43` sold out, fell through to `cpx62` at 0.177 EUR/h |
| `hours` input, job timeouts under each hour boundary | Every Hetzner run is one billed hour: job timeout 50 min, runner start up to 5, reaper deadline 2 min before the hour ends | Maintainer: a server runs 1 h, not more |
| `type=gha` image cache | Cache export errors are ignored (`ignore-error=true`) | The first dispatch failed in its image build on a GitHub cache outage (HTTP 400) |
| Phase A measures `standard-2` against `standard-4` and keeps the cheaper per run | `standard-2` kept, not measured | Maintainer: the current runner is fine |
| `ci.yml` as in Phase A | First step deletes the runner image's preinstalled toolchains (.NET, Android, GHC, Swift, PowerShell, hosted tool cache) | The first run on `standard-2` left 6.8 GiB of 82 GiB free; a full disk kills the linker |
| `make ci` green locally; rules: "`make ci` stays the local check" | Not run locally; the `CI` workflow is the check and `make ci` is optional locally, run by the agent only on request (`CLAUDE.md`, `process.md`) | Maintainer: CI runs on the cloud servers, not locally |

## Status

Implemented; `CI` green on Ubicloud. Pending: the Hetzner secrets, one
dispatch of each Hetzner workflow, a reaper dry run.

| Deferred | Why | Where it would go |
|---|---|---|
| Same setup for glyph and zuno | One repository first | Their own changes |
