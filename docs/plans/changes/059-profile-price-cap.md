# Change 059 Implementation Plan — Profile price cap fits dedicated types

Change request: the default `max-price` of a Hetzner profiling run
(0.10 EUR/h net, [change 055](055-cloud-ci.md) and Locus `db21ece`) is
under the price of every type `profile` takes. Glyph's dispatch on
2026-11-30 (run 46407438010, same `ci/hetzner.sh`) failed with `no x86
server type of profile orders at 0.10 EUR/h net or less; over it:
ccx23/hel1 0.117 ccx23/fsn1 0.1378 ccx23/nbg1 0.1378 ccx23/ash 0.1402
ccx23/hil 0.1402 ccx23/sin 0.1739`. A default dispatch can never start.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md).

## Scope recap

- `profile` default `MAX_PRICE` 0.10 → 0.15 in `ci/hetzner.sh`
  (`default_max_price`, usage text) and the `max-price` input default
  of `profile.yml`.
- `docs/architecture/testing.md`: the new default.

Out of scope:

- `mutants` default cap (0.05): its runs found types under it.
- Cache export: every `cache-to` already has `ignore-error=true`.

## Sources of truth

- Glyph run 46407438010 (live Hetzner prices, same script); Glyph's
  rerun with 0.15 got `ccx23` in `hel1` at 0.117.
- `ci/hetzner.sh`, `.github/workflows/profile.yml`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Profile cap | 0.15 EUR/h net | Above `ccx23` in every EU and US location (0.117–0.1402), so a sold-out `hel1` still finds one; excludes `sin` (0.1739). A 2 h run costs at most 0.30 EUR net |
| Version bump | Next patch, untagged | Tooling fix |

## Files created / modified

- `ci/hetzner.sh`, `.github/workflows/profile.yml`.
- `docs/architecture/testing.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version), `Cargo.lock`.

## Phase A — Profile cap

Default and usage text in `ci/hetzner.sh`, input default in
`profile.yml`, `testing.md`; version, changelog, roadmap.

## Tests

- shellcheck of `ci/hetzner.sh` in the dev container.
- After the maintainer commits and pushes: a `Profile` dispatch with
  default inputs reaches its main job.
- Full check left to CI.

## Definition of done

- Profile default 0.15 in script, workflow and docs.
- `Cargo.toml` at the next patch; `CHANGELOG.md` has its `(untagged)`
  heading with a Fixed entry; roadmap row updated.

## Open risks to watch during implementation

- Hetzner prices move; a later rise past 0.15 fails `up` with the same
  clear message, and `max-price` can be raised per dispatch.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Implemented in 0.6.11 (untagged): profile default `max-price` 0.15
in `ci/hetzner.sh`, `profile.yml` and `testing.md`. Pending: a `Profile`
dispatch with default inputs after the maintainer commits and pushes.

| Deferred | Why | Where it would go |
|---|---|---|
| Cloud check | Needs the change pushed | A `Profile` dispatch with default inputs |
