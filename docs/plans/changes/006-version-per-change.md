# Change 006 Implementation Plan — Version per change, automatic tags

Change request: every change raises the workspace version and records
its own `CHANGELOG.md` section, whether or not it is tagged; tags are
required only for breaking changes and features, optional between them,
and CI creates the required tags itself. Listed in
[roadmap.md](../../roadmap.md#change-requests). Background:
[process.md](../../process.md#versioning), change
[003](003-release-test-between-releases.md), step 16's release tooling
([16-hardening](../steps/16-hardening.md)).

## Scope recap

Today the version names the next tagged release: it is bumped at most
once per release against the newest tag, and changes collect under
`## [Unreleased]`. After this change:

- **Every change bumps** `[workspace.package] version` one step from
  the current version (not from the last tag), at the level of the
  existing SemVer table. One change, one version.
- **Every version has a section** `## [x.y.z] - YYYY-MM-DD`, newest
  first; `## [Unreleased]` goes away. A version that is not tagged ends
  its heading with ` (untagged)`.
- **Tags**: a version whose section has a `### Added` subsection or a
  `**Breaking:**` entry must be tagged (no ` (untagged)` marker). Other
  versions are untagged unless the author drops the marker.
- **A tagged version** moves the `config-template/` pin to its own tag
  and states the IPC protocol version in the same commit, so the commit
  passes `release-check`. Untagged versions leave the pin on the last
  tagged version.
- **Automatic tags**: on a push to `master`, after `check` and `deny`
  pass, CI reads the newest section; if it is tagged and `vX.Y.Z` does
  not exist, CI creates and pushes the tag and runs the release workflow
  for it. Pushing a tag by hand keeps working.
- **Current state**: `## [Unreleased]` closes as
  `## [0.1.1] - 2026-10-13 (untagged)` (its features predate the rule);
  this change is `0.1.2`.

Out of scope: publishing the drafted GitHub release (stays manual),
`PROTOCOL_VERSION` and `log::VERSION` rules (unchanged), editing plan
005 (its version row is revised when it is implemented: the next patch).

## Sources of truth

- `docs/process.md` "Versioning", its copy in `CLAUDE.md`.
- `xtask/src/release.rs`: `check`, `section`, `template_problems`, the
  checkout test.
- `.github/workflows/ci.yml`, `.github/workflows/release.yml`.
- GitHub Actions: a tag pushed with `GITHUB_TOKEN` does not start
  `on: push` workflows, so CI calls the release workflow itself
  (`workflow_call`).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Untagged marker | ` (untagged)` after the date in the heading | Visible to readers; `release-check` on an untagged section fails, so the marker cannot be tagged by accident. |
| Tag required | Section has `### Added` or `**Breaking:**` | Breaking + features, readable from the changelog without git. Tooling additions go under `Changed` unless they should release. |
| Where the rule is enforced | `release::check` and the checkout test (`make ci`) | A missing tag decision fails before merge, not after. |
| Who tags | New CI job `tag` (push to `master` only, needs `check` and `deny`), running `cargo xtask release-tag` | Tags only green commits; no manual step. |
| `cargo xtask release-tag` | Prints `vX.Y.Z` when the version's section is tagged and `check` passes, nothing when untagged, fails on problems | Logic in Rust with tests; the workflow only compares with `git ls-remote` and pushes. |
| Release from CI | `release.yml` gains `workflow_call` with input `tag`; CI job `release` calls it after `tag` pushed one | `GITHUB_TOKEN` tag pushes start no workflows. |
| Cancelling | `ci.yml` cancels in-progress runs only for pull requests | A newer push must not cancel a tag or release half-way. |
| Compare links | Footer links only for tagged versions; `[Unreleased]` link removed | Untagged versions have no ref to link. |
| Version | `0.1.1` → `0.1.2`, patch: tooling and process, nothing users rely on changes. Section `(untagged)`, entries under `Changed` | New rules applied to this change. |

## Files created / modified

- `xtask/src/release.rs`: marker and tag-required checks in `check`,
  `release-tag` command, `latest_tag` (replaces `latest_release`),
  checkout test for the new states, unit tests.
- `xtask/src/main.rs`: `release-tag` in usage and dispatch.
- `.github/workflows/ci.yml`: `tag` and `release` jobs, cancelling
  rule.
- `.github/workflows/release.yml`: `workflow_call` trigger.
- `Cargo.toml`, `Cargo.lock`: `0.1.2`.
- `CHANGELOG.md`: close `0.1.1`, add `0.1.2`, footer links.
- `docs/process.md`, `CLAUDE.md`: Versioning rules.
- `config-template/README.md`: "unreleased" → "untagged" wording.
- `docs/architecture/workspace.md`: xtask command list.
- `docs/roadmap.md`, this plan.

## Phase A — Rules and changelog

`process.md` and `CLAUDE.md` rewritten; `CHANGELOG.md` restructured;
version `0.1.2`.

## Phase B — xtask

`check`: an ` (untagged)` heading is a problem (`release-check` cannot
tag it). New `tag_problems(heading, body)`: `### Added` or
`**Breaking:**` in an untagged section is a problem. `release-tag`:
section of the current version; untagged → print nothing (after
`tag_problems`); tagged → `check` must pass, print `v{version}`.

Checkout test: the current version must have a section with no
`tag_problems`; untagged → `config-template/` names `latest_tag`;
tagged → `check(root, None)` is empty.

## Phase C — CI

`ci.yml` job `tag`: `if: github.event_name == 'push'`, needs `check`
and `deny`, `permissions: contents: write`; `rustup toolchain install`,
`tag=$(cargo xtask release-tag)`; when non-empty and
`git ls-remote --tags origin "$tag"` is empty, `git tag` and
`git push origin "$tag"`; output `tag`. Job `release`: needs `tag`, runs
when its output is non-empty, `uses: ./.github/workflows/release.yml`
with `tag`, `permissions: contents: write`.

## Tests

- `check`: untagged heading named as a problem; tag-required table
  (Added, Breaking, Fixed only, untagged and tagged).
- `latest_tag`: skips untagged sections, `None` when none is tagged.
- `release-tag`: tagged ready tree prints the tag, untagged prints
  nothing, untagged with Added fails.
- Checkout test green on this checkout (`0.1.2 (untagged)`, template
  `v0.1.0`).
- `make ci` green. Workflows checked with `actionlint` if available;
  the first real auto-tag is watched on GitHub.

## Definition of done

- Rules in `process.md` and `CLAUDE.md` match this plan.
- `make ci` green; `release-check` refuses an untagged section.
- CI tags and releases a tagged section on `master` without a manual
  step (verified on the first tagged version after merge).
- Version `0.1.2`; `CHANGELOG.md` has `[0.1.1]` and `[0.1.2]`
  sections, both `(untagged)`, and no `[Unreleased]`.

## Open risks to watch during implementation

- The `tag` job runs only after CI passes on `master`; a red master
  delays the tag, which is intended.
- Branch protection or a read-only default token blocks the tag push;
  the job then fails visibly.
- Two changes merged quickly: each push tags its own version only if
  its section is the newest, so an older tagged version whose CI run was
  superseded is tagged by nobody. Cancelling stays off for `master` to
  keep each run to completion.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Any line with `**Breaking:**` needs a tag | Only entries starting `- **Breaking:**` | This change's own changelog text mentions `**Breaking:**` and tripped the check. |
| `latest_tag` in `release.rs` | In the `tests` module | Only the checkout test uses it, as with change 003's `latest_release`. |

## Status

Implemented 2026-10-13. `make ci` green in the dev container: fmt,
clippy, 835 nextest tests (new `an_untagged_section_cannot_be_released`,
`features_and_breaking_changes_must_be_tagged`,
`the_needed_tag_follows_the_section`,
`the_latest_tag_skips_untagged_versions`; `this_checkout_names_one_tag`
passing on `0.1.2 (untagged)` with the template on `v0.1.0`), doctests,
`cargo deny`, template. `cargo xtask release-tag` prints nothing on this
checkout. `actionlint` not installed, so the workflows are unchecked
until they run on GitHub; the first auto-tag is still to be watched.

CI tagging was removed in [019](019-local-ci.md) and tagging made a
maintainer decision in [021](021-tags-by-decision.md); the first
`make release` is pending.

| Deferred | Why | Where it would go |
|---|---|---|
| Watch the first CI-created tag and release | Needs a tagged version merged to `master` | The first change with `### Added` or **Breaking:** |
