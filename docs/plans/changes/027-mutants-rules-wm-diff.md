# Change 027 Implementation Plan — Missed mutants in rules and wm's log diff

Change request: fix the 5 mutants the second full mutation run of
2026-10-31 (cargo-mutants 27.1.0, 1440 mutants, `0.5.13`) left missed:
1 in `locus-rules`, 4 in `locus-wm`'s `diff_lines`. Each one gets a test
that catches it, or, when no behaviour can tell it apart, a rewrite that
removes the equivalent mutant or an `exclude_re` entry with its reason.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing). This run is
also the pending check run of changes 020 and 023.

## Scope recap

- `locus-rules` (1): `crates/locus-rules/src/set.rs:201:37`,
  `<impl Iterator for Ascending<A, B>>::next`, the guard `b < a` as
  `b <= a`. `Ascending` came with change 022.
- `locus-wm` (4), `crates/locus-wm/src/log.rs` `diff_lines`, each an
  index `+ 1` as `* 1`:
  - `531:23`: `lcs[i + 1][j + 1]` as `lcs[i][j + 1]` on a match.
  - `531:30`: `lcs[i + 1][j + 1]` as `lcs[i + 1][j]` on a match.
  - `533:23`: `lcs[i + 1][j]` as `lcs[i][j]` on a mismatch.
  - `544:45`: the backtrack test `lcs[i + 1][j] >= lcs[i][j + 1]` as
    `lcs[i + 1][j] >= lcs[i][j]`.
- Status rows of changes 020 and 023 from this run's counts.
- After the fixes, a run of the two crates
  (`--file 'crates/locus-{rules,wm}/**'`) shows no missed mutant.

Out of scope:

- `locus-bar`, `locus-wallpaper` and the other non-pure crates:
  `cargo xtask mutants` does not test them.
- Behaviour changes: every fix is a test, an exclusion or a rewrite that
  gives the same output for every input.

## Sources of truth

- `mutants.out/missed.txt` of the run; line numbers as of `0.5.13`.
- Per-crate counts of the run (caught / unviable / missed): core
  37/20/0, layout 148/27/0, rules 76/22/1, anim 149/27/0, wm 357/73/4,
  ipc 86/25/0, config 313/75/0; no timeouts.
- A brute-force check outside the tree (Python copy of `diff_lines`, all
  pairs of texts up to 5 lines over `a`, `b`, `c`): for each of the first
  three mutants it found an input whose diff differs; for `544:45` none.
- Existing test to extend: `diff_lines_is_minimal` in
  `crates/locus-wm/src/log.rs`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| `531:23`, `531:30`, `533:23` | Three cases in `diff_lines_is_minimal`: `[a,a]`→`[b,a,a]` is `+b  a  a`; `[a,a]`→`[b,a]` is `-a +b  a`; `[a,b,a]`→`[c,a]` is `-a -b +c  a` | Real gaps: each mutant gives another diff for these (`-a +b  a +a`, `+b  a -a`, `+c  a -b -a`). |
| `544:45` | Rewrite the backtrack test as `lcs[i + 1][j] == lcs[i][j]` (removing `old[i]` keeps the LCS length) | On a mismatch `lcs[i][j]` is the max of `lcs[i + 1][j]` and `lcs[i][j + 1]`, so both forms choose alike; the mutant is equivalent. An `exclude_re` cannot name it: all four mutants share the name `replace + with * in diff_lines`, and an exclude would hide the three real ones. The rewrite's own index mutant (`lcs[i][j] == lcs[i][j]`, always remove) is caught by the existing `[a,b,c,x]`→`[x,a,b,c]` case. |
| `544:45` fallback | If the rewrite's mutants turn out missed, keep the old form and exclude by file and line if cargo-mutants matches the line; otherwise ask | Line excludes drift; only as a last resort. |
| `Ascending::next` `<` as `<=` | `exclude_re` `replace < with <= in <impl Iterator for Ascending<A, B>>::next`, reason: on equal heads both sides yield the same `u32` and the other stays for the next call | Equivalent; the name is unique. |
| Changes 020 and 023 | 020: `done`, its three crates show 0 missed. 023: `done` for ipc and layout; its rules and wm checks close with this change | Status-only edits of landed plans. |
| Version | Patch, untagged, `0.5.14`; template stays on `v0.5.13` | Tests and an output-preserving rewrite: no API, CLI, IPC or behaviour change. |

## Files created / modified

- `crates/locus-wm/src/log.rs` (backtrack test, unit test cases).
- `.cargo/mutants.toml` (the `Ascending` exclude, with reason).
- `docs/plans/changes/020-mutants-anim-config-core.md`,
  `docs/plans/changes/023-mutants-ipc-layout-rules-wm.md` (status).
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`.

## Phase A — locus-rules

`Ascending` exclude. Check: `make mutants ARGS="--file
'crates/locus-rules/**'"` shows 0 missed.

## Phase B — locus-wm

Three test cases, backtrack rewrite. Check: `make mutants ARGS="--file
'crates/locus-wm/src/log.rs'"` shows 0 missed, then the whole crate.

## Tests

- Each new case fails with its mutant applied (the run shows it
  `CAUGHT`).
- `diff_lines_is_minimal` passes unchanged after the rewrite.
- `make ci` green.

## Definition of done

- Runs of `locus-rules` and `locus-wm` show 0 missed; counts in Status.
- `make ci` green.
- `Cargo.toml` at `0.5.14`; `CHANGELOG.md` `## [0.5.14] - <date>
  (untagged)` with `### Changed` (tests for the event log diff's
  minimal-edit cases that mutation testing found untested).
- Roadmap rows of 020, 023 and 027 updated.

## Open risks to watch during implementation

- The rewrite may change a diff in a case the brute force did not reach
  (texts over 5 lines or 3 letters). It is equal by the max argument
  above; if any existing test changes, stop and ask.
- Whether `exclude_re` sees file and line is not checked; the plan does
  not depend on it unless the fallback is needed.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Separate run of `crates/locus-wm/src/log.rs`, then the crate | Crate run only | The crate run mutates `log.rs` too. |

## Status

Implemented 2026-10-31 as `0.5.14` (untagged). `make ci` is green
(1007 tests). Check runs (caught / unviable, 0 missed, 0 timeouts):
`--file 'crates/locus-rules/**'` 98 mutants, 76/22;
`--file 'crates/locus-wm/**'` 432 mutants, 359/73, including all four
`diff_lines` index mutants and the rewritten backtrack test's own.

| Deferred | Why | Where it would go |
|---|---|---|
