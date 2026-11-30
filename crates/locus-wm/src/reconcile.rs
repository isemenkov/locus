use std::collections::{BTreeMap, BTreeSet};

use locus_core::hash::{FastBuildHasher, FastMap};
use locus_core::{
    LayoutKind, Logical, OutputId, OutputInfo, Rect, ScratchpadStatus, Size, StateChange,
    TrackSnapshot, WindowId, WorkspaceId,
};
use locus_layout::{Arrangement, border_content, place_scratchpad};

use crate::effect::AnimationRequest;
use crate::model::{Configured, Home, Location};
use crate::scene::{Frame, Scene};
use crate::{Effect, State};

/// Effects a handler asks for directly rather than through a state diff.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    pub(crate) commands: Vec<Effect>,
    pub(crate) urgent: Option<WindowId>,
    /// Mapped windows whose title changed.
    pub(crate) retitled: Vec<WindowId>,
}

/// The layout of settled state, computed once per event and read by
/// [`State::observe`].
#[derive(Debug)]
pub(crate) struct Settled {
    /// Per pool, every workspace's arrangement at its stored scroll; empty
    /// for a parked pool.
    arrangements: Vec<Vec<Arrangement>>,
    pub(crate) frame: Frame,
}

/// Everything the compositor or an IPC subscriber can see, read from
/// settled state.
#[derive(Debug, PartialEq)]
pub(crate) struct Observed {
    configured: FastMap<WindowId, Configured>,
    keyboard_focus: Option<WindowId>,
    focused_workspace: Option<WorkspaceId>,
    layouts: BTreeMap<WorkspaceId, LayoutKind>,
    tracks: BTreeMap<WorkspaceId, Option<TrackSnapshot>>,
    outputs: Vec<OutputInfo>,
    scenes: BTreeMap<OutputId, Scene>,
    /// Every tile of each output's active workspace, drawn or not, with
    /// that output and workspace index: what a track pan slides.
    tiles: FastMap<WindowId, (OutputId, usize, Rect<Logical>)>,
    pads: Vec<PadView>,
}

#[derive(Debug, PartialEq)]
struct PadView {
    status: ScratchpadStatus,
    window: Option<WindowId>,
    shown: Option<(OutputId, Rect<Logical>)>,
}

impl State {
    /// Arranges every workspace of every connected output, stores the
    /// clamped scroll and records each window's configured size (the
    /// content inside the border) and visibility; the keyboard focus stops
    /// being urgent, stale focus origins are dropped and fullscreen ends
    /// for windows that lost the track focus. While no output
    /// is connected, configured state stays as it was. Pending windows are
    /// predicted last, against the settled model.
    pub(crate) fn settle(&mut self) -> Settled {
        let settled = self.settle_mapped();
        self.predict();
        settled
    }

    /// The layout of the current state, without settling it.
    pub(crate) fn settled(&self) -> Settled {
        let style = &self.config.style;
        let arrangements = self
            .pools
            .iter()
            .map(|pool| match (pool.area(), pool.bounds()) {
                (Some(area), Some(_)) => pool
                    .workspaces
                    .iter()
                    .map(|workspace| workspace.arrange(style, area))
                    .collect(),
                _ => Vec::new(),
            })
            .collect();
        self.settled_from(arrangements)
    }

    fn settled_from(&self, arrangements: Vec<Vec<Arrangement>>) -> Settled {
        let frame = self.build_frame(|pool, _| {
            arrangements[pool]
                .get(self.pools[pool].active)
                .map_or_else(Vec::new, |arrangement| arrangement.tiles.clone())
        });
        Settled {
            arrangements,
            frame,
        }
    }

    fn settle_mapped(&mut self) -> Settled {
        let settled = self.arrange_mapped();
        if let Some(focus) = self.top(self.focused, &settled.frame) {
            self.urgent.remove(&focus);
        }
        settled
    }

    fn arrange_mapped(&mut self) -> Settled {
        for workspace in self.pools.iter_mut().flat_map(|pool| &mut pool.workspaces) {
            workspace.forget_stale_origin();
            workspace.forget_stale_fullscreen();
        }
        let Some(fallback) = self.pools[self.focused].area() else {
            return self.settled();
        };
        let style = self.config.style;
        let width = self.config.border_width;
        let mut arrangements = Vec::with_capacity(self.pools.len());
        for pool in &mut self.pools {
            let (Some(area), Some(bounds)) = (pool.area(), pool.bounds()) else {
                arrangements.push(Vec::new());
                continue;
            };
            let active = pool.active;
            let mut arranged = Vec::with_capacity(pool.workspaces.len());
            for (i, workspace) in pool.workspaces.iter_mut().enumerate() {
                let arrangement = workspace.arrange(&style, area);
                workspace.scroll = arrangement.scroll;
                debug_assert_eq!(
                    arrangement,
                    workspace.arrange(&style, area),
                    "arrangement changes once its scroll is stored"
                );
                for tile in &arrangement.tiles {
                    if let Some(entry) = self.windows.get_mut(&tile.window) {
                        entry.configured = Some(if workspace.fullscreen == Some(tile.window) {
                            Configured {
                                size: bounds.size,
                                visible: i == active,
                                fullscreen: true,
                            }
                        } else {
                            Configured::new(
                                border_content(tile.rect, width).size,
                                i == active && tile.visible && workspace.fullscreen.is_none(),
                            )
                        });
                    }
                }
                arranged.push(arrangement);
            }
            arrangements.push(arranged);
        }

        let settled = self.settled_from(arrangements);
        let frame = &settled.frame;
        let mut configured = Vec::new();
        for &id in &self.dialogs {
            let Some(Location::Overlay { size, .. }) = self.windows.get(&id).map(|e| e.location)
            else {
                continue;
            };
            let area = self
                .home_of(id)
                .and_then(|home| self.home_area(home))
                .unwrap_or(fallback);
            let max = border_content(area, width).size;
            let size = size.map_or(Size::zero(), |size| fit(size, max));
            configured.push((id, Configured::new(size, frame.drawn.contains_key(&id))));
        }
        for pad in &self.pads {
            let Some(window) = pad.state.window() else {
                continue;
            };
            let state = if let Some(area) = pad.state.shown_on().and_then(|p| self.pools[p].area())
            {
                Configured::new(border_content(area, width).size, true)
            } else {
                let last = self.windows.get(&window).and_then(|e| e.configured);
                let fallback = border_content(fallback, width).size;
                Configured::new(last.map_or(fallback, |c| c.size), false)
            };
            configured.push((window, state));
        }
        for (id, state) in configured {
            if let Some(entry) = self.windows.get_mut(&id) {
                entry.configured = Some(state);
            }
        }
        settled
    }

    /// `settled` must be the layout of the current state.
    pub(crate) fn observe(&self, settled: &Settled) -> Observed {
        let style = &self.config.style;
        let frame = &settled.frame;
        let keyboard_focus = self.top(self.focused, frame);
        let mut layouts = BTreeMap::new();
        let mut tracks = BTreeMap::new();
        let mut scenes = BTreeMap::new();
        let mut tiles = FastMap::with_capacity_and_hasher(
            frame.tiles.iter().map(Vec::len).sum(),
            FastBuildHasher::default(),
        );
        for (p, pool) in self.pools.iter().enumerate() {
            let Some(output) = &pool.output else {
                continue;
            };
            for (i, workspace) in pool.workspaces.iter().enumerate() {
                let Some(id) = pool.workspace_id(i) else {
                    continue;
                };
                let arrangement = &settled.arrangements[p][i];
                layouts.insert(id, workspace.layout);
                tracks.insert(
                    id,
                    arrangement.track_snapshot(&workspace.view(style), output.area),
                );
            }
            for tile in &frame.tiles[p] {
                tiles.insert(tile.window, (output.id, pool.active, tile.rect));
            }
            if let Some(scene) = self.scene_at(p, frame, keyboard_focus) {
                scenes.insert(output.id, scene);
            }
        }
        let pads = (0..self.pads.len())
            .map(|i| {
                let state = self.pads[i].state;
                PadView {
                    status: self.pad_status(i),
                    window: state.window(),
                    shown: state.shown_on().and_then(|p| {
                        let slot = self.pools[p].output.as_ref()?;
                        Some((slot.id, slot.area))
                    }),
                }
            })
            .collect();
        let focused = &self.pools[self.focused];
        let mut configured = FastMap::with_capacity_and_hasher(
            self.windows.len() + self.pending.len(),
            FastBuildHasher::default(),
        );
        configured.extend(
            self.windows
                .iter()
                .filter_map(|(&id, entry)| Some((id, entry.configured?)))
                .chain(
                    self.pending
                        .iter()
                        .filter_map(|(&id, pending)| Some((id, pending.landing.configured?))),
                ),
        );
        Observed {
            configured,
            keyboard_focus,
            focused_workspace: focused.workspace_id(focused.active),
            layouts,
            tracks,
            outputs: self.outputs(),
            scenes,
            tiles,
            pads,
        }
    }

    /// The effects that take the compositor and subscribers from `before`
    /// to the current settled state. Workspaces and windows that appear or
    /// disappear are announced by `OutputsChanged`, configures and focus,
    /// not by layout, track or title broadcasts. Also returns the current
    /// observation, the next event's `before`.
    pub(crate) fn diff(
        &self,
        before: &Observed,
        outbox: Outbox,
        settled: &Settled,
    ) -> (Vec<Effect>, Observed) {
        let after = self.observe(settled);
        let mut effects = outbox.commands;

        for id in self.configure_order() {
            if let Some(configured) = after.configured.get(&id).copied()
                && before.configured.get(&id) != Some(&configured)
            {
                effects.push(Effect::Configure {
                    id,
                    size: configured.size,
                    visible: configured.visible,
                    fullscreen: configured.fullscreen,
                });
            }
        }

        let focus_changed = after.keyboard_focus != before.keyboard_focus;
        if focus_changed {
            effects.push(Effect::SetKeyboardFocus(after.keyboard_focus));
        }

        let animated = self.animations(before, &after, &mut effects);

        let mut broadcast = |change| effects.push(Effect::Broadcast(change));
        if after.outputs != before.outputs {
            broadcast(StateChange::OutputsChanged {
                outputs: after.outputs.clone(),
            });
        }
        if let Some(workspace) = after.focused_workspace
            && after.focused_workspace != before.focused_workspace
        {
            broadcast(StateChange::WorkspaceFocused { workspace });
        }
        for (&workspace, &layout) in &after.layouts {
            if before
                .layouts
                .get(&workspace)
                .is_some_and(|&old| old != layout)
            {
                broadcast(StateChange::LayoutChanged { workspace, layout });
            }
        }
        for (&workspace, track) in &after.tracks {
            if let Some(track) = track
                && before
                    .tracks
                    .get(&workspace)
                    .is_some_and(|old| old.as_ref() != Some(track))
            {
                broadcast(StateChange::TrackChanged {
                    workspace,
                    track: track.clone(),
                });
            }
        }
        if focus_changed {
            broadcast(StateChange::FocusChanged {
                window: after.keyboard_focus,
            });
        }
        for window in outbox.retitled {
            if let Some(entry) = self.windows.get(&window) {
                broadcast(StateChange::TitleChanged {
                    window,
                    title: entry.props.title.clone(),
                });
            }
        }
        for (pad, (old, new)) in self.pads.iter().zip(before.pads.iter().zip(&after.pads)) {
            if old.status != new.status {
                broadcast(StateChange::ScratchpadChanged {
                    name: pad.def.name.clone(),
                    status: new.status,
                });
            }
        }
        if let Some(window) = outbox.urgent {
            broadcast(StateChange::Urgent { window });
        }

        for pool in &self.pools {
            if let Some(slot) = &pool.output
                && let Some(scene) = after.scenes.get(&slot.id)
                && (animated.contains(&slot.id) || before.scenes.get(&slot.id) != Some(scene))
            {
                effects.push(Effect::Redraw(slot.id));
            }
        }
        (effects, after)
    }

    /// Tiles of active workspaces that stay on the same output and
    /// workspace but move, then scratchpads sliding in or out. Returns the
    /// outputs with a new animation.
    fn animations(
        &self,
        before: &Observed,
        after: &Observed,
        effects: &mut Vec<Effect>,
    ) -> BTreeSet<OutputId> {
        let mut animated = BTreeSet::new();
        let mut animate = |output, window, from: Rect<Logical>, to: Rect<Logical>| {
            animated.insert(output);
            effects.push(Effect::StartAnimation(AnimationRequest {
                window,
                from,
                to,
            }));
        };
        for pool in &self.pools {
            for column in &pool.active().columns {
                let window = column.window;
                if let Some(&(output, workspace, to)) = after.tiles.get(&window)
                    && let Some(&(old_output, old_workspace, from)) = before.tiles.get(&window)
                    && (output, workspace) == (old_output, old_workspace)
                    && from != to
                {
                    animate(output, window, from, to);
                }
            }
        }
        for (old, new) in before.pads.iter().zip(&after.pads) {
            match (old.shown, new.shown, new.window) {
                (Some((old_output, from)), Some((output, to)), Some(window))
                    if old.window == new.window && old_output == output =>
                {
                    if from != to {
                        animate(output, window, from, to);
                    }
                }
                (_, Some((output, to)), Some(window)) => {
                    animate(output, window, place_scratchpad(to, 0.0), to);
                }
                (Some((output, from)), None, Some(window))
                    if old.window == new.window && after.scenes.contains_key(&output) =>
                {
                    animate(output, window, from, place_scratchpad(from, 0.0));
                }
                _ => {}
            }
        }
        animated
    }

    /// Track windows by output, workspace and track order, then dialogs in
    /// map order, then scratchpad windows in configuration order, then
    /// pending windows by id.
    fn configure_order(&self) -> Vec<WindowId> {
        self.pools
            .iter()
            .flat_map(|pool| &pool.workspaces)
            .flat_map(|workspace| workspace.columns.iter().map(|column| column.window))
            .chain(self.dialogs.iter().copied())
            .chain(self.pads.iter().filter_map(|pad| pad.state.window()))
            .chain(self.pending.keys().copied())
            .collect()
    }

    fn home_area(&self, home: Home) -> Option<Rect<Logical>> {
        match home {
            Home::Track { pool, .. } => self.pools[pool].area(),
            Home::Pad(pad) => self.pools[self.pads[pad].state.shown_on()?].area(),
        }
    }
}

/// `size` shrunk to `max`; NaN and negative sizes count as zero.
fn fit(size: Size<Logical>, max: Size<Logical>) -> Size<Logical> {
    let fit = |want: f64, max: f64| {
        if want.is_nan() {
            0.0
        } else {
            want.clamp(0.0, max.max(0.0))
        }
    };
    Size::new(fit(size.width, max.width), fit(size.height, max.height))
}
