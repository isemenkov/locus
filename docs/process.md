# Locus — Process

How changes are planned, versioned and documented. `CLAUDE.md` at the
repository root carries a short copy of these rules; this file is the
full one, and wins where they differ.

## Change requests

Every change request (feature, fix, refactor, dependency bump, tooling
change) gets a plan before any code is written:

1. Take the next free number `NNN` (zero-padded, three digits) and write
   `docs/plans/changes/NNN-<slug>.md` in the [plan format](#plan-format).
2. Add a row to the change-request table in
   [roadmap.md](roadmap.md#change-requests) with status `planned`.
3. Get the plan agreed, then implement against it. Departures go into
   the plan's `Deviations` section, not silently into code.
4. When done, fill the plan's status section, update the roadmap row,
   and update [architecture/](architecture/README.md) and `CHANGELOG.md`
   where the change touches them.

Exempt: config-only changes, ones that edit configuration values alone
(`config-template/` settings, `*.toml` tool configs, CI or docker
settings) and touch no Rust code in `crates/`, `xtask/` or the
`locus-config` schema. A change that starts as config-only and turns out
to need code gets a plan at that point, before the code.

Steps 0–16 followed the same discipline; their plans are in
[plans/steps/](plans/steps/).

## Plan format

The morphly step-plan format, as in
[plans/steps/16-hardening.md](plans/steps/16-hardening.md) and
[plans/changes/001-wallpaper.md](plans/changes/001-wallpaper.md):

- Title `# Change NNN Implementation Plan — <name>`, the request in one
  paragraph, a link to the roadmap row and to the architecture files it
  builds on.
- **Scope recap**, with what is out of scope.
- **Sources of truth**: specs, upstream code, files the change copies
  from.
- **Decisions** table (decision, proposal, why), including the version
  bump: its level and why.
- **Files created / modified**.
- **Phases** (`## Phase A — …`), each small enough to review alone.
- **Tests**, **Definition of done** (including the version and changelog
  lines), **Open risks to watch during implementation**.
- **Deviations** table (planned, implemented, why).
- **Status** with measured actuals and an explicit deferral table
  (deferred, why, where it would go): nothing is dropped silently.

## Versioning

The workspace version lives once, in `[workspace.package] version` of the
root `Cargo.toml`; every crate inherits it. It names the next release, and
is bumped by [Semantic Versioning](https://semver.org/spec/v2.0.0.html)
against the last released version (the newest `vX.Y.Z` git tag):

| Change | Before 1.0 (`0.y.z`) | From 1.0 (`x.y.z`) |
|---|---|---|
| Breaking: removed or changed config builder API, `locusctl` command or flag, IPC message, event log field, keybinding or default behaviour users rely on | minor (`0.y+1.0`) | major (`x+1.0.0`) |
| New feature, backwards compatible | patch (`0.y.z+1`) | minor (`x.y+1.0`) |
| Fix, refactor, dependency bump, docs, tooling | patch (`0.y.z+1`) | patch (`x.y.z+1`) |

- Bump at most once per release: if the version is already ahead of the
  last tag by the same or a larger step, leave it; if this change needs a
  larger step, raise it (e.g. pending `0.2.1` plus a breaking change
  becomes `0.3.0`). With no tag yet, the current version is the first
  release and stays.
- Record the change under `## [Unreleased]` in `CHANGELOG.md` (Added,
  Changed, Deprecated, Removed, Fixed, Security); breaking entries start
  with **Breaking:**. The release step renames the heading to the version.
- Wire formats version separately and bump only when their format breaks:
  `locus_ipc::PROTOCOL_VERSION` (`crates/locus-ipc/src/lib.rs`) and the
  event log `locus_wm::log::VERSION` (`crates/locus-wm/src/log.rs`). Either
  bump is a breaking change for the workspace version too; say so in the
  changelog and in the version line of the release section.
- `config-template/Cargo.toml` pins `tag = "vX.Y.Z"`; move it to the new
  tag only when that release is tagged.
- Config-only changes skip the bump unless they change shipped defaults
  in `config-template/`, which is a patch.

## Commit messages

Short and plain, readable by someone who has not seen the change:

- Subject: imperative, capitalized, no trailing period, at most 50
  characters (`Fix CI running out of disk`, not `Fixed some CI stuff.`).
- Body only when the subject is not enough: a blank line, then one to
  three lines (wrapped at 72) saying what changed for the reader and
  why. No file-by-file lists, no implementation narrative; the diff and
  the plan carry those.
- A change with a plan ends the body with `Change NNN.`
- Trailers such as `Co-Authored-By:` go last, after a blank line.

## Where docs go

| Kind | Place |
| --- | --- |
| What Locus is, install, quick start | `README.md` |
| Configuring Locus (copied into the user's config crate) | `config-template/README.md` |
| User-visible changes per release | `CHANGELOG.md` |
| How Locus is built, kept current | `docs/architecture/<topic>.md`, listed in its `README.md` |
| Step and change status | `docs/roadmap.md` |
| Plans (records, not edited after the work except status) | `docs/plans/steps/`, `docs/plans/changes/` |
| Background research, never edited | `docs/research/` |
| These rules | `docs/process.md` |

A new architecture topic gets its own file and a row in
[architecture/README.md](architecture/README.md); file names are topics,
not numbers. Links between docs are relative.
