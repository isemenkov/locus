# Step 1 Implementation Plan — Core

Detailed plan for the `locus-core` step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 3 (core data model), 6
(`Action`/`Effect` vocabulary), 11 (IPC wire shape), 13 (errors) and 14
(testing).

## Scope recap

Step 1 = the shared domain model every other crate speaks at its boundary:
ID newtypes over `NonZero*`, `euclid` geometry with `Logical`/`Physical`
units + `Scale`, `WindowProps`/`WindowRole`, `LayoutKind`, `ColumnWidth`,
`ScratchpadName`, the `Action` vocabulary and its argument types,
`StateChange`, `Clock` + a manual clock for tests. Plain data, constructors
that validate, `serde` on everything that crosses a process boundary. No
behaviour beyond tiny helpers (layout cycling, ID sequences, unit
conversion).

Out of scope: `Event`/`Effect`/`State` (step 5, they belong to `locus-wm`),
`Arrangement`/`Tile`/`LayoutStyle` (step 2), `Rule`/`Matcher` (step 3),
`Animation`/`Easing` (step 4), keys and modifiers (step 7, config), IPC
envelopes and topics (step 10).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Logical scalar | `f64` for all logical geometry: `pub type Rect<U> = euclid::Rect<f64, U>` (same for `Point`, `Size`, `Vector`). Rounding to integer pixels happens only in the compositor (configure sizes, physical placement). | Scroll offsets, proportional widths, fractional scale and mid-animation rects are fractional; an `i32` core would round at every stage and accumulate drift. Smithay's `i32` rects stay behind the step 8 translation boundary. |
| Units | Marker types `Logical`, `Physical`; `pub type Scale = euclid::Scale<f64, Logical, Physical>`. Only conversion path is `logical * scale`. | ARCHITECTURE.md §3: mixing units is a compile error. Checked by a `compile_fail` doctest. |
| Workspace numbering | One 1-based numbering everywhere: `WorkspaceNumber(NonZeroU8)`; `WorkspaceId { output: OutputId, number: WorkspaceNumber }` replaces `index: u8`. | Config (`.label(1, "web")`, `.workspace(1)`), bar labels and IPC all show 1-based numbers; a second 0-based index invites off-by-one bugs at every boundary. |
| Refs vs. names | Actions take refs that may be relative (`WorkspaceRef::{Number, Next, Prev}`, `OutputRef::{Name, Next, Prev, Dir(Direction)}`). Rules (step 3) take the absolute types (`WorkspaceNumber`, `OutputName`) directly. | A rule saying "send to next workspace" is meaningless; making it unrepresentable is cheaper than a validation error. ARCHITECTURE.md §5 `RuleEffects` fields change type accordingly. |
| Directions | `TrackDirection { Left, Right }` for `MoveColumn`; `Direction { Left, Right, Up, Down }` for outputs. | Track is 1D horizontal (§1); `MoveColumn(Up)` would be a silent no-op otherwise. |
| `FocusOutput` arg | `FocusOutput(OutputRef)` instead of `FocusOutput(Direction)`. | Design chat wants one "next monitor" key (`Super+Space`) as well as directional focus; `OutputRef` covers both, same type as `SendToOutput`. |
| Validated newtypes | `Proportion` (finite, `0 < p <= 1`), `ScratchpadName` (non-empty, no whitespace/control chars), `OutputName` (non-empty), `Command` (non-empty argv). Private fields, `new() -> Result<_, CoreError>`, `serde(try_from = ...)` so invalid IPC/config input is rejected at deserialization. `ColumnWidth::Fixed(NonZeroU32)`. | Parse, don't validate (§8): an invalid width or empty command cannot reach `wm`. |
| serde | `serde` with `derive` is a normal dependency; `euclid` with its `serde` feature. IDs `#[serde(transparent)]`; unit enums `rename_all = "snake_case"`; `Action` adjacently tagged `#[serde(tag = "type", content = "args", rename_all = "snake_case")]`. | `Action` crosses IPC (§11) and config later derives `Deserialize` (§8). Internal tagging cannot carry newtype variants of unit enums (`SetLayout(LayoutKind)`); adjacent tagging handles every variant shape. |
| `non_exhaustive` | Not used in `locus-core`. | All consumers are workspace crates; exhaustive matches in `wm`/`ipc` are what catch a new `Action` variant. IPC adds `non_exhaustive` on its own wire enums (§11). |
| ID allocation | `IdSequence<T>` with `next() -> T`, starting at 1, `checked_add` on overflow returning `CoreError::IdsExhausted`. | IDs are never reused within a session (§3); the compositor (step 8) and test fixtures share one allocator instead of each counting by hand. |
| Clock | `trait Clock { fn now(&self) -> Instant; }`, `SystemClock`, and `ManualClock` (base `Instant` + `Cell<Duration>`, `advance`, `set`). `ManualClock` is always compiled, no feature flag. | `Instant` cannot be constructed from a number; offset-from-base is the only portable fake. A feature flag would need every dev-dependency to enable it; the type is ~30 lines. |
| `StateChange` | Core-owned enum: `WorkspaceFocused`, `LayoutChanged`, `FocusChanged`, `TitleChanged`, `TrackChanged`, `ScratchpadChanged`, `Urgent`, `OutputsChanged`. Payloads use core types only (`TrackSnapshot { columns: Vec<ColumnInfo>, scroll, viewport_width, focused }`). | It is the single source for `Effect::Broadcast` (step 5) and IPC `Event`s (step 10); the bar's minimap needs column widths + viewport (§12). Variants may grow in steps 5–6; that is cheap while all users are in-tree. |
| X11 role | None. `WindowRole` is `{ Toplevel, Dialog }`; no `Xwayland`/`X11Kind`. | XWayland support (step 15) goes through `xwayland-satellite`, which presents X11 windows as ordinary `xdg_toplevel`s. Locus could still mark them (satellite is one client Locus spawned, identifiable by pid), but nothing needs that yet; a `from_xwayland: bool` on `WindowProps` can be added if a rule ever does. ARCHITECTURE.md §3 updated. |
| Errors | One `thiserror` enum `CoreError` with stable `code() -> &'static str`. | §13. |

## Files created / modified

```
crates/locus-core/Cargo.toml          deps: euclid, serde, thiserror; dev: serde_json, insta
crates/locus-core/src/
  lib.rs          #![forbid(unsafe_code)], module decls, flat re-exports
  id.rs           WindowId, OutputId, WorkspaceNumber, WorkspaceId, IdSequence
  geometry.rs     Logical, Physical, Point/Size/Rect/Vector<U> aliases, Scale
  window.rs       WindowProps, WindowRole
  layout.rs       LayoutKind, ColumnWidth, Proportion, WidthDelta, ScrollOffset
  names.rs        ScratchpadName, OutputName
  action.rs       Action, TrackDirection, Direction, WorkspaceRef, OutputRef, Command
  change.rs       StateChange, TrackSnapshot, ColumnInfo, ScratchpadStatus
  clock.rs        Clock, SystemClock, ManualClock
  error.rs        CoreError
crates/locus-core/tests/action_wire.rs   serde snapshot + round-trip suite
crates/locus-core/tests/snapshots/       insta snapshots
```

Modified: root `Cargo.toml` (`[workspace.dependencies]`: `euclid`,
`serde`, `thiserror`, `serde_json`, `insta`), `clippy.toml`
(`disallowed-methods` for `euclid` unit erasure), `docs/ARCHITECTURE.md`
(decisions above), `docs/implementation-plan.md` (step 1 status).

---

## Phase A — Dependencies

Root `[workspace.dependencies]`, versions current at implementation time:

```toml
euclid = { version = "<current>", default-features = false, features = ["std", "serde"] }
serde = { version = "<current>", features = ["derive"] }
thiserror = "<current>"
serde_json = "<current>"
insta = { version = "<current>", features = ["json"] }
```

- `cargo xtask deps` must stay green: none of these reach the forbidden
  list. `cargo xtask deny` must stay green: all MIT/Apache-2.0
  (`unicode-ident` already covered by `Unicode-3.0`).
- `locus-core` gets no `tracing`; it has nothing to log.

---

## Phase B — IDs and geometry

### `id.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowId(NonZeroU64);

pub struct OutputId(NonZeroU32);           // same derives
pub struct WorkspaceNumber(NonZeroU8);     // same derives, 1-based

pub struct WorkspaceId { pub output: OutputId, pub number: WorkspaceNumber }

pub struct IdSequence<T> { next: u64, _marker: PhantomData<fn() -> T> }
impl<T: FromRawId> IdSequence<T> { pub fn next(&mut self) -> Result<T, CoreError>; }
```

- `from_raw(NonZero*)` / `get()` on each ID; `Display` as the bare number
  (logs, `locusctl`).
- `WorkspaceNumber::new(u8) -> Option<Self>` for the 1-based user value.
- `FromRawId` is a sealed trait implemented for `WindowId` and `OutputId`.

### `geometry.rs`

```rust
pub enum Logical {}
pub enum Physical {}
pub type Point<U> = euclid::Point2D<f64, U>;
pub type Size<U> = euclid::Size2D<f64, U>;
pub type Rect<U> = euclid::Rect<f64, U>;
pub type Vector<U> = euclid::Vector2D<f64, U>;
pub type Scale = euclid::Scale<f64, Logical, Physical>;
```

- Uninhabited marker enums: zero-size, cannot be constructed by accident.
- No wrapper methods; `euclid`'s own API (`rect * scale`) is the surface.
  Its unit-erasing escape hatches are banned outside the compositor (see
  risks).

---

## Phase C — Window, layout and name types

### `window.rs`

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowProps {
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub role: WindowRole,
    pub parent: Option<WindowId>,
    pub min_size: Option<Size<Logical>>,
    pub max_size: Option<Size<Logical>>,
}

pub enum WindowRole { Toplevel, Dialog }
```

- `WindowProps::toplevel(app_id)` convenience constructor for tests and
  rule examples; `with_title`, `with_parent`, `with_fixed_size` builders.
- No X11 role: X11 windows arrive via `xwayland-satellite` as normal
  toplevels; marking them is deferred until needed (see decisions).

### `layout.rs`

```rust
pub enum LayoutKind { #[default] Scroll, Stack, Grid }
impl LayoutKind {
    pub const ALL: [Self; 3];
    pub fn next(self) -> Self;   // cycle order = ALL order, wraps
}

pub struct Proportion(f32);      // 0 < p <= 1, finite
pub enum ColumnWidth { Proportion(Proportion), Fixed(NonZeroU32) }
pub enum WidthDelta { Proportion(f32), Pixels(i32) }
pub struct ScrollOffset(pub f64);
```

- `ColumnWidth::FULL` = `Proportion(1.0)`, the scroll default (§1).
- `WidthDelta` is unvalidated on purpose: the result is clamped by `wm`
  when applied, and a delta of any sign is meaningful.
- `ScrollOffset` stays a plain `f64` newtype: clamping depends on track
  extent, which only `layout` knows.

### `names.rs`

`ScratchpadName(Arc<str>)` and `OutputName(Arc<str>)`: `new(impl
Into<Arc<str>>) -> Result<Self, CoreError>`, `as_str()`, `Display`,
`Borrow<str>` (map lookups by `&str`), `serde(try_from = "String", into =
"String")`.

---

## Phase D — Action vocabulary

### `action.rs`

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "args", rename_all = "snake_case")]
pub enum Action {
    FocusNext,
    FocusPrev,
    MoveColumn(TrackDirection),
    ResizeColumn(WidthDelta),
    SetColumnWidth(ColumnWidth),
    SetLayout(LayoutKind),
    CycleLayout,
    FocusWorkspace(WorkspaceRef),
    SendToWorkspace { target: WorkspaceRef, follow: bool },
    FocusOutput(OutputRef),
    SendToOutput { target: OutputRef, follow: bool },
    ToggleScratchpad(ScratchpadName),
    Close,
    Spawn(Command),
    Quit,
}

pub enum WorkspaceRef { Number(WorkspaceNumber), Next, Prev }
pub enum OutputRef { Name(OutputName), Next, Prev, Dir(Direction) }

pub struct Command { argv: Vec<String> }   // non-empty
impl Command {
    pub fn new<I, S>(argv: I) -> Result<Self, CoreError>;
    pub fn program(&self) -> &str;
    pub fn args(&self) -> &[String];
}
```

- `Command` carries no environment or working directory yet; spawning
  semantics (inherit env, `LOCUS_SOCKET` export) are step 8. Adding an
  optional field later is wire-compatible.
- Whether `Next`/`Prev` wrap is a `wm` decision (step 5), not encoded here.
- Exact JSON shape of every variant is pinned by `insta` (Tests).

---

## Phase E — State changes, clock, errors

### `change.rs`

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateChange {
    WorkspaceFocused { workspace: WorkspaceId },
    LayoutChanged { workspace: WorkspaceId, layout: LayoutKind },
    FocusChanged { window: Option<WindowId> },
    TitleChanged { window: WindowId, title: Option<String> },
    TrackChanged { workspace: WorkspaceId, track: TrackSnapshot },
    ScratchpadChanged { name: ScratchpadName, status: ScratchpadStatus },
    Urgent { window: WindowId },
    OutputsChanged { outputs: Vec<OutputInfo> },
}

pub struct TrackSnapshot {
    pub columns: Vec<ColumnInfo>,
    pub scroll: ScrollOffset,
    pub viewport_width: f64,
    pub focused: Option<WindowId>,
}
pub struct ColumnInfo { pub window: WindowId, pub width: f64 }
pub enum ScratchpadStatus { Closed, Pending, Open, Urgent }
pub struct OutputInfo { pub id: OutputId, pub name: OutputName, pub focused: bool }
```

- All struct variants, so internal tagging works and the IPC layer can
  re-export or wrap them without reshaping.
- Column widths are resolved logical pixels, not `ColumnWidth`: the bar
  draws proportions of the track and must not reimplement layout.

### `clock.rs`

```rust
pub trait Clock { fn now(&self) -> Instant; }

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

#[derive(Debug)]
pub struct ManualClock { base: Instant, offset: Cell<Duration> }
impl ManualClock {
    pub fn new() -> Self;
    pub fn advance(&self, by: Duration);
    pub fn elapsed(&self) -> Duration;
}
```

- `advance` takes `&self` so a test can hold `&dyn Clock` for the system
  under test and still move time.

### `error.rs`

```rust
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CoreError {
    #[error("proportion must be finite and in (0, 1], got {0}")]
    InvalidProportion(f32),
    #[error("scratchpad name {0:?} must be non-empty without whitespace or control characters")]
    InvalidScratchpadName(String),
    #[error("output name must be non-empty")]
    EmptyOutputName,
    #[error("command must have at least a program")]
    EmptyCommand,
    #[error("id space exhausted")]
    IdsExhausted,
}
impl CoreError { pub fn code(&self) -> &'static str; }  // "invalid_proportion", ...
```

---

## Tests

Unit tests next to each module, integration suite for the wire format:

- **IDs:** `size_of::<Option<WindowId>>() == 8`,
  `size_of::<Option<OutputId>>() == 4`; `IdSequence` yields 1, 2, 3 and
  never repeats; sequence started near `u64::MAX` returns `IdsExhausted`
  instead of wrapping; `WorkspaceNumber::new(0)` is `None`.
- **Geometry:** `Rect<Logical> * Scale(1.5)` gives the expected
  `Rect<Physical>`; `compile_fail` doctest adding a `Size<Logical>` to a
  `Size<Physical>`.
- **Layout types:** `LayoutKind::next` cycles through `ALL` and wraps;
  `Proportion::new` accepts `1.0` and `f32::MIN_POSITIVE`, rejects `0.0`,
  `-0.1`, `1.01`, `NaN`, `inf`.
- **Names / Command:** empty, whitespace-containing and control-char
  scratchpad names rejected; `Command::new(Vec::<String>::new())` rejected;
  each rejection also checked through `serde_json::from_str` (invalid
  input fails deserialization, not later).
- **Clock:** `ManualClock::advance` moves `now()` by exactly the duration;
  two reads without advance are equal.
- **`CoreError::code`:** every variant has a distinct `snake_case` code.
- **Wire format (`tests/action_wire.rs`):** one fixture value per `Action`
  variant and per `StateChange` variant, serialized with
  `insta::assert_json_snapshot!` and round-tripped through `serde_json`.
  Fixture builders are written as an exhaustive `match` (no `_` arm) on a
  witness value, so adding a variant without a fixture is a compile error.

## Definition of done

- `cargo xtask ci` green natively and `make ci` green in the dev
  container (lint incl. `deps`, nextest + doctests, deny).
- `locus-core` public API matches this plan or every difference is in the
  deviations table.
- Every `pub` item has a doc comment where its meaning is not obvious from
  the name (units, 1-based numbering, validation rules), and `cargo doc
  -p locus-core` builds without warnings.
- Snapshots reviewed and committed.
- `docs/ARCHITECTURE.md` updated: §3 code block (`WorkspaceNumber`,
  geometry aliases, `f64` logical scalar, validated newtypes), §5
  `RuleEffects` field types (`WorkspaceNumber`, `OutputName`), §6 `Action`
  (`TrackDirection`, `FocusOutput(OutputRef)`), §7 `Rect` unit, §3
  `WindowRole` without `Xwayland` (done with this plan).
- Step 1 marked done in `docs/implementation-plan.md`.

## Open risks to watch during implementation

- **`euclid` escape hatches:** `cast_unit()` and `Rect::from_untyped`
  silently change units. `clippy.toml` `disallowed-methods` bans
  `cast_unit`, `to_untyped`, `from_untyped` workspace-wide; step 8 allows
  them on individual items in `locus-compositor` with a reason. Check that
  the paths resolve (clippy warns on unknown disallowed paths).
- **`f32` in `Proportion` vs `f64` geometry:** mixed precision needs
  explicit `f64::from`; pedantic `cast_*` lints will flag any `as`.
  Switch `Proportion` to `f64` if conversions clutter step 2.
- **`PartialEq` only on `Action`/`WindowProps`** (floats inside): no
  `HashMap<Action, _>`. Config's duplicate-binding check keys on
  `(mods, keysym)`, so this should not bite; revisit if it does.
- **Adjacent tagging verbosity:** `{"type":"focus_next"}` stays short, but
  `{"type":"send_to_workspace","args":{"target":{"number":2},"follow":true}}`
  is long for hand-written `socat` use. `locusctl` hides it; the snapshot
  review in this step is the moment to change representation cheaply.
- **`StateChange` growth:** steps 5, 6 and 11 will likely need more
  payload (window list per workspace, urgent workspace flags). Expected;
  each addition updates the snapshots and, after step 10, bumps
  `PROTOCOL_VERSION` per §11.
- **Pedantic `must_use_candidate` / `missing_errors_doc`** will fire on
  most constructors. Add `#[must_use]` and `# Errors` sections rather than
  relaxing the lints.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `IdSequence::next` | Same name, with `#[expect(clippy::should_implement_trait)]`. | It returns `Result`, so `Iterator` does not fit; the name reads naturally at call sites. |
| `ManualClock::{new, advance, elapsed}` | Adds `set(elapsed)`, `Default`. | `set` was listed in the decisions table; `Default` is required by `clippy::new_without_default`. |
| — | `Proportion::FULL`, `Proportion::get`, `ColumnWidth: Default` (= `FULL`), `WorkspaceNumber::from_raw`. | Needed to build `ColumnWidth::FULL` as a `const` and to read values back; fixtures build numbers from `NonZeroU8`. |
| `clippy.toml` bans unit erasure | Banned on `Point2D`, `Size2D`, `Vector2D` and `Rect` (`cast_unit`, `to_untyped`, `from_untyped`). | Paths verified to resolve: a scratch crate using them gets `disallowed_methods` warnings. |

## Status

Done. `make ci` green in the dev container; natively `cargo xtask lint`
and `cargo test -p locus-core` green (nextest/deny not installed on the
host).
