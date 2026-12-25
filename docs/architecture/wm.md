# Window-management core (`locus-wm`)

The "brain": a deterministic state machine with no I/O.

```rust
pub struct State { /* outputs, workspace pools, scratchpads, overlays, focus, ... */ }

pub enum Event {
    Action(Action),
    WindowPending { id: WindowId, props: WindowProps },   // before the first buffer
    WindowMapped { id: WindowId, props: WindowProps },
    WindowUnmapped(WindowId),
    WindowPropsChanged { id: WindowId, props: WindowProps },
    WindowSizeChanged { id: WindowId, size: Size<Logical> },   // dialogs, fullscreen centring
    WindowFullscreen { id: WindowId, on: bool },
    OutputAdded { id: OutputId, name: OutputName, area: Rect<Logical>,
                  bounds: Option<Rect<Logical>>, scale: Scale },   // bounds None = area
    OutputRemoved(OutputId),
    OutputChanged { id: OutputId, area: Rect<Logical>, bounds: Option<Rect<Logical>>, scale: Scale },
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
    Close, Spawn(Command), PowerOutputs(bool), Lock, Quit,
    ScaleOutput { output: Option<OutputName>, change: ScaleChange },   // None = focused
}

pub enum ScaleChange { Set(f64), By(f64), Reset }

pub enum Effect {
    Configure { id: WindowId, size: Size<Logical>, visible: bool, fullscreen: bool },
    SetKeyboardFocus(Option<WindowId>),
    StartAnimation(AnimationRequest),     // { window, from, to }
    RequestClose(WindowId),
    Spawn(Command),
    OutputPower { on: bool },            // the model is unchanged
    ScaleOutput { id: OutputId, change: ScaleChange },   // OutputChanged follows
    Lock,                                // start the lock screen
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
    pub presets: Vec<PresetDef>,         // { name, at_start, apps: [{ command, rule }] }
    pub preset_timeout: Duration,        // `preset_timeout_ms`, default 10 s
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
  outputs, scratchpad status, each output's `Scene`, the rects of
  each active workspace's tiles) against the one taken before the event.
  The pass arranges each workspace once and builds the drawn frame once
  (`Settled`); configures, focus and the observation all read that, not
  a fresh arrange. Titles are not observed: `WindowPropsChanged` that
  changes a mapped window's title queues its `TitleChanged`.
  `handle` is the only way to change a `State`, so the view observed at
  the end of one event is kept as the next one's `before`: one
  observation per event. Debug builds observe again from a fresh arrange
  and assert the kept view is equal, and assert that each arrangement
  stays the same once its scroll is stored.
  Every `Configure`, `SetKeyboardFocus`, `StartAnimation`, `Broadcast` and
  `Redraw` comes from that diff, so no handler can forget one. Effect
  order within one `handle`: `RequestClose`/`Spawn`/`OutputPower`/
  `ScaleOutput`/`Exit`,
  then `PresetGaveUp` and the next preset app's `Spawn`, `Configure`
  (outputs in connection order, each by workspace then track order; then
  dialogs in map order; then scratchpads in config order),
  `SetKeyboardFocus`, `StartAnimation` (same order as `Configure`),
  `Broadcast`s (outputs, workspace, layout, track, focus, title,
  scratchpad, urgent), `Redraw` (output order). `Redraw` for an output
  whose `Scene` changed or that got an animation.
- **Scene.** `State::scene(output)` is everything the compositor draws on
  one output: `items` bottom to top (the active workspace's visible tiles
  in track order, or only its fullscreen window, then workspace dialogs,
  the open scratchpad, its dialogs; a track focus mapped with rule
  `above_scratchpad` and the dialogs it owns move after those while a
  scratchpad is open), each a `SceneItem { window, kind:
  Tile | Fullscreen | Dialog | Scratchpad, frame, content }`; the area,
  scale, the keyboard focus if the output is focused, and the urgent
  windows among the items.
- **Fullscreen** is a window state, not a layout. `WindowFullscreen { on:
  true }` on a tile that is its workspace's track focus sets
  `Workspace.fullscreen`; the window keeps its column, so the track,
  focus return on close and widths are untouched. While set, the
  workspace's scene holds that window alone as `Fullscreen` with `frame`
  = the output's `bounds` (bar zones included) and no border, `content`
  = its committed size centred in the frame (the frame until it
  commits); its other tiles are configured `visible: false`, its dialogs
  and an open scratchpad stay above, unless the window was mapped with
  rule `above_scratchpad`: then the open scratchpad stays under it. It is configured at `bounds` with
  `fullscreen: true` (`visible` while its workspace is active, so a
  workspace switch keeps it). It ends on `on: false`, unmap, or losing
  the track focus (`FocusNext`, a new focused window, `SendToWorkspace` /
  `SendToOutput`). A pending window keeps the request and is predicted
  and mapped into fullscreen when it takes the track focus. Dialogs and
  scratchpads ignore it. `WorkspaceSnapshot.fullscreen` shows it.
- **Borders take space.** `WmConfig::border_width` (validation copies
  `appearance.border.width`) is inset on every side: `content =
  border_content(frame, width)`. A tile's or scratchpad's layout rect is
  its frame and the client is configured to the content. A dialog's
  client size is its content (shrunk to the area less the border) and its
  frame grows around it, so configure rounds never shrink it. Width `0`
  makes frame and content equal.
- **Focus stack.** Keyboard focus is derived, never stored: on the focused
  output, a track focus with rule `above_scratchpad` while a scratchpad
  is open, else the open scratchpad's newest drawn dialog, else the open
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
  leaves the track on `WindowUnmapped`. A tile that took the focus from
  another column at map remembers it (`Workspace.origin`) as long as it
  keeps that focus; if it leaves the track (close, or sent to another
  workspace) while holding it and the origin is still a column there,
  the origin takes the focus back. Otherwise the right neighbour (else the
  left) takes it. The track slides to the new focus. The origin is
  dropped in `settle` once the focus moved on or the origin left; it is
  not in snapshots, replay rebuilds it from the events.
- **Placement at map only.** Rules resolve once on `WindowMapped`, in this
  order: a window that is no dialog (rule `as_dialog`, else role, parent
  or fixed size) and matches the waiting preset app's rule, else the
  first late app's in preset and app order, is that app's (its rule's effects override the global ones; always a tile); a
  `scratchpad` naming a defined pad without a window claims it; a
  dialog joins the overlays; anything else joins the target track: rule
  `output` if connected, else the focused output; rule `workspace` there,
  else its active one. A tile with rule `slot` is inserted before the
  first column whose window has a higher slot (unslotted columns are not
  compared; equal slots keep map order), any other tile appends. An
  unfocused column inserted before the focus of a scrolling track scrolls
  the track with it, so the focus stays where it is drawn. Slots apply at
  map only: moves ignore them. Width, layout of the target
  workspace and focus as before. A window mapping elsewhere never switches
  workspace or output focus. `WindowPropsChanged` only updates props and
  broadcasts the title.
- **Pending windows.** `WindowPending` (initial commit, no buffer yet)
  records the window apart from the model. After every settle, each
  pending window is mapped alone on a copy of the model, and the copy's
  configured size and fullscreen state are what the window gets
  (`Configure`), always with `visible: true` (change 053): `visible:
  false` is sent as `xdg_toplevel.suspended`, and Qt and Chromium draw
  nothing while suspended, so a window landing hidden would never get
  its first buffer and never map. One that maps where it is not drawn
  then gets a `visible: false` configure at the same size; any other
  first configure is the mapped one by construction; `State::pending_output` names the output it would be
  drawn on. Nothing else changes: no layout, scene, focus, broadcast or
  animation. The prediction follows layout and output changes and
  `WindowPropsChanged` while pending. `WindowMapped` then places it as
  above with the props it has then, so rules, `focus_new` and a dialog's
  owner see the state at the first buffer, not at the initial commit.
  `WindowUnmapped` on a pending id drops it; `WindowFullscreen` is kept
  for its map; `FocusWindow`, `Urgent` and `WindowSizeChanged` ignore
  it. A `WindowMapped` without a prior
  `WindowPending` (older logs) places the window directly. Pending
  windows are in no snapshot or IPC reply.
- **Outputs.** One pool of `workspaces` per connected output, in
  connection order; the oldest is primary. A new output gets a fresh pool
  and does not take focus. `State::new` creates one parked pool; the first
  `OutputAdded` adopts it. `FocusOutput`/`SendToOutput` resolve
  `Name`, `Next`/`Prev` (sorted by area origin, no wrap) and `Dir`
  (nearest centre strictly that way, then across, then by id).
  `ScaleOutput` resolves the name or the focused output and only asks:
  the model's scale changes with the `OutputChanged` the compositor sends
  back. An unknown name or no output is a no-op.
- **Workspace targets.** `FocusWorkspace`/`SendToWorkspace` resolve
  `WorkspaceRef` on the focused pool: `Number`, `Next`/`Prev` (index ± 1,
  no wrap) and `Last`, the pool's previously active workspace. Every
  change of a pool's `active` (`FocusWorkspace`, `SendToWorkspace` with
  `follow`, `FocusWindow` on another workspace) records the old index as
  `previous`; refocusing the active one keeps it. No target, no-op.
  `previous` is in no snapshot; replay rebuilds it from the events.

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
  pad returns to closed on the first event after `scratchpad_timeout` at
  which no pending window would claim it: a `Tick`, or the unmap or props
  change that drops the last claimant.
  Toggling shows a hidden pad on its pinned output (if connected) or the
  focused one and focuses that output; hides a pad open on the focused
  output; moves a global pad open elsewhere to the focused output. One open
  pad per output, filling its area. Unmapping the window closes the pad.
- **Presets** (changes 052, 053): each app of each preset is `Idle`,
  `Queued`, `Waiting { since }`, `Claimed { window }` or `Late { since
  }`. `RunPreset` queues the preset's idle and late apps in order (unknown name: no-op) on one
  global queue; at most one app waits at a time, across presets. At the
  end of every `handle`: claimed apps whose window is gone and late
  apps older than `PRESET_LATE_CLAIM` (60 s) become idle; a waiting app
  gives up (`Effect::PresetGaveUp`, which the compositor logs as a
  warning) and becomes late on the first event after `preset_timeout`
  at which no pending window would claim it, or after twice that
  whatever is pending, so a window that never draws cannot stall the
  queue; then, if none waits, the queue's head is spawned and waits.
  The next non-dialog window that maps and matches the waiting app's
  rule (compiled alone into its own `RuleSet`), else a late app's, is
  claimed by it, as above, so a slow app still lands where the preset
  says;
  the pending prediction maps on a copy, so it includes the claim. A
  window opened by hand while an app waits and matching it is claimed
  too; one mapped while nothing waits never counts as an app's. The
  compositor's `autostart` spawns the plain commands, then dispatches
  `RunPreset` for every `at_start` preset in config order. Preset state
  is in no snapshot or IPC reply; replay rebuilds it from actions, maps
  and ticks.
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
