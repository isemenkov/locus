# Change 016 Implementation Plan — Weekly dependency check

Change request: a report-only check that lists newer versions of every
pinned dependency and tool, and known vulnerabilities in the lock file,
run at the start of a session when the last check is 7 or more days
old. Updates it finds go through their own change plans; the check
itself changes nothing. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) and the dependency
rules in [process.md](../../process.md#dependencies).

## Scope recap

- `cargo xtask deps-check` and `make deps-check`, run in the dev
  container. Three sections, each listing what is current and what is
  newer:
  1. **Crates**: every `Cargo.lock` package with a newer
     semver-compatible version, and every `[workspace.dependencies]`
     entry with a newer incompatible version.
  2. **Pins outside Cargo**: Rust toolchain (`rust-toolchain.toml`,
     `rust-version`, `rust:` base images), tools in the dev image's
     `cargo binstall` line, `cargo-deny` in `ci.yml`,
     `xwayland-satellite` and `libdisplay-info` tags in the Dockerfile,
     GitHub Actions `uses:` versions.
  3. **Advisories**: `cargo deny check advisories` against a freshly
     fetched advisory database; vulnerable crates listed first in the
     summary.
- A `Dependency check` section in `workspace.md` with `Last checked:
  YYYY-MM-DD` and how to act on the report.
- `CLAUDE.md` and `process.md` gain the session-start rule: date 7+
  days old → run `make deps-check`, report, set the date (a date-only
  edit needs no plan); updates go under a change plan, vulnerable ones
  first.

Out of scope:

- Applying any update, including the ones the first run finds.
- A scheduled CI job or bot opening issues: the check runs where a
  person reads it.
- `config-template/` dependencies: they are the workspace's own crates
  by tag, moved by the release process.
- Debian packages in the dev image: they follow the `trixie` base.

## Sources of truth

- `cargo update --dry-run --verbose` output format (`Updating`,
  `Unchanged ... (available: vX)`), Cargo 1.99.
- `cargo info <crate>` for the newest published version.
- `cargo deny check advisories` and `deny.toml` `[advisories]`.
- `git ls-remote --tags` for toolchain, tool and action tags.
- `xtask/src/main.rs` (`require`, `deny`), `xtask/src/release.rs`
  (parsing files under the repo root, tests with `tempfile`).
- `docker/dev/Dockerfile`, `.github/workflows/*.yml`,
  `rust-toolchain.toml`, root `Cargo.toml`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Name | `deps-check` (xtask and make) | `xtask deps` is already the DAG check. |
| Crate updates | `cargo update --dry-run --verbose`, parsed | Built into Cargo, reads the real lock file, already shows incompatible versions as `available`; `cargo-outdated` or `cargo-edit` would add an image tool for the same data. |
| Newest of a `[workspace.dependencies]` entry | `cargo info <name>` per direct dependency | Built in; gives the newest release where `cargo update` only shows ones the lock file could reach. |
| Pins outside Cargo | Read from the files themselves with small parsers, newest tag from `git ls-remote --tags` | One source per pin: no second list to forget; `git` is already in the image and needs no API token or HTTP crate. |
| Tool versions on crates.io (`cargo-nextest`, `cargo-deny`, `cargo-insta`) | `cargo info` | Their binstall versions follow crates.io releases. |
| Advisories | `cargo deny check advisories`, database fetched fresh | Same policy and ignore list as CI; CI only runs it on a push, so a quiet week has no check. |
| Exit status | 0 when the report ran, whatever it found; non-zero only when a step fails (no network, parse error) | It only reports; deciding what to update is a planned change. |
| New xtask dependencies | None | `anyhow`, `cargo_metadata` and std cover it; per the dependency rule. |
| Where the date lives | `docs/architecture/workspace.md`, `## Dependency check`, `Last checked:` line | Next to the dependency rules it serves; one line for the session rule to read. |
| `cargo-binstall` from `releases/latest` | Pin it in the Dockerfile to the release in use and include it in the pin report | Today it is the one unpinned tool in the image, against "pin every version"; found while writing this plan. |
| Version | Patch, untagged; template stays on the last tag. `0.5.2` if this lands before 015, otherwise the next patch | Tooling: no config API, CLI, IPC or behaviour change. |

## Files created / modified

- `xtask/src/deps_check.rs`: new; the three sections, parsers, report.
- `xtask/src/main.rs`: `deps-check` command and usage line.
- `Makefile`: `deps-check` target.
- `docker/dev/Dockerfile`: `cargo-binstall` pinned.
- `docs/architecture/workspace.md`: `Dependency check` section.
- `CLAUDE.md`, `docs/process.md`: session-start rule.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — Crates and advisories

`cargo xtask deps-check` runs `cargo update --dry-run --verbose`,
parses `Updating a vX -> vY` and `Unchanged a vX (available: vY)`, and
runs `cargo info` for each `[workspace.dependencies]` entry that is not
a path dependency. Then `cargo deny fetch` and `cargo deny check
advisories`, capturing its findings. Report: one table per section,
summary line with counts, vulnerable crates first.

## Phase B — Pins outside Cargo

Parsers for `rust-toolchain.toml` `channel`, `Cargo.toml`
`rust-version`, `FROM rust:<v>-<suite>` lines, the `cargo binstall`
line (`name@version`), `cargo-deny@` in `ci.yml`, `--tag`/`--branch`
in Dockerfile `git clone`/`cargo install --git` lines, and `uses:
owner/repo@ref` in workflows. Newest version per pin from `git
ls-remote --tags <remote>` (semver tags only, pre-releases skipped) or
`cargo info`. Pins of the same thing that disagree (toolchain vs base
image vs `rust-version`) are flagged. Pin `cargo-binstall`.

## Phase C — Rule and docs

`workspace.md` section with the date and how to act on the report.
Session rule in `CLAUDE.md` and `process.md`. First real run; its
findings go into Status, not into this change. Version and changelog.

## Tests

- Unit tests on fixture text: `cargo update` output (updating,
  unchanged with and without `available`), Dockerfile lines, workflow
  `uses:` lines, `git ls-remote` output with pre-release and non-semver
  tags, version ordering.
- A pin mismatch fixture (toolchain `1.99.0`, base image `1.98.0`) is
  flagged.
- `make deps-check` runs end to end in the container; with the network
  off it fails with a message naming the step.
- `make ci` green; xtask lint covers the new code.

## Definition of done

- `make deps-check` prints all three sections; `make ci` green.
- `Cargo.toml` at the next patch version; `CHANGELOG.md` `## [x.y.z] -
  <date> (untagged)` with `### Changed` (`make deps-check` reports
  newer dependency and tool versions and advisories; `cargo-binstall`
  pinned in the dev image).
- `workspace.md` has the section and the first run's date; session rule
  in `CLAUDE.md` and `process.md`; roadmap row `done`; Status has the
  first run's findings.

## Open risks to watch during implementation

- `cargo update --dry-run --verbose` wording may differ between Cargo
  versions; the parser fails loudly on an unknown line rather than
  dropping it.
- `cargo info` per direct dependency (about 40) is slow; if it takes
  more than a minute, run them in parallel threads.
- GitHub Actions use major tags (`v5`): compare majors only.
- `git ls-remote` on `rust-lang/rust` lists many tags; filter to
  `refs/tags/1.*` before parsing.
- A `### Changed` section with no `### Added` stays untagged; confirm
  `make ci`'s tag check agrees.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| No new xtask dependencies | `serde_json` added to `xtask` from `[workspace.dependencies]` | `cargo deny --format json` is the stable form of its findings; the crate is already locked (through `cargo_metadata`), so no crate is added to `Cargo.lock`. |
| `cargo deny check advisories` | `cargo deny fetch`, then `cargo deny --offline --format json check advisories` | A fetch failure names its own step; `check` has no `--disable-fetch`. |
| `cargo info` in parallel if slow | Sequential | The whole check runs in about 20 s. |
| `cargo info <crate>` in the workspace | Run in the temp dir | Inside the workspace it shows the locked version. |
| Lock section lists newer versions | Also marks each `update` or `held` | `Unchanged ... (available:)` packages are held back by a requirement or `rust-version`; worth telling apart. |
| Advisories only | Yanked crates too | `cargo deny check advisories` reports them under the same check. |

## Status

Done 2026-10-30, `0.5.2` (untagged). `make deps-check` prints the
three sections and a summary; a run with the network off fails naming
`cargo update --dry-run`.

First run (2026-10-30), for follow-up changes:

- **Advisories**: no vulnerabilities. `zbus_names` 4.3.4, `zvariant`
  5.15.0, `zvariant_derive` 5.15.0 unmaintained (RUSTSEC-2026-0370,
  -0371, -0372): merged into `zbus` 6. `cargo deny check` fails on
  them, so `make ci` is red until `zbus` moves to 6 or they are
  ignored with a reason.
- **Incompatible**: `zbus` 5.19.0 → 6.2.0 (fixes the advisories),
  `resvg` 0.48.1 → 0.49.0.
- **Compatible**: 39 lock updates (`cargo update`); declared minimums
  behind for `serde_json`, `proptest`, `globset`, `rustix`, `clap`;
  `generic-array` held.
- **Pins**: Rust 1.99.0 → 1.99.1 (toolchain and base images; no
  mismatch); `libdisplay-info` 0.3.0 → 0.4.0; `cargo-nextest` 0.9.148
  → 0.9.150; `cargo-binstall` v1.25.3 → v1.26.1; `actions/checkout`
  v5 → v7.

| Deferred | Why | Where it would go |
|---|---|---|
| Weekly CI run of the check | Report is for a person at session start; CI would need somewhere to send it | `.github/workflows/deps-check.yml` |
