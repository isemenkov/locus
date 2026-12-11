# Change 056 Implementation Plan — Mutation runs end when done, capped by cost

Change request: a Hetzner mutation run is cut off by a fixed one-hour
limit (job timeout 50 minutes). The first full run (2026-11-30, run
46380901350, `cx43` because `cx53` was sold out) tested 1663 of 1668
mutants before the timeout cancelled it. The run should go on until it
finishes, with the cost of one run capped instead: at most about $1.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[change 055](055-cloud-ci.md) and
[testing.md](../../architecture/testing.md).

## Scope recap

- `mutants.yml` gets a `max-cost` input (EUR net per run, default
  `0.80`); the fixed `1` hour passed to `ci/hetzner.sh up` goes.
- `ci/hetzner.sh up` reads `MAX_COST`: for each candidate it allows
  `floor(MAX_COST / hourly)` billed hours (at most 24); a candidate
  that cannot afford one hour is skipped. The server's `deadline`
  label (for the reaper) follows the hours of the type actually
  created. `up` outputs `hours` and `job-minutes`.
- The `mutants` job's `timeout-minutes` comes from
  `needs.up.outputs.job-minutes` (hours × 60 − 10: runner start up to
  5, `down` 1, margin), so it is a guard against a hung run, not a
  limit on a normal one.
- `down` reports the run's cost in the job summary: billed hours
  (started hours since the server's `created`) × hourly price.
- Without `MAX_COST`, `up` keeps the `<hours>` argument as now:
  `profile.yml` is unchanged.

Out of scope:

- `profile.yml`: its runs are short and stay at one hour (deferred).
- Resuming a cut-off run with `cargo mutants --iterate` from the last
  artifact (deferred).
- Sharding a run over several servers.

## Sources of truth

- `ci/hetzner.sh` (`cmd_up`, `candidates`, deadline label, `cmd_reap`).
- `.github/workflows/mutants.yml`.
- GitHub Actions: `jobs.<id>.timeout-minutes` accepts expressions with
  the `needs` and `inputs` contexts; self-hosted jobs may run up to 5
  days.
- Hetzner Cloud billing: each started hour of a server's life, net
  price from `hcloud server-type list`; `hcloud server describe -o
  json` gives `created`.
- Run 46380901350: `cx43`, 0.0256 EUR/h net, 53 minutes, cancelled at
  1663/1668.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Limit | Cost per run (`MAX_COST`), not time | Maintainer: run until done, at most $1. `down` already deletes the server as soon as the job ends, so a long cap costs nothing on a normal run; it only bounds a hung one |
| Unit and default | EUR net, `0.80` | Hetzner prices in EUR net; 0.80 EUR net stays under $1 with VAT and exchange-rate drift. At 0.0256–0.0473 EUR/h that is 16–31 hours |
| Hours ceiling | 24 | A run that needs a day is broken; keeps the reaper deadline and job timeout sane |
| Hourly cap | `max-price` stays (0.05 EUR/h) | Picks a cheap type; `max-cost` bounds time × price |
| Job timeout | `hours × 60 − 10` from `up` output | Same margins as the current 50 of 60 |
| Cost report | `down` writes billed hours × price to the summary | Maintainer asks for the price of each run |
| `profile.yml` | Unchanged | Short runs; scope kept small |
| Version bump | Patch, `0.6.8` → `0.6.9`, untagged | Tooling; not in the breaking list |

## Files created / modified

- `ci/hetzner.sh`: `MAX_COST` in `up` and in the usage text; `hours`
  and `job-minutes` outputs; `cost <name> <hourly>` command (or part
  of `down`) printing the billed hours and cost.
- `.github/workflows/mutants.yml`: `max-cost` input, `up` passes
  `MAX_COST`, `mutants` timeout from `up`, `down` writes the cost.
- `docs/architecture/testing.md`: the "One billed hour per run" item
  becomes the cost cap.
- `docs/plans/changes/055-cloud-ci.md`: none (landed record).
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version).

## Phase A — Launcher

`cmd_up`: when `MAX_COST` is set, validate it as a number; filter the
candidate list to types with `floor(MAX_COST / hourly) >= 1`; per
candidate compute hours (min of that and 24) and the deadline from it.
Output `hours` and `job-minutes`. Without `MAX_COST` the `<hours>`
argument works as before. Cost: started hours from `created` to now,
times the hourly price, printed with 4 decimals.

## Phase B — Workflow

`mutants.yml`: input, env, `timeout-minutes: ${{
fromJSON(needs.up.outputs.job-minutes) }}`, the `down` job appends
`Server cost: N h × P EUR/h = C EUR net` to `$GITHUB_STEP_SUMMARY`
(price from `up`'s `price-hourly` output), before deleting.

## Phase C — Docs

`testing.md`, changelog, roadmap row, version.

## Tests

- `shellcheck ci/hetzner.sh` in the dev container.
- `bash -n` and a local `MAX_COST=0.8 ci/hetzner.sh types mutants`
  sanity run only if a token is at hand (not required).
- After push (maintainer commits): a `Mutants` dispatch, scope `full`,
  that finishes all 1668 mutants and shows the cost line; its result
  feeds [change 057](057-missed-mutants.md).

## Definition of done

- A mutation run is not cut off before it ends unless it would cost
  more than `max-cost`.
- The summary shows the run's cost.
- `Cargo.toml` at `0.6.9`; `CHANGELOG.md` has `## [0.6.9] - <date>
  (untagged)` with a Changed entry.
- `testing.md` describes the cost cap; roadmap row updated.

## Open risks to watch during implementation

- `timeout-minutes` from a `needs` output must parse as a number;
  `fromJSON` of an empty output fails the job before it runs.
- The reaper runs every 3 hours: a server past its deadline may live
  up to 3 more hours. With `deadline` set by the budget this is still
  bounded, but the worst case is budget + 3 × hourly (≈ 0.15 EUR).
- Primary IPv4 is billed apart from the server type (fractions of a
  cent per hour); the cost line states the server price only.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Implemented 2026-11-30 (0.6.9, untagged). Checked with `bash -n` and
`shellcheck` in the dev container and the budget and cost arithmetic by
hand. Confirmed by the `Mutants` run 48779281671 of 2026-12-11, scope
`full`: all 1681 mutants tested in 46 min, cost reported as 0.0256 EUR
net.

| Deferred | Why | Where it would go |
|---|---|---|
| `profile.yml` cost cap | Short runs; not asked | A later change |
| Resume with `--iterate` | Not needed once runs finish | A later change |
