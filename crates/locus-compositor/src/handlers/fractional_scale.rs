//! `wp_fractional_scale_v1` and `wl_surface.preferred_buffer_scale`: every
//! surface of a window or layer surface is told the highest scale among
//! the outputs it is on (the buffer scale rounded up), whenever it enters
//! an output, an output's scale changes or it asks.

use smithay::delegate_fractional_scale;
use smithay::desktop::layer_map_for_output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Transform;
use smithay::wayland::compositor::{SurfaceData, send_surface_state};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};

use crate::state::LocusState;

impl FractionalScaleHandler for LocusState {
    fn new_fractional_scale(&mut self, _surface: WlSurface) {
        self.scales_stale = true;
    }
}

delegate_fractional_scale!(LocusState);

/// The scale a surface on outputs of `scales` renders at: the highest.
pub(crate) fn preferred(scales: impl IntoIterator<Item = f64>) -> Option<f64> {
    scales.into_iter().reduce(f64::max)
}

fn send(surface: &WlSurface, data: &SurfaceData, scale: f64) {
    with_fractional_scale(data, |fractional| fractional.set_preferred_scale(scale));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "output scales are small positive numbers"
    )]
    let integer = scale.ceil() as i32;
    send_surface_state(surface, data, integer, Transform::Normal);
}

impl LocusState {
    /// Tells every window and layer surface its preferred scale. A window
    /// on no output keeps what it was told last.
    pub(crate) fn send_scales(&self) {
        let scale_of = |id| {
            self.outputs
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.output.current_scale().fractional_scale())
        };
        for (_, entry) in self.windows.mapped() {
            if let Some(scale) = preferred(entry.outputs.iter().filter_map(|&id| scale_of(id))) {
                entry
                    .window
                    .with_surfaces(|surface, data| send(surface, data, scale));
            }
        }
        for entry in &self.outputs {
            let scale = entry.output.current_scale().fractional_scale();
            for layer in layer_map_for_output(&entry.output).layers() {
                layer.with_surfaces(|surface, data| send(surface, data, scale));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highest_scale_wins() {
        assert_eq!(preferred([1.0, 1.5]), Some(1.5));
        assert_eq!(preferred([2.0, 1.25]), Some(2.0));
        assert_eq!(preferred([]), None);
    }
}
