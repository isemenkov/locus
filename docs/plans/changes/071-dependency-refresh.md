# Change 071 Implementation Plan — Dependency refresh (2026-12)

Change request: upgrade dependencies. After
[change 070](070-serde-yanked.md) replaces the yanked `serde`, the
dependency check of 2026-12-25 leaves the compatible lockfile updates,
`resvg` 0.51, `libdisplay-info` 0.4, `smithay` 0.7.1 behind our exact pin,
Rust 1.101 and newer tool pins. All of them go in one change, a phase per
group, as in [change 050](050-dependency-refresh.md). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) (dependency rules, dev
builds), [bar.md](../../architecture/bar.md) (tray icons) and
[compositor.md](../../architecture/compositor.md) (udev backend).

## Scope recap

- **A. Compatible refresh**: `cargo update` (77 lock updates once 070 has
  landed), among them `zbus` 6.8.0, `jiff` 1.1.1, `rustix` 1.1.7, `tracing`
  0.1.45 and `clap` 4.6.10. Declared versions follow.
- **B. `smithay` `=0.7.0` → `=0.7.1`.**
- **C. `resvg` 0.50 → 0.51** (tray SVG icons).
- **D. `libdisplay-info` crate 0.3 → 0.4**, which has bindings for the 0.4
  library the image and hosts already use. The CI symbol check that guarded
  the mismatch goes away.
- **E. Toolchain and tools**: Rust 1.100.0 → 1.101.0, `cargo-nextest`
  0.9.154, `cargo-deny` 0.22.3, `cargo-binstall` v1.31.0, `hcloud` v1.72.1,
  the GitHub Actions runner v2.339.1.

Out of scope: `generic-array` 0.14.9 and `target-lexicon` 0.13.6, held back
by other crates' requirements.

## Sources of truth

- `make deps-check`, 2026-12-25.
- `smithay` 0.7.0 and 0.7.1 sources compared: the only code change is the
  copy of a client buffer into a hardware plane buffer
  (`backend/drm/compositor/mod.rs`). 0.7.0 indexes rows by the client's
  stride and panics when they do not fit; 0.7.1 copies the visible bytes and
  falls back when they do not fit.
- `resvg` CHANGELOG 0.51.0 (2026-12-07): `Tree::from_data` takes a third
  argument, `Resolvers`; filters are drawn by the new `filtra` crates;
  MSRV 1.89; still on `tiny-skia` 0.12.
- `libdisplay-info` 0.4.0 and its `-sys` crate: the default `auto` feature
  picks the bindings from the installed library's version.
- `zbus` CHANGELOG 6.6 to 6.8. Relevant here: a body of one structure is
  told apart from a body of its fields (6.6); a string a peer sends can no
  longer overflow the stack (6.6); a peer's malformed handshake no longer
  panics (6.7); `rustix` and `socket2` replaced by `libc` and the new
  `zocket` (6.7). The breaking entries of 6.8 are the hand-over API, which
  Locus does not use.
- `jiff` CHANGELOG 1.1.0 and 1.1.1: bug fixes in time zones and rounding.
- Rust 1.101.0 release notes (2026-12-24), compatibility section.
- A trial of phases A to D on a scratch copy, 2026-12-25 (result under
  Status).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Grouping | One change, five phases, each checked before the next | The rule for a report without vulnerable or yanked crates; one image rebuild and one mutation run |
| Order | After 070, before the login screen (069) | A failure is easier to place when the refresh and a new feature do not land together |
| `smithay` pin | Stays exact, at `=0.7.1` | The pin is deliberate: Smithay's API moves between releases |
| `resvg` 0.51 | Take it; pass `usvg::Resolvers::default()` in `icons.rs` | One call. The default has no fonts, which is what the bar's build has today |
| `libdisplay-info` 0.4 | Take it with its default features and delete `xtask/src/display_info.rs` with its `ci` step | The check existed because the 0.3 bindings did not match the 0.4 library. Matching bindings remove the hazard, so the guard has nothing left to catch |
| Rust 1.101.0 | Everywhere it is pinned, `rust-version = "1.101"` | Keeps toolchain, MSRV and image in step. It is one day old at planning time: if the image or a tool is not published for it yet, phase E waits and A to D land without it (deviation) |
| Mutation run | One full run after this change, instead of the `changed` run due today | A toolchain bump calls for a full run anyway, and it covers `locus-wm` and `locus-ipc`. Starts only after approval |
| Version | patch `0.7.7` → `0.7.8` (untagged) | Dependencies and tooling; no config, `locusctl`, IPC or event log change |
| Tag | Due after landing | `smithay` 0.7.1 fixes a crash a client can cause, and `zbus` two that a bus peer can cause. Tag only when the maintainer asks |

## Files created / modified

- `Cargo.toml`, `Cargo.lock`
- `crates/locus-bar/src/providers/dbus/icons.rs`
- `xtask/src/display_info.rs` (deleted), `xtask/src/main.rs`
- `rust-toolchain.toml`, `docker/dev/Dockerfile`, `ci/hetzner.sh`
- `docs/architecture/workspace.md` (dev builds, `rust-version` sample),
  `docs/architecture/testing.md` (the symbol check)
- `CHANGELOG.md`, `docs/roadmap.md`, this plan

## Phase A — Compatible refresh

Raise the declared versions that are behind, `cargo update`, compare the
lockfile with the report. Tests of `locus-bar`, `locus-polkit`,
`locus-secrets` (D-Bus) and `locus-config` (clock formats).

## Phase B — `smithay` 0.7.1

Move the pin. Tests of `locus-render` and `locus-compositor`.

## Phase C — `resvg` 0.51

Move the version and fix the call. The lockfile keeps one `tiny-skia`.
Tests of `locus-bar`.

## Phase D — `libdisplay-info` 0.4

Move the version, delete the check and its step, update the two
architecture files. Tests of `locus-compositor` with `udev`, and of
`xtask`. `locus` still links `libdisplay-info.so.4`.

## Phase E — Toolchain and tools

Check free space (`df -h /`). Move the pins, rebuild the image, remove the
replaced containers and images of this project. Fix new rustc and clippy
warnings.

## Tests

- No new tests. Test groups that do not depend on each other run in
  parallel within the container's limits.
- The end-to-end secrets test covers the `GetSecret` reply signature of
  change 065 under `zbus` 6.8.
- `cargo deny check` passes.
- By hand, by the maintainer, in a real session: tray icons, including an
  SVG one with a filter; the cursor over apps that draw their own; monitor
  names in `locusctl`; an app reading a stored secret.

## Definition of done

- The touched crates pass tests and clippy on Rust 1.101.0 in the rebuilt
  image; the full check is left to CI.
- `make deps-check` reports no advisories and only the two held crates.
- `Cargo.toml` at `0.7.8`; `CHANGELOG.md` `## [0.7.8] - <date> (untagged)`:
  Changed for the refresh and the Rust version, Fixed for the cursor crash,
  Security for the two `zbus` fixes.
- "Tag due" in the report. Roadmap row and status filled; the incremental
  cache cleared.

## Open risks to watch during implementation

- **D-Bus bodies.** `zbus` 6.6 is stricter about `(su)` against `su`. A tray
  app or keyring client that sends the wrong one may now be refused.
- **SVG filters** go through a new renderer. Icons with shadows may look
  slightly different.
- **Two versions of `skrifa` and `read-fonts`** stay in the lockfile:
  `cosmic-text` 0.19 needs the older ones. `cargo deny` only warns.
- **New clippy lints** in 1.101. Fixes only, no behaviour change.
- **The runner and `hcloud` pins** are used only by the cloud workflows and
  are first exercised by the mutation run.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Phase E with A to D | Not done; every pin of the phase stays, Rust 1.100.0 included | `rust:1.101.0-trixie` is not on Docker Hub (404 on 2026-12-25). The plan's own fallback |
| B, C and D each checked before the next | B, C and D built and tested in one run, after A | `libdisplay-info-sys` 0.3.0 refuses to build against the image's 0.4.0 library, so the `udev` tests of B cannot build before D |
| Changelog: Changed, Fixed, Security | Also Removed (the symbol check) and a second Fixed entry (clean builds) | An isolated build of `libdisplay-info-sys` 0.3.0 with the 0.7.7 lockfile fails the same way: 0.7.7 does not build `udev` from a clean target dir. Change 068 recorded that it did |

## Status

Phases A to D implemented 2026-12-25 (0.7.8, untagged; tag due); phase E
waits for the Rust 1.101.0 image. In the dev container, on Rust 1.100.0:

- Phase A: 388 tests of `locus-bar`, `locus-polkit`, `locus-secrets` and
  `locus-config` pass.
- Phases B to D: 647 tests of `locus-render`, `locus-compositor` (with
  `udev`), `locus-bar` and `xtask` pass. `locus` links
  `libdisplay-info.so.4`; the lockfile has one `tiny-skia` (0.12.0).
- Clippy is clean for these crates and `locus`, all targets and features.
- `cargo deny check` passes. `make deps-check`: no advisories, 0 lock
  updates, 2 held (`generic-array`, `target-lexicon`), 10 newer pins, all
  phase E.

The full check is left to CI. The checks by hand in a real session are
pending, by the maintainer.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Phase E: Rust 1.101 and the tool pins | No `rust:1.101.0-trixie` image yet | This change, once the image is published |
| The full mutation run | It was planned for the toolchain bump | After phase E, on approval |
| `generic-array`, `target-lexicon` | Held by other crates | When those crates move |
| `deps-check` lists `toml` 1.2.2 → 1.2.3 as incompatible | It is a patch release; a fault in the report, not in the dependency | A small `xtask` fix |
