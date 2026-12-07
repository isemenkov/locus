# Change 062 Implementation Plan — serde_json advisories, yanked pin-project-lite

Change request: the dependency check of 2026-12-07 (`make deps-check`)
reports `serde_json 1.0.154` vulnerable (RUSTSEC-2026-0649,
"Deserializing RawValue from Map skips JSON validation";
RUSTSEC-2026-0650, "Parsing Value from untrusted input can overflow
stack") and `pin-project-lite 0.2.18` yanked. `cargo deny` fails on
both, so the `CI` workflow fails. Vulnerable and yanked crates get their
own change before other work (change 061 waits for this one). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) (dependency rules).

## Scope recap

- `[workspace.dependencies] serde_json` to the first release that fixes
  both advisories, at most the newest (1.0.157), and its lockfile entry.
- `pin-project-lite` to the newest 0.2 release (0.2.19) in the lockfile
  only (`cargo update -p pin-project-lite`); it is a transitive
  dependency with no workspace entry.
- Nothing else in the lockfile moves.

Out of scope:

- The other 30 lock updates, the held crates, the `toml` incompatible
  release and the newer pins outside Cargo the same report lists; they
  go to a later refresh change.

## Sources of truth

- The 2026-12-07 `make deps-check` report.
- RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (patched versions, affected
  APIs), read from the advisory database `cargo deny` fetches.
- crates.io index for `serde_json` (MSRV of the target release) and
  `pin-project-lite` (why 0.2.18 was yanked).
- Workspace users of `serde_json`: hand-offs, IPC (`locus-ipc`
  `JsonLines`), config wire format, xtask reports.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| One change for both | Yes | Both make `cargo deny` fail today; neither changes code. Two plans would add a version with no step between them |
| serde_json target | The newest, 1.0.157, unless an advisory names a patched release that breaks the workspace | Patch releases of the same minor; the newest carries both fixes |
| pin-project-lite | `cargo update -p pin-project-lite` to 0.2.19 | Yanked, transitive only |
| Code | None expected | Same API; a needed change is recorded as a deviation |
| Changelog section | `### Security` | A stack overflow on untrusted input reaches the IPC server, which parses client lines with `serde_json` |
| Version | patch `0.6.13` → `0.6.14` (untagged) | Dependency bump |
| Tag | Due after landing (a security fix); tag only when the maintainer asks | Tag rules |

## Files created / modified

- `Cargo.toml` (workspace dependency, version), `Cargo.lock`
- `CHANGELOG.md`, `docs/roadmap.md`, this plan

## Phase A — Bump

Read both advisories (patched range, affected functions) and the
`pin-project-lite` yank reason. Set `serde_json` in
`[workspace.dependencies]`; `cargo update -p serde_json -p
pin-project-lite` in the dev container; check `git diff Cargo.lock`
moves only these two crates and the workspace's own versions.

## Phase B — Verify and record

In the container: `cargo deny check`, `cargo test -p locus-ipc -p
locus-config`, `cargo clippy -p locus-ipc`. The full check is left to
CI. Changelog, roadmap row, status.

## Tests

- No new tests: the IPC codec, config wire format and hand-off tests
  cover `serde_json` use.
- `cargo deny check` passes.

## Definition of done

- `cargo deny check` passes in the container; narrow tests above pass;
  full check left to CI.
- `Cargo.toml` at `0.6.14`; `CHANGELOG.md` `## [0.6.14] - <date>
  (untagged)` with `### Security`: `serde_json` at the fixed release,
  the yanked `pin-project-lite` replaced.
- Tag due noted in the report.
- Roadmap row 062 `done`; status filled.

## Open risks to watch during implementation

- **MSRV.** A `serde_json` release past the workspace's `rust-version`
  (1.100) cannot be taken; then the newest release within it that fixes
  both advisories, recorded as a deviation.
- **Behaviour change.** RUSTSEC-2026-0650's fix may add a recursion
  limit where none was; the IPC and config tests are the check.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Read the `pin-project-lite` yank reason | Not read | The crates.io index and `cargo info` give no reason for a yanked release; 0.2.19 is the newest 0.2 and `cargo deny` accepts it |

## Status

done, 2026-12-07, version 0.6.14 (untagged; tag due: security fix).
`serde_json` 1.0.157 (rust-version 1.71) and `pin-project-lite` 0.2.19;
`Cargo.lock` moved only these two and the workspace's own versions. In
the container `cargo deny check` passes, `cargo test -p locus-ipc -p
locus-config` passes, `cargo clippy -p locus-ipc` is clean; no code
changed. The full check is left to CI.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Other updates from the 2026-12-07 report | Not vulnerable or yanked | A dependency refresh change |
