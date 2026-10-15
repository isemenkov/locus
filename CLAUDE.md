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

## Build and test only in the dev container

Never run `cargo` on the host. Use `make build|test|lint|fmt|ci`, or
`docker compose run --rm dev <command>` for anything narrower (e.g.
`docker compose run --rm dev cargo test -p locus-wm --test pending`).

## Commit messages are short and plain

- Subject: imperative, capitalized, no period, at most 50 characters.
- Body only if needed: one to three lines (wrapped at 72) on what
  changed and why. No file lists or implementation narrative.
- Planned changes end the body with `Change NNN.`; trailers go last.

## Every change bumps the version

The workspace version lives once, in `[workspace.package] version` of the
root `Cargo.toml`; every crate inherits it. Every change raises it one
step from the current version by
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), tagged or not:

| Change | Before 1.0 (`0.y.z`) | From 1.0 (`x.y.z`) |
|---|---|---|
| Breaking: removed or changed config builder API, `locusctl` command or flag, IPC message, event log field, keybinding or default behaviour users rely on | minor (`0.y+1.0`) | major (`x+1.0.0`) |
| New feature, backwards compatible | patch (`0.y.z+1`) | minor (`x.y+1.0`) |
| Fix, refactor, dependency bump, tooling | patch (`0.y.z+1`) | patch (`x.y.z+1`) |

- One change, one version: add `## [x.y.z] - YYYY-MM-DD` on top of
  `CHANGELOG.md` (Added, Changed, Deprecated, Removed, Fixed, Security);
  breaking entries start with **Breaking:**.
- Tags are required for breaking changes and features (a section with
  `### Added` or **Breaking:**). Other versions end their heading with
  ` (untagged)`; drop it to tag one anyway.
- A tagged version moves the `config-template/` tags (`tag = "vX.Y.Z"`,
  `--tag vX.Y.Z`) to itself and states `IPC protocol version N` in its
  section, in the same commit; untagged ones leave the template on the
  last tag. CI creates the tag and drafts the release after `master` is
  green; no manual tagging needed.
- Wire formats version separately and bump only when their format breaks:
  `locus_ipc::PROTOCOL_VERSION` (`crates/locus-ipc/src/lib.rs`) and the
  event log `locus_wm::log::VERSION` (`crates/locus-wm/src/log.rs`). Either
  bump is a breaking change for the workspace version too; say so in the
  changelog.
- The plan names the bump in its `Decisions` table (level, why, tagged or
  not), and its definition of done includes the version and changelog
  lines.
- Config-only changes skip the bump unless they change shipped defaults
  in `config-template/`, which is a patch.
- Docs-only changes skip the bump and the changelog: ones that edit
  Markdown alone (`docs/`, `README.md`, `config-template/README.md`)
  and touch no code, config or doc comments in `crates/`.
