# Animation (`locus-anim`)

- `Animation { from: Rect<Logical>, to: Rect<Logical>, start: Instant, duration: Duration, curve: Easing }`.
  Easing is a small enum (`Linear`, `EaseOutCubic`, `CubicBezier(..)`), with
  no external easing crate. `CubicBezier` is CSS `cubic-bezier(x1, y1, x2, y2)`,
  validated at construction (finite, `x1, x2 ∈ [0, 1]`; `y` may overshoot),
  solved by Newton–Raphson with bisection fallback.
- `current(now)` returns `from`/`to` bit-for-bit at the endpoints and lerps
  origin and size (size clamped to `≥ 0`) in between; `progress(now)` exposes
  the eased scalar for non-rect uses (scrim alpha, scratchpad progress).
  Methods take `Instant`, not a clock: the caller reads its `Clock` once per
  frame.
- **Retargetable:** `retarget(to, now)` starts from the current interpolated
  rect, not from `from`, and runs the full duration again, so rapid key
  repeats never jump. Retargeting to the same `to` is a no-op.
- `AnimationSet<K>` is the keyed collection the compositor holds:
  `animate` (retargets an existing key, ignoring the caller's `from`),
  `current`, `is_active`, `active_keys`, `prune`. `K` is generic so the
  compositor can key by `WindowId` or an overlay/scratchpad enum.
- `wm` decides *what* animates (`Effect::StartAnimation`). `anim` computes
  *where it is now* at a given instant. The compositor asks for current rects
  at render time and keeps redrawing an output while any animation on it is
  active.
- Global `AnimationConfig { enabled, duration, curve }` is part of the
  config (`duration` serialized as `duration_ms`). Disabled means duration 0,
  which takes the same code path.
