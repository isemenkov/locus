use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use locus_anim::AnimationConfig;
use locus_core::hash::FastMap;
use locus_core::{Action, Clock, OutputId, OutputInfo, TrackDirection, WindowId, WorkspaceId};
use locus_layout::Arrangement;
use locus_rules::RuleSet;

use crate::model::{AppRef, OutputSlot, Pad, PadState, PendingWindow, Pool, Preset, WindowEntry};
use crate::reconcile::{Observed, Outbox};
use crate::{Effect, Event, WmConfig, invariants, preset};

/// The window-management model: one workspace pool per connected output,
/// dialogs, scratchpads and focus.
///
/// [`State::handle`] is total: any event in any order yields effects and
/// leaves the model consistent. Events naming an unknown window or output
/// are ignored.
#[derive(Debug)]
pub struct State {
    pub(crate) config: WmConfig,
    pub(crate) rules: Arc<RuleSet>,
    /// In output connection order; `pools[0]` is the primary output. While
    /// no output is connected there is exactly one, parked, pool.
    pub(crate) pools: Vec<Pool>,
    /// Index of the focused output's pool.
    pub(crate) focused: usize,
    pub(crate) windows: FastMap<WindowId, WindowEntry>,
    /// Dialogs in map order, oldest first.
    pub(crate) dialogs: Vec<WindowId>,
    /// In configuration order.
    pub(crate) pads: Vec<Pad>,
    pub(crate) urgent: BTreeSet<WindowId>,
    /// In configuration order.
    pub(crate) presets: Vec<Preset>,
    /// Apps run but not launched yet, oldest first; each is `Queued`.
    pub(crate) queue: VecDeque<AppRef>,
    /// Windows that have not drawn yet, disjoint from `windows`.
    pub(crate) pending: BTreeMap<WindowId, PendingWindow>,
    /// What the last [`State::handle`] left observable. Only `handle`
    /// changes the state, so it is the next event's `before`.
    pub(crate) observed: Option<Observed>,
}

impl State {
    /// Starts with a parked pool of `config.workspaces` empty workspaces; the
    /// first [`Event::OutputAdded`] adopts it.
    #[must_use]
    pub fn new(config: &WmConfig, rules: RuleSet) -> Self {
        let mut pads: Vec<Pad> = Vec::new();
        for def in &config.scratchpads {
            let duplicate = pads.iter().any(|pad| pad.def.name == def.name);
            debug_assert!(!duplicate, "scratchpad {} defined twice", def.name);
            if !duplicate {
                pads.push(Pad {
                    def: def.clone(),
                    state: PadState::Empty,
                });
            }
        }
        Self {
            config: config.clone(),
            rules: Arc::new(rules),
            pools: vec![Pool::new(config, None)],
            focused: 0,
            windows: FastMap::default(),
            dialogs: Vec::new(),
            pads,
            urgent: BTreeSet::new(),
            presets: preset::build(&config.presets),
            queue: VecDeque::new(),
            pending: BTreeMap::new(),
            observed: None,
        }
    }

    /// Applies `event` and returns what the compositor must do, in the
    /// order documented on [`Effect`]. Reads `clock` once.
    ///
    /// # Panics
    ///
    /// In debug builds, if the model breaks one of its invariants; that is a
    /// bug in this crate, never a property of the input.
    pub fn handle(&mut self, event: Event, clock: &dyn Clock) -> Vec<Effect> {
        let before = match self.observed.take() {
            Some(kept) => {
                debug_assert!(
                    kept == self.observe(&self.settled()),
                    "kept observation is stale"
                );
                kept
            }
            None => self.observe(&self.settled()),
        };
        let kind = event.kind();
        let mut outbox = Outbox::default();
        let now = clock.now();
        self.dispatch(event, now, &mut outbox);
        let settled = self.settle();
        let expired = self.expire_pending(now);
        if self.advance_presets(now, &mut outbox) || expired {
            self.predict();
        }
        let (effects, after) = self.diff(&before, outbox, &settled);
        self.observed = Some(after);
        #[cfg(debug_assertions)]
        if let Err(violation) = invariants::check(self) {
            panic!("wm invariant violated after {kind}: {violation}");
        }
        #[cfg(not(debug_assertions))]
        let _ = kind;
        effects
    }

    /// Where every window of `ws` goes, using its stored scroll. `None` for a
    /// workspace that does not exist or has no output.
    #[must_use]
    pub fn arrangement(&self, ws: WorkspaceId) -> Option<Arrangement> {
        let pool = self.pool_of(ws.output)?;
        let area = self.pools[pool].area()?;
        let workspace = self.pools[pool]
            .workspaces
            .get(usize::from(ws.number.get().get()) - 1)?;
        Some(workspace.arrange(&self.config.style, area))
    }

    /// The output a pending window will be drawn on, or for a window landing
    /// out of view the output its track belongs to. `None` for an unknown
    /// or mapped window and for one landing in a hidden scratchpad or as a
    /// dialog that is not drawn.
    #[must_use]
    pub fn pending_output(&self, id: WindowId) -> Option<OutputId> {
        self.pending.get(&id)?.landing.output
    }

    /// What the compositor passes to `AnimationSet::animate` with every
    /// [`Effect::StartAnimation`].
    #[must_use]
    pub fn animation_config(&self) -> AnimationConfig {
        self.config.animation
    }

    /// Panics with a description of the first broken invariant.
    #[doc(hidden)]
    pub fn check_invariants(&self) {
        if let Err(violation) = invariants::check(self) {
            panic!("wm invariant violated: {violation}");
        }
    }

    pub(crate) fn pool_of(&self, output: locus_core::OutputId) -> Option<usize> {
        self.pools
            .iter()
            .position(|pool| pool.output.as_ref().is_some_and(|slot| slot.id == output))
    }

    pub(crate) fn outputs(&self) -> Vec<OutputInfo> {
        self.pools
            .iter()
            .enumerate()
            .filter_map(|(i, pool)| {
                let slot = pool.output.as_ref()?;
                Some(OutputInfo {
                    id: slot.id,
                    name: slot.name.clone(),
                    focused: i == self.focused,
                    area: slot.area,
                })
            })
            .collect()
    }

    fn dispatch(&mut self, event: Event, now: Instant, outbox: &mut Outbox) {
        match event {
            Event::Action(action) => self.act(action, now, outbox),
            Event::WindowPending { id, props } => self.pend_window(id, props),
            Event::WindowMapped { id, props } => {
                let fullscreen = self.pending.remove(&id).is_some_and(|p| p.fullscreen);
                self.map_window(id, props, fullscreen);
            }
            Event::WindowUnmapped(id) => {
                if self.pending.remove(&id).is_none() {
                    self.unmap_window(id);
                }
            }
            Event::WindowPropsChanged { id, props } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    if entry.props.title != props.title {
                        outbox.retitled.push(id);
                    }
                    entry.props = props;
                } else if let Some(pending) = self.pending.get_mut(&id) {
                    pending.props = props;
                }
            }
            Event::WindowSizeChanged { id, size } => self.size_changed(id, size),
            Event::WindowFullscreen { id, on } => self.set_fullscreen(id, on),
            Event::OutputAdded {
                id,
                name,
                area,
                bounds,
                scale,
            } => self.add_output(OutputSlot {
                id,
                name,
                area,
                bounds: bounds.unwrap_or(area),
                scale,
            }),
            Event::OutputRemoved(id) => self.remove_output(id),
            Event::OutputChanged {
                id,
                area,
                bounds,
                scale,
            } => self.change_output(id, area, bounds.unwrap_or(area), scale),
            Event::Urgent(id) => {
                if self.windows.contains_key(&id) && self.keyboard_focus() != Some(id) {
                    self.urgent.insert(id);
                    outbox.urgent = Some(id);
                }
            }
            Event::Tick => {}
        }
    }

    fn act(&mut self, action: Action, now: Instant, outbox: &mut Outbox) {
        match action {
            Action::FocusNext => self.focus_step(TrackDirection::Right),
            Action::FocusPrev => self.focus_step(TrackDirection::Left),
            Action::FocusWindow(id) => self.focus_window(id),
            Action::MoveColumn(direction) => self.move_column(direction),
            Action::ResizeColumn(delta) => self.resize_column(delta),
            Action::SetColumnWidth(width) => self.set_column_width(width),
            Action::SetLayout(layout) => self.set_layout(layout),
            Action::CycleLayout => self.set_layout(self.pools[self.focused].active().layout.next()),
            Action::FocusWorkspace(target) => self.focus_workspace(target),
            Action::SendToWorkspace { target, follow } => self.send_to_workspace(target, follow),
            Action::FocusOutput(target) => self.focus_output(&target),
            Action::SendToOutput { target, follow } => self.send_to_output(&target, follow),
            Action::ToggleScratchpad(name) => self.toggle_scratchpad(&name, now, outbox),
            Action::RunPreset(name) => self.run_preset(&name),
            Action::Close => {
                if let Some(id) = self.keyboard_focus() {
                    outbox.commands.push(Effect::RequestClose(id));
                }
            }
            Action::Spawn(command) => outbox.commands.push(Effect::Spawn(command)),
            Action::PowerOutputs(on) => outbox.commands.push(Effect::OutputPower { on }),
            Action::ScaleOutput { output, change } => {
                if let Some(id) = self.output_or_focused(output) {
                    outbox.commands.push(Effect::ScaleOutput { id, change });
                }
            }
            Action::NextKeyboardLayout => outbox
                .commands
                .push(Effect::SwitchKeyboardLayout { forward: true }),
            Action::PrevKeyboardLayout => outbox
                .commands
                .push(Effect::SwitchKeyboardLayout { forward: false }),
            Action::Lock => outbox.commands.push(Effect::Lock),
            Action::Quit => outbox.commands.push(Effect::Exit),
        }
    }
}
