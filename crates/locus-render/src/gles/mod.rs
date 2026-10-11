//! The GLES half: Smithay render elements for [`Layer`](crate::Layer)s.
//!
//! [`RenderCache`] compiles both shaders once and keeps one element (id and
//! commit counter) per border and per solid across frames, rebuilt only
//! when its size, radius, width or colour changes, so Smithay's
//! `OutputDamageTracker` redraws only what changed or moved. Surfaces stay
//! Smithay's own elements, wrapped in [`RoundedClip`] when their corners
//! are rounded; a clip keeps its id while it stays put on its surface.
//! Everything is placed in physical pixels, each edge rounded once by
//! [`physical`], so borders, clips and solids meet without seams.
//!
//! The elements draw on any [`GlesBacked`] renderer: `GlesRenderer` (the
//! winit backend) and, with feature `multi`, the GBM/GLES
//! `MultiRenderer` of the udev backend. Shaders belong to one GLES
//! context: build the [`RenderCache`] on the renderer that draws.

mod border;
mod clip;
mod solid;

use locus_config::Color;
use locus_core::{Logical, Rect, WindowId};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, UniformName, UniformType,
};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{ImportAll, Renderer};
use smithay::utils::{Physical, Point, Rectangle, Size};

pub use border::Border;
pub use clip::RoundedClip;

use crate::shaders;
use crate::{Cache, RenderError};

/// A renderer whose frames are GLES frames, so the custom shaders can
/// draw through it.
pub trait GlesBacked: Renderer {
    fn gles_frame<'a, 'frame, 'buffer>(
        frame: &'a mut Self::Frame<'frame, 'buffer>,
    ) -> &'a mut GlesFrame<'frame, 'buffer>
    where
        'buffer: 'frame,
        Self: 'frame;

    fn gles_error(err: GlesError) -> Self::Error;
}

impl GlesBacked for GlesRenderer {
    fn gles_frame<'a, 'frame, 'buffer>(
        frame: &'a mut GlesFrame<'frame, 'buffer>,
    ) -> &'a mut GlesFrame<'frame, 'buffer>
    where
        'buffer: 'frame,
        Self: 'frame,
    {
        frame
    }

    fn gles_error(err: GlesError) -> GlesError {
        err
    }
}

/// The renderer of the udev backend: GLES on GBM devices, rendering on
/// one GPU and copying to another when an output is not on it.
#[cfg(feature = "multi")]
pub type GbmMultiRenderer<'render, 'target> =
    smithay::backend::renderer::multigpu::MultiRenderer<'render, 'target, GbmBackend, GbmBackend>;

#[cfg(feature = "multi")]
pub type GbmBackend = smithay::backend::renderer::multigpu::gbm::GbmGlesBackend<
    GlesRenderer,
    smithay::backend::drm::DrmDeviceFd,
>;

#[cfg(feature = "multi")]
impl GlesBacked for GbmMultiRenderer<'_, '_> {
    fn gles_frame<'a, 'frame, 'buffer>(
        frame: &'a mut Self::Frame<'frame, 'buffer>,
    ) -> &'a mut GlesFrame<'frame, 'buffer>
    where
        'buffer: 'frame,
        Self: 'frame,
    {
        frame.as_mut()
    }

    fn gles_error(err: GlesError) -> Self::Error {
        smithay::backend::renderer::multigpu::Error::Render(err)
    }
}

/// What a solid is cached by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SolidKey {
    Window(WindowId),
    Scrim,
}

/// Compiled shaders and the elements that persist across frames.
#[derive(Debug)]
pub struct RenderCache {
    border_program: GlesPixelProgram,
    clip_program: GlesTexProgram,
    borders: Cache<WindowId, border::Params, Border>,
    solids: Cache<SolidKey, solid::Params, (Id, CommitCounter)>,
    clips: Cache<Id, clip::Params, Id>,
}

impl RenderCache {
    /// Compiles both shaders.
    ///
    /// # Errors
    ///
    /// [`RenderError::Shader`] naming the file that failed.
    pub fn new(renderer: &mut GlesRenderer) -> Result<Self, RenderError> {
        let uniform = |name: &'static str, type_| UniformName::new(name, type_);
        let border_program = renderer
            .compile_custom_pixel_shader(
                shaders::BORDER,
                &[
                    uniform("color", UniformType::_4f),
                    uniform("radius_outer", UniformType::_1f),
                    uniform("radius_inner", UniformType::_1f),
                    uniform("width", UniformType::_1f),
                ],
            )
            .map_err(|err| RenderError::Shader {
                file: shaders::BORDER_FILE,
                log: err.to_string(),
            })?;
        let clip_program = renderer
            .compile_custom_texture_shader(
                shaders::ROUNDED_CLIP,
                &[
                    uniform("geo_size", UniformType::_2f),
                    uniform("input_to_geo", UniformType::_4f),
                    uniform("radius", UniformType::_1f),
                ],
            )
            .map_err(|err| RenderError::Shader {
                file: shaders::ROUNDED_CLIP_FILE,
                log: err.to_string(),
            })?;
        Ok(Self {
            border_program,
            clip_program,
            borders: Cache::new(),
            solids: Cache::new(),
            clips: Cache::new(),
        })
    }

    /// The same shaders with no elements yet. Each output keeps its own
    /// cache, so sweeping after its frame drops only its own elements.
    #[must_use]
    pub fn fresh(&self) -> Self {
        Self {
            border_program: self.border_program.clone(),
            clip_program: self.clip_program.clone(),
            borders: Cache::new(),
            solids: Cache::new(),
            clips: Cache::new(),
        }
    }

    /// The border of `window`; `frame` is relative to the output.
    pub fn border(
        &mut self,
        window: WindowId,
        frame: Rect<Logical>,
        width: f64,
        radius: f64,
        color: Color,
        scale: f64,
    ) -> Border {
        border::element(
            &mut self.borders,
            &self.border_program,
            window,
            border::Params::new(physical(frame, scale), width, radius, color, scale),
        )
    }

    /// A solid rect; `rect` is relative to the output.
    pub fn solid(
        &mut self,
        key: SolidKey,
        rect: Rect<Logical>,
        color: Color,
        scale: f64,
    ) -> SolidColorRenderElement {
        solid::element(&mut self.solids, key, physical(rect, scale), color)
    }

    /// `inner` clipped to `content` (relative to the output) with corners
    /// of `radius` logical pixels.
    pub fn clip<R: GlesBacked + ImportAll>(
        &mut self,
        inner: WaylandSurfaceRenderElement<R>,
        content: Rect<Logical>,
        radius: f64,
        scale: f64,
    ) -> RoundedClip<R> {
        RoundedClip::new(
            &mut self.clips,
            inner,
            self.clip_program.clone(),
            physical(content, scale),
            radius * scale,
            scale,
        )
    }

    /// Drops the elements of windows not drawn since the previous sweep.
    /// Call once per frame.
    pub fn sweep(&mut self) {
        self.borders.sweep();
        self.solids.sweep();
        self.clips.sweep();
    }
}

/// `rect` in physical pixels, each edge rounded on its own so neighbours
/// stay adjacent.
#[must_use]
pub fn physical(rect: Rect<Logical>, scale: f64) -> Rectangle<i32, Physical> {
    let x0 = round(rect.min_x() * scale);
    let y0 = round(rect.min_y() * scale);
    let x1 = round(rect.max_x() * scale);
    let y1 = round(rect.max_y() * scale);
    Rectangle::new(
        Point::from((x0, y0)),
        Size::from(((x1 - x0).max(0), (y1 - y0).max(0))),
    )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "output geometry is finite and far inside i32"
)]
fn round(v: f64) -> i32 {
    v.round() as i32
}

/// Straight-alpha `color` as premultiplied GL floats.
#[must_use]
pub fn premultiplied(color: Color) -> [f32; 4] {
    let a = f32::from(color.a) / 255.0;
    let c = |v: u8| f32::from(v) / 255.0 * a;
    [c(color.r), c(color.g), c(color.b), a]
}

const KIND: Kind = Kind::Unspecified;
