use std::collections::{HashMap, HashSet};

use locus_core::{
    CoreError, IdSequence, Logical, OutputId, Size, WindowId, WindowProps, WindowRole,
};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils;
use smithay::wayland::compositor::with_states;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData};

/// One `xdg_toplevel`. It has an id from its initial commit until it
/// unmaps; `wm` places it on its first buffer and sees it as pending
/// before that.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one window"
)]
pub(crate) struct WindowEntry {
    pub(crate) window: Window,
    pub(crate) id: Option<WindowId>,
    /// What `wm` was last told.
    pub(crate) props: Option<WindowProps>,
    pub(crate) size: Option<utils::Size<i32, utils::Logical>>,
    pub(crate) has_buffer: bool,
    /// Outputs the surface was sent `wl_surface.enter` for.
    pub(crate) outputs: HashSet<OutputId>,
    /// An activation asked for before the first buffer: `true` if its
    /// token was fresh.
    pub(crate) activation: Option<bool>,
    /// Fullscreen asked for before the initial commit announced it.
    pub(crate) fullscreen: bool,
    /// A buffer it drew while unannounced was logged.
    pub(crate) warned_unannounced: bool,
    /// Its entry in the toplevel list, from its first buffer until it
    /// unmaps.
    pub(crate) listed: Option<ForeignToplevelHandle>,
    /// Some output shows it, as `wm` last said.
    pub(crate) visible: bool,
}

impl WindowEntry {
    pub(crate) fn toplevel(&self) -> Option<&ToplevelSurface> {
        self.window.toplevel()
    }
}

/// Toplevels by surface and by [`WindowId`]. Ids come from a monotonic
/// sequence and are never reused, also not when a window unmaps and maps
/// again.
#[derive(Debug, Default)]
pub(crate) struct Windows {
    entries: HashMap<WlSurface, WindowEntry>,
    ids: HashMap<WindowId, WlSurface>,
    sequence: IdSequence<WindowId>,
}

impl Windows {
    pub(crate) fn insert(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        self.entries.insert(
            surface,
            WindowEntry {
                window: Window::new_wayland_window(toplevel),
                id: None,
                props: None,
                size: None,
                has_buffer: false,
                outputs: HashSet::new(),
                activation: None,
                fullscreen: false,
                warned_unannounced: false,
                listed: None,
                visible: true,
            },
        );
    }

    pub(crate) fn get(&self, surface: &WlSurface) -> Option<&WindowEntry> {
        self.entries.get(surface)
    }

    pub(crate) fn get_mut(&mut self, surface: &WlSurface) -> Option<&mut WindowEntry> {
        self.entries.get_mut(surface)
    }

    pub(crate) fn by_id(&self, id: WindowId) -> Option<&WindowEntry> {
        self.entries.get(self.ids.get(&id)?)
    }

    pub(crate) fn by_id_mut(&mut self, id: WindowId) -> Option<&mut WindowEntry> {
        self.entries.get_mut(self.ids.get(&id)?)
    }

    pub(crate) fn id_of(&self, surface: &WlSurface) -> Option<WindowId> {
        self.entries.get(surface)?.id
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &WindowEntry> {
        self.entries.values()
    }

    pub(crate) fn mapped(&self) -> impl Iterator<Item = (WindowId, &WindowEntry)> {
        self.entries
            .values()
            .filter_map(|entry| Some((entry.id?, entry)))
    }

    pub(crate) fn mapped_mut(&mut self) -> impl Iterator<Item = &mut WindowEntry> {
        self.entries.values_mut().filter(|entry| entry.id.is_some())
    }

    /// Gives the window a fresh id.
    pub(crate) fn map(
        &mut self,
        surface: &WlSurface,
        props: WindowProps,
    ) -> Result<WindowId, CoreError> {
        let id = self.sequence.next()?;
        if let Some(entry) = self.entries.get_mut(surface) {
            entry.id = Some(id);
            entry.props = Some(props);
            entry.size = None;
            entry.activation = None;
            self.ids.insert(id, surface.clone());
        }
        Ok(id)
    }

    /// Forgets the id; the entry stays until the toplevel is destroyed.
    pub(crate) fn unmap(&mut self, surface: &WlSurface) -> Option<WindowId> {
        let entry = self.entries.get_mut(surface)?;
        let id = entry.id.take()?;
        entry.props = None;
        entry.size = None;
        entry.has_buffer = false;
        entry.activation = None;
        entry.fullscreen = false;
        self.ids.remove(&id);
        Some(id)
    }

    pub(crate) fn remove(&mut self, surface: &WlSurface) -> Option<WindowEntry> {
        let entry = self.entries.remove(surface)?;
        if let Some(id) = entry.id {
            self.ids.remove(&id);
        }
        Some(entry)
    }

    /// The toplevel's current properties. `parent` resolves only to a
    /// mapped window.
    pub(crate) fn props(&self, toplevel: &ToplevelSurface) -> WindowProps {
        let surface = toplevel.wl_surface();
        let (app_id, title) = with_states(surface, |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|data| data.lock().ok())
                .map_or_default(|data| (data.app_id.clone(), data.title.clone()))
        });
        let (min_size, max_size) = with_states(surface, |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            (bound(current.min_size), bound(current.max_size))
        });
        WindowProps {
            app_id,
            title,
            role: WindowRole::Toplevel,
            parent: toplevel.parent().and_then(|parent| self.id_of(&parent)),
            min_size,
            max_size,
        }
    }
}

/// `xdg_toplevel` writes "no bound" as 0; a bound counts only when both
/// dimensions are set.
fn bound(size: utils::Size<i32, utils::Logical>) -> Option<Size<Logical>> {
    (size.w > 0 && size.h > 0).then(|| Size::new(f64::from(size.w), f64::from(size.h)))
}
