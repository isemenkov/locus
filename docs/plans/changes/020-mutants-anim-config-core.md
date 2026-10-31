# Change 020 Implementation Plan — Missed mutants in anim, config, core

Change request: fix the mutants the first mutation run (change 015)
found missed in the three crates it covered fully: `locus-anim` (32),
`locus-config` (38) and `locus-core` (6). Each one gets a test that
catches it, or, when no behaviour can tell it apart, an `exclude_re`
entry with its reason. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md#mutation-testing).

Depends on change 015 (`cargo xtask mutants`, `.cargo/mutants.toml`,
the dev image with `cargo-mutants`): 015 lands first, including its
full run, so this change starts from the full run's list.

## Scope recap

- `locus-anim`: the cubic Bézier solver's Newton step (`sample_dx`,
  the Newton loop of `solve_t`: 25 mutants) and its bisection (5),
  `AnimationSet::keys` and `is_empty`.
- `locus-config`: `Config`'s hand-written `PartialEq` (12), the
  `ValidConfig` accessors (7), four validation boundaries, builder
  setters (4), `ClockOptions::date`, `VolumeOptions::microphone`, the
  widget visitor's `expecting` text, the `keyboard_layout` arm of
  `WidgetConfig::with_defaults`, `ConfigErrors::into_vec`.
- `locus-core`: `Display` of `OutputId` and `WorkspaceNumber`,
  `IdSequence::clone`, `Proportion::get`, `OutputName::as_str`.
- After the fixes, a run of the three crates
  (`--file 'crates/locus-{anim,config,core}/**'`) shows no missed
  mutant.

Out of scope:

- `locus-ipc` (one missed and two timeouts so far), `locus-layout`,
  `locus-rules`, `locus-wm`: the first run stopped before finishing
  them. Their missed mutants get their own change once change 015's
  full run has covered them.
- Behaviour changes: every fix is a test or an exclusion, except the
  solver split below, which keeps results bit for bit.

## Sources of truth

- The missed list of change 015's full run (cargo-mutants 27.1.0). The
  stopped first run of 2026-10-30 found the 76 listed here; if the full
  run finds others in these three crates, they join this change and the
  counts above are corrected in Deviations. The full run of 2026-10-31
  found the same counts (32, 38, 6). One of its `locus-config` misses
  is not named above: `validate.rs` `Validator::outputs`, the scale
  step tolerance `> 1e-6` as `>=`; decide in Phase C whether a test
  can tell it apart or it goes to `exclude_re`.
- `crates/locus-anim/src/easing.rs`: `solve_t` follows WebKit's
  `UnitBezier` (Newton, then bisection).
- Existing tests to extend: `crates/locus-anim/src/easing.rs` unit
  tests and `tests/curves.rs`; `crates/locus-config/tests/{builder,
  validate,serde}.rs`; `crates/locus-core` unit tests.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Bézier solver | Split `solve_t` into `newton(u) -> Option<f64>` and `bisect(u) -> f64`, `solve_t` = `newton(u).unwrap_or_else(\|\| bisect(u))`; unit tests that `newton` converges for the CSS curves (`ease`, `ease-in`, `ease-out`, `ease-in-out`) and `bisect` alone inverts `x` within `SOLVE_EPSILON` | Today 32 bisection steps (2^-32 precision) repair any broken Newton step, so no output can catch those 25 mutants: the Newton path is untested, not equivalent. Split, each half is pinned on its own. |
| Bisection mutants (5) | `exclude_re` for `bisect`'s early-exit check (`< with ==`/`<=`, `- with +`/`/`) and `x < u` → `<=`, unless a `bisect` test catches one | They only drop the early exit (all 32 steps run, a closer result) or, at `x == u` exactly, keep the other side of an already-found root; results stay within `SOLVE_EPSILON`. |
| `Config::eq` | One test per field: a default config and a copy with that field changed are unequal; equal when only `origins` differs | The serde round-trip proptest only checks equality, so `&& → \|\|` and `eq → true` pass. The `origins` case pins why the impl is hand-written. |
| `ValidConfig` accessors | One test validating a config with a non-default value in each section, asserting each accessor returns it | Accessors are used by `locus-wm` and the compositor, whose tests don't run per mutant (`test_workspace = false`); the crate pins its own API. |
| Validation boundaries | Tests at equality: workspace number = count, battery `warning` = `critical`, volume `max` = `step`, temperature `warning` = `critical`; all valid | Pins `>` vs `>=` for documented "at least" ranges. |
| Output scale epsilon (`> 1e-6` → `>=`) | `exclude_re`, reason: the difference is exactly `1e-6` only for a scale no float step produces | Equivalent. |
| `Config::builder` → `Default::default()` | `exclude_re`, reason: `builder()` is `ConfigBuilder::default()` | Equivalent. |
| `ConfigError::source` → `None` | `exclude_re`, reason: no `ConfigErrorKind` has a source yet; drop the entry when one gains `#[source]` | Equivalent today; the delegation stays so a future source is not lost. |
| Others listed in scope | Plain tests next to the existing ones (builder setters, `date`/`microphone` fields, visitor text in a rendered error, `with_defaults("keyboard_layout")`, `into_vec`, `Display` strings, a cloned `IdSequence` continuing the numbering, `get`/`as_str`) | Real gaps. |
| One change for three crates | A phase per crate, one version | Each crate's fixes are small (6 to 38 tests); they share `.cargo/mutants.toml` and one check run. Phases keep each crate reviewable alone. |
| Version | `0.5.7`, patch; untagged; template stays on the last tag | Tests and an internal refactor: no API, CLI, IPC or behaviour change. |

## Files created / modified

- `crates/locus-anim/src/easing.rs` (split + unit tests),
  `crates/locus-anim/src/set.rs` (unit tests).
- `crates/locus-config/tests/builder.rs`, `tests/validate.rs`,
  `tests/serde.rs`, and unit tests in `src/config.rs`, `src/bar.rs`,
  `src/error.rs` where the items are crate-private.
- `crates/locus-core/src/{id,layout,names}.rs` (unit tests).
- `.cargo/mutants.toml` (excludes with reasons).
- `docs/architecture/testing.md` (mutation testing line in the
  `locus-anim` row if the solver tests are worth naming),
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — locus-core

Unit tests for the six mutants. Check with `cargo xtask mutants --file
'crates/locus-core/**'`: 0 missed.

## Phase B — locus-anim

Solver split, `newton`/`bisect` unit tests, `AnimationSet` tests,
excludes for the bisection boundaries. The existing reference-value,
convergence and `solver_inverts_x` tests must pass unchanged. Check:
0 missed in `crates/locus-anim/**`.

## Phase C — locus-config

`PartialEq` table, accessor test, boundary tests, the remaining plain
tests, excludes. Check: 0 missed in `crates/locus-config/**`.

## Tests

- Every new test fails with its mutant applied (`cargo xtask mutants
  --file <file>` shows it `CAUGHT`).
- `make ci` green.

## Definition of done

- The three crates' run shows 0 missed; counts (caught, unviable,
  timeout, excluded) in Status.
- `make ci` green.
- `Cargo.toml` at `0.5.7`; `CHANGELOG.md` `## [0.5.7] - <date>
  (untagged)` with `### Changed` (tests pin the Bézier solver's Newton
  and bisection halves separately, plus the gaps mutation testing found
  in `locus-anim`, `locus-config`, `locus-core`).
- Roadmap row `done`.

## Open risks to watch during implementation

- Line numbers drift; work from the full run's list, not the stopped
  run's.
- The solver split must not change any curve's output: the
  `css_ease_reference_values` and snapshot tests are the guard.
- A test written only to kill a mutant can be brittle (asserting exact
  error text); prefer assertions on behaviour, snapshots only where the
  crate already snapshots.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Version `0.5.7` | `0.5.9` | `0.5.7` and `0.5.8` went to changes landed meanwhile (024 among them). |
| Excludes only for `bisect`'s boundaries | The Newton slope check moved into `steep_slope`; excludes for `newton`'s and `bisect`'s `<` as `<=` and `steep_slope`'s `<` as `==`/`<=` | A flat slope sends the next step far out of `[0, 1]`, so skipping the early `None` gives `None` too: not testable. In its own function the exclude cannot hide the caught `==` of the error check next to it. |
| Five bisection excludes | `bisect` test: a start that already solves `x` is returned exactly; only the `<=` mutants are excluded | That test catches `==` and `- with +`/`/` of the early exit, which would otherwise run all 32 steps. |
| `AnimationSet` unit tests in `set.rs` | In `tests/animation.rs`, next to the other set tests | Public API; the existing set tests live there. |
| Test that `Config`s differing only in `origins` are equal | None added | `architecture_sample_builds_plain_data` already compares a built config (with origins) to a hand-made one. |
| Unit tests in `src/config.rs`, `src/bar.rs`, `src/error.rs` | All in `tests/` | Every item reached is public. |

## Status

Implemented 2026-10-31 as `0.5.9` (untagged); every new test passes
and `make test` is green (995 tests). The check run (the three crates'
`make mutants` with 0 missed, counts here) is not done yet: the
maintainer asked to run mutation testing later. Until then, which
mutants the new tests catch is reasoned, not measured.

| Deferred | Why | Where it would go |
|---|---|---|
| Missed mutants in `locus-ipc`, `locus-layout`, `locus-rules`, `locus-wm` | Measured by the 2026-10-31 full run (2, 8, 7, 33) | Change 023 |
