# Change 009 Implementation Plan — Pending pads expire on the event that frees them

Change request: `make ci` fails in `locus-wm::invariants
random_event_sequences_keep_the_model_consistent` with "reconcile is not
idempotent": a `Tick` right after another event broadcasts
`scratchpad_changed closed`. A pending scratchpad past
`scratchpad_timeout` is kept pending while a window that has not drawn
yet would claim it (change 005). When that claim goes away through an
event, not time (the pending window unmaps, or its props change so the
prediction no longer lands in the pad), the pad stays pending until the
next `Tick`, which then closes it with no other cause. Close it on the
event that drops the claim. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[wm.md](../../architecture/wm.md) (scratchpads) and
[005-map-on-first-buffer](005-map-on-first-buffer.md).

## Scope recap

- A pending pad whose timeout has passed and that no pending window
  claims is closed after every event, in the same `handle` call, so the
  closing broadcast comes with the event that caused it.
- `Tick` keeps closing pads whose timeout passes with nothing else
  happening.
- The proptest seed that found the bug is kept in
  `crates/locus-wm/proptest-regressions/invariants.txt`.

Out of scope: changing the timeout semantics (still measured from the
toggle, still waived while a pending window claims the pad), the
compositor's `Tick` cadence.

## Sources of truth

- `crates/locus-wm/src/state.rs`: `State::handle`, `dispatch`
  (`Event::Tick => self.expire_pending(now)`).
- `crates/locus-wm/src/scratchpad.rs`: `expire_pending`.
- `crates/locus-wm/src/reconcile.rs`: `settle` (`settle_mapped`, then
  `predict`).
- `crates/locus-wm/src/place.rs`: `predict`, `claim` (a pending pad shows
  its window, an empty one keeps it hidden).
- `crates/locus-wm/tests/invariants.rs`: "a `Tick` right after must then
  have nothing to do".
- The failing seed, shrunk: a pending `music` window held the `music` pad
  past a 1 ms timeout, then `WindowPropsChanged` renamed it to `foot`;
  unshrunk, the same with `WindowUnmapped` of the pending window.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where expiry runs | `handle` calls `expire_pending(now)` after `settle()` for every event; the `Tick` arm of `dispatch` does nothing more | Expiry needs the fresh predictions `settle` makes; one place covers every event that can drop a claim, including future ones. |
| Predictions after expiry | `expire_pending` returns whether a pad closed; if so, `handle` runs `predict()` again | A pending window's landing reads the pad state (`claim`: pending shows, empty hides). Only a pad no pending window claims can close, so landings should not change, but re-predicting keeps that from being an unchecked assumption at the cost of one extra pass on a rare path. |
| Event log | No format change; replay feeds recorded events with their recorded clock and gets the same result | Expiry is still a function of the event and `now`; `log::VERSION` stays. |
| Version | `0.1.6`, patch, untagged; `CHANGELOG.md` Fixed | A behaviour fix, backwards compatible; follows 008's `0.1.5`. |

## Files created / modified

- `crates/locus-wm/src/state.rs`: expiry in `handle`, `Tick` arm.
- `crates/locus-wm/src/scratchpad.rs`: `expire_pending` returns `bool`.
- `crates/locus-wm/src/lib.rs`: crate docs on pad expiry.
- `crates/locus-wm/tests/scratchpads.rs`: regression tests.
- `crates/locus-wm/proptest-regressions/invariants.txt`: added to git.
- `Cargo.toml`, `Cargo.lock`: `0.1.6`.
- `docs/architecture/wm.md`, `CHANGELOG.md`, `docs/roadmap.md`, this
  plan.

## Phase A — Expire on every event

Move the expiry call into `handle`, re-predict when a pad closed; update
the crate docs and `wm.md` ("closes on the first event after
`scratchpad_timeout` at which no pending window would claim it").

## Phase B — Tests and release lines

Regression tests, keep the proptest seed, version, changelog, roadmap.

## Tests

- `scratchpads.rs`:
  - `an_unmapped_claimant_closes_an_expired_pending_pad`: toggle, pend a
    window the rule sends to the pad, advance past the timeout, `Tick`
    (pad stays pending), unmap the pending window; that event broadcasts
    `closed` and the next `Tick` is empty.
  - `a_renamed_claimant_closes_an_expired_pending_pad`: same, but a props
    change to an app the rule does not match.
  - `pending_times_out_on_tick` unchanged and green.
- `invariants.rs` with the saved seed passes.
- `make ci` green (also unblocks change 008's definition of done).

## Definition of done

- A pending pad closes on the event that drops its last claim once the
  timeout has passed; a `Tick` after any event has nothing to do.
- Tests above pass; `make ci` green.
- Version `0.1.6` (untagged); changelog Fixed line ("A pending
  scratchpad whose window was closed or changed before drawing returns to
  closed right away once its timeout has passed, instead of on the next
  tick").
- `wm.md`, crate docs and the roadmap row updated.

## Open risks to watch during implementation

- Other events that settle state lazily on `Tick` may surface once this
  one is fixed; run the invariants test with more cases
  (`PROPTEST_CASES=5000`) before calling it done.
- Snapshot or replay logs under `crates/locus-wm/tests/` that recorded the
  late `closed` broadcast on a `Tick` would shift it to the earlier
  event; re-accept only after checking the move is that one.

## Deviations

| Planned | Implemented | Why |
|---|---|---|

## Status

Planned 2026-10-13. Done 2026-10-13: both phases landed as planned,
version `0.1.6` (untagged); invariants green at `PROPTEST_CASES=5000`,
`make ci` green.

| Deferred | Why | Where it would go |
|---|---|---|
