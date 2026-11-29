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
3. Show the plan and wait for explicit approval, then implement against
   it. Record departures in the plan's `Deviations` section.
4. When done, fill the plan's status, update the table row, and update
   `docs/architecture/<topic>.md` and `CHANGELOG.md` where affected.
   A landed plan is a record: afterwards only its status, deviations
   and roadmap row change.

Only exception: config-only changes, which edit configuration values alone
(`config-template/` settings, `*.toml` tool configs, docker settings)
and touch no Rust code in `crates/`, `xtask/` or the `locus-config` schema.
If a config change turns out to need code, write the plan before the code.

## Question decisions

Architecture, plans and research may be wrong (much of `docs/research/`
is unverified AI discussion). On an inconsistency between docs, code
contradicting a doc, or a clearly better option: stop and ask, naming
the item, evidence and proposal. Never silently follow or silently
change it. The fix needs approval and a plan.

## Git

Never commit or push unless explicitly asked to commit the current
changes. "yes", "go ahead" or plan approval are not enough; ask first.

## Build and test only in the dev container

Never run `cargo` on the host. Use `make build|test|lint|fmt|ci`, or
`docker compose run --rm dev <command>` for anything narrower (e.g.
`docker compose run --rm dev cargo test -p locus-wm --test pending`).

After building a new image, remove the project's old containers and
replaced images (`docker compose rm -f`, `docker image prune -f
--filter label=com.docker.compose.project=locus`); never other
projects' containers or any volume.

When a task is finished, every time: clear the rebuildable cache,
`docker compose run --rm dev sh -c 'rm -rf /home/dev/target/*/incremental'`
(gigabytes per session; `deps/` stays so the next build is not cold).

The full check is the `CI` workflow (`cargo xtask ci` on Ubicloud, on
every push to `master` and every pull request), not a local run. Never
run `make ci` locally unless the maintainer asks; check a change
locally only with narrow commands in the container (one crate's tests,
`cargo clippy -p <crate>`), and report that the full check is left to
CI.

Config-only changes (see the plan exception above) run no build: edit
the values, report them as not built. Template
build (`docker compose run --rm dev cargo xtask template`) or user
config build only on request.

Before a local `make ci` (on request) or `make mutants`, check free
disk space (`df -h /`). Under 10 GiB: clear the incremental cache
first; still under 10 GiB, stop and tell
the maintainer (a full disk kills the linker with `signal 7`).

## Mutation testing

`make mutants` (`cargo xtask mutants` capped at 80% of host memory)
runs on request, not after each change. Every run, including the due
ones below, starts only after explicit approval: say which run is due
and why, then wait. A run is due when `Last run: YYYY-MM-DD (<commit>)`
under `## Mutation testing` in `docs/architecture/testing.md` is 14 or
more days old and a pure crate changed since that commit (`cargo xtask
mutants-due`; a weekly workflow opens a "Mutation run due" issue). At
session start, if one is due, say so; once approved, run it (the
`Mutants` workflow, scope `changed`, on a Hetzner server, or `make
mutants ARGS="--changed-since last"` in the background), report missed
mutants per crate, and set the line to the run's date and commit (a
record-only edit, no plan). Also due: full run of the
changed crates before a tagged version and after a toolchain or
`cargo-mutants` bump; a diff run (`git diff master > mutants.diff`,
`make mutants ARGS="--in-diff mutants.diff"`) when a plan rewrites a large part of a pure
crate or adds a module.
Missed mutants go to follow-up changes, a phase per crate; equivalent ones
to `exclude_re` in `.cargo/mutants.toml` with a reason. One run at a
time.

## Dependencies

Std and existing `[workspace.dependencies]` first. A new crate only when
they cannot do the job; record why in `docs/architecture/workspace.md`
or the topic file using it. Every dependency is declared once in
`[workspace.dependencies]` with an explicit version; `cargo deny` must
pass. Adding or bumping one is a change with a plan.

At the start of a session, if `Last checked:` under `## Dependency
check` in `docs/architecture/workspace.md` is 7 or more days old: run
`make deps-check`, report its findings, set the date (a date-only edit
needs no plan). Updates go through change plans, vulnerable ones first.

## App messages

Text Locus shows or logs (`locusctl` output, config and IPC errors, log
lines, bar and notification text) never refers to docs: no paths, no
step or change numbers. Say the fact itself. Code comments may cite docs.

## Docs

- `docs/research/` is frozen; never edit it. Current truth lives in
  `docs/architecture/`, `docs/roadmap.md`, `docs/process.md`; update
  them in the same change that affects them.
- After moving or renaming a doc, check every relative link resolves.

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
- Tag only when the maintainer asks; otherwise headings end with
  ` (untagged)`. A tag is due when an untagged version since the last
  tag has a **Breaking:** entry, a security, crash or data-loss fix, an
  IPC protocol or event log format change, or a `config-template/`
  change the last tag cannot build. `make ci` warns (`tag due: …`) for
  breaking, `### Security` and wire formats; say "tag due" and why in
  the report for the rest.
- A tagged version moves the `config-template/` tags (`tag = "vX.Y.Z"`,
  `--tag vX.Y.Z`) to itself and states `IPC protocol version N; event
  log format version M` in its section, in the same commit; untagged ones leave the template on the
  last tag. The `CI` workflow on Ubicloud is the check; `make ci` is
  optional locally. Releases stay local: after pushing a
  tagged version, `make release` on that `master` commit tags, pushes
  and drafts the GitHub release (needs `gh` on the host).
- Wire formats version separately and bump only when their format breaks:
  `locus_ipc::PROTOCOL_VERSION` (`crates/locus-ipc/src/lib.rs`) and the
  event log `locus_wm::log::VERSION` (`crates/locus-wm/src/log.rs`). Either
  bump is a breaking change for the workspace version too; say so in the
  changelog.
- The plan names the bump in its `Decisions` table (level, why, tagged or
  not), and its definition of done includes the version and changelog
  lines.
- Config-only changes skip the bump and the changelog, shipped defaults
  in `config-template/` included.
- Docs-only changes skip the bump and the changelog: ones that edit
  Markdown alone (`docs/`, `README.md`, `config-template/README.md`)
  and touch no code, config or doc comments in `crates/`.
