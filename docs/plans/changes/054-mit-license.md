# Change 054 Implementation Plan — MIT license only

Change request: the maintainer relicenses Locus from `MIT OR
Apache-2.0` to MIT alone. Locus is mostly an end-user program; the
Apache-2.0 option (patent grant) buys little for it, and one license is
simpler to state and ship. The maintainer is the only author (every
commit in the history), so no other consent is needed.

Listed in [roadmap.md](../../roadmap.md#change-requests).

## Scope recap

- Workspace `license = "MIT"`; every crate inherits it.
- One license file, `LICENSE` (the MIT text, unchanged), replacing
  `LICENSE-MIT` and `LICENSE-APACHE`.
- `cargo xtask install` ships `share/licenses/locus/LICENSE`.
- README and `workspace.md` state MIT.

Out of scope:

- Earlier versions: they were released as `MIT OR Apache-2.0` and stay
  so; this applies from 0.6.7 on.
- `deny.toml`: the allowlist is about dependencies, which stay
  MIT/Apache-2.0/BSD/…; Apache-2.0 dependencies are fine under an MIT
  project. Unchanged.
- `docs/research/` and landed plans mentioning the dual license: frozen
  records.

## Sources of truth

- Root `Cargo.toml` `[workspace.package] license`.
- `xtask/src/install.rs` (install items and its tree test).
- `README.md` `## License`, `docs/architecture/workspace.md` layout.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| License | `MIT` | Maintainer's choice |
| File name | `LICENSE` (renamed from `LICENSE-MIT`, text unchanged) | The usual name for a single license; GitHub and packagers detect it |
| Installed path | `share/licenses/locus/LICENSE` | Arch convention, follows the file name |
| Earlier versions | Stay `MIT OR Apache-2.0`; the changelog says from which version MIT alone applies | A released license cannot be withdrawn |
| Version bump | Patch, `0.6.6` → `0.6.7`, untagged | Not in the breaking list (no config API, `locusctl`, IPC, event log or keybinding change); `### Changed` entry |

## Files created / modified

- `LICENSE` (renamed from `LICENSE-MIT`); `LICENSE-APACHE` removed.
- `Cargo.toml`: `license = "MIT"`, version `0.6.7`.
- `xtask/src/install.rs`: one license item; tree test expects
  `644 usr/share/licenses/locus/LICENSE`.
- `README.md`, `docs/architecture/workspace.md`, `docs/roadmap.md`,
  `CHANGELOG.md`.

## Phase A — Relicense

All of the above in one step.

## Tests

- `xtask` install tree test updated as above.
- `make ci` (`cargo deny` checks the workspace license field too).

## Definition of done

- [x] Phase A implemented; `make ci` green.
- [x] Root `Cargo.toml` version `0.6.7`; `CHANGELOG.md` has
  `## [0.6.7] - YYYY-MM-DD (untagged)` with a `### Changed` entry:
  Locus is MIT-licensed from this version; earlier versions stay
  `MIT OR Apache-2.0`.
- [x] README, `workspace.md` and the roadmap row updated.
- [x] Incremental cache cleared.

## Open risks to watch during implementation

- A packaging script outside the repository that copies
  `LICENSE-APACHE` or `LICENSE-MIT` breaks; none is in the repository.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Done. Relicensed to MIT as `0.6.7` (untagged); `make ci` green.

| Deferred | Why | Where it would go |
|---|---|---|
