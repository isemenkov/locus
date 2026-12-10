use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use locus_core::WindowId;
use locus_render::{Layer, LayerItem, Live, Plan, ShellLevel, ShellSurfaceId};
use smithay::backend::renderer::utils::{
    CommitCounter, RendererSurfaceStateUserData, with_renderer_surface_state,
};
use smithay::desktop::{LayerSurface, PopupKind, PopupManager, layer_map_for_output};
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils;
use smithay::wayland::compositor::{TraversalAction, with_states, with_surface_tree_downward};

use crate::convert;
use crate::cursor::Icon;
use crate::handlers::layer_shell;
use crate::pointer::CursorIdle;
use crate::state::{LocusState, OutputEntry};

/// One output's frame: the layers `locus-render` planned and the surfaces
/// they name.
pub(crate) struct Frame {
    pub(crate) plan: Plan,
    pub(crate) surfaces: HashMap<WindowId, Surface>,
    pub(crate) shell: HashMap<ShellSurfaceId, LayerSurface>,
    /// Popups of drawn windows that have a buffer, each window's bottom to
    /// top; each is drawn right above its window.
    pub(crate) window_popups: Vec<WindowPopup>,
    /// Popups of layer surfaces, bottom to top; each is drawn above every
    /// layer surface of its level.
    pub(crate) shell_popups: Vec<ShellPopup>,
    /// The cursor, when it is on this output and not hidden; drawn on top.
    pub(crate) cursor: Option<CursorDraw>,
    /// A drag's icon with its top-left in output-local logical
    /// coordinates, when the cursor is on this output; drawn below the
    /// cursor, above everything else.
    pub(crate) dnd_icon: Option<(WlSurface, utils::Point<f64, utils::Logical>)>,
    /// The lock surface a locked output shows, as its `ShellLevel::Lock`
    /// layer.
    pub(crate) lock: Option<WlSurface>,
}

/// The plan id of an output's lock surface.
pub(crate) const LOCK_SURFACE: ShellSurfaceId = ShellSurfaceId(0);

pub(crate) struct ShellPopup {
    pub(crate) level: ShellLevel,
    pub(crate) surface: WlSurface,
    /// The popup surface's top-left, in output-local logical coordinates.
    pub(crate) at: utils::Point<f64, utils::Logical>,
}

pub(crate) struct WindowPopup {
    pub(crate) window: WindowId,
    pub(crate) surface: WlSurface,
    /// The popup surface's top-left, in output-local logical coordinates.
    pub(crate) at: utils::Point<f64, utils::Logical>,
}

pub(crate) struct CursorDraw {
    /// The hotspot, in output-local logical coordinates.
    pub(crate) at: utils::Point<f64, utils::Logical>,
    pub(crate) image: CursorImage,
}

pub(crate) enum CursorImage {
    Named {
        name: &'static str,
        icon: Rc<Icon>,
        /// Time into an animated cursor's loop.
        millis: u64,
    },
    /// A client's `wl_pointer.set_cursor` surface.
    Surface {
        surface: WlSurface,
        hotspot: utils::Point<i32, utils::Logical>,
    },
}

impl CursorDraw {
    pub(crate) fn animated(&self) -> bool {
        matches!(&self.image, CursorImage::Named { icon, .. } if icon.animated())
    }
}

pub(crate) struct Surface {
    pub(crate) surface: WlSurface,
    /// Where the window geometry starts inside the surface (client-side
    /// shadows); the geometry is what sits at the layer's content origin.
    pub(crate) offset: utils::Point<i32, utils::Logical>,
}

/// One window without decorations, its content at the origin.
pub(crate) struct WindowPicture {
    #[cfg_attr(
        not(feature = "test-support"),
        allow(dead_code, reason = "the headless backend records it for tests")
    )]
    pub(crate) window: WindowId,
    pub(crate) surface: Surface,
    /// Its popups that have a buffer, bottom to top, each with its
    /// surface's top-left.
    pub(crate) popups: Vec<(WlSurface, utils::Point<f64, utils::Logical>)>,
    pub(crate) cursor: Option<CursorDraw>,
    pub(crate) scale: f64,
}

impl Frame {
    /// The root of every surface tree drawn: windows and their popups,
    /// layer surfaces and theirs, the cursor and the drag icon.
    pub(crate) fn roots(&self) -> Vec<WlSurface> {
        let mut roots: Vec<WlSurface> = self
            .plan
            .windows
            .iter()
            .filter_map(|window| self.surfaces.get(window))
            .map(|surface| surface.surface.clone())
            .collect();
        roots.extend(self.shell.values().map(|layer| layer.wl_surface().clone()));
        let popups: Vec<WlSurface> = roots
            .iter()
            .flat_map(PopupManager::popups_for_surface)
            .map(|(popup, _)| popup.wl_surface().clone())
            .collect();
        roots.extend(popups);
        if let Some(CursorDraw {
            image: CursorImage::Surface { surface, .. },
            ..
        }) = &self.cursor
        {
            roots.push(surface.clone());
        }
        roots.extend(self.dnd_icon.as_ref().map(|(icon, _)| icon.clone()));
        roots.extend(self.lock.clone());
        roots
    }

    /// Each drawn surface with the renderer commit it shows.
    pub(crate) fn commits(&self) -> Vec<(ObjectId, CommitCounter)> {
        let mut commits = Vec::new();
        for root in self.roots() {
            with_surface_tree_downward(
                &root,
                (),
                |_, _, ()| TraversalAction::DoChildren(()),
                |surface, states, ()| {
                    let commit = states
                        .data_map
                        .get::<RendererSurfaceStateUserData>()
                        .and_then(|state| state.lock().ok().map(|s| s.current_commit()));
                    commits.push((surface.id(), commit.unwrap_or_default()));
                },
                |_, _, ()| true,
            );
        }
        commits
    }
}

/// Plans output `index` at `now`: the scene at its animated rects plus
/// ghosts, through the output's planner. `None` for an output `wm` does not
/// know.
pub(crate) fn build(state: &mut LocusState, index: usize, now: Instant) -> Option<Frame> {
    let id = state.outputs[index].id;
    if state.locked() {
        return Some(locked(state, index));
    }
    let scene = state.wm.scene(id)?;
    let windows = &state.windows;
    let buffered = |window: WindowId| windows.by_id(window).is_some_and(|e| e.has_buffer);
    let (items, shell, shell_popups) = layer_items(&state.outputs[index]);
    let plan = state.outputs[index].planner.build(
        &scene,
        &items,
        &state.shell.appearance,
        &Live {
            now,
            animations: &state.animations,
            buffered: &buffered,
        },
    );
    let surfaces = plan
        .windows
        .iter()
        .filter_map(|&window| {
            let entry = windows.by_id(window)?;
            let toplevel = entry.toplevel().filter(|_| entry.has_buffer)?;
            Some((
                window,
                Surface {
                    surface: toplevel.wl_surface().clone(),
                    offset: entry.window.geometry().loc,
                },
            ))
        })
        .collect();
    let window_popups = window_popups(
        &plan,
        &surfaces,
        state.outputs[index].rect,
        state.outputs[index].area,
    );
    let cursor = cursor(state, index);
    let dnd_icon = dnd_icon(state, index);
    Some(Frame {
        plan,
        surfaces,
        shell,
        window_popups,
        shell_popups,
        cursor,
        dnd_icon,
        lock: None,
    })
}

/// The mapped popups of each window `plan` draws with its surface, placed
/// from the window geometry origin as the positioner and the hit test do.
/// Input method popups stay inside `area`, the output minus exclusive
/// zones, as xdg popups of windows do.
fn window_popups(
    plan: &Plan,
    surfaces: &HashMap<WindowId, Surface>,
    output: locus_core::Rect<locus_core::Logical>,
    area: locus_core::Rect<locus_core::Logical>,
) -> Vec<WindowPopup> {
    let bounds = utils::Rectangle::<f64, utils::Logical>::new(
        (
            area.origin.x - output.origin.x,
            area.origin.y - output.origin.y,
        )
            .into(),
        (area.size.width, area.size.height).into(),
    );
    let mut popups = Vec::new();
    for layer in &plan.layers {
        let Layer::Surface {
            window, content, ..
        } = *layer
        else {
            continue;
        };
        let Some(surface) = surfaces.get(&window) else {
            continue;
        };
        let origin = utils::Point::<f64, utils::Logical>::from((
            content.origin.x - output.origin.x,
            content.origin.y - output.origin.y,
        ));
        for (popup, offset) in PopupManager::popups_for_surface(&surface.surface) {
            if !mapped(popup.wl_surface()) {
                continue;
            }
            let base = origin - popup.geometry().loc.to_f64();
            let offset = place_input_popup(&popup, base, bounds).unwrap_or(offset);
            popups.push(WindowPopup {
                window,
                surface: popup.wl_surface().clone(),
                at: base + offset.to_f64(),
            });
        }
    }
    popups
}

/// An input method popup's offset from its parent surface, set on the
/// popup so the hit test finds it where it is drawn; `None` for other
/// popups. `base` is the parent surface's top-left and `bounds` the rect it
/// stays in, both output-local.
fn place_input_popup(
    popup: &PopupKind,
    base: utils::Point<f64, utils::Logical>,
    bounds: utils::Rectangle<f64, utils::Logical>,
) -> Option<utils::Point<i32, utils::Logical>> {
    let PopupKind::InputMethod(popup) = popup else {
        return None;
    };
    let size = with_renderer_surface_state(popup.wl_surface(), |s| s.surface_size())
        .flatten()
        .unwrap_or_default();
    let offset = input_popup_offset(popup.text_input_rectangle(), size, base, bounds);
    popup.set_location(offset);
    Some(offset)
}

/// Below the text cursor `cursor` (parent-surface-local), moved left where
/// a popup of `size` would cross the right of `bounds` and flipped above
/// the cursor where it would cross the bottom; never past the top or left.
/// `base` is the parent surface's top-left in the space of `bounds`.
pub(crate) fn input_popup_offset(
    cursor: utils::Rectangle<i32, utils::Logical>,
    size: utils::Size<i32, utils::Logical>,
    base: utils::Point<f64, utils::Logical>,
    bounds: utils::Rectangle<f64, utils::Logical>,
) -> utils::Point<i32, utils::Logical> {
    let (w, h) = (f64::from(size.w), f64::from(size.h));
    let left = bounds.loc.x - base.x;
    let top = bounds.loc.y - base.y;
    let right = left + bounds.size.w;
    let bottom = top + bounds.size.h;
    let mut x = f64::from(cursor.loc.x);
    if x + w > right {
        x = right - w;
    }
    let mut y = f64::from(cursor.loc.y + cursor.size.h);
    if y + h > bottom {
        y = f64::from(cursor.loc.y) - h;
    }
    (convert::round(x.max(left)), convert::round(y.max(top))).into()
}

fn mapped(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false)
}

/// A locked output: its lock surface over the background once it has a
/// buffer, the background alone until then, and the cursor.
fn locked(state: &mut LocusState, index: usize) -> Frame {
    let entry = &state.outputs[index];
    let lock = state.lock_surface(entry.id);
    let layers = lock
        .iter()
        .map(|_| Layer::Shell {
            surface: LOCK_SURFACE,
            rect: entry.rect,
            level: ShellLevel::Lock,
        })
        .collect();
    Frame {
        plan: Plan {
            layers,
            windows: Vec::new(),
            animating: false,
        },
        surfaces: HashMap::new(),
        shell: HashMap::new(),
        window_popups: Vec::new(),
        shell_popups: Vec::new(),
        cursor: cursor(state, index),
        dnd_icon: None,
        lock,
    }
}

/// The drag icon if the cursor is on output `index`.
fn dnd_icon(
    state: &LocusState,
    index: usize,
) -> Option<(WlSurface, utils::Point<f64, utils::Logical>)> {
    let icon = state
        .dnd_icon
        .as_ref()
        .filter(|icon| icon.surface.is_alive())?;
    let entry = &state.outputs[index];
    let position = state.cursor.filter(|&c| entry.rect.contains(c))?;
    let local = position - entry.rect.origin.to_vector();
    let at = utils::Point::from((local.x, local.y)) + icon.offset.to_f64();
    Some((icon.surface.clone(), at))
}

/// The cursor if it is on output `index` and not hidden.
fn cursor(state: &mut LocusState, index: usize) -> Option<CursorDraw> {
    if state.pointer_idle == CursorIdle::Hidden {
        return None;
    }
    let entry = &state.outputs[index];
    let position = state.cursor.filter(|&c| entry.rect.contains(c))?;
    let local = position - entry.rect.origin.to_vector();
    let at = utils::Point::from((local.x, local.y));
    let scale = entry.output.current_scale().fractional_scale();
    let image = cursor_image(state, scale)?;
    Some(CursorDraw { at, image })
}

/// What the cursor looks like at `scale`; `None` when a client hid it.
fn cursor_image(state: &mut LocusState, scale: f64) -> Option<CursorImage> {
    let image = match &state.cursor_status {
        CursorImageStatus::Hidden => return None,
        CursorImageStatus::Named(icon) => CursorImage::Named {
            name: icon.name(),
            icon: state.cursors.get(icon.name(), scale),
            millis: u64::try_from(state.started.elapsed().as_millis()).unwrap_or(0),
        },
        CursorImageStatus::Surface(surface) => {
            if !surface.is_alive() {
                return None;
            }
            let hotspot = with_states(surface, |states| {
                states
                    .data_map
                    .get::<CursorImageSurfaceData>()
                    .and_then(|data| data.lock().ok().map(|attributes| attributes.hotspot))
            })
            .unwrap_or_default();
            CursorImage::Surface {
                surface: surface.clone(),
                hotspot,
            }
        }
    };
    Some(image)
}

/// Window `id` alone at `scale`, as a capture shows it; with the cursor at
/// `cursor` in its content. `None` once it unmapped.
pub(crate) fn window_picture(
    state: &mut LocusState,
    id: WindowId,
    scale: f64,
    cursor: Option<locus_core::Point<locus_core::Logical>>,
) -> Option<WindowPicture> {
    let entry = state.windows.by_id(id)?;
    let surface = entry.toplevel()?.wl_surface().clone();
    let offset = entry.window.geometry().loc;
    let popups = PopupManager::popups_for_surface(&surface)
        .filter(|(popup, _)| mapped(popup.wl_surface()))
        .map(|(popup, offset)| {
            let at = (offset - popup.geometry().loc).to_f64();
            (popup.wl_surface().clone(), at)
        })
        .collect();
    let cursor = cursor.and_then(|at| {
        Some(CursorDraw {
            at: (at.x, at.y).into(),
            image: cursor_image(state, scale)?,
        })
    });
    Some(WindowPicture {
        window: id,
        surface: Surface { surface, offset },
        popups,
        cursor,
        scale,
    })
}

/// The output's mapped layer surfaces that have a buffer, in global
/// coordinates, each level bottom first, and their popups.
fn layer_items(
    entry: &OutputEntry,
) -> (
    Vec<LayerItem>,
    HashMap<ShellSurfaceId, LayerSurface>,
    Vec<ShellPopup>,
) {
    let map = layer_map_for_output(&entry.output);
    let bounds = utils::Rectangle::<f64, utils::Logical>::from_size(
        (entry.rect.size.width, entry.rect.size.height).into(),
    );
    let mut items = Vec::new();
    let mut shell = HashMap::new();
    let mut popups = Vec::new();
    for layer in map.layers() {
        let (Some(id), Some(geometry)) = (layer_shell::shell_id(layer), map.layer_geometry(layer))
        else {
            continue;
        };
        if !layer_shell::buffered(layer) {
            continue;
        }
        let level = layer_shell::level(layer.layer());
        items.push(LayerItem {
            surface: id,
            rect: convert::from_rect(geometry).translate(entry.rect.origin.to_vector()),
            level,
        });
        shell.insert(id, layer.clone());
        for (popup, offset) in PopupManager::popups_for_surface(layer.wl_surface()) {
            if !mapped(popup.wl_surface()) {
                continue;
            }
            let base = (geometry.loc - popup.geometry().loc).to_f64();
            let offset = place_input_popup(&popup, base, bounds).unwrap_or(offset);
            popups.push(ShellPopup {
                level,
                surface: popup.wl_surface().clone(),
                at: base + offset.to_f64(),
            });
        }
    }
    popups.sort_by_key(|popup| popup.level);
    (items, shell, popups)
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Point, Rectangle, Size};

    use super::input_popup_offset;

    fn offset(cursor: (i32, i32, i32, i32), size: (i32, i32), base: (f64, f64)) -> (i32, i32) {
        let bounds = Rectangle::new((0.0, 30.0).into(), (1920.0, 1050.0).into());
        let at = input_popup_offset(
            Rectangle::new((cursor.0, cursor.1).into(), (cursor.2, cursor.3).into()),
            Size::from(size),
            Point::from(base),
            bounds,
        );
        (at.x, at.y)
    }

    #[test]
    fn below_the_cursor_when_it_fits() {
        assert_eq!(offset((40, 50, 2, 16), (200, 100), (10.0, 40.0)), (40, 66));
    }

    #[test]
    fn exactly_at_the_edges_stays() {
        assert_eq!(
            offset((1710, 914, 2, 16), (200, 100), (10.0, 50.0)),
            (1710, 930)
        );
    }

    #[test]
    fn moved_left_at_the_right_edge() {
        assert_eq!(
            offset((1800, 50, 2, 16), (200, 100), (10.0, 40.0)),
            (1710, 66)
        );
    }

    #[test]
    fn flipped_above_at_the_bottom() {
        assert_eq!(
            offset((40, 1000, 2, 16), (200, 100), (10.0, 40.0)),
            (40, 900)
        );
    }

    #[test]
    fn never_past_the_top_or_left() {
        assert_eq!(
            offset((-50, 20, 2, 1040), (2000, 100), (10.0, 40.0)),
            (-10, -10)
        );
    }
}
