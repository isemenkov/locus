use locus_render::{ShellLevel, ShellSurfaceId};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::delegate_layer_shell;
use smithay::desktop::{LayerSurface, WindowSurfaceType, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    self, Layer, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;
use tracing::{debug, warn};

use crate::state::LocusState;

/// Kept in a layer surface's user data.
#[derive(Debug)]
struct ShellData {
    id: ShellSurfaceId,
    /// Whether the last commit had a buffer.
    buffered: std::cell::Cell<bool>,
}

impl WlrLayerShellHandler for LocusState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    /// Maps the surface on its output, else the focused output. With no
    /// output at all the surface is closed.
    fn new_layer_surface(
        &mut self,
        surface: wlr_layer::LayerSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let output = output
            .as_ref()
            .and_then(Output::from_resource)
            .or_else(|| self.focused_output().map(|entry| entry.output.clone()));
        let Some(output) = output else {
            debug!(namespace, "layer surface without an output; closed");
            surface.send_close();
            return;
        };
        let id = ShellSurfaceId(self.next_shell_surface);
        self.next_shell_surface += 1;
        let layer = LayerSurface::new(surface, namespace);
        layer.user_data().insert_if_missing(|| ShellData {
            id,
            buffered: std::cell::Cell::new(false),
        });
        if let Err(err) = layer_map_for_output(&output).map_layer(&layer) {
            warn!(%err, "layer surface not mapped");
        }
    }

    /// `get_popup` on a layer surface: the popup is placed inside the
    /// layer's output. It was tracked when its `xdg_popup` was created.
    fn new_popup(&mut self, _parent: wlr_layer::LayerSurface, popup: PopupSurface) {
        let positioner = popup.with_pending_state(|state| state.positioner);
        let geometry = self.popup_geometry(&popup, positioner);
        popup.with_pending_state(|state| state.geometry = geometry);
    }

    fn layer_destroyed(&mut self, surface: wlr_layer::LayerSurface) {
        self.unmapped_layers
            .retain(|(layer, _)| layer.layer_surface() != &surface);
        for index in 0..self.outputs.len() {
            let output = self.outputs[index].output.clone();
            let mut map = layer_map_for_output(&output);
            let found = map
                .layers()
                .find(|layer| layer.layer_surface() == &surface)
                .cloned();
            if let Some(layer) = found {
                map.unmap_layer(&layer);
                drop(map);
                Self::dismiss_popups(layer.wl_surface());
                self.layers_changed(index);
            }
        }
    }
}

delegate_layer_shell!(LocusState);

impl LocusState {
    /// A commit on a layer surface's root: the initial configure, the
    /// layer map arranged (configuring changed sizes), the usable area
    /// passed to `wm`, a frame. A null-buffer commit unmaps the surface
    /// until its next initial commit.
    pub(crate) fn layer_commit(&mut self, surface: &WlSurface) {
        let Some(index) = self
            .layer_output(surface)
            .or_else(|| self.remap_layer(surface))
        else {
            return;
        };
        let output = self.outputs[index].output.clone();
        let mut map = layer_map_for_output(&output);
        let Some(layer) = map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .cloned()
        else {
            return;
        };
        let buffered =
            with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false);
        let data = layer.user_data().get::<ShellData>();
        let was_buffered = data.is_some_and(|data| data.buffered.replace(buffered));
        let initial_sent = with_states(surface, |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .is_some_and(|data| data.lock().is_ok_and(|a| a.initial_configure_sent))
        });
        if was_buffered && !buffered {
            with_states(surface, |states| {
                if let Some(data) = states.data_map.get::<LayerSurfaceData>()
                    && let Ok(mut attributes) = data.lock()
                {
                    attributes.initial_configure_sent = false;
                }
            });
            map.unmap_layer(&layer);
            drop(map);
            Self::dismiss_popups(layer.wl_surface());
            self.unmapped_layers.push((layer, self.outputs[index].id));
            self.layers_changed(index);
            return;
        }
        map.arrange();
        if !initial_sent {
            layer.layer_surface().send_configure();
            self.scales_stale = true;
        }
        drop(map);
        self.layers_changed(index);
    }

    /// Maps a surface unmapped by a null-buffer commit again, on the same
    /// output if it is still there, else the focused one.
    fn remap_layer(&mut self, surface: &WlSurface) -> Option<usize> {
        let at = self
            .unmapped_layers
            .iter()
            .position(|(layer, _)| layer.wl_surface() == surface)?;
        let (layer, output) = self.unmapped_layers.remove(at);
        let index = self
            .outputs
            .iter()
            .position(|entry| entry.id == output)
            .or_else(|| {
                let focused = self.focused_output()?.id;
                self.outputs.iter().position(|entry| entry.id == focused)
            })?;
        if let Err(err) = layer_map_for_output(&self.outputs[index].output).map_layer(&layer) {
            warn!(%err, "layer surface not mapped");
            return None;
        }
        Some(index)
    }

    /// The output whose layer map holds `surface`.
    pub(crate) fn layer_output(&self, surface: &WlSurface) -> Option<usize> {
        self.outputs.iter().position(|entry| {
            layer_map_for_output(&entry.output)
                .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
                .is_some()
        })
    }

    /// Passes output `index`'s usable area to `wm` if the layer map
    /// changed it, and asks for a frame.
    pub(crate) fn layers_changed(&mut self, index: usize) {
        let entry = &self.outputs[index];
        let zone = layer_map_for_output(&entry.output).non_exclusive_zone();
        let area = crate::convert::from_rect(zone).translate(entry.rect.origin.to_vector());
        let id = entry.id;
        let bounds = Some(entry.rect);
        let scale = locus_core::Scale::new(entry.output.current_scale().fractional_scale());
        if area != entry.area {
            self.outputs[index].area = area;
            self.handle(locus_wm::Event::OutputChanged {
                id,
                area,
                bounds,
                scale,
            });
        }
        self.schedule_frame(id);
        self.refresh_focus();
    }

    /// Closes every layer surface of output `index`, before it goes away.
    pub(crate) fn close_layers(&mut self, index: usize) {
        let map = layer_map_for_output(&self.outputs[index].output);
        for layer in map.layers() {
            layer.layer_surface().send_close();
        }
    }
}

/// The plan's id of a mapped layer surface.
pub(crate) fn shell_id(layer: &LayerSurface) -> Option<ShellSurfaceId> {
    layer.user_data().get::<ShellData>().map(|data| data.id)
}

/// Whether the surface's last commit had a buffer.
pub(crate) fn buffered(layer: &LayerSurface) -> bool {
    layer
        .user_data()
        .get::<ShellData>()
        .is_some_and(|data| data.buffered.get())
}

pub(crate) fn level(layer: Layer) -> ShellLevel {
    match layer {
        Layer::Background => ShellLevel::Background,
        Layer::Bottom => ShellLevel::Bottom,
        Layer::Top => ShellLevel::Top,
        Layer::Overlay => ShellLevel::Overlay,
    }
}
