use std::collections::{HashMap, HashSet};

use locus_core::{Logical, OutputId, Size, WindowId};
use locus_wm::{Effect, SceneKind};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use tracing::{trace, warn};

use crate::state::LocusState;
use crate::{convert, spawn};

impl LocusState {
    /// Executes `effects` in order. Every window whose pending configure
    /// changed gets one `configure` at the end, however many effects
    /// touched it.
    pub(crate) fn apply(&mut self, effects: Vec<Effect>) {
        let mut touched: Vec<WindowId> = Vec::new();
        let mut animated: Vec<WindowId> = Vec::new();
        for effect in effects {
            match effect {
                Effect::Configure {
                    id,
                    size,
                    visible,
                    fullscreen,
                } => {
                    self.configure(id, size, visible, fullscreen);
                    touched.push(id);
                }
                Effect::SetKeyboardFocus(target) => {
                    let previous = std::mem::replace(&mut self.focus, target);
                    for (id, active) in [(previous, false), (target, true)] {
                        if let Some(id) = id {
                            self.set_activated(id, active);
                            touched.push(id);
                        }
                    }
                    self.refresh_focus();
                }
                Effect::StartAnimation(request) => {
                    trace!(window = %request.window, "animation started");
                    let config = self.wm.animation_config();
                    self.animations.animate(
                        request.window,
                        request.from,
                        request.to,
                        self.clock.now(),
                        &config,
                    );
                    animated.push(request.window);
                }
                Effect::RequestClose(id) => {
                    if let Some(toplevel) = self.windows.by_id(id).and_then(|e| e.toplevel()) {
                        toplevel.send_close();
                    }
                }
                Effect::Spawn(command) => self.spawn(&command),
                Effect::PresetGaveUp { preset, command } => warn!(
                    %preset,
                    program = command.program(),
                    "preset app showed no matching window in time; opening the next one"
                ),
                Effect::OutputPower { on } => self.set_power(on),
                Effect::ScaleOutput { id, change } => self.scale_changes.push((id, change)),
                Effect::SwitchKeyboardLayout { forward } => self.switch_keyboard_layout(forward),
                Effect::Lock => self.start_locker(),
                Effect::Broadcast(change) => {
                    #[cfg(feature = "test-support")]
                    self.broadcasts.push(change.clone());
                    self.ipc_broadcast(change);
                }
                Effect::Redraw(output) => self.schedule_frame(output),
                Effect::Exit => self.running = false,
            }
        }
        self.settle_ghosts(&animated);
        touched.sort_unstable();
        touched.dedup();
        for id in touched {
            let Some(toplevel) = self.windows.by_id(id).and_then(|e| e.toplevel()) else {
                continue;
            };
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            } else {
                toplevel.send_configure();
            }
        }
    }

    pub(crate) fn spawn(&mut self, command: &locus_core::Command) {
        let token = self.spawn_token();
        let session = spawn::Session {
            socket: self.socket.as_deref(),
            ipc: self.ipc.path(),
            display: self.x_display(),
            activation: Some(&token),
        };
        if let Some(child) = spawn::spawn(command, session) {
            self.children.push(child);
        }
    }

    /// A window leaving its output's scene keeps its animation only when
    /// the animation started as it left (`animated`); it is then a ghost,
    /// drawn until the animation ends. A mapped tile leaving without one
    /// means the output shows something else (workspace switch, window
    /// sent away): that output's ghosts go too, so the old view does not
    /// finish sliding over the new one. Other windows not in a scene lose
    /// their animation.
    fn settle_ghosts(&mut self, animated: &[WindowId]) {
        let shown: HashMap<WindowId, (OutputId, SceneKind)> = self
            .outputs
            .iter()
            .filter_map(|output| Some((output.id, self.wm.scene(output.id)?)))
            .flat_map(|(output, scene)| {
                scene
                    .items
                    .into_iter()
                    .map(move |item| (item.window, (output, item.kind)))
            })
            .collect();
        let mut cut: HashSet<OutputId> = HashSet::new();
        for (&window, &(output, kind)) in &self.shown {
            if shown.contains_key(&window) {
                continue;
            }
            if animated.contains(&window) {
                self.ghosts.insert(window, output);
            } else if matches!(kind, SceneKind::Tile | SceneKind::Fullscreen)
                && self.windows.by_id(window).is_some()
            {
                cut.insert(output);
            }
        }
        self.ghosts.retain(|window, output| {
            !shown.contains_key(window)
                && (!cut.contains(output) || animated.contains(window))
                && self.animations.get(window).is_some()
        });
        let stale: Vec<WindowId> = self
            .animations
            .keys()
            .filter(|window| !shown.contains_key(window) && !self.ghosts.contains_key(window))
            .copied()
            .collect();
        for window in stale {
            self.animations.remove(&window);
        }
        self.shown = shown;
    }

    /// `0×0` lets the client choose its size.
    fn configure(&mut self, id: WindowId, size: Size<Logical>, visible: bool, fullscreen: bool) {
        if let Some(entry) = self.windows.by_id_mut(id) {
            entry.visible = visible;
        }
        let active = visible || self.image_copy.captures_window(id);
        let Some(toplevel) = self.windows.by_id(id).and_then(|e| e.toplevel()) else {
            return;
        };
        let size = convert::size(size);
        toplevel.with_pending_state(|state| {
            state.size = (size.w > 0 || size.h > 0).then_some(size);
            if active {
                state.states.unset(xdg_toplevel::State::Suspended);
            } else {
                state.states.set(xdg_toplevel::State::Suspended);
            }
            if fullscreen {
                state.states.set(xdg_toplevel::State::Fullscreen);
            } else {
                state.states.unset(xdg_toplevel::State::Fullscreen);
            }
        });
    }

    /// A capture of window `id` began or ended: a hidden window is told
    /// `suspended` only while nothing captures it.
    pub(crate) fn update_suspended(&self, id: WindowId) {
        let Some(entry) = self.windows.by_id(id) else {
            return;
        };
        let Some(toplevel) = entry.toplevel() else {
            return;
        };
        let active = entry.visible || self.image_copy.captures_window(id);
        toplevel.with_pending_state(|state| {
            if active {
                state.states.unset(xdg_toplevel::State::Suspended);
            } else {
                state.states.set(xdg_toplevel::State::Suspended);
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn set_activated(&self, id: WindowId, active: bool) {
        let Some(toplevel) = self.windows.by_id(id).and_then(|e| e.toplevel()) else {
            return;
        };
        toplevel.with_pending_state(|state| {
            if active {
                state.states.set(xdg_toplevel::State::Activated);
            } else {
                state.states.unset(xdg_toplevel::State::Activated);
            }
        });
    }
}
