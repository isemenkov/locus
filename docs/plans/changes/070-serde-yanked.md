# Change 070 Implementation Plan — serde 1.0.229 was yanked

Change request: the dependency check of 2026-12-25 reports `serde`,
`serde_core` and `serde_derive` 1.0.229 as yanked. `deny.toml` denies
yanked crates, so `cargo deny` fails. Yanked crates get their own change
before the rest of a report, which is
[change 071](071-dependency-refresh.md). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) (dependency rules).

## Scope recap

- `serde`, `serde_core` and `serde_derive` to 1.0.230, together.
- Out of scope: every other update of the report (change 071).

## Sources of truth

- `make deps-check`, 2026-12-25: no vulnerable crate, these three yanked.
- crates.io index: 1.0.230 is the newest release.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Target | 1.0.230 for all three | The newest; the three are released in step |
| Code | None expected | Patch release |
| Version | patch `0.7.6` → `0.7.7` (untagged) | Dependency bump |
| Tag | Not due from this change | No advisory names 1.0.229. The tag due from 068 stands |

## Files created / modified

- `Cargo.toml` (`serde`, version), `Cargo.lock`
- `CHANGELOG.md`, `docs/roadmap.md`, this plan

## Phase A — Bump and verify

Set `serde = "1.0.230"`, then `cargo update -p serde -p serde_core -p
serde_derive`. `git diff Cargo.lock` shows only these three and the
workspace's own versions.

## Tests

- No new tests: the config wire format, hand-off and IPC codec tests cover
  serde.
- `cargo deny check` and the tests of `locus-ipc` and `locus-config`.

## Definition of done

- The checks above pass in the dev container; the full check is left to CI.
- `Cargo.toml` at `0.7.7`; `CHANGELOG.md` `## [0.7.7] - <date>
  (untagged)` with Changed: the yanked `serde` 1.0.229 replaced.
- Roadmap row `done`; status filled.

## Open risks to watch during implementation

- **The reason for the yank** is not in the index. If the serde release
  notes name a wrong result rather than a build problem, the changelog says
  so under Fixed.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |

## Status

done (0.7.7, 2026-12-25). `cargo deny check` and the tests of `locus-ipc`
and `locus-config` pass in the dev container; the full check is left to CI.

The yank: the 1.0.230 release notes do not give a reason. They list a fix
for mismatched `rust-version` values between `serde` and `serde_derive`
([serde#3088](https://github.com/serde-rs/serde/issues/3088)), which a
commenter on [serde#3141](https://github.com/serde-rs/serde/issues/3141)
names as the likely cause. That is a dependency resolution problem, not a
wrong result, so the changelog entry stays under Changed.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| The rest of the 2026-12-25 report | Not yanked or vulnerable | Change 071 |
