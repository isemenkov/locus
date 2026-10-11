# Step 4 Implementation Plan — Animation

Detailed plan for the `locus-anim` step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 3 (core data model, `Clock`),
4 (`place_scratchpad` progress), 6 (`Effect::StartAnimation`), 7
(animation), 10 (render: damage, redraw while animating) and 14 (testing).

## Scope recap

Step 4 = time-based interpolation of logical rects: `Easing` (`Linear`,
`EaseOutCubic`, `CubicBezier`), `Animation` (from/to rect, start, duration,
curve) with `current(now)`, `progress(now)`, `is_finished(now)` and
retarget-from-current; `AnimationConfig { enabled, duration, curve }` where
disabled means duration 0 on the same code path; `AnimationSet<K>`, a keyed
collection the compositor (step 8/9) holds and queries per frame. Pure, no
I/O, time only via `locus_core::Clock` / `Instant` passed in. Tested with
unit tests, `ManualClock`-driven cases, `proptest` invariants (endpoints,
continuity on retarget, bezier solver accuracy) and one `insta` table of
sampled curves.

Out of scope: deciding *what* animates and emitting
`Effect::StartAnimation` (step 6, `wm`), the `AnimationRequest` payload
(step 6, defined in `wm` against this crate's API), parsing/validating
`AnimationConfig` from user config (step 7 wraps it), redraw scheduling and
damage from animated rects (step 9), springs or velocity-preserving
retarget (see risks), opacity/scale/other non-rect properties beyond the
eased `progress` scalar.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Animated value | `Rect<Logical>` only, as in §7. `Animation::progress(now) -> f64` exposes the eased scalar for callers that animate something else (scrim alpha, `place_scratchpad` progress). No generic `Lerp` trait. | Every movement in Locus (column slide, resize, stack switch, overlay, scratchpad) is a rect. `place_scratchpad` is linear in progress, so animating its two endpoint rects is identical to easing its progress. A generic tween is one type parameter nobody needs yet. |
| Interpolation | Origin and size lerped independently (`euclid::Rect::lerp`). Size clamped to `≥ 0` per axis after lerp. | Lerping origin + size keeps the rect's shape change linear in eased time, matching what the eye tracks for both moves and resizes. The clamp only matters for overshooting beziers. |
| Endpoints exact | `current(now)` returns `from` bit-for-bit when `now ≤ start` and `to` bit-for-bit when `elapsed ≥ duration`; lerp only strictly inside. `Easing::apply(0) == 0`, `apply(1) == 1` exactly. | The last frame must land on the configured rect, or the compositor's final configure and the drawn rect disagree by an ulp and damage never settles. |
| Time | `start: Instant`, `duration: Duration`. `elapsed = now.saturating_duration_since(start)`; `t = elapsed / duration` in `f64`, clamped to `[0, 1]`. `duration == 0` ⇒ `t = 1` at every `now`. | `saturating_duration_since` makes a `now` before `start` (manual clock rewound in a test) yield `from`, not a panic. Zero duration is the disabled path from §7, no branch on `enabled` anywhere else. |
| Easing | `enum Easing { Linear, EaseOutCubic, CubicBezier(CubicBezier) }`. `EaseOutCubic = 1 − (1 − t)³`. `CubicBezier` is the CSS `cubic-bezier(x1, y1, x2, y2)` with implicit `(0,0)` and `(1,1)`. | §7, no easing crate. CSS semantics are what users copy from tools and docs. |
| `CubicBezier` validity | Private fields, `CubicBezier::new(x1, y1, x2, y2) -> Result<_, AnimError>`: all finite, `x1, x2 ∈ [0, 1]`; `y1, y2` any finite value (overshoot allowed). `serde(try_from = "[f64; 4]", into = "[f64; 4]")`. | `x ∈ [0, 1]` keeps `x(t)` monotone, so "progress at time u" has exactly one answer (the CSS rule). Overshoot (`y` outside `[0, 1]`) is a legitimate "back" curve; the size clamp keeps it safe. Same validated-newtype pattern as `Proportion`. |
| Bezier solver | Solve `x(t) = u` by Newton–Raphson (8 iterations, stop at `|x(t) − u| < 1e-7`, skip if `|x'(t)| < 1e-6`), then bisection on `[0, 1]` (up to 32 steps) as fallback; return `y(t)`. Polynomial coefficients precomputed in `new`. | The WebKit `UnitBezier` approach: fast for well-behaved curves, guaranteed convergence for flat ones (`x1 = x2 = 0`). Error ≤ 1e-6 in `x` is far below a pixel at any realistic duration. |
| Retarget | `Animation::retarget(&mut self, to, now)`: if `to == self.to`, no-op; else `from = current(now)`, `start = now`, `to = to`, duration and curve unchanged (full duration again). | §7: never jump. Same-target no-op means a key repeat that re-requests the same layout does not restart the curve and stall motion. Full duration (not remaining) keeps short retargets from snapping. |
| `AnimationConfig` | `{ enabled: bool, duration: Duration, curve: Easing }`, `Default` = enabled, 150 ms, `EaseOutCubic`. `effective_duration()` returns `Duration::ZERO` when disabled. `Animation::start(config, from, to, now)` uses it. serde: `duration` as integer milliseconds (`duration_ms`). | §1: functional animations of 100–200 ms. `Duration`'s default serde form (`{secs, nanos}`) is hostile in config. Range limits (e.g. ≤ 1 s) are a step 7 `validate()` concern, not a type invariant. |
| `AnimationSet<K>` | `K: Eq + Hash + Clone`. `animate(key, from, to, now, config)`: existing entry → `retarget(to, now)`; else start from `from`. `current(&key, now) -> Option<Rect>`, `is_active(now) -> bool`, `active_keys(now)`, `prune(now)` drops finished entries (returns their keys), `remove(&key)`, `clear()`. Backed by `HashMap`. | The compositor needs exactly this per frame (§7, §10); writing it once here keeps step 8/9 thin and lets the retarget-through-set path be tested with a fake clock. `K` generic so step 8 can key by `WindowId` or by a scratchpad/overlay enum without this crate knowing `wm` types. |
| `from` on existing entry | Ignored when the key is already animating (retarget wins). | The caller's `from` is its last committed rect; mid-flight, the drawn rect is the truth. This is the retarget guarantee at collection level. |
| Errors | `AnimError::InvalidBezier { x1, y1, x2, y2 }` with `code() = "invalid_bezier"`, `thiserror`. | §13 pattern. Only constructor input can be invalid; evaluation is total. |
| serde | `Easing`, `CubicBezier`, `AnimationConfig` derive `Serialize + Deserialize` (`rename_all = "snake_case"`, externally tagged). `Animation` and `AnimationSet` do not (hold `Instant`). | Config (step 7) deserializes the curve and config. Live animations are runtime state; `StateSnapshot` reports targets, not motion. |

## Files created / modified

```
crates/locus-anim/Cargo.toml        deps: locus-core, euclid, serde, thiserror;
                                    dev: proptest, insta, serde_json
crates/locus-anim/src/
  lib.rs          #![forbid(unsafe_code)], module decls, re-exports
  easing.rs       Easing, CubicBezier (solver), apply
  animation.rs    Animation: start, current, progress, is_finished, retarget
  config.rs       AnimationConfig, ms serde helper
  set.rs          AnimationSet<K>
  error.rs        AnimError
crates/locus-anim/tests/
  common/mod.rs   proptest strategies (rects, durations, easings, beziers)
  animation.rs    ManualClock scenarios: start/mid/end, zero duration, retarget
  invariants.rs   proptest: endpoints, continuity, monotonicity, solver accuracy
  curves.rs       insta table of each curve sampled at 11 points
  snapshots/
```

Modified: `crates/locus-anim/Cargo.toml` only gains workspace deps already
declared (`euclid`, `serde`, `thiserror`, `insta`, `proptest`,
`serde_json`); no new root `[workspace.dependencies]`, no `deny.toml`
change expected. `docs/ARCHITECTURE.md` §7 (decisions above: `AnimationSet`,
`retarget` signature, `progress`, `CubicBezier` validity, ms serde),
`docs/implementation-plan.md` (step 4 status).

---

## Phase A — Easing

```rust
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing { Linear, EaseOutCubic, CubicBezier(CubicBezier) }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f64; 4]", into = "[f64; 4]")]
pub struct CubicBezier { x1: f64, y1: f64, x2: f64, y2: f64, /* coeffs */ }

impl Easing {
    pub fn apply(self, t: f64) -> f64;
}
impl CubicBezier {
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Result<Self, AnimError>;
    pub const EASE: Self;          // (0.25, 0.1, 0.25, 1.0)
    pub fn points(self) -> [f64; 4];
}
```

- `apply`: NaN → 0, clamp `t` to `[0, 1]`, return exact `0`/`1` at the
  ends, otherwise the curve.
- `PartialEq` on `CubicBezier` compares the four control points only
  (coefficients derived).
- `const EASE` built without `new` (known-valid literal), so no runtime
  `unwrap` in library code.

## Phase B — Animation

```rust
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    from: Rect<Logical>,
    to: Rect<Logical>,
    start: Instant,
    duration: Duration,
    curve: Easing,
}

impl Animation {
    pub fn new(from: Rect<Logical>, to: Rect<Logical>, start: Instant,
               duration: Duration, curve: Easing) -> Self;
    pub fn start(config: &AnimationConfig, from: Rect<Logical>,
                 to: Rect<Logical>, now: Instant) -> Self;
    pub fn current(&self, now: Instant) -> Rect<Logical>;
    pub fn progress(&self, now: Instant) -> f64;
    pub fn is_finished(&self, now: Instant) -> bool;
    pub fn retarget(&mut self, to: Rect<Logical>, now: Instant);
    pub fn from(&self) -> Rect<Logical>;
    pub fn to(&self) -> Rect<Logical>;
}
```

Methods take `Instant`, not `&dyn Clock`: callers read the clock once per
frame and evaluate every animation at the same instant, so all windows on
an output move in lockstep. Tests pass `clock.now()` from `ManualClock`.
§3's "`anim` takes `&dyn Clock`" is satisfied at the boundary (`wm` and
the compositor hold the clock); ARCHITECTURE.md §3/§7 wording updated.

`from == to` is a valid animation that is reported finished only after
its duration (keeps `AnimationSet` semantics uniform); callers that want
to skip it check equality before calling.

## Phase C — Config and set

```rust
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationConfig {
    pub enabled: bool,
    #[serde(rename = "duration_ms", with = "millis")]
    pub duration: Duration,
    pub curve: Easing,
}

#[derive(Debug)]
pub struct AnimationSet<K> { entries: HashMap<K, Animation> }

impl<K: Eq + Hash + Clone> AnimationSet<K> {
    pub fn new() -> Self;
    pub fn animate(&mut self, key: K, from: Rect<Logical>, to: Rect<Logical>,
                   now: Instant, config: &AnimationConfig);
    pub fn current(&self, key: &K, now: Instant) -> Option<Rect<Logical>>;
    pub fn is_active(&self, now: Instant) -> bool;
    pub fn active_keys(&self, now: Instant) -> impl Iterator<Item = &K>;
    pub fn prune(&mut self, now: Instant) -> Vec<K>;
    pub fn remove(&mut self, key: &K) -> Option<Animation>;
    pub fn clear(&mut self);
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

- `millis`: private serde module, `u64` milliseconds; deserializing
  rejects nothing (range checks are step 7).
- `animate` with a disabled config on a fresh key inserts a zero-duration
  entry: `current` returns `to` at once, `prune` removes it next frame.
  Same path, no special case (§7).
- `animate` on an existing key whose config changed in between keeps the
  entry's original duration and curve (config reload is deferred, §16).

---

## Tests

### Unit tests (in modules)

- `Easing::apply` at `0`, `1`, `-1`, `2`, `NaN` for every variant.
- `EaseOutCubic(0.5) == 0.875`.
- `CubicBezier::new` rejects NaN/∞ in any slot and `x` outside `[0, 1]`;
  accepts `y1 = -0.5`, `y2 = 1.5`; same through `serde_json::from_str`.
- `CubicBezier::new(0,0,1,1)` ≈ `Linear` within `1e-6` on a grid.
- CSS `ease` reference values (e.g. `x = 0.5 → y ≈ 0.8024`) within `1e-4`.
- Flat curve `(0, 0, 0, 1)` and steep `(1, 0, 1, 1)` converge (bisection
  path) without NaN.
- `AnimError::code` distinct `snake_case` (same pattern as `CoreError`).
- `AnimationConfig` serde: `{"enabled":true,"duration_ms":150,"curve":"ease_out_cubic"}`
  round-trips; missing fields take defaults.

### `tests/animation.rs` (`ManualClock`)

- Start → `from`; half duration with `Linear` → midpoint; end and after →
  `to` exactly (`assert_eq!`, not approx).
- `now` before `start` → `from`.
- Zero duration and disabled config → `to` at `start`, `is_finished`.
- Retarget at 50 %: `current` immediately after equals `current` just
  before; then reaches the new `to` one full duration later.
- Retarget to the same `to` keeps `start` (no restart).
- Rapid retarget chain (10 retargets 16 ms apart) never moves the rect
  more than one frame's worth between consecutive samples.
- `AnimationSet`: second `animate` on a key retargets (ignores `from`);
  `is_active` false after all durations; `prune` returns finished keys and
  leaves running ones; disabled config entry pruned on the next frame.

### `tests/invariants.rs` (proptest)

Strategies: rects with origin in `[-5000, 5000]` and size in `[0, 5000]`,
durations `0..=2000 ms`, all `Easing` variants with valid random beziers
(`x ∈ [0, 1]`, `y ∈ [-1, 2]`).

- `current(start) == from`, `current(start + d) == to` (exact).
- Sizes never negative for any `now`.
- For `y1, y2 ∈ [0, 1]`, `progress` is monotone non-decreasing in `now`
  and stays in `[0, 1]`.
- Solver: for random valid bezier and `u ∈ [0, 1]`, the solved `t`
  satisfies `|x(t) − u| < 1e-6`.
- Retarget continuity: for any animation, retarget instant and new `to`,
  `current(now)` before and after retarget differ by `< 1e-9`.
- `CubicBezier` serde round-trip preserves points.

Regression persistence via `FileFailurePersistence::Direct` into
`tests/proptest-regressions/` (step 2 lesson).

### `tests/curves.rs`

`insta` snapshot: a fixed-width table of `Linear`, `EaseOutCubic`,
`CubicBezier::EASE` and one overshoot curve sampled at `t = 0.0, 0.1, …,
1.0`, values to 4 decimals. Guards against an accidental change to any
curve's shape.

## Definition of done

- `cargo xtask ci` green natively and `make ci` green in the dev
  container (fmt, clippy `-D warnings`, `deps` DAG: `locus-anim` → `core`
  only, nextest + doctests, deny).
- Public API matches this plan or every difference is in the deviations
  table.
- Proptest suite passes at the default case count; any regression file
  committed.
- Snapshot reviewed and committed.
- `cargo doc -p locus-anim` builds without warnings; doc comments state
  endpoint exactness, retarget semantics (from current, full duration,
  same-target no-op), zero duration = disabled, CSS bezier semantics and
  the `x ∈ [0, 1]` rule.
- `docs/ARCHITECTURE.md` §7 (and the `&dyn Clock` line in §3) updated per
  decisions.
- Step 4 marked done in `docs/implementation-plan.md`.

## Open risks to watch during implementation

- **Velocity discontinuity on retarget:** restarting an ease-out curve
  from the current rect makes motion briefly decelerate then speed up
  again on every key repeat. Acceptable at 150 ms; if it looks jerky in
  step 9, add velocity-matching (springs or a bezier whose initial slope
  matches the current velocity) behind the same `retarget` API.
- **Float equality in tests:** endpoint checks are exact by construction;
  every interior comparison uses an epsilon. Do not compare interior
  rects with `assert_eq!`.
- **`AnimationRequest` shape (step 6):** `wm` may want to animate only
  origin (column slide) while size snaps (client-side resize lag). If so,
  extend with a per-animation `AnimateWhat { origin, size }` flag rather
  than a second type; keep it out of this step until step 6 shows the
  need.
- **Client resize vs. animated size:** an xdg client draws at its
  configured size, not at every interpolated size; animating size means
  scaling or cropping the buffer during flight. That is step 9's problem,
  but it may push step 6 to configure the final size at start and animate
  only position.
- **`Instant` in tests across platforms:** `ManualClock` bases on
  `Instant::now()` and adds offsets, so arithmetic never underflows; keep
  all test instants derived from it, never `Instant::now()` directly.
- **`HashMap` iteration order** in `active_keys`/`prune` is unspecified;
  tests compare sets, and the compositor must not depend on order (draw
  order comes from the arrangement, not the set).

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Deps include `euclid` | Not a direct dependency. | `Rect::lerp` is reachable through `locus_core::Rect`; nothing else from `euclid` is needed. |
| Solver accuracy proptest in `tests/invariants.rs` | `solver_inverts_x` lives in `easing.rs` unit tests (own regression file `proptest-regressions/easing.txt`). | The solver is private; testing it from outside would mean public `solve_t`/`sample_x` that no caller needs. |
| `Animation` accessors `from()`, `to()` | Also `start_time()`, `duration()`, `curve()`; `AnimationSet::get(&key)`. | Tests (and step 9 debugging) need to see that retarget restarts the clock and that an existing key keeps its config. |
| `CubicBezier` derives `Debug` | Manual `Debug` printing `CubicBezier(x1, y1, x2, y2)`. | The derived form dumped the six precomputed coefficients. |
| `serde_json` dev-dependency as declared | `features = ["float_roundtrip"]` on `locus-anim`'s dev-dependency. | The `bezier_serde_round_trips` proptest found that serde_json's default float parser is off by one ulp (`0.9221859476802853` → `…852`); the type's serde is exact. Regression seed committed. |
| `retarget_is_continuous` for any animation | Durations `1..=2000 ms`. | A zero-duration animation is at `to` at every instant, so retargeting it lands on the new `to` at once: that is the disabled path, not a discontinuity. |
| — | `Easing::apply` also maps `±∞` to the ends; tested. | Falls out of the clamp; worth pinning. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG, nextest 129/129 + doctests, deny). Natively: `cargo clippy
--workspace --all-targets -D warnings`, `cargo test -p locus-anim`,
`cargo doc -p locus-anim` with `-D warnings` green (`cargo nextest` not
installed natively). One insta snapshot (`curves__sampled_curves`)
reviewed: CSS `ease` at 0.5 = 0.8024, `EaseOutCubic` at 0.5 = 0.875, the
overshoot curve symmetric about 0.5. One proptest regression file
committed (serde float round-trip). Mutation check: making `retarget` keep
the old `from` fails two `tests/animation.rs` cases.
