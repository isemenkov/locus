//! Tray menus as `xdg_popup`s of the bar's layer surface. A click on an
//! item with a `dbusmenu` asks the D-Bus thread to read it; once the menu
//! arrives the first level opens under the item with a grab (the
//! compositor gives it the keyboard and dismisses it on an outside
//! click), each open submenu as a child popup beside its row. The engine
//! paints every level; keys and the pointer move through [`MenuNav`].

use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};
use smithay_client_toolkit::shell::xdg::XdgPositioner;
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::window::{Window, WindowConfigure, WindowHandler};
use tracing::{debug, warn};
use wayland_client::protocol::{wl_keyboard, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle, WEnum};

use super::Bar;
use crate::engine::TrayMenuClick;
use crate::engine::menu::{MenuLayout, MenuNav, NavKey, NavOutcome};
use crate::model::{Menu, MenuItem};

/// Evdev codes of the keys a menu takes.
const KEY_ESC: u32 = 1;
const KEY_ENTER: u32 = 28;
const KEY_UP: u32 = 103;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_DOWN: u32 = 108;
const KEY_KPENTER: u32 = 96;
const KEY_SPACE: u32 = 57;

fn nav_key(code: u32) -> Option<NavKey> {
    Some(match code {
        KEY_UP => NavKey::Up,
        KEY_DOWN => NavKey::Down,
        KEY_LEFT => NavKey::Left,
        KEY_RIGHT => NavKey::Right,
        KEY_ENTER | KEY_KPENTER | KEY_SPACE => NavKey::Enter,
        KEY_ESC => NavKey::Escape,
        _ => return None,
    })
}

/// One open level.
struct Level {
    popup: Popup,
    layout: MenuLayout,
    items: Vec<MenuItem>,
    configured: bool,
    /// What the committed buffer shows: items, selection, scale.
    drawn: Option<(Vec<MenuItem>, Option<usize>, i32)>,
}

/// A tray menu from the click that opened it until it closes.
pub(super) struct MenuSession {
    item: String,
    path: String,
    /// Into [`Bar::surfaces`].
    surface: usize,
    click: TrayMenuClick,
    serial: u32,
    menu: Option<Menu>,
    nav: MenuNav,
    levels: Vec<Level>,
}

impl Bar {
    /// A click on a tray item with a menu: the menu is read, then shown.
    pub(super) fn open_menu(&mut self, click: TrayMenuClick) {
        self.close_menu();
        let Some((surface, serial)) = self.press else {
            return;
        };
        let Some(path) = self
            .model
            .system
            .tray
            .iter()
            .find(|item| item.id == click.item)
            .and_then(|item| item.menu.clone())
        else {
            return;
        };
        self.menu = Some(MenuSession {
            item: click.item.clone(),
            path: path.clone(),
            surface,
            click: click.clone(),
            serial,
            menu: None,
            nav: MenuNav::default(),
            levels: Vec::new(),
        });
        self.send_menu(MenuRequest::Open {
            item: click.item,
            path,
        });
    }

    #[cfg(feature = "dbus")]
    fn send_menu(&self, request: MenuRequest) {
        use crate::providers::dbus::DbusCommand;
        let command = match request {
            MenuRequest::Open { item, path } => DbusCommand::OpenMenu { item, path },
            MenuRequest::Clicked { item, path, id } => DbusCommand::MenuClicked { item, path, id },
            MenuRequest::Close => DbusCommand::CloseMenu,
        };
        if let Some(dbus) = &self.dbus {
            dbus.send(command);
        }
    }

    /// Closes every level and tells the D-Bus thread to stop following.
    pub(super) fn close_menu(&mut self) {
        if let Some(session) = self.menu.take() {
            debug!(item = session.item, "menu closed");
            drop(session.levels);
            self.send_menu(MenuRequest::Close);
        }
    }

    /// Brings the open levels in line with the menu the D-Bus thread read
    /// and the navigation, and repaints what changed.
    pub(super) fn sync_menu(&mut self, qh: &QueueHandle<Self>) {
        let Some(session) = &mut self.menu else {
            return;
        };
        match &self.model.system.menu {
            Some(open) if open.item == session.item => {
                if session.menu.as_ref() != Some(&open.menu) {
                    session.menu = Some(open.menu.clone());
                    session.nav.fit(&open.menu);
                }
            }
            _ if session.menu.is_some() => {
                self.close_menu();
                return;
            }
            _ => return,
        }
        let Some(menu) = session.menu.clone() else {
            return;
        };
        if menu.items.is_empty() {
            self.close_menu();
            return;
        }
        let wanted = session.nav.levels.len();
        let session = self.menu.as_mut().map(|s| {
            s.levels.truncate(wanted);
            s.levels.len()
        });
        let mut open = session.unwrap_or(wanted);
        while open < wanted {
            if !self.open_level(qh, &menu, open) {
                self.close_menu();
                return;
            }
            open += 1;
        }
        self.paint_menu(&menu);
    }

    /// Opens level `level`: under the clicked item, or beside the
    /// selected row of the level above.
    fn open_level(&mut self, qh: &QueueHandle<Self>, menu: &Menu, level: usize) -> bool {
        let Some(xdg) = &self.xdg else {
            return false;
        };
        let Some(session) = &self.menu else {
            return false;
        };
        let items = session.nav.items(menu, level).to_vec();
        let layout = self.engine.menu_layout(&items);
        let Ok(positioner) = XdgPositioner::new(xdg) else {
            return false;
        };
        positioner.set_size(round(layout.width), round(layout.height));
        positioner.set_constraint_adjustment(
            ConstraintAdjustment::SlideX
                | ConstraintAdjustment::FlipY
                | ConstraintAdjustment::FlipX,
        );
        let surface = self.compositor.create_surface(qh);
        let popup = if level == 0 {
            let Some(bar) = self.surfaces.get(session.surface) else {
                return false;
            };
            let height = self.engine.height();
            positioner.set_anchor_rect(
                round(session.click.x),
                0,
                round(session.click.width).max(1),
                i32::try_from(height).unwrap_or(i32::MAX),
            );
            let edge_bottom = bar_at_top(&self.model.handoff);
            positioner.set_anchor(if edge_bottom {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            });
            positioner.set_gravity(if edge_bottom {
                Gravity::BottomRight
            } else {
                Gravity::TopRight
            });
            let Ok(popup) = Popup::from_surface(None, &positioner, qh, surface, xdg) else {
                return false;
            };
            bar.layer.get_popup(popup.xdg_popup());
            popup
        } else {
            let Some(parent) = session.levels.get(level - 1) else {
                return false;
            };
            let Some(row) = session.nav.levels[level - 1].and_then(|i| parent.layout.row(i)) else {
                return false;
            };
            positioner.set_anchor_rect(
                0,
                round(row.y),
                round(parent.layout.width),
                round(row.height),
            );
            positioner.set_anchor(Anchor::TopRight);
            positioner.set_gravity(Gravity::BottomRight);
            let Ok(popup) = Popup::from_surface(
                Some(parent.popup.xdg_surface()),
                &positioner,
                qh,
                surface,
                xdg,
            ) else {
                return false;
            };
            popup
        };
        if let Some(seat) = &self.seat_handle {
            popup.xdg_popup().grab(seat, session.serial);
        }
        let scale = self.surfaces.get(session.surface).map_or(1, |s| s.scale);
        popup.wl_surface().set_buffer_scale(scale);
        popup.wl_surface().commit();
        if let Some(session) = &mut self.menu {
            session.levels.push(Level {
                popup,
                layout,
                items,
                configured: false,
                drawn: None,
            });
        }
        true
    }

    /// Repaints every configured level whose items or selection changed.
    fn paint_menu(&mut self, menu: &Menu) {
        let Some(session) = &mut self.menu else {
            return;
        };
        let scale = self.surfaces.get(session.surface).map_or(1, |s| s.scale);
        for (index, level) in session.levels.iter_mut().enumerate() {
            if !level.configured {
                continue;
            }
            let items = session.nav.items(menu, index).to_vec();
            let selected = session.nav.levels.get(index).copied().flatten();
            let key = (items.clone(), selected, scale);
            if level.drawn.as_ref() == Some(&key) {
                continue;
            }
            if items != level.items {
                level.layout = self.engine.menu_layout(&items);
                level.items.clone_from(&items);
            }
            let Some(pixmap) = self.engine.paint_menu(
                &items,
                &level.layout,
                selected,
                u32::try_from(scale).unwrap_or(1),
            ) else {
                continue;
            };
            let (Ok(w), Ok(h)) = (
                i32::try_from(pixmap.width()),
                i32::try_from(pixmap.height()),
            ) else {
                continue;
            };
            let buffer = match self
                .pool
                .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
            {
                Ok((buffer, canvas)) => {
                    super::argb(pixmap.data(), canvas);
                    buffer
                }
                Err(err) => {
                    warn!(%err, "menu buffer");
                    continue;
                }
            };
            let wl = level.popup.wl_surface();
            wl.set_buffer_scale(scale);
            wl.damage_buffer(0, 0, w, h);
            if let Err(err) = buffer.attach_to(wl) {
                warn!(%err, "menu buffer attach");
                continue;
            }
            wl.commit();
            level.drawn = Some(key);
        }
    }

    /// The open level showing on `surface`.
    pub(super) fn menu_level(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.menu
            .as_ref()?
            .levels
            .iter()
            .position(|level| level.popup.wl_surface() == surface)
    }

    /// The pointer moved to logical `y` on level `level`, or pressed there.
    pub(super) fn menu_pointer(&mut self, level: usize, y: f64, pressed: bool) {
        let Some(session) = &mut self.menu else {
            return;
        };
        let Some(menu) = session.menu.clone() else {
            return;
        };
        let Some(open) = session.levels.get(level) else {
            return;
        };
        #[expect(clippy::cast_possible_truncation, reason = "surface coordinates")]
        let index = open.layout.item_at(&open.items, y as f32);
        let outcome = match (pressed, index) {
            (true, Some(index)) => session.nav.press(&menu, level, index),
            (true, None) => NavOutcome::Nothing,
            (false, index) => session.nav.hover(&menu, level, index),
        };
        self.menu_outcome(outcome);
    }

    /// A key while a menu is open.
    pub(super) fn menu_key(&mut self, code: u32) {
        let Some(key) = nav_key(code) else {
            return;
        };
        let Some(session) = &mut self.menu else {
            return;
        };
        let Some(menu) = session.menu.clone() else {
            return;
        };
        let outcome = session.nav.key(&menu, key);
        self.menu_outcome(outcome);
    }

    fn menu_outcome(&mut self, outcome: NavOutcome) {
        match outcome {
            NavOutcome::Nothing | NavOutcome::Changed => {}
            NavOutcome::Activate(id) => {
                if let Some(session) = &self.menu {
                    debug!(item = session.item, id, "menu item chosen");
                    self.send_menu(MenuRequest::Clicked {
                        item: session.item.clone(),
                        path: session.path.clone(),
                        id,
                    });
                }
                self.close_menu();
            }
            NavOutcome::CloseAll => self.close_menu(),
        }
    }
}

#[cfg(not(feature = "dbus"))]
impl Bar {
    #[expect(clippy::unused_self, reason = "the same call as with the feature")]
    fn send_menu(&self, _request: MenuRequest) {}
}

/// What the D-Bus thread is asked about the open menu.
#[cfg_attr(
    not(feature = "dbus"),
    allow(dead_code, reason = "without D-Bus no menu opens")
)]
enum MenuRequest {
    Open { item: String, path: String },
    Clicked { item: String, path: String, id: i32 },
    Close,
}

fn bar_at_top(handoff: &crate::BarHandoff) -> bool {
    handoff.bar.position == locus_config::BarPosition::Top
}

#[expect(clippy::cast_possible_truncation, reason = "surface coordinates")]
fn round(v: f32) -> i32 {
    v.round() as i32
}

impl PopupHandler for Bar {
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        popup: &Popup,
        _config: PopupConfigure,
    ) {
        let Some(session) = &mut self.menu else {
            return;
        };
        if let Some(level) = session
            .levels
            .iter_mut()
            .find(|level| level.popup.wl_surface() == popup.wl_surface())
        {
            level.configured = true;
            level.drawn = None;
        }
        if let Some(menu) = session.menu.clone() {
            self.paint_menu(&menu);
        }
    }

    /// The compositor dismissed the menu (an outside click).
    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        if self.menu_level(popup.wl_surface()).is_some() {
            self.close_menu();
        }
    }
}

/// The bar opens no windows; binding `xdg_wm_base` through SCTK asks for
/// a window handler all the same.
impl WindowHandler for Bar {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {}

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        _: WindowConfigure,
        _: u32,
    ) {
    }
}

/// User data of the bar's `wl_keyboard`: keys only matter to an open
/// menu.
#[derive(Debug)]
pub(super) struct KeyboardData;

impl smithay_client_toolkit::dispatch2::Dispatch2<wl_keyboard::WlKeyboard, Bar> for KeyboardData {
    fn event(
        &self,
        bar: &mut Bar,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &Connection,
        _: &QueueHandle<Bar>,
    ) {
        if let wl_keyboard::Event::Key {
            key,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            bar.menu_key(key);
        }
    }
}
