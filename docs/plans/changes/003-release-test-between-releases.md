# Change 003 Implementation Plan — Release test between releases

Change request: `make ci` fails on `master` since `8e862ea` in
`xtask release::tests::this_checkout_names_one_tag`; make it pass
between releases without weakening `cargo xtask release-check`. Listed
in [roadmap.md](../../roadmap.md#change-requests). Background:
[process.md](../../process.md#versioning), step 16's release tooling
([16-hardening](../steps/16-hardening.md)).

## Scope recap

The test runs `release::check` on the checkout and allows only
changelog date problems, so it requires the checkout to be ready to tag
its version at all times. The versioning rules say the opposite between
releases: the version names the next release (`0.1.1`), changes go under
`## [Unreleased]`, and `config-template/` keeps naming the last tag
(`v0.1.0`) until the next one exists. Since the bump to `0.1.1` the test
fails with "no `## [0.1.1]` section" and "names tag v0.1.0, not v0.1.1".

The fix: the test checks the state the rules call for.

- **Release prepared** (`CHANGELOG.md` has `## [version]`): as today,
  `check` with only date problems allowed.
- **Between releases** (no such section): `CHANGELOG.md` has
  `## [Unreleased]`, and every tag in `config-template/` names the newest
  released version in `CHANGELOG.md`.

Out of scope: `release-check` itself (stays strict), the release
workflow, reading git tags (CI checkouts may be shallow or tagless).

## Sources of truth

- `docs/process.md` "Versioning".
- `xtask/src/release.rs`: `check`, `section`, `tags`, the tests.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Last released version | First `## [x.y.z]` heading in `CHANGELOG.md` | Keep a Changelog orders newest first; no git needed. |
| Code shape | Extract `template_problems(root, want)` from `check`; add `latest_release(changelog)` | The test reuses the tag check with another wanted tag; `check` behaves the same. |
| Version | No bump: `0.1.1` is already a patch ahead of `v0.1.0`; a fix is a patch. `CHANGELOG.md` `## [Unreleased]` → Fixed | Process rules. |

## Files created / modified

- `xtask/src/release.rs`: `template_problems`, `latest_release`, the
  checkout test, a unit test for `latest_release`.
- `CHANGELOG.md`, `docs/roadmap.md`, this plan.

## Phase A — Fix

Extract, add, rewrite the test.

## Tests

- `latest_release` table: skips `Unreleased`, picks the first version,
  `None` with no released section.
- Existing `release` tests unchanged and green.
- `make ci` green.

## Definition of done

- `make ci` green on this checkout (`0.1.1`, template `v0.1.0`).
- `cargo xtask release-check` output unchanged.
- Version stays `0.1.1`; changelog Fixed line.

## Open risks to watch during implementation

- A checkout with a version section but a template still on the old
  tag (mid-release) fails, as it should.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `latest_release` next to `check` | In the `tests` module | Only the test uses it; outside it is dead code and `clippy -D warnings` fails. |

## Status

Implemented 2026-10-13. `make ci` green in the dev container: fmt,
clippy, 829 nextest tests (new `the_latest_release_skips_unreleased`,
`this_checkout_names_one_tag` passing on `0.1.1` with the template on
`v0.1.0`), doctests, `cargo deny`, template. `check` and so
`release-check` unchanged.

| Deferred | Why | Where it would go |
|---|---|---|
