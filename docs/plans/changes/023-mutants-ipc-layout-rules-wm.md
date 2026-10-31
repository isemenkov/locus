# Change 023 Implementation Plan — Missed mutants in ipc, layout, rules, wm

Change request: fix the mutants the full mutation run of 2026-10-31
(cargo-mutants 27.1.0, 1420 mutants, one worker per copy of the tree)
left missed in the four crates change 020 defers: `locus-ipc` (2),
`locus-layout` (8), `locus-rules` (7) and `locus-wm` (33). Each one gets
a test that catches it, or, when no behaviour can tell it apart, an
`exclude_re` entry with its reason. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing). Follows
change 020's deferral row.

## Scope recap

- `locus-ipc` (2): `Client::request`, the error-reply guard
  `reply.is_none() || reply == Some(id)` as `true`; `socket_path`, the
  `components().count() > 1` check as `>=`.
- `locus-layout` (8): `LayoutError::code` (`""`, `"xyzzy"`); `grid.rs`
  `split`, `size < 1.0` as `<=` and the fallback `len / k` as `%`;
  `scroll.rs` `arrange`, `scroll > show_left + EPSILON` as `>=` and
  `scroll < show_right - EPSILON` as `<=`; `style.rs` `resolve_width`,
  `usable < 1.0` as `<=`; `Arrangement::track_snapshot` returning
  `None`.
- `locus-rules` (7): `RuleErrors::errors` (empty), `into_vec` (empty),
  its `Display` separator `i > 0` as `>=`; `RuleName`'s `Borrow<str>`
  (`""`, `"xyzzy"`); `RuleEffects::with_layout` as default;
  `RuleSet::is_empty` as `true`.
- `locus-wm` (33):
  - `src/invariants.rs` (10): `check` and `check_pools` returning
    `Ok(())`; the parked-pool check `pools.len() > 1` as `<`; the
    `check_tracks` location, columns-without-focus and focus-not-on-it
    guards as `false`; the `check_dialogs` unknown-owner window,
    out-of-range workspace (and its `||` as `&&`) and out-of-range pad
    guards as `false`.
  - `src/state.rs` (1): `check_invariants` as `()`.
  - `src/log.rs` (12): `Recorder::events` (`0`, `1`); `Log::state`
    without `border_width`; `snapshot_diff`'s context window (`i + 3`
    as `*`); `diff_lines`'s LCS sums, loop condition and index steps (8).
  - `src/event.rs` (2): `Event::kind` (`""`, `"xyzzy"`).
  - `src/reconcile.rs` (5): `State::animations`, the pad move guard
    (`old.window == new.window && old_output == output`) as `true` and
    its `&&` as `||`, the pad hide guard (`old.window == new.window &&
    after.scenes.contains_key(&output)`) the same two ways;
    `State::home_area` returning `None`.
  - `src/place.rs` (2): `pend_window`'s duplicate check `||` as `&&`;
    `landing` without the `Some(Home::Track { pool, .. })` arm.
  - `src/output.rs` (1): `remove_output`'s renumbering `pool > removed`
    as `>=`.
- After the fixes, a run of the four crates
  (`--file 'crates/locus-{ipc,layout,rules,wm}/**'`) shows no missed
  mutant.

Out of scope:

- `locus-anim`, `locus-config`, `locus-core`: change 020.
- The 14 timeouts (8 in `locus-ipc`'s `Client::request`, `Client::read`
  and the codec; 1 in `locus-layout`'s `column_count`; 5 in
  `locus-wm`'s `raise_tree`, `diff_lines` and `State::top`):
  cargo-mutants counts them as caught. The `locus-ipc` ones ran while
  the host was out of memory; change 024 caps that.
- Behaviour changes: every fix is a test or an exclusion.

## Sources of truth

- `mutants.out/missed.txt` of the 2026-10-31 full run; line numbers as
  of `0.5.7`.
- Existing tests to extend: `crates/locus-ipc/tests/client.rs` (the
  scripted `serve` helper), `crates/locus-ipc/src/path.rs` unit tests;
  `crates/locus-layout/tests/arrange.rs` and the `error.rs`,
  `style.rs` unit tests; `crates/locus-rules/tests/compile.rs`;
  `crates/locus-wm/tests/{animation,scratchpads,workspaces,replay}.rs`
  and the unit tests in `src/log.rs`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Error reply for another id | `client.rs` test: the server first sends an error reply with another id, then the real reply; `request` returns the real one | The `true` guard returns the stale error; no test sends one. |
| `socket_path` `> 1` as `>= 1` | `exclude_re`, reason: for a one-component display, `file_name()` is that component (or `None`, which falls back to the same value) | Equivalent. |
| `LayoutError::code` | Unit test asserting `"invalid_gap"` | Codes are documented as stable; nothing pins this one. |
| `split` | `arrange.rs` Grid tests: gaps that leave exactly 1 px per span keep the gaps; gaps that leave less drop them and every span is `len / k` | Real gaps: no test reaches the fallback. |
| Scroll `>` as `>=`, `<` as `<=` | `exclude_re`, reason: they differ only when `scroll` is exactly `show_left + 1e-9` or `show_right - 1e-9`, and then the result moves by `1e-9` | Equivalent: the epsilon exists so these cases come out the same. |
| `resolve_width` `usable < 1.0` as `<=` | `style.rs` unit test: an area whose usable width is exactly 1 resolves to 1, not 0 | Real boundary. |
| `track_snapshot` as `None` | `arrange.rs` test: a Scroll arrangement gives `Some` with one column per window, in order | The bar's minimap data is not tested in this crate. |
| `RuleErrors` | `compile.rs` test with two broken rules: `errors()` and `into_vec()` hold both, in the order of `codes()`; `to_string()` is the two messages joined by one `\n`, no leading newline | Small real gaps. |
| `RuleName` `Borrow<str>` | Test: a `HashMap<RuleName, _>` looked up by `&str` finds the entry | Real gap. |
| `with_layout`, `is_empty` | Tests: a rule with a layout effect resolves to that layout; `is_empty` is `false` for a compiled set with one rule and `true` for none | Real gaps. |
| `invariants::check` | Unit tests in `src/invariants.rs`: from a valid `State`, break one invariant each (no pools, a parked pool beside another, an entry location mismatch, columns without focus, focus not on the workspace, a dialog owned by an unknown window, by a workspace with pool in range and workspace out, by a pad out of range), assert `Err` | `check` runs only as a debug assertion on valid states, so a checker that always passes is never noticed. Unit tests because `State`'s fields are crate-private. |
| `State::check_invariants` | `#[should_panic]` unit test on a broken state, in the same module | Same cause; the hook is used by every integration test and must not go quiet. |
| `Recorder::events` | `log.rs` unit test: the count after two and three events | Public, untested. |
| `Log::state` `border_width` | `replay.rs` or `log.rs` test: a log recorded with a non-default border width replays to a state with that width | The seed logs use the default, so dropping the field changes nothing they see. |
| `snapshot_diff`, `diff_lines` | Unit tests in `log.rs`: the diff of two known multi-line texts, exact lines (`  `, `- `, `+ `, `  ...`), with changes at the start, middle and last line and a context window cut | Only reached when a replay fails, which no test does on purpose. Exact text is fine: the diff is output for people and has no snapshot. |
| `Event::kind` | Table test over every variant, asserting its name | Names show in logs and spans; nothing pins them. |
| Pad animations | `animation.rs` tests: a pad switched to another window while shown slides the new one in (no move from the old window's place); a pad moved to another output slides in there; a pad hidden after its window changed, or whose output is gone, has no slide-out | The `animations` arms differ per case; only the plain show, hide and move are tested. |
| `home_area` as `None` | Test: a shown pad's pending window is configured to a size from its output's area | Effect-visible, untested. |
| `pend_window` `||` as `&&` | `#[should_panic(expected = "pending twice")]` test: pending an id that is already mapped | The debug assertion is the only effect; with `&&` it stays quiet for a mapped id. |
| `landing` Track arm | `place.rs` unit or `workspaces.rs` test: a track window configured but not yet drawn lands with its pool's output | The fallback is only reached before the first frame. |
| `remove_output` `pool > removed` as `>=` | `exclude_re`, reason: `pool == removed` is handled by the branch above, so both compare the same for every pool that reaches it | Equivalent. |
| Timeouts | Left alone | Counted as caught. |
| One change for four crates | A phase per crate, one version | Same pattern as 020; each phase stands alone. |
| Version | Patch, untagged; the next free patch when it lands; template stays on the last tag | Tests only: no API, CLI, IPC or behaviour change. |

## Files created / modified

- `crates/locus-ipc/tests/client.rs`.
- `crates/locus-layout/tests/arrange.rs`, unit tests in
  `crates/locus-layout/src/{error,style}.rs`.
- `crates/locus-rules/tests/compile.rs`, unit tests in
  `crates/locus-rules/src/rule.rs` if the `Borrow` test needs the
  private field.
- `crates/locus-wm/src/invariants.rs`, `src/log.rs`, `src/event.rs`,
  `src/place.rs` (unit tests),
  `crates/locus-wm/tests/{animation,scratchpads,workspaces,replay}.rs`.
- `.cargo/mutants.toml` (the `socket_path`, two scroll and
  `remove_output` excludes, with reasons).
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — locus-ipc

Stale error reply test, `socket_path` exclude. Check: `make mutants
ARGS="--file 'crates/locus-ipc/**'"` (or `cargo xtask mutants` until
change 024 lands) shows 0 missed.

## Phase B — locus-layout

Error code, grid split, `resolve_width` and `track_snapshot` tests; the
two scroll excludes. Check: 0 missed in `crates/locus-layout/**`.

## Phase C — locus-rules

`RuleErrors`, `RuleName`, `with_layout` and `is_empty` tests. Check: 0
missed in `crates/locus-rules/**`.

## Phase D — locus-wm

Invariant checker tests, `check_invariants`, log and diff tests,
`Event::kind`, pad animation tests, `home_area`, `pend_window`,
`landing`, the `remove_output` exclude. Check: 0 missed in
`crates/locus-wm/**`.

## Tests

- Every new test fails with its mutant applied (the crate's run shows
  it `CAUGHT`).
- `make ci` green.

## Definition of done

- The four crates' run shows 0 missed; counts (caught, unviable,
  timeout, excluded) in Status.
- `make ci` green.
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)` with `### Changed` (tests for the gaps mutation testing
  found in `locus-ipc`, `locus-layout`, `locus-rules`, `locus-wm`:
  stale error replies, grid spacing, rule errors, the wm invariant
  checker, event log replay and diff, scratchpad animations).
- Roadmap row `done`.

## Open risks to watch during implementation

- Line numbers drift if 020, 022 or 024 land first; rerun `--list` on
  the four crates before starting and work from that.
- A test may show a real bug, not just a gap (for example a pad
  animation arm that is wrong, not only untested). Then stop and ask:
  the fix is a behaviour change and needs its own decision.
- Breaking a `State` by hand in invariant tests depends on its private
  layout; keep a helper that builds a valid state and edits one field,
  so a model change touches one place.
- Exact-text assertions are brittle; use them only for stable codes and
  names and the log diff (no snapshot exists).

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Version "the next free patch" | `0.5.10`, after 020's `0.5.9` | Landed together with 020. |
| Two scroll excludes on `arrange` | The focus edge check moved into `scroll.rs` `reveal`; one exclude for `reveal` | `grid`, `scroll` and `stack` each have an `arrange`, and scroll's own `arrange` has caught `<` mutants in the visibility check; an exclude by that name would hide them. |
| `snapshot_diff` tested on two texts | Its text part split into `text_diff(old, new)`, tested with exact lines | `snapshot_diff` takes snapshots; plain text makes the context window and `  ...` cuts exact. |
| `home_area`: a shown pad's pending window sized from its output | A dialog moved to a second, smaller output while the first keeps focus is sized to the second | `home_area` only sizes dialogs (its owner's output, else the focused one). |
| Pad test: switched to another window while shown | Not added | Not reachable: unmapping a shown pad's window closes the pad. The two guards are caught by the moved-output and gone-output tests. |
| Invariant test "no pools" | "a pool missing a workspace" | With no pools, later checks also fail (or index out of range), so `check_pools` as `Ok(())` would still be caught by accident. |
| `Borrow<str>` test maybe in `src/rule.rs` | `tests/compile.rs` | Public API is enough. |

## Status

Implemented 2026-10-31 as `0.5.10` (untagged), with change 020; every
new test passes and `make test` is green (995 tests). Done: the second
full run of 2026-10-31 (cargo-mutants 27.1.0, `0.5.13`) shows 0 missed
in ipc 86/25 and layout 148/27 (caught / unviable) and left 1 missed in
rules and 4 in wm's `diff_lines`; change 027 closed those, and its runs
show rules 76/22 and wm 359/73 with 0 missed.

| Deferred | Why | Where it would go |
|---|---|---|
| Timeouts in `locus-ipc`, `locus-layout`, `locus-wm` (14) | Counted as caught; only run time | A tooling change, if run time matters |
