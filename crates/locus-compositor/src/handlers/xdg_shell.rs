use locus_wm::Event;
use smithay::delegate_xdg_shell;
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, WindowSurfaceType, find_popup_root_surface,
    get_popup_toplevel_coords, layer_map_for_output,
};
use smithay::input::Seat;
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use tracing::{debug, error, warn};

use super::foreign_toplevel_list;
use crate::convert;
use crate::state::{ActiveGrab, LocusState};

impl XdgShellHandler for LocusState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        surface.with_pending_state(|state| {
            for tiled in [
                xdg_toplevel::State::TiledLeft,
                xdg_toplevel::State::TiledRight,
                xdg_toplevel::State::TiledTop,
                xdg_toplevel::State::TiledBottom,
            ] {
                state.states.set(tiled);
            }
        });
        self.windows.insert(surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        let geometry = self.popup_geometry(&surface, positioner);
        surface.with_pending_state(|state| state.geometry = geometry);
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            warn!(?err, "popup not tracked");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let geometry = self.popup_geometry(&surface, positioner);
        surface.with_pending_state(|state| {
            state.geometry = geometry;
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    /// A menu's grab: refused (the popup dismissed) unless `serial` is the
    /// latest press or newer, while locked, or when its root is gone.
    /// Otherwise the menu takes the keyboard and an outside click
    /// dismisses it.
    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        let kind = PopupKind::Xdg(surface.clone());
        let fresh = self
            .press
            .as_ref()
            .is_some_and(|press| serial >= press.serial);
        let Some((root, root_kind)) = self.grab_root(&kind).filter(|_| fresh && !self.locked())
        else {
            debug!(fresh, "popup grab refused");
            surface.send_popup_done();
            return;
        };
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            surface.send_popup_done();
            return;
        };
        let grab = match self.popups.grab_popup(root, kind, &seat, serial) {
            Ok(grab) => grab,
            Err(err) => {
                debug!(?err, "popup grab refused");
                return;
            }
        };
        let keyboard = self.keyboard.clone();
        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        let pointer = self.pointer.clone();
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        self.popup_grab = Some(ActiveGrab {
            grab,
            root: root_kind,
        });
        self.refresh_focus();
    }

    /// The window goes fullscreen on the output it is on, whatever output
    /// it names. Before its initial commit the request is kept until the
    /// commit announces it.
    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<WlOutput>) {
        self.fullscreen_requested(&surface, true);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.fullscreen_requested(&surface, false);
    }

    /// Locus has no maximized state; as `fullscreen_request`.
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.ignored_request(&surface, "set_maximized");
        if surface.is_initial_configure_sent() {
            surface.send_pending_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.ignored_request(&surface, "unset_maximized");
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        self.ignored_request(&surface, "set_minimized");
    }

    fn show_window_menu(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        _serial: Serial,
        _location: Point<i32, Logical>,
    ) {
        self.ignored_request(&surface, "show_window_menu");
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(entry) = self.windows.remove(surface.wl_surface()) {
            self.unlist_window(entry.listed);
            if let Some(id) = entry.id {
                self.handle(Event::WindowUnmapped(id));
            }
            self.schedule_all_frames();
        }
    }

    fn popup_destroyed(&mut self, _surface: PopupSurface) {
        self.image_copy.windows_changed();
        self.schedule_all_frames();
        self.refresh_focus();
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.props_changed(&surface);
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.props_changed(&surface);
    }

    fn parent_changed(&mut self, surface: ToplevelSurface) {
        self.props_changed(&surface);
    }
}

delegate_xdg_shell!(LocusState);

impl LocusState {
    /// Announces a toplevel as pending on its first commit, so its first
    /// configure carries the size it will get, even if a configure already
    /// went out; maps it on its first buffer (on that same commit too) and
    /// unmaps it on a null-buffer commit. Reports property and size changes.
    pub(crate) fn toplevel_commit(&mut self, surface: &WlSurface) {
        let Some(entry) = self.windows.get_mut(surface) else {
            return;
        };
        entry.window.on_commit();
        let Some(toplevel) = entry.toplevel().cloned() else {
            return;
        };
        let has_buffer =
            smithay::backend::renderer::utils::with_renderer_surface_state(surface, |state| {
                state.buffer().is_some()
            })
            .unwrap_or(false);
        let known = entry.id;
        let Some(id) = known.or_else(|| self.announce(surface, &toplevel).filter(|_| has_buffer))
        else {
            if known.is_none() && has_buffer {
                self.warn_unannounced(&toplevel);
            }
            return;
        };
        let Some(entry) = self.windows.get_mut(surface) else {
            return;
        };
        if entry.has_buffer && !has_buffer {
            let listed = entry.listed.take();
            self.unlist_window(listed);
            self.windows.unmap(surface);
            self.handle(Event::WindowUnmapped(id));
            self.schedule_all_frames();
            return;
        }
        let first = !entry.has_buffer && has_buffer;
        entry.has_buffer = has_buffer;
        let size = has_buffer.then(|| entry.window.geometry().size);
        let size_changed = size.is_some() && size != entry.size;
        if size_changed {
            entry.size = size;
        }
        if first {
            self.first_buffer(&toplevel, id);
        } else {
            self.props_changed(&toplevel);
        }
        if let (true, Some(size)) = (size_changed, size) {
            self.handle(Event::WindowSizeChanged {
                id,
                size: locus_core::Size::new(f64::from(size.w), f64::from(size.h)),
            });
        }
        self.schedule_all_frames();
    }

    /// Logs, once per toplevel, a buffer that will not be shown because
    /// window management never heard of the toplevel.
    fn warn_unannounced(&mut self, toplevel: &ToplevelSurface) {
        let props = self.windows.props(toplevel);
        let Some(entry) = self.windows.get_mut(toplevel.wl_surface()) else {
            return;
        };
        if std::mem::replace(&mut entry.warned_unannounced, true) {
            return;
        }
        warn!(
            app_id = props.app_id.as_deref().unwrap_or("-"),
            title = props.title.as_deref().unwrap_or("-"),
            "toplevel drew without being announced; it is not shown"
        );
    }

    /// Passes a fullscreen request to `wm`, or keeps it for the announce of
    /// a toplevel without an id. A request `wm` does not act on still gets
    /// a configure, as the protocol asks.
    fn fullscreen_requested(&mut self, toplevel: &ToplevelSurface, on: bool) {
        let Some(entry) = self.windows.get_mut(toplevel.wl_surface()) else {
            return;
        };
        let Some(id) = entry.id else {
            entry.fullscreen = on;
            return;
        };
        let was = is_fullscreen(toplevel);
        self.handle(Event::WindowFullscreen { id, on });
        if toplevel.is_initial_configure_sent() && is_fullscreen(toplevel) == was {
            toplevel.send_configure();
        }
    }

    /// A request Locus does not act on, logged at debug level.
    fn ignored_request(&self, toplevel: &ToplevelSurface, request: &'static str) {
        debug!(
            request,
            app_id = self
                .windows
                .props(toplevel)
                .app_id
                .as_deref()
                .unwrap_or("-"),
            "window request ignored"
        );
    }

    /// Announces a toplevel as pending, with a fullscreen request it made
    /// before, and sends its initial configure unless something already
    /// sent it.
    fn announce(
        &mut self,
        surface: &WlSurface,
        toplevel: &ToplevelSurface,
    ) -> Option<locus_core::WindowId> {
        let props = self.windows.props(toplevel);
        if props.app_id.is_none() {
            debug!("toplevel mapped without app_id; rules see none");
        }
        let fullscreen = self.windows.get(surface).is_some_and(|e| e.fullscreen);
        let id = match self.windows.map(surface, props.clone()) {
            Ok(id) => {
                let pending = Event::WindowPending { id, props };
                if fullscreen {
                    self.handle_all([pending, Event::WindowFullscreen { id, on: true }]);
                } else {
                    self.handle(pending);
                }
                Some(id)
            }
            Err(err) => {
                error!(%err, "toplevel not mapped");
                None
            }
        };
        if !toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
        id
    }

    /// Places the window with its current properties, then runs an
    /// activation it asked for before it drew.
    fn first_buffer(&mut self, toplevel: &ToplevelSurface, id: locus_core::WindowId) {
        let props = self.windows.props(toplevel);
        let Some(entry) = self.windows.get_mut(toplevel.wl_surface()) else {
            return;
        };
        entry.props = Some(props.clone());
        let activation = entry.activation.take();
        self.list_window(toplevel.wl_surface(), id, &props);
        self.handle(Event::WindowMapped { id, props });
        match activation {
            Some(true) => self.handle(Event::Action(locus_core::Action::FocusWindow(id))),
            Some(false) => self.handle(Event::Urgent(id)),
            None => {}
        }
    }

    fn props_changed(&mut self, toplevel: &ToplevelSurface) {
        let props = self.windows.props(toplevel);
        let Some(entry) = self.windows.get_mut(toplevel.wl_surface()) else {
            return;
        };
        let Some(id) = entry.id else {
            return;
        };
        if entry.props.as_ref() == Some(&props) {
            return;
        }
        entry.props = Some(props.clone());
        if let Some(listed) = &entry.listed {
            foreign_toplevel_list::update(listed, &props);
        }
        self.handle(Event::WindowPropsChanged { id, props });
    }

    /// The client's positioner, constrained to the output its root is
    /// drawn on: a window's popups to the output minus exclusive zones, a
    /// layer surface's to the whole output.
    pub(crate) fn popup_geometry(
        &self,
        surface: &PopupSurface,
        positioner: PositionerState,
    ) -> Rectangle<i32, Logical> {
        let kind = PopupKind::Xdg(surface.clone());
        let target = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.root_origin(&root))
            .map(|(output, origin)| {
                let mut target = convert::rect(output);
                target.loc -= origin + get_popup_toplevel_coords(&kind);
                target
            });
        match target {
            Some(target) => positioner.get_unconstrained_geometry(target),
            None => positioner.get_geometry(),
        }
    }

    /// The rect a popup root's popups are constrained to and the root's
    /// geometry origin, both global.
    fn root_origin(
        &self,
        root: &WlSurface,
    ) -> Option<(locus_core::Rect<locus_core::Logical>, Point<i32, Logical>)> {
        if let Some(entry) = self.windows.get(root) {
            let id = entry.id?;
            return self.outputs.iter().find_map(|output| {
                let scene = self.wm.scene(output.id)?;
                let rect = scene.item(id)?.content;
                Some((output.area, convert::point(rect.origin)))
            });
        }
        let index = self.layer_output(root)?;
        let entry = &self.outputs[index];
        let map = layer_map_for_output(&entry.output);
        let layer = map.layer_for_surface(root, WindowSurfaceType::TOPLEVEL)?;
        let geometry = map.layer_geometry(layer)?;
        Some((entry.rect, convert::point(entry.rect.origin) + geometry.loc))
    }
}

fn is_fullscreen(toplevel: &ToplevelSurface) -> bool {
    toplevel.with_pending_state(|state| state.states.contains(xdg_toplevel::State::Fullscreen))
}
