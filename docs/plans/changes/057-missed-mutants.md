# Change 057 Implementation Plan — Tests for the missed mutants of 2026-11-30

Change request: the Hetzner mutation run of 2026-11-30 (run
46380901350, commit `db21ece`, 1663 of 1668 mutants tested) missed 12
mutants in three pure crates. Each gets a test that kills it, or an
`exclude_re` entry with the reason when it is equivalent. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing).

## Scope recap

Missed mutants, a phase per crate:

- `locus-config`
  - `bar.rs:243` `ItemStyle::over` → `Default::default()`
- `locus-core`
  - `names.rs:53` `PresetName::as_str` → `""` and → `"xyzzy"`
- `locus-wm`
  - `invariants.rs:229` `check_presets` → `Ok(())`
  - `invariants.rs:248` `+=` → `-=` (waiting count)
  - `invariants.rs:249` guard `!state.windows.contains_key(&window)` → `false`
  - `place.rs:182` `&&` → `||` in `State::map_window` (`keep_view`)
  - `place.rs:228` `&&` → `||` in `State::set_fullscreen`
  - `place.rs:290` `<` → `<=` in `insert_keeping_view`
  - `scene.rs:167` arm `(Some(window), Some(bounds))` deleted in `State::frame`
  - `scene.rs:277` arm `Some(Owner::Window(w))` deleted in `owned_by`
  - `state.rs:100` `||` → `&&` in `State::handle`

Out of scope:

- The 5 mutants the run did not reach (all in
  `locus-wm/src/workspace.rs`); the next complete run covers them.
- Behaviour changes: tests only, unless a test shows a real bug; then
  stop and ask.

## Sources of truth

- `mutants.out/missed.txt` of run 46380901350.
- The functions above; existing tests in `crates/locus-wm/tests/`
  (`fullscreen.rs`, `presets.rs`, `placement.rs`, `slots.rs`,
  `scratchpads.rs`, `invariants.rs`), `crates/locus-config` and
  `crates/locus-core` unit tests.
- `.cargo/mutants.toml` `exclude_re` conventions (one reason each).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| `ItemStyle::over` | Unit test: set fields of `self` win, unset ones come from `below` | Pins the merge |
| `PresetName::as_str` | Unit test: `PresetName::new("dev")?.as_str() == "dev"` | Pins the accessor |
| `check_presets` | Tests in `invariants` that build a broken state: two `Waiting` apps, an app `Claimed` by an unmapped window, and a valid state with one `Waiting` app and one claimed mapped window; each asserts `Err` / `Ok` | Kills all three; the checker must reject what it is for |
| `map_window` `keep_view` | Test: a window mapped without focus on a Scroll workspace keeps the focused column drawn where it was; one mapped on a non-Scroll layout does not shift the scroll | `||` shifts the scroll when it must not |
| `set_fullscreen` | Test: fullscreen requested by an unfocused window does not make it the workspace's fullscreen | `||` would set it |
| `insert_keeping_view` `<` | Check first: appending (`index == len`) cannot move the focus, so `<=` is likely equivalent. If so, `exclude_re` with that reason; if a layout moves it, a test | Avoid a test that cannot fail |
| `State::frame` fullscreen arm | Test: a fullscreen window is drawn at the pool's bounds, not its tile rect | Arm deletion draws it at the tile |
| `owned_by` chain | Test: a dialog of a dialog of a window is drawn or hidden with that window (chain of two) | Deleting the arm stops the walk at the first dialog |
| `handle` `||` | Test: an event where only a scratchpad's pending launch expires (no preset change) re-predicts pending landings | `&&` skips `predict` |
| Version bump | Patch, `0.6.9` → `0.6.10` (after change 056), untagged | Tests only; every change bumps |

## Files created / modified

- `crates/locus-config/src/bar.rs` (unit test module) or its tests.
- `crates/locus-core/src/names.rs` (unit test module).
- `crates/locus-wm/src/invariants.rs` tests, `crates/locus-wm/tests/`
  (`placement.rs`, `fullscreen.rs`, `scratchpads.rs`, dialogs where
  they live).
- `.cargo/mutants.toml` if an equivalent mutant is confirmed.
- `docs/architecture/testing.md` (`Last run:` after the confirming
  run), `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — locus-config

`ItemStyle::over` test.

## Phase B — locus-core

`PresetName::as_str` test.

## Phase C — locus-wm

`check_presets`, `map_window`, `set_fullscreen`, `insert_keeping_view`
(check or exclude), `frame`, `owned_by`, `handle`.

## Tests

- Per crate in the container: `cargo test -p locus-config`, `-p
  locus-core`, `-p locus-wm`.
- Each new test is checked to fail with its mutant applied by hand.
- `make mutants ARGS="--in-diff mutants.diff"` (diff against
  `master`) locally or the `Mutants` workflow scope `diff`, after
  approval: zero missed in the touched functions.
- Full check left to CI.

## Definition of done

- All 12 mutants caught or excluded with a reason.
- `Cargo.toml` at `0.6.10`; `CHANGELOG.md` has `## [0.6.10] - <date>
  (untagged)`.
- Roadmap row updated. `Last run:` set once a complete run (change
  056) has recorded the date and commit.

## Open risks to watch during implementation

- A test might show real behaviour differs from intent (e.g.
  `set_fullscreen` on an unfocused window); then stop and ask, no
  silent fix.
- `invariants` runs only with `debug_assertions`; tests there must be
  in the same cfg.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `set_fullscreen` test: an unfocused window asking for fullscreen is not made fullscreen | Test: an unfocused tile asking to leave fullscreen leaves the focused fullscreen window as it is | The mutant is in the `else if !on && …` branch (line 228), not the `on && …` one; an unfocused `on` request was already tested |
| `map_window` `keep_view`: a focused window on a Scroll track keeps the scroll | Only the non-Scroll case: an unfocused column inserted before the focus of a Grid keeps the stored scroll | The focused Scroll case passed with the mutant applied (the scroll ends the same), so it could not catch it; the Grid test does |
| `handle` `\|\|`: a scratchpad's pending launch expires alone | A preset's late claim ends while a pending window is predicted as its: the tick reconfigures that window | Settle already re-predicts before a pad expires, and no landing depends on a pad being pending rather than empty, so the expiry-only path is not observable; the preset-only path is, and `&&` skips it |
| `insert_keeping_view` `<`: check, then exclude or test | Excluded in `.cargo/mutants.toml` | Appending moves no other column and the stored scroll is already clamped and revealed, so `<=` gives the same scroll |

## Status

Implemented 2026-11-30 (0.6.10, untagged). 11 mutants have a test
that fails with the mutant applied by hand (each checked in the dev
container); 1 is excluded as equivalent. `cargo test` and `cargo
clippy --all-targets` pass for `locus-config`, `locus-core` and
`locus-wm`; the full check is left to CI. Confirmed by the full
mutation run of 2026-12-11 (commit `3dc6066`), which replaces the diff
run: the mutants given a test are caught, and `Last run:` is set to it.

| Deferred | Why | Where it would go |
|---|---|---|
| 5 untested mutants in `workspace.rs` | Run cut off | Tested by the 2026-12-11 run; the one it missed is handled by [change 067](067-mutants-2026-12-11.md) |
