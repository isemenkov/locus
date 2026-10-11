# Step 5 Implementation Plan — WM core: track + workspaces

Detailed plan for the first `locus-wm` step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 1 (product scope), 3 (core
data model, invariants), 4 (layout), 5 (rules), 6 (wm), 7 (animation) and
14 (testing).

## Scope recap

Step 5 = the deterministic state machine for one output: `State`, `Event`,
`Effect`, `WmConfig`, `State::handle(event, clock) -> Vec<Effect>`,
`State::arrangement(ws)` and a first `State::snapshot()`. Covered:

- One output's workspace pool: configurable count, workspaces exist when
  empty, each remembers layout, scroll, column order and focus.
- Track ops: `FocusNext`/`FocusPrev` (no wrap), `MoveColumn`,
  `ResizeColumn`, `SetColumnWidth`, close (request, then slide on unmap).
- `SetLayout`/`CycleLayout` keeping order, focus and scroll memory.
- `FocusWorkspace`, `SendToWorkspace { follow }`.
- Rule-driven placement on `WindowMapped` (`workspace`, `layout`, `width`,
  `focus` effects).
- `Spawn`, `Quit`, `Urgent`, `WindowPropsChanged` (title broadcast),
  `OutputChanged` (re-arrange).
- Effects derived by diffing the model before/after each event:
  `Configure`, `SetKeyboardFocus`, `RequestClose`, `Spawn`, `Broadcast`,
  `Redraw`, `Exit`.
- Scenario tests, `insta` text snapshots, a debug-build invariant check
  after every `handle`, and a `proptest` random-event-sequence suite.

Out of scope (step 6): dialog detection and the overlay set, the rule
`as_dialog`/`scratchpad`/`output` effects, scratchpads and
`ToggleScratchpad`, a second output (`FocusOutput`, `SendToOutput`,
migration on removal), `Effect::StartAnimation` and `AnimationRequest`,
`StateSnapshot` as a stable IPC payload. Config builder/validation of
`WmConfig` (step 7). Anything touching Wayland (step 8).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Effect derivation | Event handlers only mutate the model. One `reconcile(before: &Observed)` pass at the end of `handle` re-arranges every affected workspace, writes the clamped scroll back, and diffs an `Observed` view (per-window configured size + visibility, keyboard focus, active workspace, per-workspace layout, track snapshots, titles) against the previous one to produce effects. | One code path for "what the compositor must hear", so no handler can forget a `Configure` or a broadcast. The same diff gives `Redraw` for free. Step 6 adds animation requests to the same pass (rect diff). |
| Return type | `Vec<Effect>`, not `SmallVec<[Effect; 8]>`. | Events arrive at human rate; a `smallvec` dependency buys nothing measurable. ARCHITECTURE.md §6 updated. |
| Effect order | Within one `handle`: `RequestClose`/`Spawn`/`Exit` (in action order), then `Configure` (by workspace, then track order), `SetKeyboardFocus`, `Broadcast`s (workspace → layout → track → focus → title → urgent), `Redraw`. | Deterministic order makes effect lists snapshot-testable; configures before focus lets the client receive its size before it gets keys. |
| Configure visibility | Windows on the active workspace get their tile's size and `visible`; windows on inactive workspaces get `visible: false` with their last configured size. A window with no output yet gets no `Configure`. | Hidden windows keep a stable size (same reasoning as Stack's hidden tiles); workspace switches become plain visibility flips. |
| Positions | `Configure` carries size only. The compositor asks `State::arrangement(ws)` for rects when drawing. `arrangement` is `&self` and uses the stored (already clamped) scroll, so it equals what `reconcile` computed. | Avoids a second source of truth for positions; step 6 animation effects reference the same arrangement. |
| Window close | `Action::Close` emits `RequestClose(focused)` only. The model changes on `WindowUnmapped`, which removes the column; focus moves to the column that took its index (right neighbour), else the left one; the track slides via the next arrangement. | The client may refuse or ask to save; the model must reflect what is mapped, not what was requested. |
| Focus no-wrap | `FocusNext` on the last column (and `FocusPrev` on the first) produces no effects. Same in Stack and Grid, which navigate in track order. `FocusWorkspace(Next/Prev)` also does not wrap. | §1 and §6: hard stops live in `wm`. |
| Resize | Only in Scroll; no-op in Stack/Grid. Delta in the width's own unit is added directly (`Proportion` clamped to `[0.1, 1.0]`, `Fixed` clamped to `[64, usable]` px). A mismatched delta converts through `resolve_width`: `Pixels` on a proportion stores `Fixed(round(px + d))`; `Proportion` on a fixed width stores `Proportion((px + inner_gap)/(usable + inner_gap) + d)`. `SetColumnWidth` likewise Scroll only. | A width change that cannot be seen is confusing; widths still survive a layout switch because they are stored per column. The inverse formula is `resolve_width`'s, so a round trip is stable. |
| Move column | Swaps the focused column with its neighbour; focus stays on the moved window; at either end, no effects. In Stack/Grid it reorders too (order is shared by all layouts). | Order is the workspace's, not the layout's (§3). |
| New windows | Appended at the end of the target track with `rules.width` or `WmConfig::default_width`. Target workspace = `rules.workspace` if within `1..=count`, else the active one (out-of-range numbers are a step 7 `validate()` error). Focus: `rules.focus` or `WmConfig::focus_new` (default `true`); on an inactive workspace the window only becomes that workspace's remembered focus if it had none, and the active workspace does not change. | §1 append-at-end. Never stealing the screen for a window that opened elsewhere matches the HCI doc's interruption concerns. |
| Rule `layout` effect | Sets the target workspace's layout when the window maps (broadcasts `LayoutChanged` if it differs). | The only reading of a per-window layout effect that fits per-workspace layouts. Documented on `RuleEffects::layout`. |
| Rule re-evaluation | Rules run once, at map. `WindowPropsChanged` updates stored props and broadcasts `TitleChanged`; it never moves a window. | A browser changing its title must not make its window jump workspaces. |
| Event::OutputAdded | Gains `name: OutputName`: `OutputAdded { id, name, area, scale }`. | `OutputInfo` and rule `output` effects need the name; the compositor has it at hotplug time. ARCHITECTURE.md §6 updated. |
| Pools without output | `State::new` creates one parked pool (workspaces, no output). The first `OutputAdded` adopts it; windows mapped earlier appear then. Removing the only output parks the pool again: memory kept, only an `OutputsChanged` broadcast, no configures. A second `OutputAdded` in step 5 is recorded but gets no pool (step 6). | `handle` must be total for any event order; parking also is what step 6 wants when a laptop's only screen goes away. |
| Unknown / duplicate ids | Unmapping or changing an unknown window, or mapping an id twice, yields no effects and trips a `debug_assert!`. | §13: degrade in release, catch in debug. |
| `Tick` | No-op in step 5. | Reserved for step 6 (pending scratchpad timeouts). |
| `WmConfig` | `{ workspaces: NonZeroU8, default_layout: LayoutKind, default_width: ColumnWidth, focus_new: bool, style: LayoutStyle, animation: AnimationConfig }`, `Default` = 9, Scroll, full width, true, `LayoutStyle::default()`, `AnimationConfig::default()`. Plain struct, `serde` derive. `animation` stored but unused until step 6. | `locus-config` (step 7) builds it; keeping it plain data avoids a second builder. |
| Snapshot | `StateSnapshot { outputs, workspaces: [{ id, layout, scroll, focus, columns: [{ window, width, app_id, title }] }], focused_workspace, focused_window }`, `Serialize` only. Tests render it as text for `insta`. | Scenario tests need it now; step 6 extends it and fixes it as an IPC payload. |
| Errors | No `WmError` in step 5: inputs are typed and `handle` is total. | Nothing can fail; an empty error enum is noise. |

## Files created / modified

```
crates/locus-wm/Cargo.toml        deps: locus-core, locus-layout, locus-rules,
                                  locus-anim, serde; dev: proptest, insta, serde_json
crates/locus-wm/src/
  lib.rs          #![forbid(unsafe_code)], re-exports
  config.rs       WmConfig
  event.rs        Event
  effect.rs       Effect
  state.rs        State: new, handle, arrangement, snapshot
  model.rs        Pool, Workspace, WindowEntry, Location; lookup index
  place.rs        WindowMapped → rule resolution → target workspace, width, focus
  track.rs        focus next/prev, move, resize, set width, remove + refocus
  workspace.rs    focus / send to workspace, layout set / cycle
  reconcile.rs    Observed view, arrange + scroll write-back, diff → effects
  invariants.rs   #[cfg(debug_assertions)] check(&State)
  snapshot.rs     StateSnapshot
crates/locus-wm/tests/
  common/mod.rs   Scenario harness, text renderer, FakeCompositor, strategies
  track.rs        focus/move/resize/close scenarios
  workspaces.rs   switch, send, follow, layout memory
  placement.rs    rules on map, focus rules, inactive-workspace maps
  outputs.rs      parked pool, adopt, OutputChanged, removal
  invariants.rs   proptest random event sequences
  snapshots/
```

Modified: `crates/locus-wm/Cargo.toml` (workspace deps only, no new root
deps, no `deny.toml` change). `docs/ARCHITECTURE.md` §6 (`Vec<Effect>`,
`OutputAdded.name`, reconcile pass, close semantics, `WmConfig` fields),
`docs/implementation-plan.md` (step 5 status), doc comment on
`locus_rules::RuleEffects::layout`.

---

## Phase A — Types

```rust
pub enum Event {
    Action(Action),
    WindowMapped { id: WindowId, props: WindowProps },
    WindowUnmapped(WindowId),
    WindowPropsChanged { id: WindowId, props: WindowProps },
    OutputAdded { id: OutputId, name: OutputName, area: Rect<Logical>, scale: Scale },
    OutputRemoved(OutputId),
    OutputChanged { id: OutputId, area: Rect<Logical>, scale: Scale },
    Urgent(WindowId),
    Tick,
}

pub enum Effect {
    Configure { id: WindowId, size: Size<Logical>, visible: bool },
    SetKeyboardFocus(Option<WindowId>),
    RequestClose(WindowId),
    Spawn(Command),
    Broadcast(StateChange),
    Redraw(OutputId),
    Exit,
}
```

Both `Clone + Debug + PartialEq`. `Event` also `Serialize + Deserialize`
(recorded event logs, step 16); `euclid`'s `serde` feature already covers
`Scale`.

## Phase B — Model and invariants

```rust
struct Pool { output: Option<OutputSlot>, workspaces: Vec<Workspace>, active: usize }
struct OutputSlot { id: OutputId, name: OutputName, area: Rect<Logical>, scale: Scale }
struct Workspace { layout: LayoutKind, columns: Vec<Column>, focus: Option<WindowId>, scroll: ScrollOffset }
struct WindowEntry { props: WindowProps, location: Location, configured: Option<(Size<Logical>, bool)> }
enum Location { Track { pool: usize, workspace: usize } }   // step 6 adds Overlay, Scratchpad
```

`State` holds `config`, `rules`, `pools: Vec<Pool>` (one in step 5),
`windows: HashMap<WindowId, WindowEntry>`, `pending_outputs` (seen but
unpooled, step 6).

`invariants::check` (debug builds, end of every `handle`):

- every `WindowEntry` location points at a column holding that id, and
  every column's window has an entry pointing back (exactly-one-place
  rule, §3);
- no window id appears twice across all tracks;
- each workspace's `focus` is `None` or one of its columns, and is `None`
  only when the track is empty;
- `workspaces.len() == config.workspaces`, `active` in range;
- stored scroll equals the scroll `arrange` returns for it (settled);
- with an output, every window has `configured = Some(_)`.

## Phase C — Reconcile

```rust
struct Observed {
    configured: BTreeMap<WindowId, (Size<Logical>, bool)>,
    keyboard_focus: Option<WindowId>,
    active: Option<WorkspaceId>,
    layouts: BTreeMap<WorkspaceId, LayoutKind>,
    tracks: BTreeMap<WorkspaceId, TrackSnapshot>,
    titles: BTreeMap<WindowId, Option<String>>,
    outputs: Vec<OutputInfo>,
}
```

`handle` = `let before = self.observe(); dispatch(event); self.settle();
diff(before, self.observe())`. `settle` arranges every workspace of a
pooled output and stores the clamped scroll; `observe` reads only settled
state. `Redraw(output)` is emitted when any configure, visibility, active
workspace, layout or scroll on that output changed. Keyboard focus is the
active workspace's `focus`. `TrackChanged` only for Scroll workspaces
(`track_snapshot` is `None` otherwise).

## Phase D — Window and output events

- `WindowMapped`: `rules.resolve(&props)` → target per decisions table →
  append column → maybe focus → maybe set layout.
- `WindowUnmapped`: remove column, refocus neighbour, drop entry.
- `WindowPropsChanged`: replace props.
- `Urgent`: `Broadcast(Urgent { window })` directly (not a diffable state
  in step 5; step 6 adds per-window urgency for the bar).
- `OutputAdded` / `OutputRemoved` / `OutputChanged`: per decisions table.

## Phase E — Actions

Dispatch per `Action` variant into `track.rs` / `workspace.rs`. `Spawn`
→ `Effect::Spawn` (also with no output), `Quit` → `Effect::Exit`,
`Close` → `RequestClose`. Step 6 variants (`FocusOutput`, `SendToOutput`,
`ToggleScratchpad`) are no-ops with a `// step 6` match arm, not `todo!()`
(must stay total).

`SendToWorkspace { target, follow }`: moves the focused column (width
kept) to the end of the target, makes it the target's focus, refocuses the
source like a close; `follow` also activates the target. Target equal to
the source or out of range: no effects.

---

## Tests

### Harness (`tests/common`)

`Scenario::new(WmConfig, rules)` with helpers `output(w, h)`,
`map(app_id) -> WindowId`, `unmap(id)`, `act(Action)`, each returning the
effects; `render()` prints the snapshot as text:

```
output 1 "test" 1920x1080
* ws1 scroll   scroll=0     [foot]* [firefox] (0.5)
  ws2 stack                 (empty)
```

`FakeCompositor` applies effects (`Configure` → size/visible per window,
`SetKeyboardFocus`, `RequestClose` → records) and is compared with the
state after every step: same visible set, same sizes, same keyboard focus.
That checks the reconcile diff against the model rather than trusting it.

### Scenario files

- `track.rs`: focus next/prev and no-wrap at both ends (empty effects);
  move left/right and at the edges; resize in each unit, mismatched units,
  clamps; resize/set width no-op in Stack; close → `RequestClose` only,
  unmap middle → neighbour focused and scroll settles; unmap last column
  → focus moves left; unmap only column → focus `None`.
- `workspaces.rs`: switch keeps per-workspace layout/scroll/order/focus;
  `Next`/`Prev` no-wrap; switching hides old windows (`visible: false`,
  same size); send with and without follow; send to self/out of range is
  a no-op; layout cycle Scroll → Stack → Grid → Scroll keeps focus and
  restores scroll.
- `placement.rs`: rule to workspace 3 does not switch workspace and sets
  its focus only when empty; `focus: false`; rule width; rule layout
  change broadcast; out-of-range workspace falls back; props change never
  moves a window.
- `outputs.rs`: maps before any output appear on adoption with configures;
  `OutputChanged` reconfigures every visible window; removing the output
  keeps memory and re-adding restores it; second output ignored.
- Effects snapshots (`insta`) for a handful of longer scenarios: the event
  list, the effect list per step and the final render.

### `tests/invariants.rs` (proptest)

Strategy: sequences of 1..200 events mixing maps (random app ids from a
small set, some matching a rule), unmaps of live and dead ids, every step
5 action, output add/change/remove. After each event: no panic, invariant
check (always on in tests via a `#[doc(hidden)] pub fn check_invariants`),
`FakeCompositor` agrees with the state, `arrangement(ws)` equals a fresh
`arrange` with stored scroll, and handling `Tick` immediately after yields
no effects (reconcile is idempotent). Regression files committed
(`FileFailurePersistence::Direct`, as in steps 2 and 4).

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container
  (fmt, clippy `-D warnings`, `deps` DAG: `locus-wm` → core, layout, rules,
  anim only, nextest + doctests, deny).
- Public API matches this plan or every difference is in the deviations
  table.
- Every action and event variant has at least one scenario test; step 6
  variants have a test asserting they are no-ops for now.
- Proptest suite passes at the default case count; regression files and
  snapshots reviewed and committed.
- `cargo doc -p locus-wm` without warnings; doc comments state close
  semantics, no-wrap, append-at-end, rule-at-map-only, effect ordering.
- ARCHITECTURE.md §6 and implementation-plan.md updated.

## Open risks to watch during implementation

- **Reconcile cost:** re-arranging every workspace per event is
  `O(windows)`; fine for tens of windows. If the step 16 performance pass
  flags it, track dirty workspaces instead of all.
- **Float noise in diffs:** `Configure` diffs compare `f64` sizes; a
  scroll write-back that changes a size by an ulp would spam configures.
  Arrange is deterministic, so equal inputs give equal outputs; the
  idempotence proptest guards it. If it ever fires, round sizes to the
  configured integer size before diffing, not with an epsilon.
- **`TrackSnapshot` only for Scroll:** the bar minimap (step 11) may want
  order info for Stack/Grid workspaces too. If so, build the snapshot from
  columns directly in `wm` instead of via `Arrangement::track_snapshot`.
- **Min/max size hints:** columns ignore `props.min_size` in step 5. A
  client with a min width larger than its column will overflow; decide in
  step 8 whether resize clamps honour it.
- **Parked pool vs step 6 migration:** step 6's "move to primary output"
  must reuse the parked-pool path for the last-output case, not add a
  second mechanism.
- **Effect order assumptions in the compositor:** step 8 must not rely on
  more ordering than the decisions table guarantees.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `State.pools: Vec<Pool>`, `Location::Track { pool, workspace }` | One `pool: Pool`; `Location::Track { workspace }`. | Step 5 has exactly one pool; a `Vec` always indexed at 0 adds indexing without behaviour. Step 6 introduces the `Vec` together with output focus. |
| `arrangement(ws) -> Arrangement` | `-> Option<Arrangement>`. | A workspace on an unpooled or unknown output, or while parked, has no area to arrange in. |
| Unknown ids trip a `debug_assert!` | Unmap, props change and urgent for an unknown window are silent no-ops. Only a duplicate map (and a duplicate `OutputAdded`) asserts. | `xdg_activation` urgency and property updates can race with an unmap; the proptest feeds dead ids on purpose. |
| Inactive-workspace windows keep their last configured size | They get the size their tile has in that workspace's arrangement, `visible: false`. | Same result for a plain switch, but a window mapped or sent to an inactive workspace (or one whose layout a rule changes) is configured with the size it will show at, and `settle` needs no special case. |
| `Redraw` when any configure, visibility, active workspace, layout or scroll on the output changes | `Redraw` when the active workspace's visible tiles (rect + window), the output's area/scale, or keyboard focus change. | Precise: a window appended off-screen or a hidden Stack tile does not redraw; a Grid focus change (border, no configure) does. |
| Broadcast order workspace → layout → track → focus → title → urgent | `OutputsChanged` first, then as planned. | The plan did not place it; outputs are the outermost change. |
| — | `LayoutChanged`/`TrackChanged`/`TitleChanged` only for workspaces and windows present before and after the event. A newly adopted output is announced by `OutputsChanged` + `WorkspaceFocused`; a new window by its configure and focus. | Avoids nine layout broadcasts on every hotplug; subscribers re-read the snapshot on `OutputsChanged`. |
| Removing the only output parks the pool; a second output is ignored | Removing the pooled output hands the pool to the first unpooled output if there is one, else parks it. | Leaving windows invisible while a screen is connected is the worst outcome; this is the parked-pool path step 6 extends, not a second mechanism. |
| `StateSnapshot.workspaces[].id` | `output: Option<OutputId>`, `number`, `active`. | A parked pool has no `WorkspaceId`. |
| `invariants.rs` behind `#[cfg(debug_assertions)]` | `check` always compiled, returns `Result<(), String>`; `handle` calls it only in debug builds; `#[doc(hidden)] State::check_invariants` panics with the violation. | Tests can check in release builds too (`cargo test --release` passes). |
| — | Rule `focus: false` on the active workspace still focuses the window when the track was empty. | Invariant: a non-empty workspace has a focus. |
| — | `WmConfig` is `#[serde(default)]`; `Event` is adjacently tagged (`type`/`args`) like `Action`. | Internally tagged enums cannot hold newtype ids. Round-trip unit test in `event.rs`. |
| Strategies in `tests/common` | In `tests/invariants.rs`, the only user. | Keeps `common` to the harness. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG, nextest 180/180 + doctests, deny). Natively: clippy, `cargo test
-p locus-wm` in debug and release, `cargo doc -p locus-wm` with `-D
warnings`. 49 scenario tests, one serde round-trip unit test, one
proptest (random sequences of up to 200 events over random configs, every
step checked against a fake compositor, `Tick` after each must be
effect-free). Four insta snapshots reviewed (`track__half_columns_session`,
`workspaces__workspace_session`, `placement__placement_session`,
`outputs__hotplug_session`). No proptest regression file: the suite never
failed on the final code. Mutation checks: skipping the scroll write-back
in `settle` and ignoring visibility in the configure diff each fail the
proptest within a few cases.
