//! Pointer routing, independent of the backend: backends convert their
//! events to [`PointerInput`] and nothing else.
//!
//! The cursor lives in global logical coordinates. Relative motion moves it
//! within the union of the outputs: it crosses to another output only
//! where their edges touch, and slides along the edge of its own output
//! otherwise ([`clamp`]). Moving it redraws only the outputs it left and
//! entered. Hit order mirrors the
//! draw order top-down: `overlay` and `top` layer surfaces, then the scene
//! (scratchpad, dialogs, tiles clipped to the usable area), then `bottom`
//! and `background`. Smithay's default grab keeps the pointer focus on the
//! pressed surface while any button is down (the implicit grab).
//!
//! Click-to-focus: a press on a window that does not have the keyboard runs
//! `Action::FocusWindow` through `wm` like a key binding, then the press is
//! delivered at the pre-scroll position. A press on an `on_demand` layer
//! surface gives it the keyboard until a window is clicked (`focus.rs`).
//! Popups of a layer surface are hit before every surface of its level.
//!
//! Focus follows mouse (`input.focus_follows_mouse`): pointer input that
//! moves the cursor onto another window than the one under its previous
//! position focuses it through `wm`, as sway's `yes`. A window that comes
//! under a still cursor (map, scroll, animation) is not focused, nor is
//! anything while a grab is active or the session is locked. An
//! `on_demand` layer surface keeps the keyboard until a click.
//!
//! Wheel bindings: steps of a wheel (or tilt wheel) with the held
//! modifiers bound to an action run it once per 120 `v120` units, so
//! high-resolution wheels fire once per detent; those axes are not sent
//! to the client. Touchpad scrolling is never a binding. When the fingers
//! lift, the client gets `axis_stop` ([`stops`]).

use std::time::{Duration, Instant};

use locus_config::{Modifiers, Wheel};
use locus_core::{Action, Logical, OutputId, Point, Rect, Vector, WindowId};
use locus_wm::layout::border_content;
use locus_wm::{Event, SceneItem, SceneKind};
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputBackend, PointerAxisEvent};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{LayerSurface, WindowSurfaceType, layer_map_for_output};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, MotionEvent, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{self, SERIAL_COUNTER};
use smithay::wayland::compositor::{RectangleKind, get_parent};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::shell::wlr_layer::Layer as WlrLayer;

use tracing::trace;

use crate::convert;
use crate::handlers::activation::Press;
use crate::state::LocusState;

/// One pointer event from any backend.
#[cfg_attr(
    not(any(feature = "winit", feature = "udev", feature = "test-support")),
    allow(dead_code, reason = "headless alone has no input device")
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PointerInput {
    /// Absolute position on `output`, in its logical coordinates.
    #[cfg_attr(
        not(any(feature = "winit", feature = "test-support")),
        allow(dead_code, reason = "only winit reports motion per output")
    )]
    Motion {
        output: OutputId,
        position: Point<Logical>,
    },
    /// Relative motion in logical pixels; the unaccelerated deltas go to
    /// `zwp_relative_pointer_v1`.
    #[cfg_attr(
        not(any(feature = "udev", feature = "test-support")),
        allow(dead_code, reason = "only libinput reports relative motion")
    )]
    Relative {
        dx: f64,
        dy: f64,
        dx_unaccel: f64,
        dy_unaccel: f64,
    },
    /// Absolute position as fractions `0..=1` of the box around every
    /// output (tablets in absolute mode, virtual machines).
    #[cfg_attr(
        not(feature = "udev"),
        allow(dead_code, reason = "only libinput reports absolute motion")
    )]
    Normalized { x: f64, y: f64 },
    /// A Linux evdev button code (`BTN_LEFT` = `0x110`).
    Button { code: u32, pressed: bool },
    /// Scroll in logical pixels; `discrete` in wheel steps × 120; `stop`
    /// marks the axes (horizontal, vertical) whose scroll ended.
    Axis {
        source: AxisSource,
        dx: f64,
        dy: f64,
        discrete: Option<(i32, i32)>,
        stop: (bool, bool),
    },
}

/// Whether an event ends the scroll on an axis: libinput reports lifted
/// fingers as a last event with value 0. `amount` is `None` when the event
/// does not carry the axis.
#[cfg_attr(
    not(any(feature = "winit", feature = "udev", feature = "test-support")),
    allow(dead_code, reason = "headless alone has no input device")
)]
pub(crate) fn stops(source: AxisSource, amount: Option<f64>) -> bool {
    source == AxisSource::Finger && amount == Some(0.0)
}

/// A backend's scroll event: logical pixels, and wheel steps × 120 when
/// the device has steps.
#[cfg_attr(
    not(any(feature = "winit", feature = "udev")),
    allow(dead_code, reason = "headless alone has no input device")
)]
pub(crate) fn axis<B: InputBackend>(event: &impl PointerAxisEvent<B>) -> PointerInput {
    let steps = |axis| event.amount_v120(axis).map_or(0, convert::round);
    let amount = |axis| {
        event
            .amount(axis)
            .or_else(|| event.amount_v120(axis).map(|v| v / 120.0 * 15.0))
            .unwrap_or(0.0)
    };
    let discrete = (event.amount_v120(Axis::Horizontal).is_some()
        || event.amount_v120(Axis::Vertical).is_some())
    .then(|| (steps(Axis::Horizontal), steps(Axis::Vertical)));
    let source = event.source();
    let stop = |axis| stops(source, event.amount(axis));
    PointerInput::Axis {
        source,
        dx: amount(Axis::Horizontal),
        dy: amount(Axis::Vertical),
        discrete,
        stop: (stop(Axis::Horizontal), stop(Axis::Vertical)),
    }
}

/// Whether the cursor is drawn: since when no pointer input came, or
/// hidden after idling (not drawn, no pointer focus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CursorIdle {
    Since(Instant),
    Hidden,
}

/// `v120` wheel units towards the next bound step, per axis, for the
/// modifiers they were collected under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WheelSteps {
    mods: Modifiers,
    horizontal: i32,
    vertical: i32,
}

impl WheelSteps {
    /// Adds `v120` units on one axis and returns how many whole steps they
    /// complete. A change of modifiers or direction starts over.
    pub(crate) fn add(&mut self, mods: Modifiers, axis: Axis, v120: i32) -> u32 {
        if mods != self.mods {
            *self = Self {
                mods,
                ..Self::default()
            };
        }
        let acc = match axis {
            Axis::Horizontal => &mut self.horizontal,
            Axis::Vertical => &mut self.vertical,
        };
        if acc.signum() == -v120.signum() {
            *acc = 0;
        }
        *acc = acc.saturating_add(v120);
        let steps = acc.unsigned_abs() / 120;
        *acc %= 120;
        steps
    }

    pub(crate) fn clear(&mut self, axis: Axis) {
        match axis {
            Axis::Horizontal => self.horizontal = 0,
            Axis::Vertical => self.vertical = 0,
        }
    }
}

/// The wheel direction of `v120` units on `axis`; positive is down or
/// right, as libinput reports it after `natural_scroll`.
fn wheel(axis: Axis, v120: i32) -> Wheel {
    match (axis, v120 > 0) {
        (Axis::Vertical, true) => Wheel::Down,
        (Axis::Vertical, false) => Wheel::Up,
        (Axis::Horizontal, true) => Wheel::Right,
        (Axis::Horizontal, false) => Wheel::Left,
    }
}

/// What is under the cursor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hit {
    pub(crate) surface: WlSurface,
    /// The surface's origin in global logical coordinates.
    pub(crate) origin: utils::Point<f64, utils::Logical>,
    pub(crate) window: Option<WindowId>,
    /// The layer surface hit, or whose popup was hit.
    pub(crate) layer: Option<LayerSurface>,
}

#[cfg_attr(
    not(any(feature = "winit", feature = "udev", feature = "test-support")),
    allow(dead_code, reason = "headless alone has no input device")
)]
impl LocusState {
    pub(crate) fn pointer_input(&mut self, input: PointerInput, time: u32) {
        self.input_activity();
        let hidden = self.pointer_idle == CursorIdle::Hidden;
        self.pointer_idle = CursorIdle::Since(self.clock.now());
        if hidden {
            self.schedule_cursor_frame();
            self.pointer_motion(time);
        }
        match input {
            PointerInput::Motion { output, position } => {
                let Some(entry) = self.outputs.iter().find(|entry| entry.id == output) else {
                    return;
                };
                let to = entry.rect.origin + position.to_vector();
                self.constrained_motion(to, time);
            }
            PointerInput::Relative {
                dx,
                dy,
                dx_unaccel,
                dy_unaccel,
            } => {
                let Some(from) = self.cursor.or_else(|| self.home()) else {
                    return;
                };
                let rects = self.output_rects();
                let to = clamp(&rects, from, from + Vector::new(dx, dy));
                self.constrained_motion(to, time);
                self.relative_motion((dx, dy), (dx_unaccel, dy_unaccel));
            }
            PointerInput::Normalized { x, y } => {
                let rects = self.output_rects();
                let Some(bounds) = rects.iter().copied().reduce(|a, b| a.union(&b)) else {
                    return;
                };
                let to = bounds.origin + Vector::new(x * bounds.width(), y * bounds.height());
                let from = self.cursor.unwrap_or(to);
                self.constrained_motion(clamp(&rects, from, to), time);
            }
            PointerInput::Button { code, pressed } => self.pointer_button(code, pressed, time),
            PointerInput::Axis {
                source,
                dx,
                dy,
                discrete,
                stop,
            } => self.pointer_axis(source, (dx, dy), discrete, stop, time),
        }
    }

    /// Runs the wheel bindings the steps match and sends the rest of the
    /// scroll to the client.
    fn pointer_axis(
        &mut self,
        source: AxisSource,
        (dx, dy): (f64, f64),
        discrete: Option<(i32, i32)>,
        stop: (bool, bool),
        time: u32,
    ) {
        let wheel_source = matches!(source, AxisSource::Wheel | AxisSource::WheelTilt);
        let mods = crate::input::modifiers(&self.keyboard.modifier_state());
        let mut frame = AxisFrame::new(time).source(source);
        let mut sent = false;
        let mut actions = Vec::new();
        for (axis, value, steps, stopped) in [
            (Axis::Horizontal, dx, discrete.map(|d| d.0), stop.0),
            (Axis::Vertical, dy, discrete.map(|d| d.1), stop.1),
        ] {
            let steps = steps.filter(|&s| s != 0);
            if let Some(v120) = steps.filter(|_| wheel_source && !self.locked())
                && let Some(action) = self.shell.keymap.lookup_wheel(mods, wheel(axis, v120))
            {
                let action = action.clone();
                for _ in 0..self.wheel_steps.add(mods, axis, v120) {
                    actions.push(action.clone());
                }
                continue;
            }
            self.wheel_steps.clear(axis);
            if value != 0.0 {
                frame = frame.value(axis, value);
                sent = true;
            }
            if let Some(steps) = steps {
                frame = frame.v120(axis, steps);
                sent = true;
            }
            if stopped {
                frame = frame.stop(axis);
                sent = true;
            }
        }
        if sent {
            let pointer = self.pointer.clone();
            pointer.axis(self, frame);
            pointer.frame(self);
        }
        for action in actions {
            trace!(?action, "wheel binding");
            self.handle(Event::Action(action));
        }
    }

    /// Moves the cursor towards `to` as the active constraint allows: not
    /// at all while locked (no motion is sent), kept inside the region
    /// while confined.
    fn constrained_motion(&mut self, to: Point<Logical>, time: u32) {
        let follow = self.shell.input.focus_follows_mouse;
        let before = follow.then(|| self.hovered_window());
        let to = match self.active_constraint() {
            Some(Constraint::Locked) => return,
            Some(Constraint::Confined(rects)) => {
                let from = self.cursor.unwrap_or(to);
                if rects.iter().any(|r| r.contains(from)) {
                    clamp(&rects, from, to)
                } else {
                    to
                }
            }
            None => to,
        };
        self.move_cursor(to);
        self.pointer_motion(time);
        if let Some(before) = before {
            self.follow_mouse(before);
        }
    }

    fn hovered_window(&self) -> Option<WindowId> {
        self.cursor
            .and_then(|c| self.hit(c))
            .and_then(|hit| hit.window)
    }

    /// Focuses the window the cursor moved onto, when it is not the one
    /// under the cursor's previous position.
    fn follow_mouse(&mut self, before: Option<WindowId>) {
        if self.locked() || self.pointer.is_grabbed() {
            return;
        }
        let Some(window) = self.hovered_window() else {
            return;
        };
        if before != Some(window) && self.focus != Some(window) {
            self.handle(Event::Action(Action::FocusWindow(window)));
        }
    }

    /// `zwp_relative_pointer_v1` motion to the pointer focus, with and
    /// without acceleration; sent whatever the constraint.
    fn relative_motion(&mut self, delta: (f64, f64), unaccel: (f64, f64)) {
        let focus = self.pointer_focus();
        let utime = u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX);
        let pointer = self.pointer.clone();
        pointer.relative_motion(
            self,
            focus,
            &RelativeMotionEvent {
                delta: delta.into(),
                delta_unaccel: unaccel.into(),
                utime,
            },
        );
        pointer.frame(self);
    }

    /// The surface with pointer focus and its global origin.
    fn pointer_focus(&self) -> Option<(WlSurface, utils::Point<f64, utils::Logical>)> {
        let surface = self.pointer.current_focus()?;
        let hit = self.cursor.and_then(|c| self.hit(c))?;
        (hit.surface == surface).then_some((hit.surface, hit.origin))
    }

    /// The pointer focus's constraint while it is active, with a confined
    /// region in global coordinates.
    fn active_constraint(&self) -> Option<Constraint> {
        let (surface, origin) = self.pointer_focus()?;
        let size = with_renderer_surface_state(&surface, |state| state.surface_size())
            .flatten()
            .unwrap_or_default();
        with_pointer_constraint(&surface, &self.pointer, |constraint| {
            let constraint = constraint.filter(|c| c.is_active())?;
            Some(match &*constraint {
                PointerConstraint::Locked(_) => Constraint::Locked,
                PointerConstraint::Confined(confined) => {
                    let surface_rect = Rect::new(
                        Point::new(origin.x, origin.y),
                        locus_core::Size::new(f64::from(size.w), f64::from(size.h)),
                    );
                    let region = confined.region().map(|region| {
                        region
                            .rects
                            .iter()
                            .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
                            .map(|(_, rect)| {
                                convert::from_rect(*rect).translate(surface_rect.origin.to_vector())
                            })
                            .collect::<Vec<_>>()
                    });
                    Constraint::Confined(confine_rects(surface_rect, region.as_deref()))
                }
            })
        })
    }

    /// Activates the pointer focus's constraint once its surface also has
    /// the keyboard; deactivates constraints whose surface lost either.
    pub(crate) fn update_constraint(&mut self) {
        let focus = self.pointer.current_focus();
        if let Some(previous) = self.constrained.take()
            && Some(&previous) != focus.as_ref()
        {
            with_pointer_constraint(&previous, &self.pointer, |constraint| {
                if let Some(constraint) = constraint.filter(|c| c.is_active()) {
                    constraint.deactivate();
                }
            });
        }
        let Some(surface) = focus else {
            return;
        };
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        let keyboard = self.keyboard.current_focus().is_some_and(|k| k == root);
        let cursor = self.cursor;
        let origin = self.pointer_focus().map(|(_, origin)| origin);
        with_pointer_constraint(&surface, &self.pointer, |constraint| {
            let Some(constraint) = constraint else {
                return;
            };
            if !keyboard {
                if constraint.is_active() {
                    constraint.deactivate();
                }
                return;
            }
            let inside = match (constraint.region(), cursor, origin) {
                (Some(region), Some(cursor), Some(origin)) => {
                    let local = (cursor.x - origin.x, cursor.y - origin.y);
                    region.contains((convert::round(local.0), convert::round(local.1)))
                }
                _ => true,
            };
            if inside && !constraint.is_active() {
                constraint.activate();
            }
        });
        self.constrained = Some(surface);
    }

    fn output_rects(&self) -> Vec<Rect<Logical>> {
        self.outputs.iter().map(|entry| entry.rect).collect()
    }

    /// The centre of the focused output, else of the first: where the
    /// cursor starts and where it goes when its output is unplugged.
    pub(crate) fn home(&self) -> Option<Point<Logical>> {
        let entry = self.focused_output().or_else(|| self.outputs.first())?;
        Some(entry.rect.center())
    }

    /// Puts the cursor at `to` and redraws the outputs it was and is on.
    pub(crate) fn move_cursor(&mut self, to: Point<Logical>) {
        let from = self.cursor.replace(to);
        if from == Some(to) {
            return;
        }
        let ids: Vec<_> = self
            .outputs
            .iter()
            .filter(|entry| {
                entry.rect.contains(to) || from.is_some_and(|from| entry.rect.contains(from))
            })
            .map(|entry| entry.id)
            .collect();
        for id in ids {
            self.schedule_frame(id);
        }
    }

    /// A new cursor image redraws the output under the cursor.
    pub(crate) fn set_cursor_status(&mut self, status: CursorImageStatus) {
        if self.cursor_status == status {
            return;
        }
        self.cursor_status = status;
        self.schedule_cursor_frame();
    }

    /// Redraws the output under the cursor.
    pub(crate) fn schedule_cursor_frame(&mut self) {
        let Some(cursor) = self.cursor else {
            return;
        };
        if let Some(id) = self
            .outputs
            .iter()
            .find(|entry| entry.rect.contains(cursor))
            .map(|entry| entry.id)
        {
            self.schedule_frame(id);
        }
    }

    /// Sends motion to whatever is under the cursor (the grab decides
    /// while a button is down).
    pub(crate) fn pointer_motion(&mut self, time: u32) {
        let Some(cursor) = self.cursor else {
            return;
        };
        let hit = self.hit(cursor);
        if hit.is_none() && !self.pointer.is_grabbed() {
            self.set_cursor_status(CursorImageStatus::Named(CursorIcon::Default));
        }
        let location = (cursor.x, cursor.y).into();
        let pointer = self.pointer.clone();
        pointer.motion(
            self,
            hit.map(|hit| (hit.surface, hit.origin)),
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        self.update_constraint();
    }

    fn pointer_button(&mut self, code: u32, pressed: bool, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        if pressed {
            let hit = self.cursor.and_then(|c| self.hit(c));
            let client = hit
                .as_ref()
                .and_then(|hit| self.display.get_client(hit.surface.id()).ok())
                .map(|client| client.id());
            self.press = Some(Press { serial, client });
            self.click(hit);
        }
        let pointer = self.pointer.clone();
        pointer.button(
            self,
            &ButtonEvent {
                serial,
                time,
                button: code,
                state: if pressed {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
            },
        );
        pointer.frame(self);
        self.update_constraint();
        if self.popup_grab.is_some() {
            self.refresh_focus();
        }
        if !pressed && !self.pointer.is_grabbed() {
            self.pointer_refresh(time);
        }
    }

    /// Focus follows a press: a window not focused is focused through
    /// `wm`, an `on_demand` layer surface takes the keyboard. Inside a
    /// grab other than a popup's the press changes nothing.
    fn click(&mut self, hit: Option<Hit>) {
        if self.locked() {
            let output = self
                .cursor
                .and_then(|c| self.outputs.iter().find(|e| e.rect.contains(c)))
                .map(|e| e.id);
            if let Some(output) = output {
                self.lock_clicked(output);
            }
            return;
        }
        if self.pointer.is_grabbed() && self.popup_grab.is_none() {
            return;
        }
        match hit {
            Some(Hit {
                window: Some(window),
                ..
            }) => {
                self.window_clicked();
                if self.focus != Some(window) {
                    self.handle(Event::Action(Action::FocusWindow(window)));
                }
            }
            Some(Hit {
                layer: Some(layer), ..
            }) => self.layer_clicked(&layer),
            _ => {}
        }
    }

    /// Moves the pointer focus when the surface under a still cursor
    /// changed: something mapped, unmapped or moved, or a grab ended.
    /// A hidden cursor keeps no focus until the next pointer input.
    pub(crate) fn pointer_refresh(&mut self, time: u32) {
        let Some(cursor) = self.cursor else {
            return;
        };
        if self.pointer.is_grabbed() || self.pointer_idle == CursorIdle::Hidden {
            return;
        }
        let hit = self.hit(cursor).map(|hit| hit.surface);
        if hit != self.pointer.current_focus() {
            self.pointer_motion(time);
        }
    }

    /// Hides the cursor once `input.cursor.hide_after_ms` passed without
    /// pointer input and no grab is active: not drawn, and the pointer
    /// focus left so hover effects end. Returns how long until the next
    /// check is useful, `None` when none is (off, hidden, no cursor yet).
    pub(crate) fn hide_check(&mut self, time: u32) -> Option<Duration> {
        let timeout = Duration::from_millis(u64::from(self.shell.input.cursor.hide_after_ms));
        let CursorIdle::Since(seen) = self.pointer_idle else {
            return None;
        };
        if timeout.is_zero() || self.cursor.is_none() {
            return None;
        }
        if self.pointer.is_grabbed() {
            return Some(timeout);
        }
        let idle = self.clock.now().saturating_duration_since(seen);
        let remaining = timeout.saturating_sub(idle);
        if !remaining.is_zero() {
            return Some(remaining);
        }
        self.pointer_idle = CursorIdle::Hidden;
        self.schedule_cursor_frame();
        let location = self.cursor.map_or_default(|c| (c.x, c.y).into());
        let pointer = self.pointer.clone();
        pointer.motion(
            self,
            None,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        self.update_constraint();
        None
    }

    /// Where the frame draws `item`'s content: mid-animation that is not
    /// the scene's rect yet.
    fn drawn_content(&self, item: &SceneItem, now: Instant) -> Rect<Logical> {
        let border = self.shell.appearance.border.width;
        self.animations
            .get(&item.window)
            .filter(|a| a.to() == item.frame)
            .map_or(item.content, |a| border_content(a.current(now), border))
    }

    /// The window under the cursor and where in its content the cursor is.
    pub(crate) fn cursor_window(&self) -> Option<(WindowId, Point<Logical>)> {
        if self.locked() || self.pointer_idle == CursorIdle::Hidden {
            return None;
        }
        let cursor = self.cursor?;
        let window = self.hit(cursor)?.window?;
        let entry = self.outputs.iter().find(|e| e.rect.contains(cursor))?;
        let scene = self.wm.scene(entry.id)?;
        let content = self.drawn_content(scene.item(window)?, self.clock.now());
        Some((window, cursor - content.origin.to_vector()))
    }

    /// The topmost surface accepting input at `point`.
    pub(crate) fn hit(&self, point: Point<Logical>) -> Option<Hit> {
        let entry = self.outputs.iter().find(|e| e.rect.contains(point))?;
        if self.locked() {
            return Some(Hit {
                surface: self.lock_surface(entry.id)?,
                origin: (entry.rect.origin.x, entry.rect.origin.y).into(),
                window: None,
                layer: None,
            });
        }
        let output = &entry.output;
        let global = utils::Point::<f64, utils::Logical>::from((point.x, point.y));
        let local = global - utils::Point::from((entry.rect.origin.x, entry.rect.origin.y));
        let layers = |levels: &[WlrLayer]| -> Option<Hit> {
            let map = layer_map_for_output(output);
            for &level in levels {
                for types in [
                    WindowSurfaceType::POPUP,
                    WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE,
                ] {
                    for layer in map.layers_on(level).rev() {
                        let Some(geometry) = map.layer_geometry(layer) else {
                            continue;
                        };
                        let at = local - geometry.loc.to_f64();
                        if let Some((surface, loc)) = layer.surface_under(at, types) {
                            let origin = global - at + loc.to_f64();
                            return Some(Hit {
                                surface,
                                origin,
                                window: None,
                                layer: Some(layer.clone()),
                            });
                        }
                    }
                }
            }
            None
        };
        if let Some(hit) = layers(&[WlrLayer::Overlay]) {
            return Some(hit);
        }
        let scene = self.wm.scene(entry.id);
        let items = scene.as_ref().map_or(&[][..], |scene| &scene.items[..]);
        let above_top = items
            .iter()
            .position(|item| item.kind == SceneKind::Fullscreen)
            .unwrap_or(items.len());
        let windows = |items: &[SceneItem]| -> Option<Hit> {
            let scene = scene.as_ref()?;
            let now = self.clock.now();
            for item in items.iter().rev() {
                let Some(window) = self.windows.by_id(item.window) else {
                    continue;
                };
                if !window.has_buffer {
                    continue;
                }
                let content = self.drawn_content(item, now);
                let geometry = window.window.geometry().loc.to_f64();
                let origin =
                    utils::Point::<f64, utils::Logical>::from((content.origin.x, content.origin.y))
                        - geometry;
                let at = global - origin;
                let mut types = WindowSurfaceType::POPUP;
                let shown = if item.kind == SceneKind::Fullscreen {
                    item.frame
                } else {
                    scene.area
                };
                if let Some(visible) = content.intersection(&shown)
                    && visible.contains(point)
                {
                    types |= WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
                }
                if let Some((surface, loc)) = window.window.surface_under(at, types) {
                    return Some(Hit {
                        surface,
                        origin: origin + loc.to_f64(),
                        window: Some(item.window),
                        layer: None,
                    });
                }
            }
            None
        };
        if let Some(hit) = windows(&items[above_top..]) {
            return Some(hit);
        }
        if let Some(hit) = layers(&[WlrLayer::Top]) {
            return Some(hit);
        }
        if let Some(hit) = windows(&items[..above_top]) {
            return Some(hit);
        }
        layers(&[WlrLayer::Bottom, WlrLayer::Background])
    }
}

/// What the pointer focus's active constraint does to motion.
enum Constraint {
    Locked,
    /// Global rects the cursor stays in.
    Confined(Vec<Rect<Logical>>),
}

/// Where a confined cursor may go: the region's rects cut to the surface,
/// or the whole surface when there is no region (or nothing is left).
pub(crate) fn confine_rects(
    surface: Rect<Logical>,
    region: Option<&[Rect<Logical>]>,
) -> Vec<Rect<Logical>> {
    let rects: Vec<Rect<Logical>> = region
        .unwrap_or_default()
        .iter()
        .filter_map(|rect| rect.intersection(&surface))
        .collect();
    if rects.is_empty() {
        vec![surface]
    } else {
        rects
    }
}

/// Where relative motion from `from` towards `to` ends: `to` when it lies
/// on some output; otherwise `to` clamped into the output holding `from`
/// (or, when none does, the output nearest `to`), so the cursor slides
/// along that output's edge. `to` unchanged when there are no outputs.
pub(crate) fn clamp(
    outputs: &[Rect<Logical>],
    from: Point<Logical>,
    to: Point<Logical>,
) -> Point<Logical> {
    if outputs.iter().any(|rect| rect.contains(to)) {
        return to;
    }
    let home = outputs.iter().find(|rect| rect.contains(from)).or_else(|| {
        outputs
            .iter()
            .min_by(|a, b| distance(a, to).total_cmp(&distance(b, to)))
    });
    let Some(home) = home else {
        return to;
    };
    Point::new(
        to.x.clamp(home.min_x(), last(home.min_x(), home.max_x())),
        to.y.clamp(home.min_y(), last(home.min_y(), home.max_y())),
    )
}

/// The largest coordinate still inside a half-open `min..max`.
fn last(min: f64, max: f64) -> f64 {
    max.next_down().max(min)
}

fn distance(rect: &Rect<Logical>, point: Point<Logical>) -> f64 {
    let dx = (rect.min_x() - point.x)
        .max(point.x - rect.max_x())
        .max(0.0);
    let dy = (rect.min_y() - point.y)
        .max(point.y - rect.max_y())
        .max(0.0);
    dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use locus_core::Size;
    use proptest::prelude::*;

    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
        Rect::new(Point::new(x, y), Size::new(w, h))
    }

    fn p(x: f64, y: f64) -> Point<Logical> {
        Point::new(x, y)
    }

    #[test]
    fn clamp_table() {
        let left = rect(0.0, 0.0, 1920.0, 1080.0);
        let right = rect(1920.0, 0.0, 1280.0, 720.0);
        let outputs = [left, right];
        let edge = 1920.0_f64.next_down();
        let cases = [
            ("inside", p(10.0, 10.0), p(20.0, 30.0), p(20.0, 30.0)),
            (
                "across a shared edge",
                p(1910.0, 500.0),
                p(1930.0, 510.0),
                p(1930.0, 510.0),
            ),
            (
                "back across",
                p(1925.0, 10.0),
                p(1915.0, 10.0),
                p(1915.0, 10.0),
            ),
            (
                "into the gap: slides down the edge",
                p(1910.0, 900.0),
                p(1930.0, 950.0),
                p(edge, 950.0),
            ),
            (
                "past the outer edge",
                p(5.0, 5.0),
                p(-40.0, -3.0),
                p(0.0, 0.0),
            ),
            (
                "past the bottom",
                p(100.0, 1070.0),
                p(110.0, 1200.0),
                p(110.0, 1080.0_f64.next_down()),
            ),
            (
                "diagonal corner",
                p(3190.0, 710.0),
                p(3300.0, 800.0),
                p(3200.0_f64.next_down(), 720.0_f64.next_down()),
            ),
        ];
        for (case, from, to, expected) in cases {
            assert_eq!(clamp(&outputs, from, to), expected, "{case}");
        }
    }

    #[test]
    fn confine_region_is_cut_to_the_surface() {
        let surface = rect(100.0, 100.0, 400.0, 300.0);
        assert_eq!(confine_rects(surface, None), [surface], "no region");
        assert_eq!(confine_rects(surface, Some(&[])), [surface], "empty region");
        assert_eq!(
            confine_rects(surface, Some(&[rect(50.0, 150.0, 100.0, 100.0)])),
            [rect(100.0, 150.0, 50.0, 100.0)]
        );
        assert_eq!(
            confine_rects(surface, Some(&[rect(900.0, 900.0, 10.0, 10.0)])),
            [surface],
            "a region outside the surface leaves the surface"
        );
        let region = [rect(150.0, 150.0, 100.0, 100.0)];
        let rects = confine_rects(surface, Some(&region));
        let from = p(200.0, 200.0);
        assert_eq!(
            clamp(&rects, from, p(400.0, 180.0)),
            p(250.0_f64.next_down(), 180.0),
            "motion out of the region slides along its edge"
        );
    }

    #[test]
    fn clamp_from_nowhere_lands_on_the_nearest_output() {
        let outputs = [rect(0.0, 0.0, 100.0, 100.0), rect(500.0, 0.0, 100.0, 100.0)];
        assert_eq!(
            clamp(&outputs, p(-1.0, -1.0), p(450.0, 50.0)),
            p(500.0, 50.0)
        );
        assert_eq!(clamp(&[], p(1.0, 1.0), p(9.0, 9.0)), p(9.0, 9.0));
    }

    fn rects() -> impl Strategy<Value = Vec<Rect<Logical>>> {
        prop::collection::vec(
            (-4000i32..4000, -4000i32..4000, 1i32..4000, 1i32..4000).prop_map(|(x, y, w, h)| {
                rect(f64::from(x), f64::from(y), f64::from(w), f64::from(h))
            }),
            1..5,
        )
    }

    proptest! {
        #[test]
        fn clamp_always_lands_on_an_output(
            outputs in rects(),
            from in (-9000.0f64..9000.0, -9000.0f64..9000.0),
            to in (-9000.0f64..9000.0, -9000.0f64..9000.0),
        ) {
            let result = clamp(&outputs, p(from.0, from.1), p(to.0, to.1));
            prop_assert!(outputs.iter().any(|r| r.contains(result)), "{result:?}");
        }
    }
}
