# Locus — Architecture

Kept in sync as code lands. No code exists yet; this is the target shape the
Cargo workspace gets scaffolded into. Product background:
[design chat](chat-Rust%20Linux%20Window%20Manager%20Design.txt) (feature
decisions), [HCI evaluation](<Beyond the Floating Window_ An HCI Evaluation of the 'Locus' Paradigm’s Promise and Perils.markdown>)
(risks), [crate research](<Building Locus_ An Architectural Blueprint for a Scroll-Track Wayland Compositor in Rust.markdown>)
(dependency stack).

Structural model borrowed from `~/code/morphly` (Go): one shared
domain-model package, stage packages that never import each other, one
composition root that alone wires them, data-driven rules that carry their
own test examples, and loud validation at load time. Here it is upgraded to
idiomatic Rust: crate boundaries make the dependency DAG a compile error
rather than a convention, the window-management core is pure and
side-effect-free (functional core / imperative shell), and Smithay is
quarantined in one adapter crate.

## 1. Product scope (what the architecture must serve)

Decisions already made in the design discussion, restated as constraints:

| Area | Decision |
| --- | --- |
| Tiling | Strict. Regular toplevels never float. Only dialogs/transients float, as centered overlays. |
| Layouts | `Scroll` (default), `Stack`, `Grid`. Fullscreen is not a layout (merged into Stack). Per-workspace; cycle + direct select; switching keeps order and focus. |
| Scroll track | Horizontal 1D. Windows always full height (no vertical resize). Default width = full output width, horizontally resizable. New windows append at the end. Manual reorder. Hard stops at both ends. Closing a middle window slides neighbours together. |
| Workspaces | Configurable count, exist when empty, numbered + optional label/icon. Each remembers layout, scroll position, window order, focus. |
| Multi-monitor | Independent workspace pool per output. Windows movable between outputs. Output focus is its own shortcut. |
| Scratchpads | Multiple, named, each with its own shortcut. Fullscreen overlay, always on top, slides down. Global or per-output. Shown in the bar as closed/open/urgent indicators. |
| Navigation | Focus next at the end of the track does nothing (no wrap). |
| Bar | First-class navigator. Native Rust core widgets (workspaces + minimap + scratchpad indicators, layout, title, tray, volume, battery, network, clock, MPRIS) + custom script/IPC widgets. Qtile-style decorations (powerline, pills). Font stacks with fallbacks, per-widget overrides. Tray context menus (`com.canonical.dbusmenu`) drawn by the bar in popups of its layer surface. |
| Config | dwl-style: Rust code compiled into the binary. |
| State | Stateless across restarts; full workspace memory within a session. |
| Visuals | Configurable gaps, borders, rounded corners, colours (manual or system theme). Short functional animations (100–200 ms). |
| IPC | Socket API + `locusctl` CLI; bar and scripts are clients. |

The HCI evaluation flags "stateless vs. deep memory" as a contradiction. The
architecture resolves it explicitly: memory lives in the in-process `State`
for the session's lifetime; nothing is persisted to disk; after restart,
autostart + window rules rebuild placement. No hidden state file.

## 2. Workspace layout

```
locus/
  Cargo.toml                  workspace root: members, [workspace.dependencies], [workspace.lints]
  rust-toolchain.toml         pinned stable toolchain (same version as docker/dev)
  LICENSE-MIT, LICENSE-APACHE dual license
  deny.toml                   cargo-deny: license allowlist, advisories, duplicate versions
  crates/
    locus-core/               domain model shared by every crate (no I/O, no Smithay)
    locus-layout/             pure layout algorithms: Scroll, Stack, Grid, overlay placement
    locus-rules/              window-rule engine: matchers, compiled RuleSet, example replay
    locus-anim/               animation clock, easing, geometry interpolation
    locus-wm/                 window-management state machine: State + Event → Effects
    locus-config/             config schema, builder API, validation → ValidConfig
    locus-ipc/                wire protocol: requests, replies, events, framing, client
    locus-render/             draw plan (pure) + GLES elements: borders, rounded clips, scrim, damage
    locus-compositor/         Smithay adapter: event loop, backends, protocols, input, effect executor
    locus-bar/                bar client: widget engine, providers, layer-shell transport
    locus-wallpaper/          wallpaper client: per-workspace images on the background layer
    locus/                    composition root: `run(config)`, default config, `locus` binary
    locusctl/                 CLI binary over locus-ipc
  config-template/            starter user-config crate (copied to ~/.config/locus); own [workspace],
                              tested by `cargo xtask template` against the checkout
  xtask/                      dev automation: lint, test, deny, deps (DAG check), snap, template, ci, run-nested
  docs/
```

### Dependency DAG

```
                        locus-core
        ┌──────────┬───────┼─────────┬──────────┐
   locus-layout  locus-rules  locus-anim  locus-ipc
        └──────────┴───┬───┴─────────┘          │
                    locus-wm                    │
                       │                        │
                  locus-config ─────────────────┤
          ┌────────────┼──────────────┐         │
   locus-render ─▶ locus-compositor  locus-bar ──┤
                       │             locus-wallpaper ┘
                       │
                     locus  (composition root)        locusctl ── locus-ipc
```

Resolved edges (the exact table lives in `xtask/src/deps.rs`):

| Crate | Workspace deps |
| --- | --- |
| `locus-core` | — |
| `locus-layout`, `locus-rules`, `locus-anim`, `locus-ipc` | core |
| `locus-wm` | core, layout, rules, anim |
| `locus-config` | core, wm (no `ipc` edge; `rules`, `layout`, `anim` types come through `locus_wm::{rules, layout, anim}` re-exports) |
| `locus-render` | core, config, wm (reads `Scene` and `AnimationSet`) |
| `locus-compositor` | core, wm, config, render, ipc (`frame.rs` asks `locus-render` for the draw plan) |
| `locus-bar` | core, config, ipc |
| `locus-wallpaper` | core, config, ipc |
| `locus` | core, config, compositor (the bar and the wallpaper are spawned by binary name, not linked) |
| `locusctl` | core, ipc |

Rules (the morphly "only `pipeline` imports every stage" rule). Cargo only
rejects cycles, so `cargo xtask deps` (part of `xtask lint`) enforces the
rest from `cargo metadata`: every workspace edge must be in the table above,
and pure crates must not reach `smithay`, `calloop*`, `wayland-*`, `winit`,
`tokio`, `zbus`, `pipewire*`, `nix`, `rustix` or `mio` through normal/build
dependencies, transitively (dev-dependencies are exempt):

- `locus-core` depends on nothing in the workspace. Every other crate
  speaks `locus-core` types at its boundary.
- Pure crates (`core`, `layout`, `rules`, `anim`, `wm`, `config`, `ipc`)
  never depend on Smithay, calloop, wayland-*, or any I/O crate. They build
  and test on any machine in seconds.
- Sibling pure crates do not depend on each other except where the DAG above
  shows (`wm` composes `layout`/`rules`/`anim`). `layout` never knows about
  rules; `rules` never knows about layouts.
- Only `locus-compositor` touches Smithay, apart from `locus-render`'s
  `gles` feature (Smithay's GLES renderer types, enabled by the
  compositor's `winit` feature); only `locus-render` contains GPU code;
  only `locus-bar` touches D-Bus/PipeWire/sysfs; only `locus-wallpaper`
  decodes images. Without `gles`,
  `locus-render` is pure and builds with no Smithay.
- Only the `locus` crate wires the compositor, the client supervisors, the IPC
  server and the config together. It contains no logic of its own.
- `locus-ipc` depends only on `locus-core` + `serde`, so third-party tools
  can depend on it without pulling in the compositor.

### Workspace-wide settings

```toml
[workspace]
resolver = "3"
members = ["crates/*", "xtask"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.99"
license = "MIT OR Apache-2.0"
publish = false

[workspace.lints.rust]
unsafe_code = "deny"
missing_debug_implementations = "warn"
unreachable_pub = "warn"

[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "warn"
```

- `rust-version` tracks the `rust-toolchain.toml` pin and is bumped with it.
  Resolver 3 is MSRV-aware, so an older `rust-version` would make Cargo pick
  older dependency versions for a toolchain nothing tests.
- `module_name_repetitions` is not listed: Clippy moved it to `restriction`,
  so `pedantic` no longer enables it.
- CI runs clippy with `-D warnings`, so every pedantic lint and
  `expect_used` are effectively errors outside tests (`clippy.toml` allows
  `unwrap`/`expect` in tests). A relaxed lint goes into
  `[workspace.lints.clippy]` with a reason, never a file-level `allow`.

- Every crate sets `[lints] workspace = true`. Pure crates add
  `#![forbid(unsafe_code)]`. `locus-render`/`locus-compositor` may
  `#[allow(unsafe_code)]` on individual items, each with a `// SAFETY:` note.
- All third-party versions live once in `[workspace.dependencies]`; member
  crates write `smithay = { workspace = true, features = [...] }`.
- `cargo-deny` enforces the permissive-license policy from the crate research
  (MIT/Apache-2.0/BSD/ISC/Zlib; GPL/LGPL flagged) in CI and bans `tokio`
  (calloop only, sections 9 and 12).

## 3. Core data model (`locus-core`)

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
- `Action` (the command vocabulary, section 6) and `Clock` live here too:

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

## 4. Layout engine (`locus-layout`)

Pure functions from "what is on this workspace" to "where each thing goes":

```rust
pub struct Column { pub window: WindowId, pub width: ColumnWidth }

pub struct WorkspaceView<'a> {
    pub columns: &'a [Column],
    pub focus: Option<WindowId>,
    pub scroll: ScrollOffset,
    pub style: &'a LayoutStyle,
}

pub struct Tile { pub window: WindowId, pub rect: Rect<Logical>, pub visible: bool }

pub struct Arrangement {
    pub tiles: Vec<Tile>,
    pub scroll: ScrollOffset,
    pub track_extent: Option<f64>,
}

pub struct LayoutStyle { inner_gap: f64, outer_gap: f64 } // validated, serde(try_from)

pub fn arrange(kind: LayoutKind, view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement;
pub fn resolve_width(width: ColumnWidth, area: Rect<Logical>, style: &LayoutStyle) -> f64;
pub fn place_overlay(dialog: Size<Logical>, parent: Option<Rect<Logical>>, area: Rect<Logical>) -> Rect<Logical>;
pub fn place_scratchpad(area: Rect<Logical>, progress: f64) -> Rect<Logical>;
```

- **Closed set → enum dispatch.** `LayoutKind` is an enum and `arrange`
  matches on it. No `dyn Layout` trait objects: the set of layouts is a
  product decision, not a plugin point. A trait can be introduced later if
  user-defined layouts become a requirement; it would wrap the same functions.
- **Columns** carry window and width together, so a window without a width
  (or a stale width) is unrepresentable; `wm` stores `Vec<Column>` as the
  workspace order. `resolve_width` turns `Proportion(p)` into
  `p·(usable + inner_gap) − inner_gap` (`usable = area.width − 2·outer_gap`)
  and clamps every width to `[1, usable]`; `wm` uses it for pixel resizes
  and `TrackSnapshot`.
- **Scroll:** columns laid left to right using `ColumnWidth`, gaps from
  `LayoutStyle`, all full height. Off-screen columns keep their real track
  position; `visible` = the column overlaps the area horizontally. `scroll`
  is clamped to `[0, track_extent - area.width]` (hard stops). When focus changes, the
  offset moves the minimum amount needed to bring the focused column fully
  into view, keeping the outer gap beside it. `arrange` returns the clamped
  offset; `wm` stores it back (workspace scroll memory). Stack and Grid
  pass `scroll` through unchanged, so switching back restores it.
- **Stack:** the focused (top) window gets `area` inset by the outer gap;
  the others are kept in order with the same rect and `visible: false`, so
  clients keep a stable configure size (a zero size would tell them to pick
  their own), the compositor skips drawing them and the bar still lists
  them.
- **Grid:** balanced `ceil(sqrt(n))` columns, rows filled in track order;
  the last, partial row stretches its cells to the full width.
- **Overlay / scratchpad:** `place_overlay` centers on the parent (or the
  area), shrinks to fit and shifts inside `area`. `place_scratchpad` is
  linear in `progress ∈ [0, 1]` (0 = just above `area`); easing is `anim`'s.
- **Total functions:** layout never fails; degenerate areas (less than 1 px
  after gaps) collapse sizes to 0 instead of panicking. Only
  `LayoutStyle::new` returns `LayoutError`.
- `Arrangement` is plain data (`Debug + PartialEq + serde`), so it is
  snapshot-testable and can be dumped over IPC for debugging.

Tests: `proptest` invariants (tiles inside the track, no overlaps, order
preserved, offset inside the hard stops, focused column fully visible) plus
`insta` snapshots that render arrangements as ASCII strips for review.

## 5. Window rules (`locus-rules`)

The analogue of morphly's declarative rule engine: rules are data, compiled
and validated once, and every rule carries examples that run as tests.

```rust
pub struct RuleName(Arc<str>); // non-empty, no control chars, unique per set

pub struct Rule {
    pub name: RuleName,
    pub when: Matcher,
    pub then: RuleEffects,
    pub examples: Vec<RuleExample>,
}

pub enum Matcher {
    AppId(Pattern),
    Title(Pattern),
    Role(WindowRole),
    All(Vec<Matcher>),
    Any(Vec<Matcher>),
    Not(Box<Matcher>),
}

pub enum Pattern { Exact(String), Glob(String), Regex(String) }

pub struct RuleEffects {
    pub workspace: Option<WorkspaceNumber>,
    pub output: Option<OutputName>,
    pub layout: Option<LayoutKind>,
    pub width: Option<ColumnWidth>,
    pub scratchpad: Option<ScratchpadName>,
    pub as_dialog: Option<bool>,
    pub focus: Option<bool>,
}

pub struct RuleExample { pub props: WindowProps, pub should_match: bool }

pub struct ResolvedPlacement {
    pub effects: RuleEffects,
    pub matched: Vec<RuleName>, // declaration order
}

pub struct RuleSet { /* compiled: regex::Regex, globset, prefilter index */ }

impl RuleSet {
    pub fn compile(rules: Vec<Rule>) -> Result<Self, RuleErrors>;
    pub fn empty() -> Self;
    pub fn resolve(&self, props: &WindowProps) -> ResolvedPlacement;
}
```

- **Fail loudly at compile time:** `compile` collects every problem, each
  naming its rule, into `RuleErrors` (one `RuleError` per problem, stable
  `code()`): empty or duplicate name, invalid regex/glob, empty `All`/`Any`,
  a rule with no effect, `scratchpad` together with `workspace`/`output` in
  one rule, no example with `should_match`, or an example its own matcher
  disagrees with. A compiled `RuleSet` therefore has verified examples by
  construction; the config template's test suite reaches them through
  `validate()` → `compile`, so `cargo test` in `~/.config/locus` catches a
  bad rule before the user rebuilds.
- **Pattern semantics:** all case-sensitive. `Exact` and `Glob` match the
  whole string (glob `*` also crosses `/`); `Regex` is unanchored, with
  `^…$` and `(?i)` inline. A pattern never matches an absent property, so
  `Not(AppId(_))` matches a window without an app id.
- **Deterministic resolution:** every matching rule applies in declaration
  order, and a later rule's `Some(_)` field overrides an earlier one. There
  is no hidden priority score.
- **Prefilter:** each rule's *required app ids* are computed (`Exact`
  app id → itself; `All` → the first child that has a set; `Any` → the
  union if every child has one; anything else → none). Rules with a set are
  indexed under each id. Of the rest, each rule's *required title regex*
  (`Title` `Regex` → itself; `Title` `Exact` → `^escaped$`; `All` → the
  first child that has one; `Any` → the alternation of its children's,
  each in a group so flags stay inside, if every child has one; anything
  else, globs included → none) goes into one `RegexSet`, and the rules
  without either are always evaluated. A window evaluates its app id's
  bucket, the always-evaluated rules and the rules whose title regex the
  set matched, by declaration index, so the result is identical to a full
  scan. A set over the size limit falls back to evaluating those rules
  always. Budget: under 5 µs at 1000 rules, half app ids and half title
  regexes (step 16: 0.4 µs).
- The `regex` crate (linear time, no backtracking) is the only regex
  engine. Look-around is intentionally unavailable.

## 6. Window-management core (`locus-wm`)

The "brain": a deterministic state machine with no I/O.

```rust
pub struct State { /* outputs, workspace pools, scratchpads, overlays, focus, ... */ }

pub enum Event {
    Action(Action),
    WindowMapped { id: WindowId, props: WindowProps },
    WindowUnmapped(WindowId),
    WindowPropsChanged { id: WindowId, props: WindowProps },
    WindowSizeChanged { id: WindowId, size: Size<Logical> },   // dialogs only
    OutputAdded { id: OutputId, name: OutputName, area: Rect<Logical>, scale: Scale },
    OutputRemoved(OutputId),
    OutputChanged { id: OutputId, area: Rect<Logical>, scale: Scale },
    Urgent(WindowId),
    Tick,
}

pub enum Action {
    FocusNext, FocusPrev,
    FocusWindow(WindowId),   // wire {"type":"focus_window","args":3}
    MoveColumn(TrackDirection),
    ResizeColumn(WidthDelta), SetColumnWidth(ColumnWidth),
    SetLayout(LayoutKind), CycleLayout,
    FocusWorkspace(WorkspaceRef),
    SendToWorkspace { target: WorkspaceRef, follow: bool },
    FocusOutput(OutputRef),
    SendToOutput { target: OutputRef, follow: bool },
    ToggleScratchpad(ScratchpadName),
    Close, Spawn(Command), PowerOutputs(bool), Quit,
}

pub enum Effect {
    Configure { id: WindowId, size: Size<Logical>, visible: bool },
    SetKeyboardFocus(Option<WindowId>),
    StartAnimation(AnimationRequest),     // { window, from, to }
    RequestClose(WindowId),
    Spawn(Command),
    OutputPower { on: bool },            // the model is unchanged
    Broadcast(locus_core::StateChange),
    Redraw(OutputId),
    Exit,
}

pub struct WmConfig {
    pub workspaces: NonZeroU8,          // per output, default 9
    pub default_layout: LayoutKind,
    pub default_width: ColumnWidth,
    pub focus_new: bool,
    pub style: LayoutStyle,
    pub animation: AnimationConfig,
    pub scratchpads: Vec<ScratchpadDef>, // { name, command, output: Option<OutputName> }
    pub scratchpad_timeout: Duration,    // `scratchpad_timeout_ms`, default 10 s
    pub border_width: f64,               // not serialized; copied from appearance.border.width
}

impl State {
    pub fn new(config: &WmConfig, rules: RuleSet) -> Self;
    pub fn handle(&mut self, event: Event, clock: &dyn Clock) -> Vec<Effect>;
    pub fn arrangement(&self, ws: WorkspaceId) -> Option<Arrangement>;
    pub fn scene(&self, output: OutputId) -> Option<Scene>;
    pub fn animation_config(&self) -> AnimationConfig;
    pub fn snapshot(&self) -> StateSnapshot;   // locus_core::StateSnapshot
}
```

- **Reconcile pass.** Handlers only mutate the model. At the end of every
  `handle`, one pass re-arranges each workspace, stores the clamped
  scroll, and diffs an observed view (configured size + visibility per
  window, keyboard focus, focused workspace, layouts, track snapshots,
  titles, outputs, scratchpad status, each output's `Scene`, the rects of
  each active workspace's tiles) against the one taken before the event.
  Every `Configure`, `SetKeyboardFocus`, `StartAnimation`, `Broadcast` and
  `Redraw` comes from that diff, so no handler can forget one. Effect
  order within one `handle`: `RequestClose`/`Spawn`/`OutputPower`/`Exit`, `Configure`
  (outputs in connection order, each by workspace then track order; then
  dialogs in map order; then scratchpads in config order),
  `SetKeyboardFocus`, `StartAnimation` (same order as `Configure`),
  `Broadcast`s (outputs, workspace, layout, track, focus, title,
  scratchpad, urgent), `Redraw` (output order). `Redraw` for an output
  whose `Scene` changed or that got an animation.
- **Scene.** `State::scene(output)` is everything the compositor draws on
  one output: `items` bottom to top (the active workspace's visible tiles
  in track order, then workspace dialogs, the open scratchpad, its
  dialogs), each a `SceneItem { window, kind: Tile | Dialog | Scratchpad,
  frame, content }`; the area, scale, the keyboard focus if the output is
  focused, and the urgent windows among the items.
- **Borders take space.** `WmConfig::border_width` (validation copies
  `appearance.border.width`) is inset on every side: `content =
  border_content(frame, width)`. A tile's or scratchpad's layout rect is
  its frame and the client is configured to the content. A dialog's
  client size is its content (shrunk to the area less the border) and its
  frame grows around it, so configure rounds never shrink it. Width `0`
  makes frame and content equal.
- **Focus stack.** Keyboard focus is derived, never stored: on the focused
  output, the open scratchpad's newest drawn dialog, else the open
  scratchpad, else the newest dialog owned by the active workspace, else
  the track focus; each redirected to its own newest drawn dialog. Only
  `Close` targets the keyboard focus; track and workspace actions act on
  the focused output's active track even under an open scratchpad.
- **Urgency** is state (`Event::Urgent` on any window but the keyboard
  focus; cleared on focus or unmap), shown per workspace in the snapshot
  and as `ScratchpadStatus::Urgent` for a hidden pad.
- **Animation contract.** `StartAnimation` is emitted for windows drawn on
  the same output and workspace before and after whose rect changed (track
  pans including off-screen tiles, resizes, reorders, neighbours of a
  closed column) and for scratchpad slides (`place_scratchpad(area, 0)` ↔
  `area`); never for workspace switches, output moves, new windows or
  dialogs. Rects are frames. Emitted even when animations are disabled. The compositor feeds
  it to `AnimationSet::animate` with `State::animation_config()` and draws
  a window with a live animation at its animated rect even after the scene
  drops it, so a hidden scratchpad slides out.
- **Configure carries size only.** Positions come from
  `State::arrangement`. Windows on inactive workspaces are configured
  `visible: false` at the size their tile has there, so a workspace switch
  is a visibility flip.
- **Close is a request.** `Action::Close` emits `RequestClose`; the column
  leaves the track on `WindowUnmapped`, when the right neighbour (else the
  left) takes focus and the track slides.
- **Placement at map only.** Rules resolve once on `WindowMapped`, in this
  order: a `scratchpad` naming a defined pad without a window claims it; a
  dialog joins the overlays; anything else appends to the end of the
  target track: rule `output` if connected, else the focused output; rule
  `workspace` there, else its active one. Width, layout of the target
  workspace and focus as before. A window mapping elsewhere never switches
  workspace or output focus. `WindowPropsChanged` only updates props and
  broadcasts the title.
- **Outputs.** One pool of `workspaces` per connected output, in
  connection order; the oldest is primary. A new output gets a fresh pool
  and does not take focus. `State::new` creates one parked pool; the first
  `OutputAdded` adopts it. `FocusOutput`/`SendToOutput` resolve
  `Name`, `Next`/`Prev` (sorted by area origin, no wrap) and `Dir`
  (nearest centre strictly that way, then across, then by id).

- **Every input becomes an `Action`.** Keybindings, IPC commands, bar clicks
  and pointer gestures all resolve to the same `Action` enum and go through
  `State::handle`. There is one code path per behaviour, whatever triggered it.
- **Effects, not calls.** `wm` never touches a Wayland object. It returns
  `Effect`s; the compositor executes them. This is what makes the core
  replayable: a recorded `Vec<Event>` reproduces any bug in a unit test.
- **`FocusWindow(id)`.** A tile: its output takes focus, its workspace
  becomes active (hiding a scratchpad open there), its column the track
  focus (scrolled the minimum, as `FocusNext`). A dialog: the same for
  the end of its owner chain, and the dialog is raised with its ancestors
  (each taking its own dialogs along, so owners stay before what they own).
  A hidden scratchpad window opens. The focus stack still decides, so a
  workspace-owned dialog keeps the keyboard. Unknown ids and the current
  focus do nothing. Clicks, the bar's minimap and scripts use it.
- **Hard stops and no-wrap** live here (`FocusNext` on the last column
  yields no effects), not in the layout or the input layer.
- **Dialog handling:** `WindowMapped` with `role == Dialog`, a parent, or a
  fixed min=max size (unless a rule overrides `as_dialog`) goes into the
  overlay set, centered over its parent via `layout::place_overlay`. Its
  owner is the parent if known, else the keyboard focus at map time, else
  the focused workspace; it is drawn exactly when the owner is, so dialogs
  follow `SendToWorkspace`/`SendToOutput`. When an owner unmaps, its
  dialogs pass to its own owner, else to its workspace or scratchpad.
  Dialogs are configured `0×0` until `WindowSizeChanged` reports a size,
  then that size shrunk to the output area less the border.
- **Scratchpads:** `ToggleScratchpad` on an unspawned pad emits
  `Effect::Spawn` and marks the pad *pending*. The next `WindowMapped` whose
  resolved placement names that pad claims it (shown if pending, hidden
  otherwise; a pad that has a window ignores further claimants). A pending
  pad returns to closed on the first `Tick` after `scratchpad_timeout`.
  Toggling shows a hidden pad on its pinned output (if connected) or the
  focused one and focuses that output; hides a pad open on the focused
  output; moves a global pad open elsewhere to the focused output. One open
  pad per output, filling its area. Unmapping the window closes the pad.
- **Output hotplug:** `OutputRemoved` appends each workspace's columns, in
  order with their widths, to the same-index workspace of the primary
  output (an empty target takes the source's focus); workspace-owned
  dialogs move along, pads open there are hidden, and output focus moves to
  the primary if it was on the removed output. The last output parks its
  pool with its memory instead. Nothing is closed.
- `State::snapshot()` builds `locus_core::StateSnapshot`. `locusctl debug
  state` dumps it, and failing tests print it.
- **Event logs** (`log.rs`, step 16). Since `handle` reads only its
  `Event` and one instant of its `Clock`, the events of a session
  reproduce it. A log is newline-delimited JSON: a header
  `{"type":"header","v":1,"locus":…,"wm":WmConfig,"border_width":…,"rules":[Rule]}`
  (`border_width` separately: `WmConfig` does not serialize it), then
  `{"type":"event","t_ns":…,"event":Event}` per event, `t_ns` being the
  nanoseconds from the start of recording to the instant `handle` read, so
  a replay sees exactly the same durations, and
  `{"type":"checkpoint","n":…,"snapshot":StateSnapshot}` after every 100th
  event and at a clean exit. `Recorder<W: Write>` writes one flushed line
  per call (`event` before `handle`, so an event that panics is on disk;
  `handled` after it; `finish` for the last checkpoint). `Log::parse`
  checks `v` before anything else, skips blank lines, ignores a last line
  without its newline (a write a crash cut short) and rejects any other bad
  line; `Log::replay` rebuilds the `State` from the header, applies every
  event on a `ManualClock` set to its `t_ns`, checks the invariants after
  each and compares each checkpoint. `Log::redact` replaces every title
  with `title-N`, one `N` per window in order of appearance, app ids kept.
  `serde_json` runs with `float_roundtrip` so geometry survives the trip.
  A change to `Event`, `WmConfig` or `Rule` that old logs cannot parse
  bumps `v` and rewrites the seed logs in the same commit.

Tests: scenario tests (a list of `Event`s plus assertions on the snapshot and
the emitted effects), a fake `Clock`, and a debug-build invariant check after
every `handle`.

## 7. Animation (`locus-anim`)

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

## 8. Configuration (`locus-config` + user crate)

The dwl model, made a proper Rust library: the user's config is a small
binary crate that depends on `locus` and calls `run`.

```
~/.config/locus/
  Cargo.toml        [dependencies] locus = { git = "...", tag = "v0.x" }
  src/main.rs
```

```rust
use locus::prelude::*;

fn main() -> std::process::ExitCode {
    locus::run(config())
}

fn config() -> Config {
    Config::builder()
        .workspaces(9)
        .label(1, "web")
        .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
        .bind(SUPER, Key::l, Action::FocusNext)
        .scratchpad(
            Scratchpad::new("term", cmd(["foot", "--app-id", "scratch-term"]))
                .app_id("scratch-term")
                .key(SUPER, Key::grave),
        )
        .rule(Rule::app_id("firefox").workspace(1).example_match("firefox"))
        .bar(BarConfig::default())
        .build()
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
```

- `locus-config` owns the schema types and the builder. `Config::validate`
  returns `ValidConfig`, a newtype that can only come from validation (parse,
  don't validate). `run` accepts only `ValidConfig` internally, so an
  unvalidated config cannot reach the compositor.
- **Type safety where it is free:** keys are `xkeysym` constants, modifiers
  are `bitflags`, layouts/actions are enums. A typo is a compile error. Only
  things the type system cannot check (regexes, duplicate bindings,
  scratchpad names referenced by rules but never defined, rule examples) are
  checked by `validate`, and the template's `#[test]` runs that before any
  rebuild.
- **Schema.** `Config { wm: WmConfig, rules, bindings, workspaces (labels/
  icons, same on every output), appearance (border width + active/
  inactive/urgent colours, corner radius, background), keyboard (xkb
  RMLVO names, repeat), autostart, bar, outputs, input, xwayland,
  wallpaper }`, all `Serialize + Deserialize`
  with `#[serde(default)]`. Scratchpad definitions stay in
  `WmConfig::scratchpads`; a pad key is an ordinary `ToggleScratchpad`
  binding. Wire forms: keys as raw keysym `u32`, modifiers as bitflags
  text (`"SUPER | SHIFT"`), colours as `"#rrggbb[aa]"`, durations as `_ms`
  integers. `Rule` in the prelude is `locus_config::RuleBuilder`; its name
  defaults to the matcher (`app_id=firefox`). `Scratchpad::app_id(..)`
  adds a rule `scratchpad:<name>` claiming that app id.
- **Outputs and input.** `outputs: Vec<OutputConfig { name, enabled,
  mode: Option<ModeConfig { width, height, refresh_mhz }>, scale,
  position }>` matched by connector name (`eDP-1`, `DP-2`, `HDMI-A-1`);
  builder `.output(Output::new("eDP-1").scale(1.5).position(0, 0))`
  (`.mode`, `.mode_at`, `.off`). udev applies all of it; headless and
  winit outputs take the configured scale (physical size kept) and
  position. `input: InputConfig { touchpad: TouchpadConfig { tap,
  natural_scroll, disable_while_typing, accel_speed, accel_profile,
  middle_emulation, click_method }, mouse: MouseConfig { natural_scroll,
  accel_speed, accel_profile } }`, applied best-effort by libinput
  capability (a device that taps is a touchpad). Defaults: tap and
  natural scroll on touchpads, neither on mice.
- **Wallpaper.** `wallpaper: WallpaperConfig { default:
  Option<WallpaperImage>, workspaces: BTreeMap<WorkspaceNumber,
  WallpaperImage> }`, `WallpaperImage { path, mode: WallpaperMode (fill,
  fit, stretch, center, tile), color: Option<Color> }`; map keys are
  strings on the wire (`"3"`). Builder `.wallpaper(path)`,
  `.wallpaper_with(Wallpaper::new(path).mode(..).color(..))`,
  `.workspace_wallpaper(n, path)`, `.workspace_wallpaper_with(n, ..)`;
  the last call for a number wins. Empty by default: no wallpaper client
  runs and `appearance.background` shows. Handed to `locus-wallpaper` as
  `WallpaperHandoff { locus, protocol, wallpaper, background }` (§12a).
- **Builder errors.** Builder methods take plain inputs and never fail or
  panic. Bad input (a pad name with a space, workspace `0`, proportion
  `1.5`, a malformed colour, an invalid rule name) is recorded with the
  builder call's `#[track_caller]` location and reported first by
  `validate`. `cmd([])` yields an empty program that `validate` rejects.
- **Validation** collects every problem, in this order: builder inputs;
  animation duration ≤ 1 s and scratchpad timeout in 1 ms..=60 s;
  workspace definitions in range and unique; bindings (duplicate chord,
  workspace numbers in range, pads defined, non-empty spawn commands);
  autostart commands; scratchpads (unique, non-empty command, claimed by
  some rule's `scratchpad` effect); rules (`RuleSet::compile`, then
  workspace range and pads defined); appearance (finite, ≥ 0); bar
  (height ≥ 1, fonts when enabled, script commands); outputs (`output`:
  duplicate names, scale non-finite, outside `0.25..=8` or not a
  multiple of 1/120 with the nearest one suggested, zero mode size or
  refresh, two outputs at one position); input (`input`: `accel_speed`
  outside `-1..=1`); wallpaper (`wallpaper`: an empty path or one neither
  absolute nor starting with `~/`; `workspace_out_of_range` for a
  workspace image above the count). Not errors: a wallpaper file that
  does not exist (the client warns), no `Quit` binding, rule and output names
  (machine-specific), a configured mode the monitor does not offer
  (`warn!` naming the offered modes, then the size at its highest
  refresh, else the preferred mode), unknown xkb names (startup fails with
  `error[keymap]` naming layout, variant, options and model). Errors render as `error[code]: message` plus
  `  --> file:line:col` when the builder call is known.
- **Key binding contract.** A binding's identity is `(mods, keysym folded
  to lower case)`; `SHIFT` lives in `mods`, so `SUPER+SHIFT+a` and
  `SUPER+SHIFT+A` collide. The compositor looks up the pressed key the
  same way: every held modifier (`SUPER`, `CTRL`, `ALT`, `SHIFT` from
  xkb's effective state; Lock and NumLock ignored) plus the key's
  unshifted (level 1) keysym in the active layout, lowercased, so
  `SUPER+SHIFT+1` matches although xkb reports `exclam`. With a layout
  that has no Latin letters active (e.g. Cyrillic) letter bindings do not
  match; niri's "first Latin layout" fallback is the fix if it bites.
- `ValidConfig::into_parts() -> (WmConfig, RuleSet, ShellConfig)` hands the
  compiled rules to `wm::State::new` exactly once. `locus::run(Config)`
  validates and prints the errors, then installs a `tracing` subscriber,
  builds the compositor (`LOCUS_BACKEND=winit|udev|headless`; without it
  winit when `WAYLAND_DISPLAY` or `DISPLAY` is set, else udev; a backend
  not compiled in falls back to the other GPU backend, then headless; a
  winit `backend` failure adds a note suggesting `LOCUS_BACKEND=udev`),
  spawns autostart and runs until quit; a compositor failure prints
  `error[code]: message` and exits with failure.
- **No macros at first.** The builder is plain functions. A declarative
  `macro_rules!` sugar layer can come later on top of the same builder;
  proc-macros only if a measured ergonomics problem appears.
- **Deferred:** KDL/TOML hot-reload (the crate research recommends a hybrid).
  Schema types derive `serde::Deserialize` from day one, so a runtime file
  loader can be added without changing the schema. It is not built until the
  rebuild loop proves painful.
- The workspace's own `locus` binary uses `locus::default_config()`, so the
  project runs without a user crate.

## 9. Compositor shell (`locus-compositor`)

The imperative shell around the pure core. It is the only crate allowed to
know Smithay exists.

```
locus-compositor/src/
  lib.rs            Compositor::new(ValidConfig, BackendChoice) / with_clock / run(); test-support API
  error.rs          CompositorError + code()
  state.rs          LocusState: wm::State + Smithay protocol states + windows + outputs + backend,
                    output power
  focus.rs          KeyboardTarget, pure resolve (lock > exclusive layer > popup grab >
                    on-demand layer > wm focus): the one place the seat's keyboard is set
  present.rs        a frame's presentation feedback and frame callbacks: presented,
                    discarded, or held until vblank
  capture.rs        Capture/CaptureTarget for screencopy, writing rows into client shm
  windows.rs        WindowId ↔ Smithay Window/ToplevelSurface map, props extraction
  backend/
    mod.rs          Backend trait (kind, render → damaged, hold (presentation until vblank),
                    schedule_frame, output_removed, VT switch, dmabuf feedback/import,
                    set_power, capture), enum-dispatched AnyBackend
    elements.rs     the one layer → Smithay element walk (+ cursor, drag icon, layer popups,
                    lock surface), generic over the renderer; offscreen capture through it
    headless.rs     no GPU: records each frame's layers, cursor, layer popups, drag icon,
                    power and captures (background fill) per output
    winit.rs        feature "winit": nested window, GLES via elements.rs, host cursor hidden,
                    redraw-paced frames, resize → OutputChanged, close → Quit, dmabuf
    udev/           feature "udev": mod.rs (session, udev monitor, GpuManager, render, VT),
                    device.rs (GPU add/change/remove, connector scan, CRTC pick, vblank),
                    input.rs (libinput → key/PointerInput, InputConfig), edid.rs (libdisplay-info)
  handlers/         one file per protocol: compositor, xdg_shell (popups, grabs), seat, output, shm,
                    selection (data device, primary selection, ext + wlr data control, DnD icon),
                    layer_shell (zwlr_layer_shell_v1: LayerMap per output, exclusive zones, popups),
                    cursor_shape (wp_cursor_shape_v1), dmabuf (zwp_linux_dmabuf_v1, import by the backend),
                    decoration (xdg + KDE, server side always), activation (xdg_activation_v1),
                    viewporter, fractional_scale, presentation, session_lock (ext_session_lock_v1),
                    idle (ext_idle_notify_v1, zwp_idle_inhibit_manager_v1), pointer_constraints
                    (+ relative_pointer), screencopy (zwlr_screencopy_manager_v1 v3) and output_power
                    (zwlr_output_power_management_v1), the last two on wayland-protocols-wlr's
                    server bindings
  input.rs          key events → binding lookup → wm::Action; interception, binding repeat
  bindings.rs       compiled keymap: (mods, keysym) → Action, built once from ValidConfig
  effects.rs        wm::Effect executor: configure, focus, animate, spawn, close, redraw, exit
  spawn.rs          Command → child process in its own process group, session environment
                    (activation token, XDG_CURRENT_DESKTOP=locus), activation-environment export
  frame.rs          scene + animations → locus-render plan per output, plus the surfaces it names
  convert.rs        f64 layout geometry → Smithay integer geometry
  ipc_server.rs     IPC listener + connection sources, request dispatch, event fan-out, caps
  pointer.rs        PointerInput (any backend) → hit-test, enter/leave/motion/button/axis, click-to-focus,
                    clamp (relative motion across outputs), cursor status
  cursor.rs         xcursor theme loading per name × pixel size, built-in arrow, animation frames
  outputs.rs        pure: pick_mode, arrange, configured (output config over a backend's spec)
  pacing.rs         pure: per-output vblank pacing state (Idle / Pending { redraw } / Paused)
                    and the frame held for its vblank
  client_supervisor.rs ClientSpec, Handoffs; spawns locus-bar and locus-wallpaper with their hand-offs
                    on stdin (non-blocking, written from a calloop source), restarts with backoff
  frame_stats.rs    per-output ring of the last 600 frames: CPU time, damaged share, layer count
  xwayland/         (feature `xwayland`) mod.rs: XwaylandSpec discovery, --test-listenfd-support,
                    lazy satellite spawn, crash-loop guard, debug-state status; sockets.rs: X
                    display search, lock file, abstract + path listeners, cleanup on drop
```

- **Loop.** `Compositor` owns the calloop `EventLoop`, the Wayland
  `Display` and `LocusState`. One turn: dispatch calloop sources (the
  display's poll fd, the listening socket, the winit window, a 1 s timer
  sending `Event::Tick` and reaping children, key repeat timers), then
  `dispatch_clients`, popup cleanup, a frame for every dirty output,
  `flush_clients`, then the IPC connections' queued output is written and
  finished connections are closed. `run` turns until the `Exit` effect
  clears `running`.
  The display stays outside the loop so no `unsafe` access to a calloop
  `Generic` is needed.
- **Backends.** `Backend` covers only what frames need (`render` with
  the bottom-to-top layers, `schedule_frame`, `output_removed`); input
  and output changes reach `LocusState` through calloop sources.
  `headless` (always compiled) renders nothing and records the `Layer`s,
  and a scheduled frame renders at the end of the loop turn; outputs come
  from `HeadlessSpec`, and its socket is none, `wayland-N`, or a path.
  `winit` shows one output `winit` at `0,0` sized to the window in
  logical px, scale rounded to 1/120; winit converts pointer events to
  `PointerInput` and nothing more. winit and udev draw through the same
  `backend/elements.rs` walk, so popups, clips, borders and the cursor
  cannot drift between them. `OutputSpec.physical` (make, model, serial,
  size in mm, refresh, exact pixel mode) is what `wl_output` reports;
  headless and winit say make `Locus`, 60 Hz.
- **udev** (feature `udev`). `LibSeatSession` (seatd or logind; without
  one, startup fails with `session` telling to run from a TTY). Every GPU
  udev reports is opened through the session into a `DrmOutputManager`
  (GBM allocator and exporter, formats `Argb8888`/`Xrgb8888`) and added to
  a `GpuManager<GbmGlesBackend>`. Drawing always happens on the primary
  GPU (`LOCUS_DRM_DEVICE`, else the seat's boot GPU, else the first);
  outputs of another GPU get a `MultiRenderer` copy. Connectors are named
  `<type>-<id>` as the kernel spells them; each connected one gets the
  first free CRTC its encoders allow (greedy, in connector order; none
  free → `warn!`, stays dark), `pick_mode`, the configured scale (else 1,
  no DPI guessing), a place from `arrange` (configured positions kept,
  others left to right after the rightmost configured edge, top-aligned)
  and its EDID make/model/serial; outputs that move when a connector
  comes or goes get `OutputChanged`. Hotplug (`UdevEvent::Changed`)
  rescans; a removed secondary GPU removes its outputs; a removed primary
  GPU logs `backend` and quits. Session pause: DRM paused, libinput
  suspended, intercepted held keys dropped, pacing `Paused`; resume:
  devices reactivated, buffers reset, connectors rescanned, every output
  redrawn. `XF86Switch_VT_n` (xkb's `Ctrl+Alt+Fn`) is checked before
  bindings and switches VT (not an `Action`). dmabuf feedback comes from
  the primary render node; imports go through its renderer. Each output
  keeps its own `RenderCache` (`RenderCache::fresh`: shaders shared), so
  its sweep never drops another output's elements.
- **Layer shell and usable area.** Layer surfaces map on the output they
  name, else the focused one, into Smithay's `LayerMap`. Every layer
  commit arranges the map (sending the initial configure on the first) and,
  when `non_exclusive_zone()` differs from the area `wm` has, sends
  `OutputChanged { area }`: tiles, dialogs and scratchpads stay inside
  the usable area, so a bar is never covered. A null-buffer commit unmaps
  the surface until its next initial commit; removing an output sends
  `closed` to its layer surfaces. Keyboard interactivity: `exclusive` on
  `top`/`overlay` takes the keyboard while mapped (the newest such
  surface wins); `exclusive` below the scene and `on_demand` take it on a
  click and lose it on a click on a window or when unmapped; `none`
  never. Bindings stay live whoever has the keyboard. Layer popups
  (`get_popup`) are placed by their positioner inside the layer's output,
  drawn above every surface of the layer's level once they have a buffer,
  and hit before them.
- **Keyboard focus** (`focus.rs`). `wm` owns window focus;
  `SetKeyboardFocus` updates `self.focus` and `activated`, then
  `refresh_focus` runs `resolve`: the lock surface (nothing while locked
  without one), the newest exclusive layer, a popup grab (beating an
  exclusive layer only when rooted in it, else dismissed), a clicked
  on-demand layer, the `wm` window. It runs after every effect batch and
  every layer, lock and popup change; `activated` follows `wm` only, so a
  launcher over a window does not deactivate it.
- **Popups and grabs.** `xdg_popup.grab` installs Smithay's
  `PopupKeyboardGrab` and `PopupPointerGrab` (a press on another
  client's surface or on nothing dismisses; keys go to the menu). A grab
  is refused (`popup_done`) when its serial is older than the latest key
  or button press, while locked, or when its root is gone. A grab that
  loses to an exclusive layer or the lock is dismissed and its keyboard
  and pointer grabs released. Popup geometry is the positioner
  unconstrained into the output of its root (window or layer surface):
  flip, slide and resize.
- **Selections.** The clipboard and `zwp_primary_selection_v1` follow the
  keyboard focus; `ext_data_control_v1` and `zwlr_data_control_v1` are
  open to every client (no security context yet). Client drag-and-drop is
  Smithay's `DnDGrab`; the icon is drawn above everything but the cursor,
  at the cursor plus the offset the client attached it with.
- **Window protocols.** Decorations are server side always (xdg and KDE
  managers); no titlebar is drawn, borders are the decoration.
  `xdg_activation_v1`: a token is fresh when created with a serial of the
  latest press (or newer) by the client that had the focus for it, or
  when Locus exported it to a child it spawned (`XDG_ACTIVATION_TOKEN`
  and `DESKTOP_STARTUP_ID`, fresh 10 s by the compositor clock); a fresh
  token runs `FocusWindow`, any other known token only `Urgent`, unknown
  ones are ignored, each works once, and unused tokens expire after
  60 s. Viewporter is Smithay's; the render path honours it.
  `wp_fractional_scale_v1` and `preferred_buffer_scale` (rounded up)
  tell each window the highest scale among the outputs it is on (it gets
  `wl_surface.leave` once no longer drawn on one), layer surfaces their
  output's, on enter, on scale changes and on request.
- **Session lock** (`ext_session_lock_v1`). On `lock` every output draws
  only its lock surface (`ShellLevel::Lock`) or the background until it
  commits; `locked` is sent once every output rendered such a frame.
  Keys go to the lock surface of the output last clicked (the focused
  one at first); bindings are off except VT switching; IPC `action`
  answers `locked` (except `power_outputs`); screencopy and popup grabs
  fail, pending captures fail. A second lock while a live locker holds
  it is refused (`finished`). A locker that dies leaves the session
  locked on the background (warned once: run the locker again); a new
  locker takes over at once. Outputs plugged while locked draw the
  background. `unlock` restores focus and redraws.
- **Idle and power.** Every key, motion, button and scroll is activity
  for `ext_idle_notify_v1` (timeouts are the idle daemon's, on Smithay's
  calloop timers). An idle inhibitor counts only while its surface's
  window was in some output's last frame (or its layer surface is
  mapped). `Action::PowerOutputs(bool)` → `Effect::OutputPower`: off
  clears each output (udev: DRM `clear`, pacing paused) and renders
  nothing, the outputs stay in `wm`; any input turns them on again and
  is delivered. `zwlr_output_power_management_v1` drives the same
  per-output switch.
- **Pointer constraints.** `zwp_relative_pointer_v1` gets libinput's
  accelerated and raw deltas on every relative motion. A constraint
  activates when its surface has both pointer and keyboard focus (and the
  cursor is inside its region) and deactivates when either leaves.
  Locked: no absolute motion, the cursor stays; a cursor hint moves the
  cursor without motion events, so it is in place on unlock. Confined:
  motion is clamped into the region cut to the surface (the whole surface
  without one) with the same `clamp` as outputs.
- **Screencopy** (`zwlr_screencopy_manager_v1` v3). A frame offers shm
  `Xrgb8888`/`Argb8888` and, with a GPU, `linux_dmabuf` `Xrgb8888` at
  the output's pixel size or the region × scale; `copy` captures the
  output's next frame, `copy_with_damage` the next damaged one (damage
  reported as the whole region). winit and udev render the frame's
  element list again offscreen (udev on the primary GPU), read it back
  into shm or blit it into the dmabuf; headless fills shm with the
  background. The shm write is the compositor's one `unsafe` block:
  Smithay hands out a client pool only as a raw pointer. Wrong size or
  format, a locked session, an output off or gone → `failed`.
- **Environment.** Children get `XDG_CURRENT_DESKTOP=locus` and
  `XDG_SESSION_TYPE=wayland`. On udev, Locus runs
  `dbus-update-activation-environment --systemd WAYLAND_DISPLAY
  XDG_CURRENT_DESKTOP XDG_SESSION_TYPE LOCUS_SOCKET` (plus `DISPLAY` when
  the session has an X display) once at startup so
  D-Bus-activated portals (`xdg-desktop-portal-wlr`) find the session; in
  a systemd user session this also changes the activation environment
  of the user's other sessions (one desktop per user is assumed).
  `dist/locus-portals.conf` routes Screenshot and ScreenCast to `wlr`.
- **Pointer** (`pointer.rs`). Backends only convert events to
  `PointerInput { Motion, Relative, Normalized, Button, Axis }`; the
  cursor lives in global logical space. Relative motion (libinput) starts
  at the focused output's centre and goes through the pure `clamp`: a
  target on some output is taken as is, else it is clamped into the
  output the cursor is on, so the cursor crosses only where outputs
  touch and slides along edges otherwise; `Normalized` (absolute
  devices) maps onto the outputs' bounding box, then clamps. A cursor
  left off every output by an unplug or resize goes to the focused
  output's centre. Moving it schedules frames only on the outputs it
  left and entered. Hit order mirrors the draw order top-down: `overlay` and
  `top` layers, scene items top-down (tiles clipped to the usable area;
  popups first), then `bottom` and `background`. Smithay's default grab
  is the implicit grab: while a button is down the pressed surface keeps
  the pointer. When anything drawn changes, the surface under a still
  cursor is re-checked so `leave`/`enter` follow unmaps and scrolls.
  Click-to-focus: a press on a window without the keyboard runs
  `Action::FocusWindow` through `handle` first, then the press is
  delivered (at the pre-scroll position when the track moves, as in
  niri). A click on an on-demand layer surface gives it the keyboard
  (see Layer shell); while locked a click picks the output whose lock
  surface gets the keys. No focus-follows-mouse.
- **Cursor.** `SeatHandler::cursor_image` (`wl_pointer.set_cursor`, and
  `wp_cursor_shape_v1` mapped by Smithay to `CursorIcon` names; Smithay
  ignores stale serials) stores the status and redraws the output under
  the cursor; pointer motion onto no client surface resets it to
  `default`. The cursor is not a `locus-render` layer: `frame.rs` adds it
  to the frame of the output it is on, and `elements.rs` draws it on top
  (`Kind::Cursor`, so `DrmCompositor` uses the cursor plane): a client
  surface at cursor − hotspot (it gets frame callbacks; its commits
  redraw), or a theme image from `cursor.rs` (`XCURSOR_THEME`/
  `XCURSOR_SIZE`, default `default`/24, loaded at size × output scale,
  nearest nominal size, multi-frame cursors animated by their delays;
  unknown names → `default`, no `default` → a built-in arrow). Hidden →
  nothing. winit hides the host cursor. Children inherit the user's
  `XCURSOR_*` from the environment; nothing is set.
- **Client supervisors.** One `ClientSupervisor` each for the bar and
  the wallpaper, set by `HeadlessSpec.bar` and `.wallpaper`:
  `ClientSpec { Disabled, Auto, Command }` (headless default `Disabled`;
  winit, udev and the `locus` binary `Auto`: `LOCUS_BAR` /
  `LOCUS_WALLPAPER`, else the binary of that name beside the executable,
  else on `PATH`). The bar runs when the config enables it, the
  wallpaper when the config names an image. Each is spawned through
  `spawn.rs` with stdin piped, gets its hand-off (`BarHandoff`,
  `WallpaperHandoff`) as one JSON object and stdin closed; the wallpaper
  starts first, both before autostart. The 1 s tick notices an exit;
  restarts wait 1 s doubling to 30 s, reset after 60 s alive; exit code
  3 or a failed spawn stops that client's supervision. Times come from
  the compositor clock.
- **Windows.** A toplevel maps (`WindowMapped`) on its initial commit,
  before any buffer, with props from `xdg_toplevel` (`app_id`, `title`,
  `parent` resolved to a mapped `WindowId`, min/max size where both
  dimensions are set); the first configure then carries the tile size.
  It unmaps on destroy or a null-buffer commit; a later initial commit
  maps it again under a fresh id (ids are never reused). Title, app id
  and parent changes and committed min/max changes send
  `WindowPropsChanged`; each new committed geometry size sends
  `WindowSizeChanged`. Popups are tracked by Smithay's `PopupManager`,
  constrained to the output their root window is drawn on, and never
  reach `wm`.
- **Effects.** `Configure` sets the pending size (`0×0` = client
  chooses) and `suspended` when not visible; tiles always carry the four
  `tiled_*` states and `activated` follows `SetKeyboardFocus`. Each touched
  window gets one configure at the end of the batch. `RequestClose` sends
  `close`; `Spawn` runs the command with `WAYLAND_DISPLAY` set to Locus's
  socket, `LOCUS_SOCKET` to the IPC socket, a fresh activation token in
  `XDG_ACTIVATION_TOKEN`/`DESKTOP_STARTUP_ID` (each removed when there is
  none; the compositor never calls `set_var`), `DISPLAY` set to the
  session's X display or removed, and without the host's
  `WAYLAND_SOCKET`, so a client that cannot use this session
  fails instead of opening on the host; `Redraw` marks an output
  dirty; `OutputPower` switches every output's display; `Exit` stops the loop and leaves children running. `Broadcast`
  becomes a `locus_ipc::Event`, encoded once and queued on every
  connection subscribed to its topic, in effect order. `StartAnimation` goes to the
  compositor's `AnimationSet<WindowId>` (retargeting a running one). A
  window leaving every scene keeps its animation only if it started in
  the same batch (a hidden scratchpad, a tile panned off): it is a ghost
  until the animation ends. A tile leaving without one (workspace switch,
  window sent away) cuts its output's ghosts; other animations of windows
  in no scene are dropped.
- **Keys.** A press whose chord matches a binding becomes
  `Event::Action` and is intercepted, and so is that key's release.
  Holding it repeats the action at the xkb repeat delay/rate, except
  `Spawn`, `Close`, `Quit` and `ToggleScratchpad`. Clients repeat the
  keys they receive from `wl_keyboard.repeat_info`.
- **Frames.** `Redraw`, commits and an animating previous frame call
  `schedule_frame(output)`: headless marks the output dirty, winit asks
  the host for a redraw and renders on `WinitEvent::Redraw`, so an
  animation runs at the host's pace instead of spinning the loop. udev
  paces by vblank (`Pacing`): an idle output renders at the end of the
  turn; while a flip is pending a request is remembered and the frame
  renders after `DrmEvent::VBlank` (`frame_ready(id)`); a frame without
  damage queues nothing and the output stays idle. A rendered frame's
  `wp_presentation` feedback and frame callbacks (`present.rs`) are
  presented at once by headless and winit (flags none, refresh from the
  mode; headless tells damage by comparing what it recorded and each
  surface's commit counter), held by udev until the flip's vblank
  (timestamp and sequence from the DRM event, `VSYNC | HW_CLOCK |
  HW_COMPLETION`; without a usable timestamp, now and no `HW_CLOCK`) and
  dropped, callbacks kept for the next frame, on pause or power off; a
  frame without damage discards its feedback and sends its callbacks
  right away. udev sends every drawn surface per-output dmabuf feedback
  after each frame: a scan-out tranche (renderer ∩ primary and overlay
  plane formats) when its element went to or failed for a plane, the
  render feedback otherwise. Each frame is `locus-render`'s plan of the
  scene at one `now`: windows at their animated frame, ghosts at their
  last stack position, the background as the clear colour. Popups are
  drawn above their window, unclipped. Frame callbacks and
  `wl_surface.enter` go to the windows drawn, only after a successful
  render; an output whose frame still moves schedules the next one, so
  an idle session renders nothing. Finished animations are pruned by
  time after each pass.
- **IPC.** `HeadlessSpec::ipc` is `IpcSpec::None` (default), `Auto` or a
  path; winit and the `locus` binary use `Auto`, which places the socket
  after the Wayland one (`$XDG_RUNTIME_DIR/locus/<wayland name>.sock`), so
  nested sessions do not collide. Startup creates the directory `0700`,
  refuses an existing one that is not ours or is open to group/others,
  replaces a stale socket file (connect refused), refuses a live one
  (code `ipc`), and removes the file on drop. The listener and every
  connection are calloop `Generic` sources over duplicated descriptors
  of non-blocking `std` sockets, so the sockets live in `IpcServer` and a
  callback names only a connection id; sources are removed at the end of
  the turn, outside dispatch. Requests are read up to 64 KiB per wakeup
  and answered in order: queries from `wm.snapshot()`, `action` through
  `handle(Event::Action)` exactly like a binding, answered `ok` after its
  effects (`no_output` when no output is connected, except `spawn`,
  `power_outputs` and `quit`; `locked` while the session is locked,
  except `power_outputs`). Output is queued and written at the end of the turn; a full
  socket registers a `WRITE` source until drained. A connection with more
  than 4 MiB unwritten is dropped with a `warn!`; a line over 1 MiB gets
  `request_too_large` and the connection closes after the reply. A client
  that half-closes still gets its replies; a subscribed one stays until
  a write fails.


- **One thread, one state, no locks.** calloop owns `LocusState`, and every
  callback gets `&mut LocusState`. No `Arc<Mutex<_>>` anywhere in the
  compositor. Work that must leave the thread (spawned children, background
  watchers) reports back through `calloop::channel`.
- **No async runtime in the compositor.** No tokio. IPC sockets, timers,
  signals and child reaping are all calloop sources.
- **Translation boundary:** Smithay types stop at `handlers/` and
  `windows.rs`. Handlers convert to `wm::Event`, call `state.wm.handle`,
  and hand the effects to `effects.rs`. No handler implements placement
  logic.
- **Backend features:** `winit` and `udev` are Cargo features;
  `locus-compositor` defaults to `winit` only (cheap tests), the `locus`
  binary to both. `xwayland` is a feature that launches
  `xwayland-satellite`, following the Niri precedent, rather than embedding
  X11 window management. Satellite presents X11 windows as ordinary
  `xdg_toplevel`s, so `wm` and `rules` treat them like any toplevel. They
  stay identifiable (satellite is one client Locus spawned) if a rule ever
  needs a `from_xwayland` flag; until then there is no X11-specific role.
- **XWayland** (step 15). Locus owns the X display: at startup it takes
  the first free `:N` (`O_EXCL` lock `/tmp/.X{N}-lock` with its pid, a
  dead or unreadable owner's lock replaced once; abstract
  `@/tmp/.X11-unix/XN` and path `/tmp/.X11-unix/XN` bound; any failure
  moves to `N+1`, up to `:32`), so `DISPLAY` is known before any child
  exists and survives satellite restarts. Both listeners are level
  `Generic` sources; the first readable one is noted in the callback and
  handled after dispatch: the sources go and `xwayland-satellite :N
  -listenfd A -listenfd B` is spawned (session environment without
  `DISPLAY`), accepting the waiting client itself. The listeners'
  `FD_CLOEXEC` is cleared only around that `spawn()`, which is safe only
  while this is the one thread that spawns: a spawning thread added later
  must replace the toggle. The 1 s tick reaps satellite; an exit re-adds
  the sources, three exits within 5 s of their spawn in a row close the
  listeners (X clients fail fast) and keep the lock and `DISPLAY`. Startup
  runs `--test-listenfd-support` (1 s timeout) first. Config
  `xwayland.enabled = false`, no binary (`LOCUS_XWAYLAND_SATELLITE`, else
  `PATH`), an old one or no free display: no `DISPLAY`, never an error.
  Drop removes the socket file and the lock. X11 windows are the mapped
  windows of the client whose credentials carry satellite's pid, counted
  for `debug state`.
- **Client misbehaviour is never a crash.** Protocol violations post a
  protocol error to that client. A panic inside a single client's handling
  is a bug, caught in debug builds by `debug_assert!`s, never by
  `catch_unwind`. A client that stops reading is disconnected when its
  socket buffer fills; others are unaffected.
- **No blocking write to a peer on the loop thread.** Wayland clients are
  written by Smithay without blocking, IPC connections through their
  queues, and the bar's hand-off through a non-blocking pipe from a
  `Generic` write source that closes stdin when done (`EPIPE` from a bar
  that exits first ends it). A stopped bar with a hand-off larger than the
  pipe buffer leaves the loop running. The event log is a regular file.
- **Event log** (step 16). `LOCUS_RECORD=<path>` (read by `locus::run`,
  file `0600`, truncated, a warning that it holds window titles) makes
  `Compositor::recording` start a `locus_wm::log::Recorder` before the
  first output is added. `LocusState::handle` reads the clock once and
  gives `wm` that instant, so the log holds exactly what `wm` saw. A
  write error is logged once and stops the recording, never the session;
  `run` writes the final checkpoint on a clean exit. A log from winit and
  one from udev differ for the "same" session (bar zones, tick timing).
- **Panic hook.** `locus::run` installs a hook that logs the panic with
  its location (and a backtrace when `RUST_BACKTRACE` asks) through
  `tracing`, so it reaches the journal, then runs the default hook. The
  event log needs no flush. `panic = "unwind"` stays: under udev, `Drop`
  restores the VT; `abort` would leave a dead console.
- **Frame statistics.** Every rendered frame pushes CPU time (build and
  render call, not GPU time), damaged area over output area (headless
  from its layer diff, winit from the damage tracker; udev does not
  report it) and layer count into its output's ring (600, allocated
  once). `frame_stats` answers with p50/p95/p99/max per output. Budget:
  CPU under 1 ms p99 at 20 windows.
- **Hit-testing where things are drawn.** A window mid-animation is hit at
  its animated rect, as the planner draws it, and an ending animation
  refreshes the pointer focus.

## 10. Rendering (`locus-render`)

Two halves, so the draw is tested without a GPU and a renderer swap
replaces one module.

- **`plan` (always compiled, pure).** `Planner::build(&Scene,
  &[LayerItem], &Appearance, &Live) -> Plan` (one `Planner` per output)
  returns the bottom-to-top `Layer`s: `Shell` items of the `background`
  and `bottom` layer-shell levels, the scene's layers, then `top` and
  `overlay` (`LayerItem { surface: ShellSurfaceId, rect, level }`, from
  the compositor's `LayerMap`). `ShellLevel::Lock` never reaches the
  planner: a locked output's frame is built by the compositor as one
  `Shell` item of that level (its lock surface) over the background. The scene's layers are `Surface { window, content, clip_radius }`
  (or `Solid` in the border colour until the window has a buffer), then
  `Border { frame, width, radius, color }` per window, and one `Scrim`
  over the output area right below the lowest dialog (`appearance.scrim`,
  alpha `0` disables it). Windows sit at their animated frame when their
  animation heads for the scene's frame; a window that left the scene
  with a live animation is drawn at the stack position of the previous
  frame until it ends or leaves the output. Border colour: `urgent`,
  else `active` for the focus, else `inactive`. Radii are clamped to half
  the smaller side; the content clip radius is `corner_radius`, the
  border's outer radius `corner_radius + width`. `Plan::animating` tells
  the shell to schedule another frame.
- **`gles` (feature `gles`; `multi` adds the udev renderer).** The
  elements draw on any `GlesBacked` renderer (a small local trait:
  `GlesRenderer`, and `GbmMultiRenderer` = Smithay's `MultiRenderer` over
  `GbmGlesBackend<GlesRenderer, DrmDeviceFd>`, whose frames are GLES
  frames); `RoundedClip<R>` wraps `WaylandSurfaceRenderElement<R>`.
  Shaders belong to one EGL context, so the udev backend builds the cache
  on the primary GPU and draws only there. `RenderCache::new(&mut GlesRenderer)`
  compiles `shaders/border.frag` (pixel shader: rounded-rect SDF ring,
  one-pixel anti-aliasing) and `shaders/rounded_clip.frag` (Smithay's
  texture shader with a rounded-rect alpha mask, installed with
  `override_default_tex_program`). Both are `include_str!`ed; a compile
  failure stops startup with `shader` naming the file. Elements:
  `Border`, `RoundedClip` around Smithay's `WaylandSurfaceRenderElement`
  (falls back to an unclipped draw for transformed or solid-colour
  buffers; handles viewporter crops), and `SolidColorRenderElement` for
  solids and the scrim. All rects are rounded to physical pixels edge by
  edge, so borders, clips and solids meet without seams at fractional
  scales.
- **Damage.** Smithay's `OutputDamageTracker`. `RenderCache` keeps one id
  and commit counter per border and solid (by window, or the output for
  the scrim) and per clip (by surface element); a counter bumps only
  when size, radius, width or colour change, and a clip takes a new id
  when it moves relative to its surface. A move therefore damages old ∪
  new rects only. Entries not drawn in a frame are swept after it.
  `LOCUS_DEBUG_DAMAGE=1` (winit) turns on Smithay's tint debug flag so
  redrawn regions show.
- `wgpu` is deferred, not rejected (crate research, Phase 4). All GPU code
  is confined to this crate, so a renderer swap does not touch `wm`,
  `layout` or `compositor` logic.

## 11. IPC (`locus-ipc` + `locusctl`)

```
locus-ipc/src/
  envelope.rs   Envelope<T> { v, id, #[serde(flatten)] body }
  request.rs    Request, Topic
  message.rs    Message, Event (From<StateChange>, topic()), WindowInfo, WindowKind
  error.rs      ErrorCode, IpcError, ClientError, CodecError
  codec.rs      Codec trait, JsonLines, LineBuffer, decode_request (error classification)
  view.rs       workspaces(&StateSnapshot), windows(&StateSnapshot)
  path.rs       socket_path, resolve (flag / LOCUS_SOCKET / XDG_RUNTIME_DIR + WAYLAND_DISPLAY)
  client.rs     blocking Client: request (ids, queued events), subscribe → Events iterator
```

```rust
pub const PROTOCOL_VERSION: u32 = 1;

#[serde(tag = "type", rename_all = "snake_case")] #[non_exhaustive]
pub enum Request { Version, State, Workspaces, Windows, Action { action: Action },
                   Subscribe { topics: Vec<Topic> }, Unsubscribe { topics: Vec<Topic> },
                   SetBarText { name: String, text: Option<String> }, BarTexts,
                   FrameStats { reset: bool } }

#[serde(tag = "type", rename_all = "snake_case")] #[non_exhaustive]
pub enum Message { Version { protocol: u32, compositor: String }, State { state: StateSnapshot },
                   Workspaces { workspaces: Vec<WorkspaceSnapshot> }, Windows { windows: Vec<WindowInfo> },
                   Ok, Subscribed { topics: Vec<Topic> }, Error(IpcError), Event { event: Event },
                   BarTexts { texts: BTreeMap<String, String> },
                   FrameStats { outputs: Vec<OutputFrameStats> } }

// Mirrors StateChange variant for variant (From<StateChange> is an exhaustive
// match), plus BarTextChanged, which is no window-management state.
pub enum Event { WorkspaceFocused, LayoutChanged, FocusChanged, TitleChanged, TrackChanged,
                 ScratchpadChanged, Urgent, OutputsChanged, BarTextChanged { name, text } }
pub enum Topic { Workspace, Layout, Focus, Title, Track, Scratchpad, Urgent, Outputs, BarText, All }

pub struct Envelope<T> { pub v: u32, pub id: Option<u64>, #[serde(flatten)] pub body: T }
pub struct IpcError { pub code: ErrorCode, pub message: String }   // "{code}: {message}"
```

- **Wire.** One compact JSON object per `\n`-terminated UTF-8 line, at most
  1 MiB. `{"v":1,"id":7,"type":"action","action":{"type":"focus_next"}}` →
  `{"v":1,"id":7,"type":"ok"}`. Variants carrying a tagged core type use a
  named field, so every object has one `type`. A reply echoes its
  request's `id`; events carry `id: null`. Easy to debug with `socat`.
  The codec sits behind a `Codec` trait (`JsonLines` today); framing is
  the codec-independent `LineBuffer`.
- **Versioning.** Every request carries `v == PROTOCOL_VERSION`, else
  `unsupported_version` naming both. Unknown fields are ignored both
  ways, so additive fields need no bump; an unknown `type` is
  `unknown_request`, so clients feature-detect. `Request`, `Message` and
  `Event` expose `TYPES` and `type_name()`; in-crate tests tie them to the
  variants with exhaustive matches.
- **`ErrorCode`** (stable, `snake_case`): `invalid_json` (not JSON, not
  UTF-8, not an object), `invalid_request` (no `v`, bad `id`, known `type`
  with wrong fields), `unknown_request`, `unsupported_version`,
  `request_too_large` (connection closed after the reply), `no_output`
  (action needs an output and none is connected), `locked` (the session
  is locked; only `power_outputs` runs), `internal` (reserved).
  `decode_request` classifies a line in that precedence and returns the
  `id` when it could be read; malformed lines keep the connection open,
  blank lines are ignored. Scripts match codes, never message text.
- **Queries.** `state` is `locus_core::StateSnapshot` (outputs with area
  and active workspace, workspaces with urgency, overlays with their
  owner, scratchpads with status and their window's app id and title,
  focused output and window); `workspaces` is its workspace list;
  `windows` flattens it into `WindowInfo { id, app_id, title, kind:
  tile|dialog|scratchpad, output, workspace, focused }`: tiles in
  workspace and column order, dialogs (placed through their owner chain),
  then scratchpad windows. Per-window urgency is not in the snapshot.
  The `state` reply also carries `xwayland: {display, running,
  client_windows} | null` (step 15; absent parses as `null`), which
  `locusctl debug state` prints beside the snapshot and `locusctl state`
  leaves out.
- **Subscriptions.** `subscribe` adds topics (idempotent), `unsubscribe`
  removes them (`all` clears); both reply `subscribed` with the
  connection's set. Connections stay request-capable: replies and events
  interleave in order. Nothing is sent on subscribe; send `subscribe`
  then `state` on one connection: the reply reflects every earlier change
  and every later event is newer. An idle session sends nothing.
- **Bar texts** (step 12). `set_bar_text {name, text}` stores the text
  the bar's `ipc_text` widgets named `name` show (`text: null` or absent
  clears) and replies `ok`; `bar_texts` replies `bar_texts {texts}`.
  Names are `[a-z0-9_-]{1,64}`, texts at most 1 KiB, at most 64 set at
  once; a violation is `invalid_request` naming the rule
  (`check_bar_text`). The map lives in `ipc_server.rs`, outside `wm` and
  its snapshot, and outlives connections, so a restarted bar gets the
  values back; only a real change broadcasts `bar_text_changed` (topic
  `bar_text`). Additive: no `PROTOCOL_VERSION` bump.
- **Frame statistics** (step 16). `frame_stats {reset}` replies
  `frame_stats {outputs}`: per output in connection order its name,
  `frames` (at most 600), and `cpu_us`, `damage` (share of the output,
  `null` when the backend does not report it) and `elements` as
  `{p50, p95, p99, max}` (nearest rank); `reset: true` empties the record
  after answering. For diagnosis (`locusctl debug frames`), additive.
- **Socket.** `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock` (a display
  given as a path contributes its file name), directory `0700` and owned
  by the user, exported as `LOCUS_SOCKET`. Not `/tmp`, so other users
  cannot connect; any process of the user can, including `spawn`, which
  grants nothing the user lacks. No further authentication.
- **Backpressure.** 4 MiB unwritten per connection, then it is dropped
  (no `lagged` message); the bar reconnects on close (step 11).
- **Client.** `Client::from_env(flag)` resolves flag, `LOCUS_SOCKET`, then
  `socket_path`. `ClientError::code()`: `socket_not_found`, `connect`,
  `io`, `decode`, `closed`, or the remote `ErrorCode`.
- **Schema stability is tested:** `insta` snapshots of every
  `Request`/`Message`/`Event` line, `Topic` and `ErrorCode`; a diff in
  review means a protocol change, so `PROTOCOL_VERSION` is bumped
  deliberately when a field is renamed or removed (including in
  `locus-core`'s `Action` and snapshots, which are serialized as-is).
- **`locusctl`** (`clap` derive): `locusctl [--socket PATH] [--json]
  <version|state|workspaces|windows|debug state|debug frames [--reset]|action …|subscribe
  TOPIC…|bar-text NAME [TEXT…]|bar-texts>`. `bar-text mode resize` sets
  `mode` (words joined by spaces), `bar-text mode` clears it,
  `bar-texts` prints `NAME TEXT` per line. `action` has one kebab-case subcommand per `Action`
  (`focus-next`, `focus-window 3`, `move-column left`, `resize-column -10%`,
  `set-column-width 800px`, `focus-workspace 3|next|prev`,
  `send-to-workspace 2 --follow`, `focus-output DP-1|left`,
  `toggle-scratchpad term`, `spawn -- foot -e htop`, …) converted by an
  exhaustive `match`, plus `action json '<Action>'`; a test spells every
  `Action` through the CLI. `version`, `workspaces`, `windows` print one
  human line per item, `state` one JSON line, `debug state` pretty JSON,
  `debug frames` a `NAME: N frames` line per output and its CPU time
  (µs), damaged share (%) and layer count as p50/p95/p99/max,
  `subscribe` one event per line until the server closes; `--json`
  prints each reply's message. Exit 0 ok, 1 `error[code]: message`, 2
  usage.

## 12. Bar (`locus-bar`)

**Decision:** a first-party separate process, spawned and supervised by the
compositor, drawing on a `zwlr_layer_shell_v1` surface. This reconciles the
two source documents. The design chat wants an *integrated* bar with native
core widgets; the crate research wants an *external* layer-shell client for
crash isolation. It is integrated in product terms (same workspace, same
config, native Rust widgets, minimap fed by the compositor's IPC event
stream) and external in process terms (a bar crash never takes the session
down; the supervisor restarts it with backoff).

```
locus-bar/src/
  main.rs           reads the BarHandoff JSON from stdin (or --config FILE) → run → exit code
  lib.rs            read_handoff / parse_handoff (protocol check), run
  error.rs          BarError + code(): bar_config, bar_incompatible, wayland, font, io
  model.rs          BarModel (hand-off + last StateSnapshot + SystemState), OutputView
                    per output, View { output, system }, SystemUpdate
  engine/
    layout.rs       horizontal widget layout: left/center/right groups, padding, margins
    decor.rs        decorations: powerline arrows, pills, rounded boxes (tiny-skia paths)
    text.rs         cosmic-text: font stacks, fallbacks, per-widget font, rich spans
    format.rs       {placeholder} rendering, icon bands, H:MM, clipping
    paint.rs        Engine: Widget → tiny-skia Pixmap; Button, Click and its commands
    menu.rs         tray menu levels: layout, paint, MenuNav (keys and pointer)
  widgets/          workspaces (+ minimap + scratchpad zone), layout, title (step 11);
                    clock, system (battery, volume, network, mpris, script, ipc_text),
                    tray (step 12)
  providers/        data sources:
                    locus_ipc (event stream, bar texts), clock (wall-clock timer),
                    sysfs (battery: timer + uevent socket), script (children, LineSplitter),
                    backoff, volume (cube-root arithmetic), pipewire (feature `pipewire`),
                    dbus/ (feature `dbus`: NetworkManager, MPRIS, SNI tray, icons, dbusmenu;
                    zbus on its own thread)
  transport/
    layer_shell.rs  smithay-client-toolkit layer surface per output, input → widget hit-test
    layer_shell/menu.rs  tray menus as xdg_popups of the bar surface, raw wl_keyboard
```

- **Config skeleton** (`locus_config::BarConfig`, step 7): `enabled`,
  `position` (top/bottom), `height`, `font` (stack), and `left`/`center`/
  `right` lists of `WidgetConfig`, a `#[non_exhaustive]` enum with a
  variant per widget above plus `CustomScript { command, interval_ms,
  style, commands }` and `IpcText { name, style, commands }`. Steps 11–12
  add widget options and decorations behind `#[serde(default)]`, never by
  renaming; `"clock"` and `{"custom_script": {"command": …}}` still parse.
- **Hand-off.** The supervisor writes `BarHandoff { locus, protocol,
  bar, workspaces, appearance, scratchpads }` to stdin. A `protocol`
  other than the bar's `locus_ipc::PROTOCOL_VERSION` exits 3
  (`bar_incompatible`, not restarted); another `locus` version only warns.
  Exit 0 on Wayland EOF, 1 on any other error.
- **Model.** IPC events are triggers only: subscribe `all`, then `state`;
  each read that brought events asks for one more `state` once the last is
  answered, and the reply replaces the snapshot. `WorkspaceSnapshot.track`
  carries resolved widths for shown workspaces. `OutputView` is per
  output: its workspaces, active track and layout, the title of the
  focused window (focused output) or of the active workspace's remembered
  focus, unpinned scratchpads plus pinned ones open there. Next to it,
  `SystemState` (clock, clock instances showing their alternate format,
  battery, volume, network, tray items, MPRIS, script lines by instance,
  bar texts) is the same on every output; providers change it only
  through `SystemState::apply(SystemUpdate) -> bool`, which bumps
  `generation` on a real change. A surface records `(OutputView, width,
  scale, generation)` of its committed buffer and redraws when any
  differs: an idle session commits only on clock ticks.
- **Widget = pure view.** `trait Widget { measure; paint; hit(view, x,
  button) -> Vec<Click>; scroll(view, x, steps) -> Vec<Click>; shrinkable;
  style }` over `View { output, system }`, enum-dispatched (`AnyWidget`).
  The one-line system widgets implement `Label` (text and colour, click
  commands, built-in click and wheel) and get `Widget` from it. `Click =
  Wm(Action) | Volume(ToggleMute | Adjust {delta, max}) | Mpris {player,
  PlayPause | Next | Previous} | Tray {item, Activate | SecondaryActivate
  | ContextMenu {x, y} | Scroll(steps)} | TrayMenu {item, x, width} |
  ToggleClock(instance)`. A left click
  on workspace → `FocusWorkspace(n)`, minimap segment → `FocusWindow(id)`,
  scratchpad → `ToggleScratchpad`, layout → `CycleLayout`, volume →
  mute, MPRIS → play/pause, clock → its alternate format, tray item →
  `Activate` (middle `SecondaryActivate`); the right button, or the left
  on `ItemIsMenu`, opens the item's menu: `TrayMenu` when it exports a
  `dbusmenu`, else `ContextMenu` at the item's bar-surface position. The wheel walks workspaces, the track over the
  minimap, the volume by `step` up to `max`, MPRIS tracks, or scrolls a
  tray item (smooth scrolling: one step per 15 px). A configured
  `ClickCommands` entry replaces a button's built-in action with
  `Wm(Spawn(cmd))`, so programs open on the clicked output with the
  compositor's environment. When the clicks hold a `Wm` and the bar's
  output is not focused, `FocusOutput(name)` comes first. Compositor
  actions go over IPC one request at a time, in order; the rest go to
  their provider.
- **Tray menus.** `TrayMenu` asks the D-Bus thread to follow the item's
  `com.canonical.dbusmenu` (`providers/dbus/menu.rs`): `AboutToShow(0)`,
  `GetLayout(0, -1)` parsed into `Menu { items: [MenuItem { id, label
  (mnemonic `_` removed), enabled, visible, toggle: None | Check(on) |
  Radio(on), separator, children }] }`, re-read on `LayoutUpdated` and
  `ItemsPropertiesUpdated` until closed, sent back as
  `SystemUpdate::Menu`. The transport (`transport/layer_shell/menu.rs`)
  opens the first level as an `xdg_popup` of the bar's layer surface
  (`get_popup`), anchored under the item, with a grab on the click's
  serial, and each open submenu as a child popup beside its row. The
  engine measures and paints a level (`engine/menu.rs`: rows of the bar's
  height, thin separators, check/radio marks, a `>` for submenus, dim
  disabled rows, the selection tinted with the accent) and `MenuNav`
  moves through it: Up/Down skip separators, disabled and hidden rows and
  wrap, Right/Enter open a submenu, Enter or a click chooses a leaf
  (`Event(id, "clicked")`, the menu closes), Left/Esc close one level,
  Esc on the root or the compositor's `popup_done` close it all; the
  pointer selects on hover. Keys arrive on a raw `wl_keyboard` (evdev
  codes, no xkb).
- **Formats.** Every system text widget takes `{placeholder}` formats
  (`{{`/`}}` escape; one parser in `locus_config::format`, rendering in
  `engine/format.rs`); validation rejects unknown placeholders. Icon
  placeholders pick from `icons` lists in equal bands of the level
  (charge, volume over `0..=max`, wifi strength); defaults are ASCII
  (`BAT`, `VOL`, `MUTE`, `WIFI`, `ETH`, `OFF`). Clock formats are `jiff`
  strftime with an optional time zone (offset or IANA name; names are
  resolved at bar start, `bar_config` when unknown).
- **Layout and style.** Left from the left edge, right from the right,
  center centred and shifted clear of both; on overflow the title (else
  the last left widget) shrinks with `…`, then widgets are hidden.
  `BarConfig.style: BarStyle` (colours, padding, spacing, margin,
  `Decoration { None, Pill, Box, Powerline }`; accent and urgent default
  to the border colours) and `BarConfig.widgets: WidgetOptions` (per-kind
  options and `WidgetStyle` overrides), all `#[serde(default)]`. Fonts:
  the first installed family of a stack, missing ones warned once, none
  at all → `font`; `LOCUS_BAR_FONTS` replaces system fonts (tests).
- **Rendering is transport-agnostic:** the engine paints into a CPU
  `Pixmap`. Moving the bar in-process later would only mean a new transport
  that hands the pixmap to `locus-render`, with no widget changes.
- **Providers.** Started only for configured kinds. Clock: a calloop
  timer re-armed each tick to the next wall-clock boundary of the finest
  unit its formats show (second for `%S %T %s %r %X %c`, else minute).
  Battery: `/sys/class/power_supply` system batteries (`scope = Device`
  skipped, `device` selects one) combined by energy, re-read every 30 s
  and on `NETLINK_KOBJECT_UEVENT` datagrams of `SUBSYSTEM=power_supply`;
  a failed read keeps the last value; no battery hides it. Volume
  (feature `pipewire`): the PipeWire loop's fd is a calloop `Generic`
  source, each wakeup one `iterate(0)`; follows the `default` metadata's
  `default.audio.sink` node's `Props` (`channelVolumes`, `mute`), shown
  as the cube root of the loudest channel; commands write `Props`
  keeping the channel balance; daemon gone → hidden, reconnect after 1 s
  doubling to 30 s. Scripts: `std::process::Command` children (stdin
  null, stderr shared), stdout a calloop source read once per wakeup
  through a `LineSplitter` (1 KiB lines); continuous scripts show each
  line and restart on failure with `Backoff` (1 s doubling to 30 s, reset
  after 60 s alive), interval scripts show the last line of each run and
  skip ticks while a run is alive; a child whose stdout closed is reaped
  without blocking (killed after 2 s); children die with their runner.
  IPC text: the provider asks `bar_texts` after `state` and applies
  `bar_text_changed`; a disconnect clears the texts.
- **No polling shell-outs** for core widgets: battery reads sysfs on uevent/
  timer, volume listens to PipeWire, the tray, MPRIS and network listen on
  D-Bus. Only `custom_script` spawns processes, from the bar itself so
  they inherit its environment; click commands go through the compositor.
- **D-Bus thread** (feature `dbus`, started only for network, MPRIS or
  tray): `zbus` 5 on `async-io`, connections built with
  `internal_executor(false)` and ticked by the thread's `LocalExecutor`,
  so zbus starts no thread of its own (`async-io` keeps its idle reactor
  helper thread). Updates go out over `calloop::channel`, commands come in
  over `async-channel`. Addresses come from `DbusAddresses::from_env` in
  the bar (tests pass a private bus). A bus that cannot be reached hides
  its widgets, is warned about once and retried every 30 s. Network: any
  `PropertiesChanged` from NetworkManager or its name changing hands
  re-reads `PrimaryConnection` → `Type`, `Id`, wifi access point `Ssid`
  and `Strength`. MPRIS: players from `ListNames` and `NameOwnerChanged`
  (`ignore` by short name), refreshed on their `PropertiesChanged`; shown
  is the last to switch to `Playing` among those playing, else the last
  to play, else the newest. Tray: owns `org.kde.StatusNotifierWatcher`
  when free and serves it, else follows the running watcher (and starts
  over when it changes hands); registers `StatusNotifierHost-<pid>`;
  items refetched (`GetAll`, including their `Menu` path) on their
  signals and dropped with their bus name. Icons are resolved on this thread: `IconPixmap` ARGB32 (the
  smallest size at least the icon's, else the largest) to premultiplied
  RGBA; `IconName` in `IconThemePath`, then the `tray.icon_theme` through
  `freedesktop-icons`, PNG by `tiny-skia`, SVG by `resvg`; attention
  icons while `NeedsAttention`; by-name cache cleared past 128 entries.
  Icon size: bar height − 2 × padding at the largest output scale.
  Tokio stays out of this crate too.
- **Features.** `pipewire` and `dbus`, both default. Without one its
  widgets are hidden and the bar says so once at `info`. CI lints
  `--all-features` and `locus-bar --no-default-features`.
- **Minimap:** the workspaces widget draws, for the active workspace, a thin
  second line split into one segment per column. Segment widths are
  proportional to the column widths; the viewport is highlighted and the
  focused column marked. It comes from the snapshot's `track`, so the
  first state already has it.

## 12a. Wallpaper (`locus-wallpaper`)

**Decision:** a first-party separate process like the bar (§12), so
decoding large or untrusted image files never runs on the compositor's
thread. Layer shell already places it (`ShellLevel::Background`); the
compositor has no wallpaper code beyond the supervisor.

```
locus-wallpaper/src/
  main.rs        stdin hand-off or --config FILE → run → exit code
  lib.rs         read_handoff / parse_handoff (protocol check)
  error.rs       WallpaperError: wallpaper_config, wallpaper_incompatible, wayland, io
  choice.rs      (config, outputs' active workspaces) → image per output
  image.rs       `~/` expansion, decode (image: JPEG, PNG, WebP), Sources: one decode per path
  compose.rs     Placement per WallpaperMode, compose to a buffer-sized pixmap, Recent (LRU)
  ipc.rs         subscribe [workspace, focus, outputs] + state; events trigger a state request
  transport.rs   SCTK: a layer surface per output, shm buffers, fractional scale + viewport
```

- **Surfaces.** Per `wl_output` whose image is set: layer `background`,
  namespace `locus-wallpaper`, anchored to all edges with size `0×0`,
  `exclusive_zone = -1`, no keyboard, an empty input region, opaque
  region over the whole surface, `XRGB8888` buffers. Created only for
  outputs with an image and destroyed when the image goes, so
  `appearance.background` stays the fallback. Outputs are matched to the
  snapshot by `wl_output` name (v4).
- **Choice.** An output shows the image of its active workspace, else
  the default; workspace numbers are per output, so an image for
  workspace 3 shows on every output whose active workspace is 3. Until
  the first snapshot nothing is shown; without `LOCUS_SOCKET` (a manual
  run) every output shows the default.
- **Scale.** With `wp_fractional_scale_v1` and `wp_viewporter` the buffer
  is `round(logical × preferred / 120)` and the viewport destination the
  logical size; otherwise the integer buffer scale.
- **Scaling.** `Fill` covers and crops centred, `Fit` letterboxes,
  `Stretch` distorts, `Center` is 1:1 in physical pixels, `Tile` repeats
  from the top-left (swaybg's modes). The cropped source is resized by
  `image::imageops::resize` (Catmull-Rom, its support widened when
  downscaling, so a 6000-pixel photo does not alias) and drawn over the
  image's colour, else `appearance.background`, with tiny-skia.
- **Caches.** Decoded images by path, decoded on first use and kept; a
  path that failed is warned about once and shows the colour. Per
  surface, the last 3 composed buffers by (image, physical size, scale),
  so flipping between two workspaces does not scale again. A surface
  commits only when that key changes: an idle session, or a switch to a
  workspace with the same image, commits nothing.
- **Hand-off.** `WallpaperHandoff { locus, protocol, wallpaper,
  background }`; another protocol exits 3 (not restarted), another crate
  version warns.

## 13. Errors, logging, diagnostics

- Library crates: one `thiserror` enum per crate (`LayoutError`,
  `RuleError`, `ConfigError`, `IpcError`, ...), each variant with a stable
  `code()`. No `anyhow` in libraries. `CompositorError` codes: `socket`
  (cannot listen), `backend` (winit window or event source), `keymap`
  (xkb rejects the RMLVO names, all four named), `renderer` (a frame
  failed; logged, the session continues), `shader` (a shader failed to
  compile at renderer init, the file named; startup stops),
  `event_loop` (calloop or the display failed), `ipc` (the IPC socket's
  directory cannot be created or is unsafe, the socket is held by a live
  Locus, or binding failed; per-connection I/O errors are logged, never
  fatal), `session` (no seat: libseat found neither seatd nor logind, or
  the seat is taken; the message says to start from a TTY with one of
  them). udev failures use `backend` with `backend: "udev"` (no GPU, a
  GPU that cannot be opened is logged with its path and skipped, the
  primary GPU removed); a failed `render_frame`/`queue_frame` is
  `renderer` naming the connector, logged, retried on the next frame.
  `locus-render`'s `RenderError` has `shader` and maps to it.
  `locus_wm::log::ReplayError` codes: `log_version` (no header, or a `v`
  this build cannot read), `log_parse` (a line that is not a log line,
  with its number, or a checkpoint out of place), `log_rules` (the
  header's rules no longer compile), `diverged` (checkpoint `n`, with a
  line diff of the recorded and replayed snapshots), `invariant` (after
  event `n`). `cargo xtask replay` prints them as `error[code]: message`.
  `LOCUS_RECORD` that cannot be opened is a warning, not an error.
  `ConfigErrorKind::InvalidOutput` (`output`, naming output, field, value
  and what was expected) and `InvalidInput` (`input`).
  `ConfigErrorKind::InvalidBarStyle` (`bar_style`): non-finite or
  negative bar paddings and radii, title `max_chars == 0`.
  `ConfigErrorKind::InvalidWidget` (`bar_widget`, naming widget, field,
  value and what was expected): unknown placeholder, unbalanced brace, a
  clock format `jiff` cannot format, an empty or malformed-offset time
  zone, empty icon list, battery `warning < critical`, volume `step == 0`
  or `max < step`, mpris `max_chars == 0`, script `interval_ms == 0`,
  `ipc_text` names not `[a-z0-9_-]{1,64}` or repeated in one bar. `BarError`:
  `bar_config`, `bar_incompatible`, `wayland`, `font`, `io`, printed by
  `locus-bar` as `error[code]: message`. `wallpaper` for a wallpaper
  path that is empty or neither absolute nor `~/`. `WallpaperError`:
  `wallpaper_config`, `wallpaper_incompatible`, `wayland`, `io`, printed
  by `locus-wallpaper` the same way; an unreadable image is a `warn!`,
  not an error.
  Protocol mistakes of clients (a screencopy buffer of the wrong size, a
  power mode for a gone output) are per-request protocol events plus a
  `debug!`, never a `CompositorError`.
  `locus-ipc`: `ErrorCode` on the wire (§11), `ClientError::code()` on the
  client side, printed by `locusctl` as `error[code]: message`.
- Binaries (`locus`, `locusctl`, `locus-bar`, `locus-wallpaper`, `xtask`): `anyhow` for
  propagation. `ConfigError` renders with rule/binding names so a failed
  `validate` reads like a compiler error.
- `tracing` everywhere. Spans: `event{kind}` around each `State::handle`,
  `frame{output}` around each render. `RUST_LOG`-style filtering through
  `tracing-subscriber`, with journald output under a session.
- `unwrap`/`expect` are denied by lint outside tests. Invariant breaks use
  `debug_assert!` in pure crates. In release, the compositor logs and
  degrades (e.g. re-runs layout) rather than aborting the session.

## 14. Testing strategy

| Layer | Technique |
| --- | --- |
| `locus-layout` | `proptest` invariants + `insta` ASCII snapshots of arrangements |
| `locus-rules` | unit tests, example verification in `compile` over every rule (default config and the template's), prefilter-vs-full-scan proptest, error snapshots |
| `locus-anim` | fake `Clock`, retarget-mid-flight cases |
| `locus-wm` | scenario tests: `Vec<Event>` → snapshot + effects; `tests/replay.rs` replays every `tests/logs/*.jsonl` (invariants after each event, every checkpoint, an `insta` snapshot of the final state and effect counts per kind). The seed logs are recorded by the real recorder through the headless compositor (`locus-compositor/tests/record.rs`, rewritten with `LOCUS_WRITE_LOGS=1`); a bug report's redacted log is added beside them. Unit tests of the format: round trip, version, cut and bad lines, tampered checkpoint, broken rules, redaction |
| benchmarks | `divan` benches, `cargo xtask bench`, not in CI: `locus-rules` resolve (10/100/1000 rules, app id and title rules), `locus-layout` arrange (Scroll/Stack/Grid at 1–500 windows), `locus-wm` handle over the seed logs with and without recording, `locus-render` `Planner::build` (10/100 windows and a dialog). Budgets in §5, §9 and step 16 |
| `locus-config` | one test per error code, rendered-errors snapshot, serde round-trip proptest; the template's `config_is_valid` run by `cargo xtask template` (part of `xtask ci`) on a copy whose `locus` git dependency is rewritten to this checkout's path |
| `locus-ipc` | `insta` wire-line snapshots of every request, message, event, topic and error code (fixture lists built through exhaustive matches); `Envelope<Request>`/`Envelope<Message>` round-trip proptests over generated actions, changes and snapshots; `LineBuffer` split-read and over-cap proptests; request error classification; `windows()` views; `Client` against a scripted `UnixListener` thread |
| `locusctl` | clap parse table (every `Action` spelled through the CLI, exhaustive), the binary against a fake server thread (output formats, remote error and missing socket exit codes) |
| `locus-render` | compile-only check that the elements satisfy `RenderElement` for `GlesRenderer` and (feature `multi`) `GbmMultiRenderer`; draw plans of `wm` scenes (no GPU): `insta` snapshots of layer lists, ghosts and animation mid-flight with a fixed `Instant`; `RenderCache` bookkeeping unit tests; shader sources checked for their uniforms. Shader compilation and drawing are checked by hand |
| `locus-compositor` | integration tests against the headless backend: `wayland-client` test clients on `UnixStream::pair` in the same thread, each wait alternating `Compositor::dispatch(0)` with non-blocking client reads until a `wl_display.sync` returns; assertions on what clients received (configures, states, `close`, keyboard enter/keys), `wm().snapshot()` and the recorded layers (animations advanced with the `ManualClock`); key events injected as evdev codes through the same filter as winit's; a `ManualClock` through `Compositor::with_clock`. IPC: connections on `UnixStream::pair` via `insert_ipc_client`, read without blocking between dispatches; the `all` stream compared with the recorded `Broadcast` effects; caps, malformed lines, disconnects; one file binds real sockets in a tempdir for the directory rules. The test API sits behind the `test-support` feature. Pure units: `pick_mode`/`arrange` tables, `clamp` table + proptest (always lands on an output), `Pacing`, cursor theme fallback/size/animation with an injected loader, VT keysyms. Headless: cursor status per surface and shape (`cursor_shown`), relative motion across outputs (`pointer_motion`), output config applied, no dmabuf without a GPU. Step 14 suites, one per protocol family: `popups`, `layer_focus`, `selection` (two clients, real pipes), `decoration`, `activation` (spawned children's environment), `fractional_scale` (+ viewport), `presentation`, `session_lock` (fake session for VT keys), `idle` (real 50 ms timeout), `output_power`, `pointer_constraints`, `screencopy` (shm contents read back); pure: the focus precedence table, activation freshness, confine rects, held frames. Step 15: `xwayland.rs` with `tests/common/fake-satellite.sh` (records argv, `DISPLAY` and its inherited fds, checked as listening in `/proc/net/unix`; accepts one client with `perl`) on a tempdir X directory: lazy start, `DISPLAY` in spawned children, restart by the next client, crash-loop stop, `--test-listenfd-support` failing, config off, missing binary, release on drop, `debug state`; pure: display search, lock format and stale locks, crash-loop counter. One test runs a real satellite (0.8.3), Xwayland and `xterm`, all in the dev image, so a native `cargo xtask ci` needs them installed. Step 16: `record.rs` (three recorded sessions replay with every checkpoint equal, a full disk stops recording only), `damage.rs` (5 s idle renders nothing, a focus move damages the two borders, a commit its surface, a bar redraw the bar; `frame_stats`), `isolation.rs` (a killed bar's zone released and the bar back after backoff, a stopped bar with a 128 KiB hand-off, a bar exiting mid hand-off, a child ignoring `SIGTERM` at quit; clients vanishing with a popup grab, before acking, mid capture, holding the clipboard; an unsent configure serial, an oversized buffer, long titles, 1000 map/unmap cycles, a client that stops reading; a proptest of 50 random operations over 3 clients with invariants after each). Winit is checked by hand (`cargo xtask run-nested`); udev (DRM, libseat, libinput, EDID, multi-GPU) is built and linted in CI and checked by hand from a TTY |
| `locus-bar` | layout arithmetic with a no-overlap proptest; `OutputView`s and click/wheel → `Click` tables per button, `SystemState::apply`; the format renderer (proptest: valid templates leave no placeholder) and icon bands; PNG paint snapshots (`insta` binary) of every widget and state, decoration and scratchpad status, scale 1 and 2 (tray included), with a fixture font only; providers without a session: clock boundaries, sysfs on tempdir trees and recorded uevent datagrams, `LineSplitter`, `Backoff` and real `sh` scripts on a calloop loop, volume arithmetic; the D-Bus thread against a private `dbus-daemon` (tempdir config; the test fails when the binary is missing) with fake NetworkManager, MPRIS players, SNI items and watcher served by zbus; the IPC provider against a scripted server on `UnixStream::pair`; end-to-end tests running the real binary against a headless compositor on real sockets (clicks, idle commits, a script line and a bar text redrawing, a click command spawned; a tray menu opened by a right click as a popup above the bar and chosen by keys, on a private bus). Menus: `dbusmenu` layout parsing from a recorded reply, a fake `dbusmenu` (open, click, `LayoutUpdated` re-read), the navigation table, PNG snapshots of a level at scale 1 and 2. PipeWire is checked by hand. Compositor side: `layer_shell.rs`, `pointer.rs`, `client_supervisor.rs` (scripts as fake bars and wallpaper clients, every case for both, `ManualClock` backoff), `ipc_bar_text.rs` |
| `locus-wallpaper` | pure: `place` table per mode and a sweep of degenerate and extreme sizes (crop inside the source, placement inside the buffer), exact pixels for `Center`/`Tile`/transparency/colour fill, `Recent` eviction, choice table, `~/` expansion, a failed path tried once, hand-off protocol check; PNG snapshots (`insta` binary) of every mode at scale 1 and 1.5 from generated gradients; end-to-end: the real binary against a headless compositor with two outputs (one at 1.5) on real sockets, asserting through the `test-support` accessors `background_pixel`, `background_buffer_size` and `background_buffer_id`: each output follows its active workspace and the default, JPEG/PNG/WebP, a missing image shows its colour, no surface without an image, a hot-plugged output, the buffer in physical pixels with the layer at the output's logical rect and no exclusive zone, no commit while idle or for the same image |

The bulk of behaviour lives in the pure crates, so `cargo nextest run` over
them is the primary feedback loop. It runs without a GPU, a seat, or a
Wayland session.

## 15. Morphly → Locus pattern map

| morphly (Go) | Locus (Rust) | Upgrade |
| --- | --- | --- |
| `internal/core` shared model, no sibling deps | `locus-core` | Cargo makes a reverse dependency impossible, not just discouraged |
| Stages never import each other; only `pipeline` wires them | Pure crates + `locus` composition root | DAG enforced by the crate graph |
| `pipeline` orchestrator runs stages per request | `locus-compositor` runs `Event → wm::handle → Effects → frame` | Pure core returns effects instead of performing I/O |
| `cmd/*` thin binaries | `locus`, `locusctl`, `locus-bar`, `xtask` bins | Same |
| One `Config` struct, testable `LoadFrom` | `ValidConfig` newtype from `validate()` | Unvalidated config unrepresentable |
| `DomainError{Op, Code}` | per-crate `thiserror` enums with stable `code()` | Exhaustive matching on error kinds |
| Injectable `core.Clock` | `Clock` trait | Same, plus deterministic animation tests |
| Rules as data, validated at load, every rule ships examples replayed as tests | `locus-rules` with `RuleExample`, examples verified by `RuleSet::compile` in `cargo test` | Patterns compiled once, linear-time regex |
| Engine vs language data (`rules` vs `rulesuk`) | Engine crates vs config data (`default_config`, user crate) | Same split |
| Inverted-index rule prefilter | App-id bucket index in `RuleSet` | Same idea, scaled down |
| Byte offsets + `ReverseMap` discipline | `Logical`/`Physical` typed geometry | Unit mix-ups are compile errors |
| Versioned response envelope | `Envelope<T>{v, id}` + schema snapshots | Breaking changes visible in review |
| Frontend boundary lint (`eslint-plugin-boundaries`) | Crate visibility + `unreachable_pub` lint | Compiler-enforced |
| ARCHITECTURE.md + step plans with deferral tables | Same docs workflow (section 17) | Same |

Not carried over: morphly's offline resource-build pipeline (mmap'd FST
artifacts) has no counterpart, since Locus has no large static datasets.

## 16. Deferred / open

| Item | Reason | Revisit when |
| --- | --- | --- |
| Runtime config file + hot reload (KDL) | Compiled config is the chosen model | Rebuild loop measurably slows daily tweaking |
| `wgpu` renderer | GLES is enough for 2D; wgpu adds memory/overhead | GLES limits a needed effect, or portability matters |
| Sticky windows | Liked in discussion, conflicts with strict per-workspace ownership | After scratchpads land; define as "pinned overlay" or drop |
| Overview / bird's-eye mode | "Maybe later" | After Grid layout is stable |
| Floating anything beyond dialogs | Product decision (no-floating) | Never by default; a rule-gated escape hatch only if a real app breaks |
| Drag-and-drop between tiles | HCI blind spot; needs pointer-grab design | With pointer/gesture work in Phase 4 |
| Session state persistence | Product decision (stateless) | Never by default |

## 17. Build order

Pure core first (morphly's "core + markup + segment offset-correct end to end
before anything else"). The compositor shell is written against a core that
is already tested.

1. **Scaffold:** workspace, lints, `deny.toml`, CI (fmt, clippy, nextest,
   deny), `xtask`.
2. **`locus-core` + `locus-layout`:** Scroll/Stack/Grid with proptest +
   snapshots. No Smithay yet.
3. **`locus-rules` + `locus-anim` + `locus-wm`:** full state machine
   driven by scenario tests (workspaces, track ops, hard stops, scratchpad
   lifecycle, dialog overlays, output hotplug).
4. **`locus-config`:** builder, validation, `default_config`, template crate.
5. **`locus-compositor` (winit):** nested compositor, `xdg-shell`, keyboard
   → `Action`, effects executor, plain rects, then real client surfaces.
6. **`locus-render`:** borders, gaps, rounded corners, animations, damage.
7. **`locus-ipc` + `locusctl`:** socket server, subscriptions, schema
   snapshots.
8. **`locus-bar`:** engine, workspaces+minimap+scratchpads widget, then
   system widgets and tray.
9. **udev backend:** DRM/KMS, libseat, libinput, hotplug, multi-GPU basics.
10. **Daily-driver protocols:** layer-shell for third-party clients,
    session-lock, idle-inhibit, screencopy/portals, fractional scale,
    `xwayland-satellite`.

Each step gets a `docs/stepN-implementation-plan.md` in the morphly format:
scope recap, sources of truth, decisions table, phases, tests, definition of
done, open risks, and a status section with measured actuals and an explicit
deferral table (nothing silently dropped).

The same rule holds after the build order is done: every change request
(feature, fix, refactor, dependency bump, tooling change) gets its own
`docs/changes/NNN-<slug>-implementation-plan.md` in that format before
work starts, and is listed in
[implementation-plan.md](implementation-plan.md#change-requests). The only
exception is a config-only change: one that edits configuration values
alone (`config-template/` settings, `*.toml` tool configs, CI or docker
settings) and touches no Rust code in `crates/`, `xtask/` or the
`locus-config` schema.
