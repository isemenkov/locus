# Locus

Docs index: [docs/README.md](docs/README.md). Architecture:
[docs/architecture/](docs/architecture/README.md); status:
[docs/roadmap.md](docs/roadmap.md). The rules below are a short copy of
[docs/process.md](docs/process.md), which has the full version and wins
where they differ.

## Every change goes through an implementation plan

Before writing any code for a change request (feature, fix, refactor,
dependency bump, tooling change):

1. Write `docs/plans/changes/NNN-<slug>.md` (next free three-digit
   number) in the plan format of `docs/process.md`: scope recap, sources
   of truth, decisions, files created / modified, phases, tests,
   definition of done, open risks, deviations, status with deferral table.
2. Add it to the "Change requests" table in `docs/roadmap.md`.
3. Get the plan agreed, then implement against it. Record departures in
   the plan's `Deviations` section.
4. When done, fill the plan's status, update the table row, and update
   `docs/architecture/<topic>.md` and `CHANGELOG.md` where affected.

Only exception: config-only changes, which edit configuration values alone
(`config-template/` settings, `*.toml` tool configs, CI or docker settings)
and touch no Rust code in `crates/`, `xtask/` or the `locus-config` schema.
If a config change turns out to need code, write the plan before the code.

## Commit messages are short and plain

- Subject: imperative, capitalized, no period, at most 50 characters.
- Body only if needed: one to three lines (wrapped at 72) on what
  changed and why. No file lists or implementation narrative.
- Planned changes end the body with `Change NNN.`; trailers go last.

## Every change bumps the version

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
- The plan names the bump in its `Decisions` table (level and why), and
  its definition of done includes the version and changelog lines.
- Config-only changes skip the bump unless they change shipped defaults
  in `config-template/`, which is a patch.
