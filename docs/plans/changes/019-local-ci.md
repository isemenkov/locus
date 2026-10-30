# Change 019 Implementation Plan — Local CI and releases only

Change request: remove all GitHub CI; every check runs locally. Tagging
and the draft GitHub release, which `ci.yml` and `release.yml` do today,
move to a local `make release`. Plan 015 drops its GitHub jobs and runs
mutation testing locally only. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[process.md](../../process.md#versioning) and
[workspace.md](../../architecture/workspace.md).

## Scope recap

- **No GitHub workflows.** `.github/workflows/ci.yml` and `release.yml`
  are deleted, with `.github/`. `make ci` in the dev container is the
  only check; nothing runs on push or pull request.
- **`make release`** replaces the `tag` job and the release workflow,
  run by hand on an up-to-date `master`:
  1. on the host: `git fetch`; `HEAD` must equal `origin/master`
     unless the tag already exists at `HEAD` (re-drafting a release);
  2. in the container, `cargo xtask dist`: refuses an untagged
     version, runs `release-check --tag vX.Y.Z` (clean tree, changelog
     section, template tags, then `ci`), installs into
     `dist-bin/locus-X.Y.Z`, writes
     `dist-bin/locus-X.Y.Z-x86_64-linux.tar.gz`, its `.sha256`,
     `dist-bin/notes.md` (the version's changelog section) and
     `dist-bin/tag`;
  3. on the host: creates `vX.Y.Z` unless it exists at `HEAD` (exists
     elsewhere: refuse), pushes it, and runs `gh release create
     --draft --verify-tag` with the tarball, checksum and notes.
- **`release-tag` goes.** It only fed the CI `tag` job; `dist` uses the
  same check (`needed_tag`).
- **`deps-check` stops reading `.github/workflows/`**: the action pins
  are gone; the workflow scan, its parser and tests are removed.
- **Plan 015 (not landed) is edited** to run locally only: no PR job,
  no `mutants.yml`; `cargo xtask mutants` with `--in-diff` against
  `master` and `--shard` for a split full run by hand.
- **Docs**: `process.md` (versioning: `make release` instead of CI tags;
  building: no "system libraries CI uses"; config-only exemption no
  longer names CI), the `CLAUDE.md` copy, `workspace.md`, `testing.md`,
  `bar.md` ("CI lints" → `make ci` lints), plan 018's out-of-scope
  lines that name GitHub CI.

Out of scope:

- A git pre-push hook running `make ci`: nothing forces `make ci`
  before a push now; a hook is its own change if wanted.
- Signing tags or tarballs: none today.
- Other architectures: the tarball stays x86_64 Linux, as today.

## Sources of truth

- `.github/workflows/ci.yml` (`tag` job), `.github/workflows/release.yml`
  (steps reproduced by `dist` and `make release`).
- `xtask/src/release.rs` (`run`, `run_tag`, `needed_tag`, `section`),
  `xtask/src/install.rs` (`run`), `xtask/src/deps_check.rs` (`pins`,
  `workflow_pins`).
- `docs/process.md` § Versioning, `CLAUDE.md`.
- `gh release create` manual (`--draft`, `--verify-tag`,
  `--notes-file`).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| CI | None on GitHub; `make ci` is the gate | User request; the dev container already runs everything CI ran (lint, test, deny, template), on more cores. |
| Release trigger | `make release`, by hand | No CI to tag after a green `master`; one command keeps tag, push and draft together. |
| Split host / container | Build, checks and tarball in the container (`cargo xtask dist`); `git tag`, `git push`, `gh` on the host | Cargo only runs in the container; SSH keys and `gh` auth live on the host. |
| Tagged commit | `HEAD == origin/master` after `git fetch` | Same as CI: only a pushed `master` commit is tagged. |
| Re-drafting | Tag exists at `HEAD`: skip tagging, draft again; exists elsewhere: refuse | Replaces `workflow_dispatch` on an existing tag; a tag is never moved. |
| Output dir | `dist-bin/` (already gitignored and cleared by `make clean`) | `dist/` holds tracked session files; `stage/` is `make stage`'s. |
| Tarball tools | `tar`, `sha256sum` spawned from xtask | Same commands as `release.yml`; in the dev image already. No new crate. |
| `release-tag` | Removed | Its only caller was the CI `tag` job. |
| Workflow pins in `deps-check` | Removed with their tests | No workflows left to read. |
| Plan 015 | Local only: drop PR job, `mutants.yml`, CI risks; keep `--in-diff`, `--shard` by hand | User decision; 015 has not landed, so its text may change. |
| New host tool | `gh`, checked by `make release` before anything runs | Draft releases need it; documented in `process.md`. |
| Version | Patch, untagged: next free (`0.5.5` after 018's `0.5.4`) | Tooling: no config API, `locusctl`, IPC or behaviour change. |

## Files created / modified

- Deleted: `.github/workflows/ci.yml`, `.github/workflows/release.yml`.
- `xtask/src/release.rs`: `dist`, `release-tag` removed.
- `xtask/src/main.rs`: `dist` command, usage text.
- `xtask/src/deps_check.rs`: workflow pins removed.
- `Makefile`: `release` target.
- `docs/process.md`, `CLAUDE.md`, `docs/architecture/workspace.md`,
  `docs/architecture/testing.md`, `docs/architecture/bar.md`,
  `docs/plans/changes/015-mutation-testing.md`,
  `docs/plans/changes/018-faster-builds.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml`.

## Phase A — `dist` and `make release`

`cargo xtask dist` with unit tests on the parts that need no build
(untagged refusal, notes extraction, file names). `make release` with
the host checks. `release-tag` removed.

## Phase B — Remove workflows and `deps-check` pins

Delete `.github/`; remove the workflow scan from `deps-check`; `make
deps-check` still runs and lists no workflow pins.

## Phase C — Docs and plan 015

Process rules, `CLAUDE.md`, architecture files, plan 015 and 018 text,
changelog, roadmap.

## Tests

- Unit (xtask): `dist` on an untagged section fails naming the version;
  notes are exactly the version's section body; tarball and checksum
  names carry the version.
- `make ci` green.
- `make release` dry checks by hand on the current untagged version:
  stops at "untagged" before tagging anything; with `HEAD` ahead of
  `origin/master`, stops before the container runs.
- Full `make release` is first exercised by the next tagged version;
  recorded then in Status.

## Definition of done

- `make ci` green; no `.github/`.
- `Cargo.toml` at `0.5.5`; `CHANGELOG.md` `## [0.5.5] - <date>
  (untagged)` with `### Changed` (`make release` checks, tags, pushes
  and drafts the GitHub release locally; `deps-check` reads no
  workflows) and `### Removed` (GitHub CI and release workflows,
  `cargo xtask release-tag`).
- Docs and plan 015 updated; roadmap row `done`.

## Open risks to watch during implementation

- `release-check` inside `dist` refuses a dirty tree; `dist-bin/` is
  gitignored, so a previous run's output does not count. Cleared at
  the start of `dist`.
- The tarball is built on the developer's machine instead of a fresh
  runner: the dev image pins the toolchain and system libraries, so
  the binaries match what CI produced.
- Nothing stops a push that fails `make ci`; see out of scope.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Plan 018's out-of-scope lines naming GitHub CI edited | Left as they are | 018 has landed; `process.md` keeps a landed plan's text as a record, and those lines were true when it landed. |
| Host check: `HEAD == origin/master` unless the tag exists at `HEAD` | The tag name is read from `Cargo.toml` on the host for that check, before the container runs; after `dist`, `dist-bin/tag` drives tagging | The re-draft exception needs the tag name before `dist` has written it. |

## Status

Done. `make ci` green, 932 tests (930 before, plus the `dist` tag,
notes and archive-name tests, minus the workflow pin test). `cargo
xtask dist` on the untagged `0.5.5` stops with "0.5.5 is marked
(untagged) in CHANGELOG.md; there is nothing to release". The `make
release` host checks (refusal with `HEAD` ahead of `origin/master`) are
checked by hand; the full run is exercised by the next tagged version.

| Deferred | Why | Where it would go |
|---|---|---|
