# Change 050 Implementation Plan — Dependency refresh (2026-11)

Change request: upgrade dependencies. The dependency check of
2026-11-24 reports no advisories, 49 semver-compatible lockfile updates,
two incompatible workspace dependencies (`jiff` 1.0, `resvg` 0.50) and
newer pins for the Rust toolchain and the dev image tools. Bring all of
them current in one change, a phase per group, except the pins that
cannot move (below). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) (dependency rules,
dependency check) and [bar.md](../../architecture/bar.md) (clock, tray
icons).

## Scope recap

- **A. Compatible refresh**: `cargo update` (49 lock updates, among them
  `zbus` 6.5.0, `toml` 1.2.2, `clap` 4.6.9, `jiff` 0.2.46 on the way to
  B). Raise the declared versions in `[workspace.dependencies]` that are
  behind: `anyhow` 1.0.105, `regex` 1.13.2, `globset` 0.4.22, `zbus`
  6.5.0, `zruntime` 0.2.4, `clap` 4.6.9.
- **B. `resvg` 0.49 → 0.50** (tray SVG icons in `locus-bar`).
- **C. `jiff` 0.2 → 1.0** (bar clock, clock format validation in
  `locus-config`).
- **D. Toolchain and dev image**: Rust 1.99.1 → 1.100.0
  (`rust-toolchain.toml`, `rust-version`, the three `rust:` base images
  in `docker/dev/Dockerfile`), `cargo-nextest` 0.9.152, `cargo-deny`
  0.22.1, `cargo-binstall` v1.28.0.
- **E. Rule text**: the dependency rule in `docs/process.md` and
  `workspace.md` ("each update the report suggests is its own change")
  is amended to allow a grouped refresh (decision below).
- Out of scope:
  - `libdisplay-info` C library 0.3.0 → 0.4.0 in the dev image: the
    image builds 0.3 to match the soname hosts ship (Arch:
    `libdisplay-info 0.3.0-1`) and the `libdisplay-info` 0.3.0 Rust
    binding, which is current. Moves when hosts and the binding do.
  - Held lock entries `generic-array` 0.14.9, `target-lexicon` 0.13.6:
    kept back by requirements of other crates, not by this workspace.
  - `rustc-demangle`, `smithay` and the rest already current.

## Sources of truth

- `make deps-check` output, 2026-11-24.
- crates.io `cargo info`: `jiff` 1.0.3 MSRV 1.85, `resvg` 0.50.0 MSRV
  1.85, `zbus` 6.5.0 MSRV 1.89, `toml` 1.2.2 MSRV 1.85; all within 1.99.
- Changelogs read for this plan:
  - `jiff` CHANGELOG (1.0.0, 2026-11-15): `Zoned` renamed
    `ZonedDateTime`, `to_zoned` → `to_zoned_datetime`, `ToSpan` sealed,
    a few fallible conversions; features `std`, `tz-system`,
    `tzdb-zoneinfo` unchanged. strftime pass-through behaviour has been
    in place since 0.2.34 (we are on 0.2.38).
  - `resvg` CHANGELOG (0.50.0): bbox methods return `Option`,
    `layout::Span` decoration fields boxed, `Options::max_depth` added,
    `currentColor` inherits the parent's `color` (was black), recursive
    references rejected.
  - `zbus` releases 6.2–6.5: received bodies validated (6.2), calls
    fail once the reader has ended (6.3), D-Bus errors from other
    domains keep their own name (6.5). `jiff` and `zoter` are optional
    features Locus does not enable.
  - `cargo-deny` CHANGELOG 0.21–0.22: `advisories.unmaintained` defaults
    to `workspace` scope, withdrawn ignored advisories warn
    `advisory-withdrawn`, `git-fetch-with-cli` deprecated.
  - Rust 1.100.0 announcement: never-type fallback change for editions
    before 2024 (the workspace is 2024), Cargo warns on unused
    dependencies, build-dir layout change.
- Users: `crates/locus-bar/src/{model.rs,providers/clock.rs,
  widgets/clock.rs}`, `crates/locus-bar/tests/{clock.rs,common/mod.rs}`,
  `crates/locus-config/src/validate.rs` (`jiff`);
  `crates/locus-bar/src/providers/dbus/icons.rs` (`resvg`, `usvg`,
  `tiny_skia`); `crates/locus-bar/src/providers/dbus/` (`zbus`).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Grouping | One change, phases A–D, each phase built and tested before the next | Nothing is vulnerable or yanked; every item is small; one CI run, one image rebuild and one mutation run instead of five of each. A phase that turns out large is split off into its own change (deviation) |
| Rule text | Amend `process.md` and `workspace.md`: "Vulnerable or yanked crates get their own change first; the rest of a report may go in one refresh change with a phase per incompatible upgrade" | The current text forbids this grouping; this is the maintainer's call (asked 2026-11-24, answer: "make the best") |
| `jiff` 1.0 | Take it; rename `Zoned` → `ZonedDateTime` and `to_zoned` → `to_zoned_datetime` at the users | `jiff` types are not in the `locus-config` builder API (only strftime strings are), so the rename is internal |
| `resvg` 0.50 | Take it; adapt `icons.rs` only if it calls changed APIs | `currentColor` inheriting is a fix for symbolic tray icons, not a regression |
| `tiny-skia` | Stays 0.12.0; the lockfile must keep one `tiny-skia` | `resvg` re-exports it into `icons.rs`; a second version would fail `cargo deny` duplicates and mismatch types |
| Toolchain | 1.100.0 everywhere it is pinned, `rust-version = "1.100"` | Keeps toolchain, MSRV and image in step (deps-check mismatch rule) |
| `cargo-deny` 0.22 | Take it; `deny.toml` unchanged unless the new `unmaintained` default or `advisory-withdrawn` needs it | Our two ignores are unmaintained crates reached through dependencies; `workspace` scope may make them unneeded, in which case they are removed (deviation) |
| `libdisplay-info` 0.4 | Not taken | Soname mismatch with hosts; see out of scope |
| Version | patch `0.6.2` → `0.6.3` (untagged) | Dependency bump and tooling; no config API, `locusctl`, IPC or event log change |
| Tag | Not due from this change | No security, crash or wire-format fix; MSRV raise matters only to building from source, which uses the pinned toolchain |

## Files created / modified

- `Cargo.toml` (declared versions, `rust-version`), `Cargo.lock`
- `rust-toolchain.toml`, `docker/dev/Dockerfile`
- `crates/locus-bar/src/model.rs`, `src/providers/clock.rs`,
  `src/widgets/clock.rs`, `tests/clock.rs`, `tests/common/mod.rs`
  (`jiff` rename)
- `crates/locus-config/src/validate.rs` (`jiff` rename)
- `crates/locus-bar/src/providers/dbus/icons.rs` (only if `resvg` 0.50
  needs it)
- `deny.toml` (only if `cargo-deny` 0.22 needs it)
- `docs/process.md`, `docs/architecture/workspace.md` (rule text,
  `rust-version` sample)
- `CHANGELOG.md`, `docs/roadmap.md`, this plan

## Phase A — Compatible refresh

Raise the six declared versions; `cargo update` in the dev container;
`git diff Cargo.lock` matches the report's 49 entries. `make test`.
Watch the bar's D-Bus tests (zbus 6.2 body checks, 6.3 reader-ended
behaviour, the 2 s stop bound).

## Phase B — `resvg` 0.50

Set `resvg = "0.50.0"`; `cargo update -p resvg`; check one `tiny-skia`
and one `usvg` in the lock; fix `icons.rs` against compiler errors.
`make test` (bar icon tests).

## Phase C — `jiff` 1.0

Set `jiff = "1.0.3"`; rename at the users; `make test` (clock widget,
`until_next`, clock format validation, `locus-config` diagnostics
snapshots must not change).

## Phase D — Toolchain and dev image

Bump `rust-toolchain.toml`, `rust-version`, the `rust:` base images,
`cargo-binstall`, `cargo-nextest`, `cargo-deny`. Check `df -h /` first
(the image rebuild needs room; under 10 GiB clear the incremental cache,
then old images per CLAUDE.md). Rebuild the image, remove the old
containers and replaced images. Fix new rustc or clippy warnings; check
Cargo's new unused-dependency warnings and drop any it finds.

## Phase E — Verify and record

`make ci`. `make deps-check`: only the out-of-scope items left. Rule
text, changelog, roadmap row, status.

## Tests

- No new tests: each phase is covered by existing ones (bar D-Bus
  thread tests, tray icon tests, clock tests, `locus-config` validation
  and snapshot tests).
- `cargo deny check` passes with one version of `tiny-skia`, `jiff`,
  `zbus`.
- After landing: a full mutation run is due (toolchain bump, and 24
  days since the last run); it starts only after the maintainer
  approves.

## Definition of done

- `make ci` green on Rust 1.100.0 in the rebuilt image.
- `make deps-check`: no advisories; only `libdisplay-info` 0.4,
  `generic-array` and `target-lexicon` left.
- `Cargo.toml` at `0.6.3`; `CHANGELOG.md` `## [0.6.3] - <date>
  (untagged)` with `### Changed`: dependencies refreshed (`zbus` 6.5,
  `jiff` 1.0, `resvg` 0.50), Rust 1.100 required to build; tray SVG
  icons using `currentColor` take the icon's colour instead of black.
- `process.md` and `workspace.md` rule text amended.
- Roadmap row 050 `done`; status filled; incremental cache cleared.

## Open risks to watch during implementation

- **Stricter zbus message checks** (6.2) could reject a tray app's
  malformed messages that 6.2-before accepted; the bar would lose that
  item. Watch logs in the live check.
- **zbus reader-ended behaviour** (6.3) changes how the D-Bus thread
  sees a dropped connection; the stop-time tests are the check.
- **`resvg` pulling another `tiny-skia`**: if 0.50 needs a newer one,
  the workspace `tiny-skia` moves with it (another declared bump,
  recorded as a deviation).
- **Disk**: 6.4 GiB free at planning time, under the 10 GiB floor for
  `make ci`; phase D adds an image. Cleanup first; if still short, stop
  and tell the maintainer.
- **`jiff` 1.0 renames beyond the changelog** (e.g. `DateTime::to_zoned`):
  the compiler finds them; formatting output must stay identical.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Disk cleanup: incremental cache, then old images | Also `docker builder prune -af` (6.8 GB of unused build cache, all projects; no images, containers or volumes) before phase A, and `target/debug` emptied before the phase D image rebuild | The incremental cache was already empty and 6.4 GiB stayed free; phases A–C took it down to 3.5 GiB. The maintainer approved the prune; the 1.99 artifacts were stale under 1.100 anyway |
| Fix new rustc or clippy warnings | Clippy 1.100's `map_unwrap_or` now covers `map(..).unwrap_or_default()`: 17 call sites in `locus-bar`, `locus-compositor`, `locus-config`, `locus-polkit` move to `map_or_default`; `double_must_use` drops `#[must_use]` from `locus::run` (`ExitCode` is already `must_use`) | New lints in the toolchain bump; no behaviour change |
| Drop unused dependencies Cargo finds | `anyhow` removed from `locus-bar` | Cargo 1.100's `unused_dependencies` warning |
| `deny.toml` unchanged unless needed | Both advisory ignores (`RUSTSEC-2026-0196` cgmath, `RUSTSEC-2026-0192` ttf-parser) removed; `workspace.md` advisories text updated | cargo-deny 0.22's `workspace` scope for unmaintained crates no longer reports them, and the stale ignores warned `advisory-not-detected` |
| `rust-version` sample in `workspace.md` | Updated; `config-template/README.md` "Rust 1.99" left as is | The template README describes the pinned tag v0.6.1, which builds with 1.99; it moves with the next tag |

## Status

done 2026-11-24. `make ci` green on Rust 1.100.0 in the rebuilt image
(1195 tests, no warnings, `cargo deny` ok). `make deps-check`: no
advisories, 0 lock updates, 2 held (`generic-array`, `target-lexicon`),
1 newer pin (`libdisplay-info` 0.4.0). `0.6.3` (untagged); tag not due.
A full mutation run is due (toolchain bump, last run 2026-10-31) and
waits for the maintainer's approval.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| `libdisplay-info` C library 0.4.0 in the dev image | Hosts and the Rust binding are on 0.3 | A change when Arch ships 0.4 and the binding supports it |
