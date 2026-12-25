# Change 076 Implementation Plan — Overlay and wallpaper crash at some sizes

Change request: the login screen is broken. `locus-greeter` panics at its
first frame on a 1920x1080 display at scale 1.4, three times in a row, and
the text login takes over. `locus-wallpaper` panics the same way. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[greeter.md](../../architecture/greeter.md) and
[polkit.md](../../architecture/polkit.md).

## Scope recap

The display is 1371x771 logical pixels there, so a client draws 1919x1079
physical ones: 8282404 bytes. `SlotPool::create_buffer` hands out memory in
multiples of 64 bytes, here 8282432. Both clients copy with
`copy_from_slice`, which panics unless the lengths are equal. At scale 1.0
the image is 8294400 bytes, a multiple of 64, and nothing shows.

In scope: the copy in `locus-prompt` (login screen, lock screen, polkit
and Secret Service prompts) and in `locus-wallpaper`, with regression
tests. The bar converts pixel by pixel and is not affected.

## Sources of truth

- Journal of 2026-12-25: `copy_from_slice: source slice length (8282404)
  does not match destination slice length (8282432)` at
  `locus-prompt/src/ui/surface.rs:742` and
  `locus-wallpaper/src/transport.rs:423`, from 14:38 on, when the scale
  went from 1.0 to 1.4.
- `smithay-client-toolkit` 0.21.1, `shm/slot.rs`: to be read in the dev
  container first. The rounding is inferred from the two lengths
  (8282432 = 64 x 129413).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Fix | Copy into the first `pixels.len()` bytes of the canvas | The buffer's stride and height already describe exactly those bytes; the rest is padding |
| Shared helper | None | One line in each of two crates |
| Version | patch, `0.9.1` → `0.9.2` (untagged) | A fix. Tag due: it fixes a crash |

## Files created / modified

- `crates/locus-prompt/src/ui/surface.rs`,
  `crates/locus-wallpaper/src/transport.rs`: the copy
- `crates/locus-greeter/tests/e2e.rs`, `crates/locus-lock/tests/e2e.rs`,
  `crates/locus-wallpaper/tests/e2e.rs`: regression tests
- `Cargo.toml`, `Cargo.lock` (version), `CHANGELOG.md`, `docs/roadmap.md`

## Phase A — Tests, then the fix

End-to-end tests on a 1920x1080 output at scale 1.4 that fail with the
panic; then the two copies.

## Tests

- The new tests, seen failing before the fix.
- Tests and clippy of `locus-prompt`, `locus-greeter`, `locus-lock` and
  `locus-wallpaper` in the dev container.
- By hand, by the maintainer, at scale 1.4 after installing: the
  wallpaper shows, then log in from the login screen, then lock and unlock.

## Definition of done

- Phase A landed; the tests above pass, the full check is left to CI.
- `Cargo.toml` at `0.9.2`; `CHANGELOG.md` has its `(untagged)` section
  with the fix. Roadmap row and Status filled.

## Open risks to watch during implementation

- **Lock screen.** It draws through the same code. Until the fix is
  installed, locking at such a scale likely leaves the session locked with
  no password field.
- **One pixel short.** 1919x1079 on a 1920x1080 display may leave a
  line uncovered at the right and bottom edges. Look at it in the hand
  check.

## Deviations

None yet.

## Status

Implemented on 2026-12-25 (`0.9.2`, tag due: crash fix). The new tests
failed with the panic before the fix and pass after it; `slot.rs` rounds
with `(len + 63) & !63`. The full check is left to CI. The hand check by
the maintainer is pending.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| The missing pixel at fractional scales, if it shows | Rounding of the logical size, not the crash | Own change |
