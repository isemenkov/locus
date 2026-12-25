#![allow(dead_code, reason = "each test binary uses a subset")]
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::num::{NonZeroU8, NonZeroU32, NonZeroU64};
use std::time::Duration;

use locus_core::{
    Action, ColumnWidth, Command, LayoutKind, Logical, ManualClock, OutputId, OutputName,
    OwnerSnapshot, Point, Proportion, Rect, Scale, ScratchpadName, Size, StateChange,
    StateSnapshot, WindowId, WindowProps, WorkspaceId, WorkspaceNumber,
};
use locus_layout::border_content;
use locus_rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleName, RuleSet};
use locus_wm::{
    AnimationRequest, Effect, Event, SceneItem, SceneKind, ScratchpadDef, State, WmConfig,
};

pub(crate) const NONE: [Effect; 0] = [];
pub(crate) const NO_CONFIGURES: [&Effect; 0] = [];
pub(crate) const NO_ANIMATIONS: [AnimationRequest; 0] = [];
pub(crate) const NO_REDRAWS: [OutputId; 0] = [];

pub(crate) fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

pub(crate) fn output_id(n: u32) -> OutputId {
    OutputId::from_raw(NonZeroU32::new(n).unwrap())
}

pub(crate) fn num(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

pub(crate) fn prop(p: f32) -> ColumnWidth {
    ColumnWidth::Proportion(Proportion::new(p).unwrap())
}

pub(crate) fn fixed(px: u32) -> ColumnWidth {
    ColumnWidth::Fixed(NonZeroU32::new(px).unwrap())
}

pub(crate) fn size(w: f64, h: f64) -> Size<Logical> {
    Size::new(w, h)
}

pub(crate) fn area(w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::origin(), Size::new(w, h))
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

pub(crate) fn pad_name(name: &str) -> ScratchpadName {
    ScratchpadName::new(name).unwrap()
}

/// A scratchpad running `name-cmd`, global unless `output` is given.
pub(crate) fn pad_def(name: &str, output: Option<&str>) -> ScratchpadDef {
    ScratchpadDef {
        name: pad_name(name),
        command: Command::new([format!("{name}-cmd")]).unwrap(),
        output: output.map(|o| OutputName::new(o).unwrap()),
        icon: None,
        label: None,
    }
}

pub(crate) fn config(workspaces: u8) -> WmConfig {
    WmConfig {
        workspaces: NonZeroU8::new(workspaces).unwrap(),
        ..WmConfig::default()
    }
}

/// A rule matching app id `app` exactly.
pub(crate) fn rule(name: &str, app: &str, then: RuleEffects) -> Rule {
    Rule::new(
        RuleName::new(name).unwrap(),
        Matcher::app_id(Pattern::exact(app)),
        then,
    )
    .example(RuleExample::matches(WindowProps::toplevel(app)))
}

pub(crate) fn rules(rules: Vec<Rule>) -> RuleSet {
    RuleSet::compile(rules).unwrap()
}

pub(crate) fn configure(id: WindowId, w: f64, h: f64, visible: bool) -> Effect {
    Effect::Configure {
        id,
        size: size(w, h),
        visible,
        fullscreen: false,
    }
}

pub(crate) fn configure_fullscreen(id: WindowId, w: f64, h: f64, visible: bool) -> Effect {
    Effect::Configure {
        id,
        size: size(w, h),
        visible,
        fullscreen: true,
    }
}

pub(crate) fn broadcasts(effects: &[Effect]) -> Vec<&StateChange> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Broadcast(change) => Some(change),
            _ => None,
        })
        .collect()
}

pub(crate) fn animations(effects: &[Effect]) -> Vec<AnimationRequest> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::StartAnimation(request) => Some(*request),
            _ => None,
        })
        .collect()
}

pub(crate) fn redraws(effects: &[Effect]) -> Vec<OutputId> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Redraw(output) => Some(*output),
            _ => None,
        })
        .collect()
}

pub(crate) fn configures(effects: &[Effect]) -> Vec<&Effect> {
    effects
        .iter()
        .filter(|e| matches!(e, Effect::Configure { .. }))
        .collect()
}

/// Mirrors what a compositor knows after executing effects.
#[derive(Debug, Default)]
pub(crate) struct FakeCompositor {
    pub(crate) windows: BTreeMap<WindowId, (Size<Logical>, bool)>,
    /// Windows last configured fullscreen.
    pub(crate) fullscreen: BTreeSet<WindowId>,
    /// Each output's whole rect.
    pub(crate) bounds: BTreeMap<OutputId, Rect<Logical>>,
    pub(crate) keyboard_focus: Option<WindowId>,
    pub(crate) close_requests: Vec<WindowId>,
    pub(crate) spawned: Vec<Command>,
    pub(crate) gave_up: Vec<Command>,
    pub(crate) animations: Vec<AnimationRequest>,
    pub(crate) exited: bool,
    /// The last output power asked for.
    pub(crate) power: Option<bool>,
    /// Keyboard layout switches asked for; `true` is forward.
    pub(crate) layout_switches: Vec<bool>,
    /// `Lock` effects so far.
    pub(crate) locks: usize,
    /// The config's border width, to derive content from frames.
    pub(crate) border: f64,
    /// Windows sent `WindowPending` and not mapped or unmapped since:
    /// configured, but in no model or scene.
    pub(crate) pending: BTreeSet<WindowId>,
}

impl FakeCompositor {
    fn bounds(&self, output: OutputId) -> Rect<Logical> {
        self.bounds[&output]
    }

    fn verify_item(&self, output: OutputId, item: &SceneItem) {
        if item.kind == SceneKind::Fullscreen {
            assert_eq!(item.frame, self.bounds(output), "fullscreen frame");
            assert!(
                item.frame.contains_rect(&item.content),
                "fullscreen content inside its frame"
            );
        } else {
            assert_eq!(
                item.content,
                border_content(item.frame, self.border),
                "content inside the border"
            );
        }
    }

    pub(crate) fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Configure {
                    id,
                    size,
                    visible,
                    fullscreen,
                } => {
                    self.windows.insert(*id, (*size, *visible));
                    if *fullscreen {
                        self.fullscreen.insert(*id);
                    } else {
                        self.fullscreen.remove(id);
                    }
                }
                Effect::SetKeyboardFocus(focus) => self.keyboard_focus = *focus,
                Effect::StartAnimation(request) => self.animations.push(*request),
                Effect::RequestClose(id) => self.close_requests.push(*id),
                Effect::Spawn(command) => self.spawned.push(command.clone()),
                Effect::Exit => self.exited = true,
                Effect::OutputPower { on } => self.power = Some(*on),
                Effect::SwitchKeyboardLayout { forward } => self.layout_switches.push(*forward),
                Effect::Lock => self.locks += 1,
                Effect::PresetGaveUp { command, .. } => self.gave_up.push(command.clone()),
                Effect::ScaleOutput { .. } | Effect::Broadcast(_) | Effect::Redraw(_) => {}
            }
        }
    }

    /// Asserts that what the effects told the compositor matches the model:
    /// keyboard focus, and with an output, every tile's size and visibility,
    /// and exactly the windows the scenes draw are visible.
    pub(crate) fn verify(&self, state: &State) {
        let snapshot = state.snapshot();
        assert_eq!(
            self.keyboard_focus, snapshot.focused_window,
            "keyboard focus"
        );
        if snapshot.outputs.is_empty() {
            return;
        }
        let mut drawn = BTreeSet::new();
        for output in &snapshot.outputs {
            let scene = state.scene(output.id).unwrap();
            assert_eq!(scene.area, output.area, "scene area");
            let expected_focus = output.focused.then_some(snapshot.focused_window).flatten();
            assert_eq!(scene.focus, expected_focus, "scene focus");
            for item in &scene.items {
                let window = item.window;
                assert!(drawn.insert(window), "window {window} drawn twice");
                self.verify_item(output.id, item);
            }
            for placed in &scene.items {
                if let Some(pad) = snapshot
                    .scratchpads
                    .iter()
                    .find(|p| p.window == Some(placed.window))
                {
                    assert_eq!(placed.kind, SceneKind::Scratchpad);
                    assert_eq!(placed.frame, output.area, "pad {} fills the area", pad.name);
                    assert_eq!(
                        self.windows.get(&placed.window).map(|c| c.0),
                        Some(border_content(output.area, self.border).size),
                        "pad {} configured to the area",
                        pad.name
                    );
                }
            }
        }

        let mut expected = BTreeMap::new();
        for ws in &snapshot.workspaces {
            let id = WorkspaceId {
                output: ws.output.unwrap(),
                number: ws.number,
            };
            let arrangement = state.arrangement(id).unwrap();
            assert_eq!(arrangement.scroll, ws.scroll, "stored scroll is settled");
            if let Some(fullscreen) = ws.fullscreen {
                assert_eq!(ws.focus, Some(fullscreen), "fullscreen is the track focus");
            }
            for tile in arrangement.tiles {
                let configured = if ws.fullscreen == Some(tile.window) {
                    (self.bounds(id.output).size, ws.active)
                } else {
                    (
                        border_content(tile.rect, self.border).size,
                        ws.active && tile.visible && ws.fullscreen.is_none(),
                    )
                };
                expected.insert(tile.window, configured);
            }
        }
        let fullscreen: BTreeSet<WindowId> = snapshot
            .workspaces
            .iter()
            .filter_map(|ws| ws.fullscreen)
            .chain(
                self.fullscreen
                    .iter()
                    .copied()
                    .filter(|id| self.pending.contains(id)),
            )
            .collect();
        assert_eq!(self.fullscreen, fullscreen, "configured fullscreen");
        for (id, configured) in &expected {
            assert_eq!(
                self.windows.get(id),
                Some(configured),
                "tile {id} configure"
            );
        }

        let live: BTreeSet<WindowId> = snapshot
            .workspaces
            .iter()
            .flat_map(|ws| ws.columns.iter().map(|c| c.window))
            .chain(snapshot.overlays.iter().map(|o| o.window))
            .chain(snapshot.scratchpads.iter().filter_map(|p| p.window))
            .chain(self.pending.iter().copied())
            .collect();
        assert_eq!(
            self.windows.keys().copied().collect::<BTreeSet<_>>(),
            live,
            "every live window configured"
        );
        let visible: BTreeSet<WindowId> = self
            .windows
            .iter()
            .filter(|(id, _)| !self.pending.contains(id))
            .filter_map(|(&id, &(_, visible))| visible.then_some(id))
            .collect();
        assert_eq!(visible, drawn, "configured visible = drawn by a scene");
    }
}

/// Rank of an effect in the documented order; must not decrease.
fn rank(effect: &Effect) -> u8 {
    match effect {
        Effect::RequestClose(_)
        | Effect::Spawn(_)
        | Effect::PresetGaveUp { .. }
        | Effect::OutputPower { .. }
        | Effect::ScaleOutput { .. }
        | Effect::SwitchKeyboardLayout { .. }
        | Effect::Lock
        | Effect::Exit => 0,
        Effect::Configure { .. } => 1,
        Effect::SetKeyboardFocus(_) => 2,
        Effect::StartAnimation(_) => 3,
        Effect::Broadcast(change) => match change {
            StateChange::OutputsChanged { .. } => 4,
            StateChange::WorkspaceFocused { .. } => 5,
            StateChange::LayoutChanged { .. } => 6,
            StateChange::TrackChanged { .. } => 7,
            StateChange::FocusChanged { .. } => 8,
            StateChange::TitleChanged { .. } => 9,
            StateChange::ScratchpadChanged { .. } => 10,
            StateChange::Urgent { .. } => 11,
        },
        Effect::Redraw(_) => 12,
    }
}

pub(crate) fn assert_ordered(effects: &[Effect]) {
    for pair in effects.windows(2) {
        assert!(
            rank(&pair[0]) <= rank(&pair[1]),
            "effects out of order: {:?} before {:?}",
            pair[0],
            pair[1]
        );
    }
}

/// Drives a [`State`] like the compositor would, checking after every event
/// that the model is consistent and the effects reproduce it.
pub(crate) struct Scenario {
    pub(crate) state: State,
    pub(crate) fake: FakeCompositor,
    pub(crate) clock: ManualClock,
    next_window: u64,
    next_output: u32,
    outputs: BTreeMap<OutputId, Rect<Logical>>,
    default_layout: LayoutKind,
    last: Vec<Effect>,
    log: String,
    pending: BTreeMap<WindowId, WindowProps>,
}

impl Scenario {
    pub(crate) fn new(config: &WmConfig, rules: RuleSet) -> Self {
        Self {
            state: State::new(config, rules),
            fake: FakeCompositor {
                border: config.border_width,
                ..FakeCompositor::default()
            },
            clock: ManualClock::new(),
            next_window: 1,
            next_output: 1,
            outputs: BTreeMap::new(),
            default_layout: config.default_layout,
            last: Vec::new(),
            log: String::new(),
            pending: BTreeMap::new(),
        }
    }

    /// Default config, no rules, one 1920×1080 output.
    pub(crate) fn desktop() -> Self {
        let mut s = Self::new(&WmConfig::default(), RuleSet::empty());
        s.output(1920.0, 1080.0);
        s
    }

    pub(crate) fn send(&mut self, label: &str, event: Event) -> Vec<Effect> {
        let effects = self.state.handle(event, &self.clock);
        self.state.check_invariants();
        assert_ordered(&effects);
        self.fake.apply(&effects);
        self.fake.verify(&self.state);
        let _ = writeln!(self.log, "> {label}");
        for effect in &effects {
            let _ = writeln!(self.log, "  {}", fmt_effect(effect));
        }
        self.last.clone_from(&effects);
        effects
    }

    /// An output at the origin, named `test` (the first) or `test-<id>`.
    pub(crate) fn output(&mut self, w: f64, h: f64) -> Vec<Effect> {
        self.output_at(0.0, 0.0, w, h)
    }

    pub(crate) fn output_at(&mut self, x: f64, y: f64, w: f64, h: f64) -> Vec<Effect> {
        let id = output_id(self.next_output);
        let name = if id.get().get() == 1 {
            "test".to_owned()
        } else {
            format!("test-{id}")
        };
        self.named_output(&name, rect(x, y, w, h))
    }

    pub(crate) fn named_output(&mut self, name: &str, area: Rect<Logical>) -> Vec<Effect> {
        self.output_in(name, area, None)
    }

    /// An output whose usable `area` is less than its whole `bounds`, as
    /// with a bar.
    pub(crate) fn output_in(
        &mut self,
        name: &str,
        area: Rect<Logical>,
        bounds: Option<Rect<Logical>>,
    ) -> Vec<Effect> {
        let id = output_id(self.next_output);
        self.next_output += 1;
        self.outputs.insert(id, area);
        self.fake.bounds.insert(id, bounds.unwrap_or(area));
        self.send(
            &format!(
                "output_added {id} {name:?} {}x{} at {},{}",
                area.size.width, area.size.height, area.origin.x, area.origin.y
            ),
            Event::OutputAdded {
                id,
                name: OutputName::new(name).unwrap(),
                area,
                bounds,
                scale: Scale::new(1.0),
            },
        )
    }

    /// Same origin, new size.
    pub(crate) fn change_output(&mut self, id: OutputId, w: f64, h: f64) -> Vec<Effect> {
        let origin = self.outputs.get(&id).map_or(Point::origin(), |a| a.origin);
        let area = Rect::new(origin, Size::new(w, h));
        self.outputs.insert(id, area);
        self.fake.bounds.insert(id, area);
        self.send(
            &format!("output_changed {id} {w}x{h}"),
            Event::OutputChanged {
                id,
                area,
                bounds: None,
                scale: Scale::new(1.0),
            },
        )
    }

    pub(crate) fn remove_output(&mut self, id: OutputId) -> Vec<Effect> {
        self.outputs.remove(&id);
        self.send(&format!("output_removed {id}"), Event::OutputRemoved(id))
    }

    pub(crate) fn map(&mut self, app_id: &str) -> WindowId {
        self.map_props(WindowProps::toplevel(app_id))
    }

    /// Sends `WindowPending` for a new window; [`Scenario::map_pending`]
    /// maps it.
    pub(crate) fn pend(&mut self, app_id: &str) -> WindowId {
        self.pend_props(WindowProps::toplevel(app_id))
    }

    pub(crate) fn pend_props(&mut self, props: WindowProps) -> WindowId {
        let id = window(self.next_window);
        self.next_window += 1;
        let label = format!(
            "pend #{id} {}",
            props.app_id.as_deref().unwrap_or("(no app id)")
        );
        self.fake.pending.insert(id);
        self.pending.insert(id, props.clone());
        self.send(&label, Event::WindowPending { id, props });
        id
    }

    /// Windows sent `WindowPending` and not mapped or unmapped since.
    pub(crate) fn pending(&self) -> Vec<WindowId> {
        self.pending.keys().copied().collect()
    }

    /// Maps a pending window with its latest props, as on its first buffer.
    pub(crate) fn map_pending(&mut self, id: WindowId) -> Vec<Effect> {
        let props = self.pending.remove(&id).unwrap();
        self.fake.pending.remove(&id);
        self.send(&format!("map #{id}"), Event::WindowMapped { id, props })
    }

    /// A props change on a pending or mapped window.
    pub(crate) fn change_props(&mut self, id: WindowId, props: WindowProps) -> Vec<Effect> {
        if let Some(pending) = self.pending.get_mut(&id) {
            pending.clone_from(&props);
        }
        self.send(
            &format!("props #{id}"),
            Event::WindowPropsChanged { id, props },
        )
    }

    pub(crate) fn map_props(&mut self, props: WindowProps) -> WindowId {
        let id = window(self.next_window);
        self.next_window += 1;
        let label = format!(
            "map #{id} {}",
            props.app_id.as_deref().unwrap_or("(no app id)")
        );
        self.send(&label, Event::WindowMapped { id, props });
        id
    }

    /// A `role: Dialog` window with `parent`.
    pub(crate) fn map_dialog(&mut self, app_id: &str, parent: Option<WindowId>) -> WindowId {
        let mut props = WindowProps::toplevel(app_id);
        props.role = locus_core::WindowRole::Dialog;
        props.parent = parent;
        self.map_props(props)
    }

    pub(crate) fn unmap(&mut self, id: WindowId) -> Vec<Effect> {
        self.fake.windows.remove(&id);
        self.fake.fullscreen.remove(&id);
        self.fake.pending.remove(&id);
        self.pending.remove(&id);
        self.send(&format!("unmap #{id}"), Event::WindowUnmapped(id))
    }

    pub(crate) fn fullscreen(&mut self, id: WindowId, on: bool) -> Vec<Effect> {
        self.send(
            &format!("fullscreen #{id} {}", if on { "on" } else { "off" }),
            Event::WindowFullscreen { id, on },
        )
    }

    pub(crate) fn resize(&mut self, id: WindowId, w: f64, h: f64) -> Vec<Effect> {
        self.send(
            &format!("size #{id} {w}x{h}"),
            Event::WindowSizeChanged {
                id,
                size: size(w, h),
            },
        )
    }

    pub(crate) fn urgent(&mut self, id: WindowId) -> Vec<Effect> {
        self.send(&format!("urgent #{id}"), Event::Urgent(id))
    }

    pub(crate) fn act(&mut self, action: Action) -> Vec<Effect> {
        let label = format!("action {}", serde_json::to_string(&action).unwrap());
        self.send(&label, Event::Action(action))
    }

    pub(crate) fn toggle(&mut self, name: &str) -> Vec<Effect> {
        self.act(Action::ToggleScratchpad(pad_name(name)))
    }

    pub(crate) fn tick(&mut self) -> Vec<Effect> {
        self.send("tick", Event::Tick)
    }

    pub(crate) fn advance(&mut self, by: Duration) {
        self.clock.advance(by);
        let _ = writeln!(self.log, "> clock +{}ms", by.as_millis());
    }

    pub(crate) fn outputs(&self) -> Vec<OutputId> {
        self.outputs.keys().copied().collect()
    }

    /// Effects of the last event.
    pub(crate) fn effects(&self) -> &[Effect] {
        &self.last
    }

    pub(crate) fn snapshot(&self) -> StateSnapshot {
        self.state.snapshot()
    }

    pub(crate) fn log(&self) -> &str {
        &self.log
    }

    pub(crate) fn focused_window(&self) -> Option<WindowId> {
        self.snapshot().focused_window
    }

    pub(crate) fn focused_output(&self) -> Option<OutputId> {
        self.snapshot().focused_output
    }

    /// The focused output's active workspace.
    pub(crate) fn focused_workspace(&self) -> Option<WorkspaceId> {
        let snapshot = self.snapshot();
        snapshot
            .outputs
            .iter()
            .find(|o| o.focused)
            .map(|o| WorkspaceId {
                output: o.id,
                number: o.active_workspace,
            })
    }

    /// The focused output's workspace `n`.
    pub(crate) fn ws(&self, n: u8) -> WorkspaceId {
        WorkspaceId {
            output: self.focused_output().unwrap_or(output_id(1)),
            number: num(n),
        }
    }

    /// Windows of workspace `n` of the first pool.
    pub(crate) fn columns(&self, n: u8) -> Vec<WindowId> {
        self.snapshot().workspaces[usize::from(n) - 1]
            .columns
            .iter()
            .map(|c| c.window)
            .collect()
    }

    /// Windows of workspace `n` of `output`.
    pub(crate) fn columns_on(&self, output: OutputId, n: u8) -> Vec<WindowId> {
        self.snapshot()
            .workspaces
            .iter()
            .find(|ws| ws.output == Some(output) && ws.number == num(n))
            .unwrap()
            .columns
            .iter()
            .map(|c| c.window)
            .collect()
    }

    pub(crate) fn focus_of(&self, n: u8) -> Option<WindowId> {
        self.snapshot().workspaces[usize::from(n) - 1].focus
    }

    pub(crate) fn width_of(&self, id: WindowId) -> ColumnWidth {
        self.snapshot()
            .workspaces
            .iter()
            .flat_map(|ws| &ws.columns)
            .find(|c| c.window == id)
            .unwrap()
            .width
    }

    /// Active workspace number of the first pool.
    pub(crate) fn active(&self) -> u8 {
        self.snapshot()
            .workspaces
            .iter()
            .find(|ws| ws.active)
            .unwrap()
            .number
            .get()
            .get()
    }

    /// Outputs with their workspaces that are active, non-empty or off the
    /// default layout, then dialogs and scratchpads.
    pub(crate) fn render(&self) -> String {
        let snapshot = self.snapshot();
        let mut out = String::new();
        let mut groups: Vec<(Option<OutputId>, String)> = snapshot
            .outputs
            .iter()
            .map(|output| {
                let marker = if output.focused { " *" } else { "" };
                (
                    Some(output.id),
                    format!(
                        "output {} {:?} {}x{} at {},{}{marker}",
                        output.id,
                        output.name.as_str(),
                        output.area.size.width,
                        output.area.size.height,
                        output.area.origin.x,
                        output.area.origin.y
                    ),
                )
            })
            .collect();
        if snapshot.outputs.is_empty() {
            groups.push((None, "parked".to_owned()));
        }
        for (output, header) in groups {
            let _ = writeln!(out, "{header}");
            for ws in snapshot.workspaces.iter().filter(|ws| ws.output == output) {
                if !(ws.active || !ws.columns.is_empty() || ws.layout != self.default_layout) {
                    continue;
                }
                let marker = if ws.active { '*' } else { ' ' };
                let mut line = format!("{marker} ws{} {}", ws.number, layout_name(ws.layout));
                if ws.layout == LayoutKind::Scroll {
                    let _ = write!(line, " scroll={}", round3(ws.scroll.0));
                }
                if ws.urgent {
                    line.push_str(" urgent");
                }
                if ws.columns.is_empty() {
                    line.push_str(" (empty)");
                }
                for column in &ws.columns {
                    let app = column.app_id.as_deref().unwrap_or("?");
                    let focus = if ws.focus == Some(column.window) {
                        "*"
                    } else {
                        ""
                    };
                    let _ = write!(
                        line,
                        " [{app}#{}]{focus}{}",
                        column.window,
                        fmt_width(column.width)
                    );
                }
                let _ = writeln!(out, "{line}");
            }
        }
        self.render_overlays(&snapshot, &mut out);
        out
    }

    fn render_overlays(&self, snapshot: &StateSnapshot, out: &mut String) {
        let placed: BTreeMap<WindowId, Rect<Logical>> = snapshot
            .outputs
            .iter()
            .filter_map(|o| self.state.scene(o.id))
            .flat_map(|scene| scene.items)
            .filter(|item| item.kind != SceneKind::Tile)
            .map(|item| (item.window, item.content))
            .collect();
        for overlay in &snapshot.overlays {
            let owner = match &overlay.owner {
                OwnerSnapshot::Window(w) => format!("#{w}"),
                OwnerSnapshot::Workspace { output, number } => match output {
                    Some(o) => format!("ws{number} of {o}"),
                    None => format!("ws{number} parked"),
                },
                OwnerSnapshot::Scratchpad(name) => format!("pad {name}"),
            };
            let at = placed.get(&overlay.window).map_or_else(
                || "hidden".to_owned(),
                |r| {
                    format!(
                        "{}x{} at {},{}",
                        round3(r.size.width),
                        round3(r.size.height),
                        round3(r.origin.x),
                        round3(r.origin.y)
                    )
                },
            );
            let app = overlay.app_id.as_deref().unwrap_or("?");
            let focus = if snapshot.focused_window == Some(overlay.window) {
                "*"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "dialog [{app}#{}]{focus} owner={owner} {at}",
                overlay.window
            );
        }
        for pad in &snapshot.scratchpads {
            let status = serde_json::to_value(pad.status).unwrap();
            let mut line = format!("pad {} {}", pad.name, status.as_str().unwrap());
            if let Some(output) = pad.output {
                let _ = write!(line, " on {output}");
            }
            if let Some(window) = pad.window {
                let focus = if snapshot.focused_window == Some(window) {
                    "*"
                } else {
                    ""
                };
                let _ = write!(line, " [#{window}]{focus}");
            }
            let _ = writeln!(out, "{line}");
        }
    }
}

fn layout_name(layout: LayoutKind) -> &'static str {
    match layout {
        LayoutKind::Scroll => "scroll",
        LayoutKind::Stack => "stack",
        LayoutKind::Grid => "grid",
    }
}

fn fmt_width(width: ColumnWidth) -> String {
    match width {
        ColumnWidth::Proportion(p) if p == Proportion::FULL => String::new(),
        ColumnWidth::Proportion(p) => format!("({})", round3(f64::from(p.get()))),
        ColumnWidth::Fixed(px) => format!("({px}px)"),
    }
}

pub(crate) fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

pub(crate) fn fmt_effect(effect: &Effect) -> String {
    match effect {
        Effect::Configure {
            id,
            size,
            visible,
            fullscreen,
        } => format!(
            "configure #{id} {}x{} {}{}",
            round3(size.width),
            round3(size.height),
            if *visible { "visible" } else { "hidden" },
            if *fullscreen { " fullscreen" } else { "" }
        ),
        Effect::SetKeyboardFocus(Some(id)) => format!("keyboard_focus #{id}"),
        Effect::SetKeyboardFocus(None) => "keyboard_focus none".to_owned(),
        Effect::StartAnimation(AnimationRequest { window, from, to }) => {
            format!("animate #{window} {} -> {}", fmt_rect(*from), fmt_rect(*to))
        }
        Effect::RequestClose(id) => format!("request_close #{id}"),
        Effect::Spawn(command) => format!("spawn {}", serde_json::to_string(command).unwrap()),
        Effect::PresetGaveUp { preset, command } => format!(
            "preset_gave_up {preset} {}",
            serde_json::to_string(command).unwrap()
        ),
        Effect::Broadcast(change) => {
            format!("broadcast {}", serde_json::to_string(change).unwrap())
        }
        Effect::Redraw(output) => format!("redraw output {output}"),
        Effect::OutputPower { on } => format!("output_power {}", if *on { "on" } else { "off" }),
        Effect::ScaleOutput { id, change } => format!("scale_output {id} {change:?}"),
        Effect::SwitchKeyboardLayout { forward } => format!(
            "switch_keyboard_layout {}",
            if *forward { "next" } else { "prev" }
        ),
        Effect::Lock => "lock".to_owned(),
        Effect::Exit => "exit".to_owned(),
    }
}

fn fmt_rect(r: Rect<Logical>) -> String {
    format!(
        "{}x{}@{},{}",
        round3(r.size.width),
        round3(r.size.height),
        round3(r.origin.x),
        round3(r.origin.y)
    )
}
