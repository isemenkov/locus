# Change 018 Implementation Plan — Faster, smaller dev builds

Change request: `make ci` takes long and filled the disk twice during
change 017 (`No space left on device`, the `target` volume at 29.7 GB).
Cut build time and target size without changing what CI checks.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) and
[testing.md](../../architecture/testing.md).

## Scope recap

- **Template check shares the workspace target dir.** `xtask
  template` builds `config-template/` with `CARGO_TARGET_DIR=<checkout>/target/template`,
  a second target dir: every dependency (smithay, cosmic-text, zbus,
  …) compiles a second time on each cold build, on the host disk.
  It uses the workspace's target dir instead.
- **Less debug info in the dev profile.** Dependencies build without
  debug info; workspace crates keep line tables, so backtraces still
  name files and lines.
- **Stale artifacts are swept on a toolchain change.** A new Rust
  version leaves the old one's artifacts in the `target` volume next to
  the new ones (the 017 failure). `xtask` records the `rustc -vV`
  release it built with and empties the target dir when it changes.
  `make clean-target` empties it on demand.
- **Measured before and after**: cold and warm `make ci` wall time and
  `target` size, recorded in Status.

Out of scope:

- Release profile (`make stage`, release CI job): unchanged.
- `sccache`, another linker: Rust 1.99 already links with `rust-lld`
  on x86_64 Linux, and the target volume is the cache.
- GitHub Actions caching: CI there builds from a fresh runner; a cache
  action is its own change if wanted.
- Fewer CI steps: every clippy, test and template run stays.

## Sources of truth

- Cargo book: profiles (`debug`, `[profile.dev.package."*"]`),
  `CARGO_TARGET_DIR`, build cache sharing between workspaces
  (artifacts keyed by package, version, features, profile and
  toolchain).
- `xtask/src/template.rs` (`test`: target dir), `xtask/src/main.rs`
  (`ci`, `lint`, `test`), `Makefile`, `docker/dev/Dockerfile`
  (`CARGO_TARGET_DIR=/home/dev/target`), `docker-compose.yml`
  (`target` volume).
- Change 017 session: `debug/deps` 24 GB, `debug/incremental` 4.8 GB
  after a 1.99.0 → 1.99.1 bump.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Template target dir | Unset `CARGO_TARGET_DIR` override; the template builds into the inherited one (`/home/dev/target` in the container) | Its `Cargo.lock` is the workspace's copy and its `locus` a path dependency, so most dependency artifacts match and are reused; Cargo keys the rest apart, so sharing is safe. Builds run one after another, so the target-dir lock costs nothing. |
| Dependency debug info | `[profile.dev.package."*"] debug = false` | Largest share of `debug/deps` size and link time; stepping into a dependency is rare and can be turned back on per package locally. |
| Workspace crate debug info | `[profile.dev] debug = "line-tables-only"` | Backtraces and panics keep file:line; full variable info is rarely used here. Measured: if the saving over full `debug` is small, keep full and record it. |
| Test profile | Inherits `dev` (Cargo default) | One set of artifacts for build, clippy deps and tests. |
| Toolchain sweep | `xtask` writes `<target>/.locus-toolchain` (the `release:` line of `rustc -vV`); at the start of `ci`, `lint` and `test`, a different or missing stamp with a non-empty target dir empties it first, printing that it did | Automatic: the next toolchain bump cannot fill the disk; a plain `cargo build` skips it, which is fine since `make build` follows a `make test` or `ci` in practice. No new tool (`cargo-sweep`) for a one-line check. |
| On-demand cleanup | `make clean-target`: empties the `target` volume and `<checkout>/target` | `make clean` also drops the registry and git volumes (`down --volumes`); this keeps downloads. |
| Incremental | Unchanged | Helps the edit–test loop; its 4.8 GB is swept with the rest on a toolchain change. |
| New dependencies | None | std and `anyhow`. |
| Version | Patch `0.5.4`, untagged (next free patch) | Tooling: no config API, CLI, IPC or behaviour change. |

## Files created / modified

- `Cargo.toml`: `[profile.dev]`, `[profile.dev.package."*"]`, version.
- `xtask/src/template.rs`: no `CARGO_TARGET_DIR` override.
- `xtask/src/main.rs`: toolchain stamp check before `ci`, `lint`,
  `test`.
- `Makefile`: `clean-target`.
- `docs/architecture/workspace.md` (dev profile, sweep, `clean-target`),
  `docs/architecture/testing.md` (template check target dir),
  `docs/roadmap.md`, `CHANGELOG.md`.

## Phase A — Baseline

Empty target; time cold `make ci`, then warm `make ci` with no change;
record both and `du -sh` of the target dir and `<checkout>/target`.

## Phase B — Profile and template

Profile settings; template on the shared target dir. Cold and warm
`make ci` timed again, sizes recorded.

## Phase C — Toolchain sweep and `clean-target`

Stamp check in xtask with unit tests; `make clean-target`. Checked by
hand: change the stamp, run `make lint`, see the sweep message and an
empty-then-rebuilt target.

## Phase D — Docs

`workspace.md`, `testing.md`, changelog, roadmap, Status with the
numbers.

## Tests

- Unit tests (xtask): stamp missing → sweep; stamp equal → no sweep;
  stamp different → sweep and new stamp written; empty target dir →
  no sweep message, stamp written.
- `make ci` green before and after, same test count.
- Template check still builds against this checkout (it fails today
  when `crates/locus` breaks the template; break a builder name
  locally and see it fail, then revert).

## Definition of done

- `make ci` green; cold and warm times and target sizes before and
  after in Status.
- `Cargo.toml` at `0.5.4`; `CHANGELOG.md` `## [0.5.4] - <date>
  (untagged)` `### Changed` (dev profile debug info, shared template
  target, toolchain sweep, `make clean-target`).
- Docs updated; roadmap row `done`.

## Open risks to watch during implementation

- Feature unification differs between the template and the workspace
  (different root package): some dependencies rebuild anyway. Measured
  in Phase B; still no second full build.
- `line-tables-only` and snapshot or panic-message tests: none read
  debug info today; a failing test shows it.
- Sweep on a shared target dir while another container builds: `make`
  runs one container at a time here; the sweep only runs at the start
  of an xtask command.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Dev profile in `Cargo.toml` | In `.cargo/config.toml` | The template copy is its own workspace root, so `Cargo.toml` profiles do not reach it; with different profiles its dependency artifacts would not match the workspace's. Cargo reads `.cargo/config.toml` from the working directory, which `xtask` sets to the workspace root for both. |
| `debug = "line-tables-only"` measured against full `debug` for workspace crates | Not measured separately; kept | Both settings went in together; the combined saving is below. |
| Sweep checked at the start of `ci`, `lint`, `test` | Once in `main` before those three commands | `ci` calls `lint` and `test`; one check per run. |
| Sweep message | `Emptying <dir>: it holds artifacts of Rust <old> (or an unknown Rust), this build uses Rust <new>` | Says why the dir is emptied. |

## Status

Done. `make ci` green, 930 tests (925 before plus the five sweep
tests). Measured with `make ci` on this machine, cold meaning an
empty `target` volume and no `<checkout>/target`:

| | Before | After |
|---|---|---|
| Cold `make ci` | 1001 s | 375 s |
| Warm `make ci`, no change | 43 s | 42 s |
| `target` volume after cold run | 21.5 GB (`debug/deps` 18.3 GB, `incremental` 2.9 GB) | 7.5 GB (`debug/deps` 5.5 GB, `incremental` 1.9 GB) |
| `<checkout>/target` (template) | 2.1 GB | none |
| Crates compiled by the template check | 165 | 63 |

The template still compiles the `locus` crates and dependencies whose
features unify differently in its workspace. On a fresh volume the
first run has no stamp, so the sweep empties what `cargo xtask` just
built for itself (once). Checked by hand: a stamp set to `1.99.0`
made `make lint` print the sweep line and rebuild from 1.1 GB; a
misspelled builder in `config-template/src/main.rs` failed `cargo
xtask template` (`E0599`), then reverted.

| Deferred | Why | Where it would go |
|---|---|---|
