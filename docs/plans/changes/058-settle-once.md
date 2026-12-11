# Change 058 Implementation Plan — Arrange once per wm event

Change request: act on the profile run of 2026-11-30 (`Profile`
workflow run 46401821976, commit `db21ece`, Hetzner, base and head both
`master`, so its base/head column is noise only). Every bench is far
under its budget, so this is headroom work, not a fix: cut the repeated
layout work and allocation churn the `handle` profile shows in
`locus-wm`, and the linear lookup in the compositor's `render_dirty`.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#profiling) and
[step 16 budgets](../steps/16-hardening.md#budgets).

## Results this plan starts from

Divan medians of the run (head), against the step 16 budgets:

| Bench | Measured | Budget |
|---|---|---|
| `resolve` 1000 rules, unmatched / indexed app id | 0.21 / 0.26 µs | < 5 µs |
| `arrange` 500 windows, Grid / Scroll / Stack | 4.3 / 2.4 / 0.54 µs | < 50 µs |
| `handle` per event over the seed logs | 1.7 (layout-animation, 154 events) to 3.0 µs (window-churn, 176) | < 20 µs |
| `handle` recorded | 2.5 to 3.9 µs | within noise of unrecorded (not met: +30 to +45 %) |
| `plan` `Planner::build` 10 / 100 windows | 0.23 / 1.5 µs | part of frame < 1 ms |
| `frame` `commit_all` 5 / 20 / 50 windows | 54 / 213 / 551 µs | < 1 ms p99 at 20 (GPU session; clients' share included here) |

Hot functions by self time:

- `handle`: `State::observe` 11.5 %, `State::handle` 8.5 %,
  `locus_layout::arrange` 8.4 % + 2.9 %, `State::frame` 3.0 %,
  `State::settle` 2.2 %; allocator (`malloc`, `cfree`, `alloc`,
  `__rdl_dealloc`, most of `[libc.so.6]`) about 21 %; `reserve_rehash`
  of the `Configured` and tile maps 2.5 %; `drop_glue::<Observed>`
  1.3 %.
- `frame`: `LocusState::render_dirty` 9.6 % self, smithay
  `lock_user_data` 7.2 %, the rest spread over wayland dispatch.
- `resolve`, `arrange`, `plan`: the function itself first, then divan's
  harness; nothing outside the function worth a change.

Cause in the code, per `handle` call:

- `settle_mapped` arranges every workspace of every pool
  (`reconcile.rs:79`) and calls `frame()`, which arranges each active
  workspace again (`scene.rs:165`).
- `diff` calls `observe()`, which calls `frame()` again (active
  workspaces a third time) and arranges every workspace again for its
  track snapshot (`reconcile.rs:152`).
- So each inactive workspace is arranged twice and each active one four
  times; `frame()` and its `drawn` map are built twice.
- `observe()` clones every window's title into a fresh `BTreeMap`
  (`titles`) and collects `configured` and `tiles` into maps without a
  capacity, every event.
- `render_dirty` tests `frame.plan.windows.contains(&w)` (a `Vec`) for
  every mapped window (`state.rs:816`): quadratic in windows.

## Scope recap

- `locus-wm`: arrange each workspace once per `handle`; build `frame()`
  once; stop cloning titles into each observation; pre-size the
  observation's maps.
- `locus-compositor`: replace the quadratic `contains` in
  `render_dirty` with a set lookup.
- Re-run the `Profile` workflow with base `db21ece`, head the change,
  and record the actuals in the step 16 budget table.

Out of scope:

- `resolve`, `arrange`, `Planner::build`: under 2 % of their budgets;
  no change.
- smithay's `lock_user_data`: upstream code; only fewer calls from our
  side would cut it, and the profile does not show which caller
  dominates (the artifact keeps no `.folded`).
- The recorded `handle` overhead (+30 to +45 %, the step 16 table says
  "within noise"): a doc fix in this change, a speed-up deferred.
- Profile workflow changes (keep `.folded`, compare against the last
  run's artifact): tooling, deferred.

## Sources of truth

- Artifact `profile` of run 46401821976: `head/profile/*.hot.md`,
  `*.divan.txt`, `compare/summary.md`.
- `crates/locus-wm/src/reconcile.rs` (`settle`, `settle_mapped`,
  `observe`, `diff`), `scene.rs` (`frame`, `scene_at`), `state.rs`
  (`handle`, `dispatch`), `invariants.rs:146` (stored scroll equals a
  fresh arrange's).
- `crates/locus-compositor/src/state.rs` `render_dirty`.
- Seed logs `crates/locus-wm/tests/logs/*.jsonl` and the replay tests:
  identical effects before and after are the behaviour check.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where arrangements live | `settle_mapped` returns a `Settled` value: per pool, per workspace, the `Arrangement` it computed; `frame()` and `observe()` take it instead of arranging | One arrange per workspace per event; no cached state on `State` that could go stale |
| Arrangement after storing the scroll | Reuse the arrangement that produced the stored scroll; `debug_assert` in `handle` that it equals a fresh `workspace.arrange` | `invariants.rs:146` already holds the scroll part; the assert covers the tiles too |
| `frame()` | Built once in `settle_mapped` from `Settled`, kept in it, read by the dialog pass and by `observe()` | It is built twice today from the same state |
| Callers outside `handle` | `State::arrangement`, `snapshot.rs`, `place.rs` (prediction against hypothetical inserts), `invariants.rs` keep calling `arrange` | Not per event, or on a different input |
| `observe()` at the start of `handle` when nothing is kept | Builds its own `Settled` (as today, once) | Only the first event and after a cleared observation |
| Titles | Drop `titles` from `Observed`. `dispatch` pushes `(id)` to a new `Outbox::retitled` when `WindowPropsChanged` changes a mapped window's title; `diff` broadcasts `TitleChanged` for those | Same broadcasts (appearing and vanishing windows are not title broadcasts already), no per-event clone of every title. Stop and ask if a seed log shows a title broadcast this misses |
| Map capacity | `configured` and `tiles` collected with capacity `windows.len() + pending.len()` | Removes `reserve_rehash` |
| `render_dirty` | Build a `FastSet<WindowId>` of `frame.plan.windows` once per output, use it for the leave pass | Linear instead of quadratic; `plan.windows` order stays for the enter pass |
| Version bump | Patch, `0.6.10` → `0.6.11`, untagged | Performance refactor, no behaviour change; every change bumps |

## Files created / modified

- `crates/locus-wm/src/reconcile.rs`, `scene.rs`, `state.rs`.
- `crates/locus-compositor/src/state.rs`.
- `docs/plans/steps/16-hardening.md` (budget actuals, run and
  machine), `docs/architecture/wm.md` where it describes settle and observe.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — Settled arrangements

`Settled` type, `settle_mapped` returns it, `frame()` and `observe()`
take it, `handle` threads it through `settle` → `diff`; the equality
`debug_assert`.

## Phase B — Lighter observation

`Outbox::retitled` and the title broadcast from it; `titles` removed
from `Observed`; map capacities.

## Phase C — Compositor leave pass

`FastSet` lookup in `render_dirty`.

## Phase D — Measure and record

`Profile` workflow, base `db21ece`, head this branch, all benches.
Record the `handle` and `frame` medians in the step 16 table with run
id and server type, and correct the "recorded: within noise" line.

## Tests

- `locus-wm` in the container: `cargo test -p locus-wm` (seed log
  replays compare every effect, so a changed effect order or a lost
  broadcast fails them), `cargo clippy -p locus-wm --all-targets`.
- A test that a title change of a mapped window broadcasts once, and a
  `WindowPropsChanged` with the same title broadcasts nothing (if not
  already covered).
- `locus-compositor`: `cargo test -p locus-compositor` (the `damage.rs`
  and output enter/leave tests cover the leave pass).
- Mutants diff run of `locus-wm` after approval (the plan rewrites part
  of a pure crate).
- Full check left to CI.

## Definition of done

- `handle` medians lower than the 2026-11-30 run on the same server
  type, every seed log; `frame` not slower.
- No change in any seed log replay's effects.
- `Cargo.toml` at `0.6.11`; `CHANGELOG.md` has `## [0.6.11] - <date>
  (untagged)` with a Changed entry.
- Step 16 budget table and roadmap row updated.

## Open risks to watch during implementation

- The reused arrangement might differ from a fresh one when the scroll
  was clamped (tiles placed with the old scroll). The `debug_assert`
  finds it; then arrange once more only for workspaces whose scroll
  changed, and record that as a deviation.
- `predict()` runs after `settle_mapped` and may read `frame()`; it
  must take the same `Settled` or keep its own path, not a stale one.
- Hetzner timings vary by server type and neighbour; compare base and
  head from the same run only.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Version `0.6.10` → `0.6.11` | `0.6.11` → `0.6.12` | Change 059 landed first and took `0.6.11` |
| `frame()` built once in `settle_mapped` | Also the frame `settle_mapped` built first for `keyboard_focus()` (clearing the focus's urgency) is gone: the focus is read from the settled frame after arranging | A third frame build per event; the settled focus is the one the invariants and observers see, and no seed log replay changed |
| `predict()` keeps its own path | `landing` reads the frame from its copy's `settle()` instead of building it again | Same input, one build fewer per pending window |
| Equality `debug_assert` in `handle` | In `settle_mapped`, per workspace, right after storing the scroll | Where both arrangements are at hand; held on every test and seed log, so no re-arrange was needed |

## Status

Phases A–C implemented 2026-11-30: `cargo test -p locus-wm`,
`cargo test -p locus-compositor`, clippy on both and `cargo fmt` pass in
the container; every seed log replays with unchanged effects. Full
check left to CI. The full mutation run of 2026-12-11 covers this
change's `locus-wm` code and replaces the diff run; its two misses are
handled by [change 067](067-mutants-2026-12-11.md). Phase D (`Profile`
run on Hetzner) is pending approval and runs as phase C of
[change 066](066-frame-time-split.md); the actuals go to the budgets
table in [testing.md](../../architecture/testing.md#budgets), not to the
step 16 plan, which is a record.

| Deferred | Why | Where it would go |
|---|---|---|
| Recorded `handle` overhead (+30 to +45 %) | Recorder cost, separate path | A follow-up change after this one's numbers |
| Keep `.folded` in the profile artifact; compare against the last run's artifact instead of re-running base | Tooling | Dropped by change 066: the SVGs carry full stacks, and base is the last profiled commit, run on the same server |
| Fewer `lock_user_data` calls in the frame path | Needs per-caller stacks the artifact lacks | A later change; the SVGs carry the stacks |
