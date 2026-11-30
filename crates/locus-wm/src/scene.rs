use locus_core::hash::FastMap;
use locus_core::{Logical, OutputId, Point, Rect, Scale, Size, WindowId};
use locus_layout::{Tile, border_content, border_frame, place_overlay};

use crate::State;
use crate::model::{Home, Location, Owner};

/// Everything the compositor draws on one output, from
/// [`State::scene`].
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub output: OutputId,
    pub area: Rect<Logical>,
    pub scale: Scale,
    /// Bottom to top: the active workspace's drawn tiles in track order, or
    /// only its fullscreen window, then its dialogs, the open scratchpad
    /// and the scratchpad's dialogs. Dialogs are in map order. A track
    /// focus with rule `above_scratchpad` and the dialogs it owns move
    /// above the scratchpad's dialogs while a scratchpad is open.
    pub items: Vec<SceneItem>,
    /// The keyboard focus if this is the focused output.
    pub focus: Option<WindowId>,
    /// The urgent windows among `items`, in item order.
    pub urgent: Vec<WindowId>,
}

/// One drawn window. `frame` includes the border, `content` is what the
/// client draws into: `frame` inset by the border width on every side.
/// A fullscreen window has no border: its `frame` is the whole output and
/// its `content` the size it committed, centred in the frame and cut to
/// it (the whole frame until it commits).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneItem {
    pub window: WindowId,
    pub kind: SceneKind,
    pub frame: Rect<Logical>,
    pub content: Rect<Logical>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SceneKind {
    Tile,
    /// Drawn above `top` layer-shell surfaces (the bar) and below
    /// `overlay` ones; what is above it in the scene is drawn above it too.
    Fullscreen,
    Dialog,
    Scratchpad,
}

impl Scene {
    /// The item showing `window`.
    #[must_use]
    pub fn item(&self, window: WindowId) -> Option<&SceneItem> {
        self.items.iter().find(|item| item.window == window)
    }
}

/// What is drawn right now, computed from settled state.
#[derive(Debug, Default)]
pub(crate) struct Frame {
    /// Every drawn window: its pool and frame.
    pub(crate) drawn: FastMap<WindowId, (usize, Rect<Logical>)>,
    /// Per pool, every tile of its active workspace, drawn or not; empty
    /// for a parked pool.
    pub(crate) tiles: Vec<Vec<Tile>>,
}

impl State {
    /// What output `output` shows. `None` for an unknown output.
    #[must_use]
    pub fn scene(&self, output: OutputId) -> Option<Scene> {
        let pool = self.pool_of(output)?;
        let frame = self.frame();
        let focus = self.top(self.focused, &frame);
        self.scene_at(pool, &frame, focus)
    }

    pub(crate) fn scene_at(
        &self,
        pool: usize,
        frame: &Frame,
        keyboard_focus: Option<WindowId>,
    ) -> Option<Scene> {
        let slot = self.pools[pool].output.as_ref()?;
        let width = self.config.border_width;
        let item = |window, kind, frame| SceneItem {
            window,
            kind,
            frame,
            content: border_content(frame, width),
        };
        let lifted = self.lifted(pool, frame);
        let dialogs_on = |pad: bool, of_lifted: bool| {
            self.dialogs.iter().filter_map(move |&id| {
                let &(p, rect) = frame.drawn.get(&id)?;
                let home = self.home_of(id)?;
                let owned = lifted.is_some_and(|w| self.owned_by(id, w));
                (p == pool && matches!(home, Home::Pad(_)) == pad && owned == of_lifted)
                    .then(|| item(id, SceneKind::Dialog, rect))
            })
        };
        let fullscreen = self.pools[pool]
            .active()
            .fullscreen
            .map(|window| SceneItem {
                window,
                kind: SceneKind::Fullscreen,
                frame: slot.bounds,
                content: centred(
                    self.windows.get(&window).and_then(|e| e.reported),
                    slot.bounds,
                ),
            });
        let mut items: Vec<SceneItem> = match fullscreen {
            Some(fullscreen) => vec![fullscreen],
            None => frame.tiles[pool]
                .iter()
                .filter(|tile| tile.visible)
                .map(|tile| item(tile.window, SceneKind::Tile, tile.rect))
                .collect(),
        };
        let lifted_item = lifted.and_then(|w| {
            let i = items.iter().position(|item| item.window == w)?;
            Some(items.remove(i))
        });
        items.extend(dialogs_on(false, false));
        if let Some(window) = self
            .shown_pad(pool)
            .and_then(|i| self.pads[i].state.window())
        {
            items.push(item(window, SceneKind::Scratchpad, slot.area));
        }
        items.extend(dialogs_on(true, false));
        if let Some(lifted_item) = lifted_item {
            items.push(lifted_item);
            items.extend(dialogs_on(false, true));
        }
        let urgent = items
            .iter()
            .map(|item| item.window)
            .filter(|window| self.urgent.contains(window))
            .collect();
        Some(Scene {
            output: slot.id,
            area: slot.area,
            scale: slot.scale,
            items,
            focus: keyboard_focus.filter(|_| pool == self.focused),
            urgent,
        })
    }

    /// Lays out the active workspace of every pool (only its fullscreen
    /// window, over the whole output, when it has one), the open
    /// scratchpads and the dialogs whose owner is drawn. Owners map before their dialogs, so
    /// one pass in map order sees every owner first. A dialog's content is
    /// placed inside the area less the border, so its frame fits the area.
    pub(crate) fn frame(&self) -> Frame {
        self.build_frame(|pool, area| {
            self.pools[pool]
                .active()
                .arrange(&self.config.style, area)
                .tiles
        })
    }

    /// [`State::frame`] with `active_tiles(pool, area)` giving the tiles of
    /// each output's active workspace.
    pub(crate) fn build_frame(
        &self,
        mut active_tiles: impl FnMut(usize, Rect<Logical>) -> Vec<Tile>,
    ) -> Frame {
        let mut frame = Frame {
            drawn: FastMap::default(),
            tiles: Vec::with_capacity(self.pools.len()),
        };
        for (i, pool) in self.pools.iter().enumerate() {
            let Some(area) = pool.area() else {
                frame.tiles.push(Vec::new());
                continue;
            };
            let tiles = active_tiles(i, area);
            match (pool.active().fullscreen, pool.bounds()) {
                (Some(window), Some(bounds)) => {
                    frame.drawn.insert(window, (i, bounds));
                }
                _ => {
                    for tile in tiles.iter().filter(|tile| tile.visible) {
                        frame.drawn.insert(tile.window, (i, tile.rect));
                    }
                }
            }
            frame.tiles.push(tiles);
        }
        for pad in &self.pads {
            if let Some(window) = pad.state.window()
                && let Some(pool) = pad.state.shown_on()
                && let Some(area) = self.pools[pool].area()
            {
                frame.drawn.insert(window, (pool, area));
            }
        }
        for &id in &self.dialogs {
            let Some(entry) = self.windows.get(&id) else {
                continue;
            };
            let Location::Overlay {
                owner,
                parent,
                size,
            } = entry.location
            else {
                continue;
            };
            let pool = match owner {
                Owner::Window(w) => frame.drawn.get(&w).map(|&(p, _)| p),
                Owner::Workspace { pool, workspace } => {
                    let p = &self.pools[pool];
                    (p.output.is_some() && p.active == workspace).then_some(pool)
                }
                Owner::Scratchpad(i) => self.pads[i].state.shown_on(),
            };
            let Some((pool, area)) = pool.and_then(|p| Some((p, self.pools[p].area()?))) else {
                continue;
            };
            let parent = parent
                .and_then(|p| frame.drawn.get(&p))
                .filter(|&&(p, _)| p == pool)
                .map(|&(_, rect)| rect);
            let natural = size.or(entry.props.min_size).unwrap_or(Size::zero());
            let width = self.config.border_width;
            let content = place_overlay(natural, parent, border_content(area, width));
            frame.drawn.insert(id, (pool, border_frame(content, width)));
        }
        frame
    }

    pub(crate) fn keyboard_focus(&self) -> Option<WindowId> {
        self.top(self.focused, &self.frame())
    }

    /// The window that takes keyboard input when `pool`'s output is
    /// focused: the track focus lifted above the open scratchpad, else the
    /// open scratchpad's newest dialog, else the open scratchpad, else the newest dialog owned by the active workspace,
    /// else the track focus; each redirected to its own newest dialog.
    /// Only drawn dialogs count. A parked pool falls back to its track
    /// focus.
    pub(crate) fn top(&self, pool: usize, frame: &Frame) -> Option<WindowId> {
        let newest = |pred: &dyn Fn(WindowId, Owner) -> bool| {
            self.dialogs.iter().rev().copied().find(|&d| {
                frame.drawn.contains_key(&d) && self.owner(d).is_some_and(|owner| pred(d, owner))
            })
        };
        let redirect = |mut window: WindowId| {
            while let Some(d) = newest(&|_, owner| owner == Owner::Window(window)) {
                window = d;
            }
            window
        };
        if let Some(lifted) = self.lifted(pool, frame) {
            return Some(redirect(lifted));
        }
        if let Some(i) = self.shown_pad(pool) {
            let top = newest(&|d, _| self.home_of(d) == Some(Home::Pad(i)))
                .or(self.pads[i].state.window())?;
            return Some(redirect(top));
        }
        let p = &self.pools[pool];
        let owned = Owner::Workspace {
            pool,
            workspace: p.active,
        };
        newest(&|_, owner| owner == owned)
            .or(p.active().focus)
            .map(redirect)
    }

    /// `pool`'s track focus while it is drawn above the open scratchpad:
    /// a drawn tile mapped with rule `above_scratchpad`.
    fn lifted(&self, pool: usize, frame: &Frame) -> Option<WindowId> {
        self.shown_pad(pool)?;
        let focus = self.pools[pool].active().focus?;
        let entry = self.windows.get(&focus)?;
        (entry.above_scratchpad && frame.drawn.get(&focus).is_some_and(|&(p, _)| p == pool))
            .then_some(focus)
    }

    /// Whether `dialog`'s owner chain passes through `window`.
    fn owned_by(&self, dialog: WindowId, window: WindowId) -> bool {
        let mut current = dialog;
        for _ in 0..=self.dialogs.len() {
            match self.owner(current) {
                Some(Owner::Window(w)) if w == window => return true,
                Some(Owner::Window(w)) => current = w,
                _ => return false,
            }
        }
        false
    }

    pub(crate) fn shown_pad(&self, pool: usize) -> Option<usize> {
        self.pads
            .iter()
            .position(|pad| pad.state.shown_on() == Some(pool))
    }

    pub(crate) fn owner(&self, dialog: WindowId) -> Option<Owner> {
        match self.windows.get(&dialog)?.location {
            Location::Overlay { owner, .. } => Some(owner),
            Location::Track { .. } | Location::Scratchpad { .. } => None,
        }
    }

    /// Where `id` lives: its own track or pad, or the end of a dialog's
    /// owner chain.
    pub(crate) fn home_of(&self, id: WindowId) -> Option<Home> {
        let mut location = self.windows.get(&id)?.location;
        for _ in 0..=self.dialogs.len() {
            let owner = match location {
                Location::Track { pool, workspace } => {
                    return Some(Home::Track { pool, workspace });
                }
                Location::Scratchpad { pad } => return Some(Home::Pad(pad)),
                Location::Overlay { owner, .. } => owner,
            };
            match owner {
                Owner::Window(w) => location = self.windows.get(&w)?.location,
                Owner::Workspace { pool, workspace } => {
                    return Some(Home::Track { pool, workspace });
                }
                Owner::Scratchpad(pad) => return Some(Home::Pad(pad)),
            }
        }
        None
    }
}

/// `size` centred in `bounds` and cut to it; all of `bounds` for `None`.
fn centred(size: Option<Size<Logical>>, bounds: Rect<Logical>) -> Rect<Logical> {
    let Some(size) = size else {
        return bounds;
    };
    let axis = |want: f64, room: f64| {
        let len = if want.is_nan() {
            room
        } else {
            want.clamp(0.0, room)
        };
        (len, (room - len) / 2.0)
    };
    let (width, dx) = axis(size.width, bounds.size.width);
    let (height, dy) = axis(size.height, bounds.size.height);
    Rect::new(
        Point::new(bounds.origin.x + dx, bounds.origin.y + dy),
        Size::new(width, height),
    )
}
