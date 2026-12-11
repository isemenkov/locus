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
3. Show the plan and wait for explicit approval of it, then implement
   against it. Departures go into the plan's `Deviations` section, not
   silently into code.
4. When done, fill the plan's status section, update the roadmap row,
   and update [architecture/](architecture/README.md) and `CHANGELOG.md`
   where the change touches them.

A landed plan is a record: afterwards only its status section,
`Deviations` table and roadmap row change.

Exempt: config-only changes, ones that edit configuration values alone
(`config-template/` settings, `*.toml` tool configs, docker
settings) and touch no Rust code in `crates/`, `xtask/` or the
`locus-config` schema. A change that starts as config-only and turns out
to need code gets a plan at that point, before the code.

Steps 0–16 followed the same discipline; their plans are in
[plans/steps/](plans/steps/).

## Building and testing

Every build, test, lint and `cargo` command runs in the dev container,
never on the host: `make build`, `make test`, `make lint`, `make fmt`,
`make ci`, or `docker compose run --rm dev <command>` for anything else
(one test binary, one crate). The container pins the toolchain and
system libraries. The full check is the `CI` workflow: `cargo xtask ci`
in the dev image on an Ubicloud runner for every push to `master` and
every pull request ([cloud runs](architecture/testing.md#cloud-runs)).
`make ci` is optional locally and the agent runs it only when the
maintainer asks; a change is checked locally with narrow commands in
the container (one crate's tests, `cargo clippy -p <crate>`), and the
report says the full check is left to CI. Releases stay local.

After building a new `locus-dev` or `locus-gui` image, remove the
project's old containers and the images the build replaced:
`docker compose rm -f` and `docker image prune -f --filter
label=com.docker.compose.project=locus`. Leave other projects'
containers and every volume alone.

When a task is finished (its last build or test done), clear the
rebuildable compiler cache in the target volume: `docker compose run
--rm dev sh -c 'rm -rf /home/dev/target/*/incremental'`. Incremental
caches grow by gigabytes per session and only speed up the next edit;
compiled dependencies in `deps/` stay, so the next build does not start
from scratch. Do it every time, also when the disk is not full.

Config-only changes (exempt from plans above) run no build: the values are edited and reported as not built. Building
the template (`docker compose run --rm dev cargo xtask template`) or
the maintainer's config happens only on request.

Before a local `make ci` (on request) or `make mutants`, check free
space on the disk holding the target volume (`df -h /`). Under 10 GiB free, clear the incremental cache as
above first; still under 10 GiB, stop and tell the maintainer instead
of running it. A full disk makes the linker die with a bus error
(`signal 7`), which reads like a toolchain bug.

## Mutation testing

`cargo xtask mutants` mutates the pure crates (`locus-core`,
`locus-layout`, `locus-rules`, `locus-anim`, `locus-wm`, `locus-ipc`,
`locus-config`) and checks that their own tests notice. How to run it
and read its output: [testing](architecture/testing.md#mutation-testing).

It runs on request, not after each change. Every run, the ones the
table below calls for included, starts only after the maintainer
approves it: name the run (diff, crates or full) and why it is due,
then wait. Runs go through `make mutants`, which caps their memory,
locally or in the `Mutants` workflow on a Hetzner server created for
the run ([cloud runs](architecture/testing.md#cloud-runs)). A diff run (`git diff master > mutants.diff`, then
`make mutants ARGS="--in-diff mutants.diff"`) takes minutes; a full run
took 46 minutes with 2 workers on a Hetzner `cx43` (2026-12-11), 2.3
hours with one worker before.

| When | Run |
|---|---|
| On request | What was asked: diff, one crate (`--file 'crates/<crate>/**'`) or full |
| `Last run: YYYY-MM-DD (<commit>)` under `## Mutation testing` in [testing](architecture/testing.md#mutation-testing) is 14 or more days old and a pure crate changed since that commit (`cargo xtask mutants-due`; the weekly `Mutation run due` workflow opens an issue), at the start of a session | Say a run of the changed crates is due; once approved, start the `Mutants` workflow with scope `changed` (or `make mutants ARGS="--changed-since last"` in the background), then set the line to the run's date and commit (a record-only edit needs no plan) |
| Before a tagged version (`make release`) | Full run of the crates changed since the last tag |
| A plan rewrites a large part of one of those crates or adds a module there | Diff run of that change, named in the plan's Tests |
| A toolchain or `cargo-mutants` bump | Full run, to check the numbers did not shift |
| Any other change | None |

- Missed mutants of a full run are reported; they go to follow-up
  changes, a phase per crate, several crates in one change when
  their fixes are small. Missed mutants of a diff run that a plan
  asked for get a test in the same change.
- An equivalent mutant (no behaviour can tell it apart) gets an
  `exclude_re` entry in `.cargo/mutants.toml` with a one-line reason.
  Timeouts count as caught.
- Long runs go in the background; never two runs at once, they share
  `mutants.out/`.

## Questioning decisions

Architecture, plans and research may be wrong: much of
[research/](research/) is unverified AI discussion. On an inconsistency
between docs, code that contradicts a doc, or a clearly better option,
stop and ask, naming the item, the evidence and the proposal. Never
silently follow it or silently change it. Raising is welcome at any
time; the fix needs approval and goes through a plan like any other
change.

## Dependencies

- The standard library and crates already in `[workspace.dependencies]`
  first. Add a crate only when they cannot do the job reasonably, and
  record why in [architecture/workspace.md](architecture/workspace.md)
  or the topic file that uses it, in the same change.
- Every dependency goes through `[workspace.dependencies]` with an
  explicit version; `cargo deny` (license, advisories, duplicates,
  bans) must pass.
- Adding, removing or bumping a dependency is a change with a plan.
- At the start of a session, when the `Last checked:` date in
  [workspace.md](architecture/workspace.md#dependency-check) is 7 or
  more days old: run `make deps-check`, report what it found and set
  the date to today. A date-only edit needs no plan. Vulnerable or
  yanked crates get their own change first; the rest of a report may
  go in one refresh change with a phase per incompatible upgrade.

## Git

Never commit or push unless explicitly asked to commit the current
changes. "yes", "go ahead" or approving a plan is not a request to
commit; ask first.

## Messages the software shows

Text Locus shows or logs (`locusctl` output and help, config and IPC
errors, log lines, bar and notification text) never refers to the
docs: no paths such as `docs/architecture/bar.md`, no step or change
numbers. It states the fact itself. Code comments may cite docs.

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
  bump: its level and why, and whether the version is tagged.
- **Files created / modified**.
- **Phases** (`## Phase A — …`), each small enough to review alone.
- **Tests**, **Definition of done** (including the version and changelog
  lines), **Open risks to watch during implementation**.
- **Deviations** table (planned, implemented, why).
- **Status** with measured actuals and an explicit deferral table
  (deferred, why, where it would go): nothing is dropped silently.

## Versioning

The workspace version lives once, in `[workspace.package] version` of the
root `Cargo.toml`; every crate inherits it. Every change raises it one
step from the current version by
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), whether or
not the version is tagged:

| Change | Before 1.0 (`0.y.z`) | From 1.0 (`x.y.z`) |
|---|---|---|
| Breaking: removed or changed config builder API, `locusctl` command or flag, IPC message, event log field, keybinding or default behaviour users rely on | minor (`0.y+1.0`) | major (`x+1.0.0`) |
| New feature, backwards compatible | patch (`0.y.z+1`) | minor (`x.y+1.0`) |
| Fix, refactor, dependency bump, tooling | patch (`0.y.z+1`) | patch (`x.y.z+1`) |

- One change, one version. The change adds its own section on top of
  `CHANGELOG.md`, `## [x.y.z] - YYYY-MM-DD`, with Added, Changed,
  Deprecated, Removed, Fixed or Security subsections; breaking entries
  start with **Breaking:**.
- Versions are tagged when the maintainer asks; the agent never drops
  the marker or runs `make release` on its own. Untagged versions end
  their heading with ` (untagged)`; dropping the marker tags one.
  `cargo xtask release-check` and `dist` refuse an untagged version.
- A tag is due when any untagged version since the last tagged one has:
  1. a **Breaking:** entry: configs pinned to the old tag must move
     deliberately;
  2. a `### Security` section, or a fix for a crash or data loss that
     users on the last tag hit;
  3. a wire format change: the IPC protocol or event log format version
     differs from the one the last tagged section states;
  4. a `config-template/` change that uses an API or option the last
     tag lacks, so a fresh config from the template does not build on
     that tag.

  `make ci` prints `tag due: <reason>` for rules 1, 2 (`### Security`)
  and 3, and passes. Crash and data-loss fixes and rule 4 are judged by
  hand: the agent states "tag due" and why in its report when a change
  hits one. A feature alone does not make a tag due.
- A tagged version moves every `tag = "vX.Y.Z"` and `--tag vX.Y.Z` in
  `config-template/` to its own tag and states `IPC protocol version N;
  event log format version M` in its section, in the same commit. Untagged versions leave
  `config-template/` on the last tagged version. Only tagged versions get
  a link at the bottom of `CHANGELOG.md`.
- Releases are local: after pushing a tagged version to `master`, run
  `make release` on that commit. On the host it checks that `HEAD` is
  `origin/master` (after `git fetch`); in the container `cargo xtask
  dist` refuses an untagged version, runs `release-check --tag vX.Y.Z`
  (clean tree, changelog, template tags, then `ci`) and writes the
  install tree, its tarball, checksum and release notes to
  `dist-bin/`; back on the host it creates and pushes `vX.Y.Z` and
  drafts the GitHub release with `gh`, which must be installed and
  logged in. A tag already at `HEAD` is kept and its release drafted
  again; a tag at another commit is refused, never moved.
- Wire formats version separately and bump only when their format breaks:
  `locus_ipc::PROTOCOL_VERSION` (`crates/locus-ipc/src/lib.rs`) and the
  event log `locus_wm::log::VERSION` (`crates/locus-wm/src/log.rs`). Either
  bump is a breaking change for the workspace version too; say so in the
  changelog section.
- Config-only changes skip the bump and the changelog, shipped defaults
  in `config-template/` included.
- Docs-only changes skip the bump and the changelog: ones that edit
  Markdown alone (`docs/`, `README.md`, `config-template/README.md`)
  and touch no code, config or doc comments in `crates/`.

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

- [research/](research/) is a frozen input; never edit it. Current
  truth lives in `architecture/`, `roadmap.md` and this file; update
  them in the same change that affects them.
- After moving or renaming a doc, check that every relative link to and
  from it still resolves.
