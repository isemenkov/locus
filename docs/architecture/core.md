# Core data model (`locus-core`)

Every crate reads and writes these. No crate keeps a shadow copy of window
or workspace state.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(NonZeroU64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutputId(NonZeroU32);

/// 1-based everywhere: config, bar labels, IPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceNumber(NonZeroU8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceId { pub output: OutputId, pub number: WorkspaceNumber }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScratchpadName(Arc<str>);   // non-empty, no whitespace/control chars

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutputName(Arc<str>);       // non-empty

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayoutKind { #[default] Scroll, Stack, Grid }

#[derive(Clone, Debug)]
pub struct WindowProps {
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub role: WindowRole,
    pub parent: Option<WindowId>,
    pub min_size: Option<Size<Logical>>,
    pub max_size: Option<Size<Logical>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRole { Toplevel, Dialog }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnWidth { Proportion(Proportion), Fixed(NonZeroU32) }

pub struct Proportion(f32);            // finite, 0 < p <= 1

pub type Rect<U> = euclid::Rect<f64, U>;   // also Point, Size, Vector
pub type Scale = euclid::Scale<f64, Logical, Physical>;

pub const SCALE_RANGE: RangeInclusive<f64> = 0.25..=8.0;
pub const SCALE_DENOMINATOR: f64 = 120.0;   // wp_fractional_scale_v1
pub fn round_scale(scale: f64) -> f64;      // nearest valid scale
```

- Logical geometry is `f64` throughout. Scroll offsets, proportional
  widths, fractional scale and mid-animation rects are fractional; rounding
  to integer pixels happens only in the compositor.
- Validated newtypes (`Proportion`, `ScratchpadName`, `OutputName`,
  `Command`) have private fields, a `new() -> Result<_, CoreError>`, and
  `serde(try_from = ...)`, so invalid config or IPC input is rejected at
  deserialization and cannot reach `wm`.

- Geometry types (`Point`, `Size`, `Rect`) are `euclid` typed units with two
  unit markers, `Logical` and `Physical`. Mixing them is a compile error;
  conversion happens only through an output's `Scale`. This replaces
  morphly's "offsets are always PlainText-relative until the last step" rule
  with a type-level guarantee.
- IDs are newtypes over `NonZero*` (`Option<WindowId>` stays 8 bytes) and
  are never reused within a session.
- The range and step of a display scale live here once: config validation,
  `locusctl` and `ScaleChange::apply(current, original)` use them. `apply`
  always returns a finite scale in range and a multiple of 1/120 (given a
  valid `current` and `original`); a target that is not finite changes
  nothing.
- `Action` (the command vocabulary, [wm](wm.md)) and `Clock` live here too:

```rust
pub trait Clock { fn now(&self) -> Instant; }
```

  `locus-wm` and the compositor take `&dyn Clock`, so tests drive time
  deterministically (the role of morphly's `core.Clock`). `locus-anim`
  takes the `Instant` read from it once per frame, so every animation on an
  output is sampled at the same instant.

Invariants, stated once:

- Window order is a `Vec<Column>` (window + width) per workspace. Layouts
  read it and never reorder it. Only `wm` mutates it, and only in response to an `Action`.
- A window belongs to exactly one of: one workspace's track, one
  scratchpad, or the overlay set (dialogs). `wm` asserts this in debug
  builds after every transition.
- `StateSnapshot` (outputs, workspaces, overlays, scratchpads, focused
  output and window) lives here as plain `Serialize + Deserialize` data:
  the IPC `State` payload and `locusctl debug state` output. `wm` builds
  it; an `insta` JSON snapshot in `locus-core` guards its shape. Each
  `WorkspaceSnapshot` has `track: Option<TrackSnapshot>` (resolved widths,
  scroll, viewport, focus) while it is shown in the Scroll layout, equal
  to its last `TrackChanged`; absent in older input.
- Logical coordinates go up to `Rect<Logical>` inside the pure crates;
  `Physical` appears only in `locus-render` and `locus-compositor`.
- `hash::FastMap` and `FastSet`: `HashMap`/`HashSet` with a fast,
  deterministic hasher (rustc-hash 2's mixing step, no dependency) for
  maps keyed by compositor-assigned ids or config strings: the wm's
  window maps, `AnimationSet`, the render caches, the rule index. They
  do not resist hash flooding; client input such as an app id is only
  looked up in them, never inserted. SipHash cost about 14% of `handle`
  and of `resolve` (change 022).
