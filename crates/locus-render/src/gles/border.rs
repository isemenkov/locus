use locus_config::Color;
use locus_core::WindowId;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{GlesPixelProgram, Uniform};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Size};

use super::{GlesBacked, KIND, premultiplied};
use crate::Cache;

/// A rounded ring drawn by the border pixel shader over a rect in physical
/// pixels, rounded the same way as clips and solids so a border meets its
/// content without a seam at fractional scales.
#[derive(Clone, Debug)]
pub struct Border {
    program: GlesPixelProgram,
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    uniforms: Uniforms,
}

#[derive(Debug, PartialEq)]
pub(super) struct Params {
    geometry: Rectangle<i32, Physical>,
    uniforms: Uniforms,
}

/// In physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Uniforms {
    color: [f32; 4],
    radius_outer: f32,
    radius_inner: f32,
    width: f32,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "shader uniforms are f32; borders are a few pixels"
)]
impl Params {
    pub(super) fn new(
        geometry: Rectangle<i32, Physical>,
        width: f64,
        radius: f64,
        color: Color,
        scale: f64,
    ) -> Self {
        Self {
            geometry,
            uniforms: Uniforms {
                color: premultiplied(color),
                radius_outer: (radius * scale) as f32,
                radius_inner: ((radius - width).max(0.0) * scale) as f32,
                width: (width * scale) as f32,
            },
        }
    }
}

impl Uniforms {
    fn list(self) -> [Uniform<'static>; 4] {
        [
            Uniform::new("color", self.color),
            Uniform::new("radius_outer", self.radius_outer),
            Uniform::new("radius_inner", self.radius_inner),
            Uniform::new("width", self.width),
        ]
    }
}

/// The cached border of `window`. Its counter bumps when its size or
/// uniforms change, never on a move.
pub(super) fn element(
    cache: &mut Cache<WindowId, Params, Border>,
    program: &GlesPixelProgram,
    window: WindowId,
    params: Params,
) -> Border {
    cache
        .get(
            window,
            params,
            |p| Border {
                program: program.clone(),
                id: Id::new(),
                commit: CommitCounter::default(),
                geometry: p.geometry,
                uniforms: p.uniforms,
            },
            |border, p| {
                if border.geometry.size != p.geometry.size || border.uniforms != p.uniforms {
                    border.commit.increment();
                }
                border.geometry = p.geometry;
                border.uniforms = p.uniforms;
            },
        )
        .0
        .clone()
}

impl Element for Border {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(Size::from((
            f64::from(self.geometry.size.w),
            f64::from(self.geometry.size.h),
        )))
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn kind(&self) -> Kind {
        KIND
    }
}

impl<R: GlesBacked> RenderElement<R> for Border {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), R::Error> {
        R::gles_frame(frame)
            .render_pixel_shader_to(
                &self.program,
                src,
                dst,
                Size::from((self.geometry.size.w, self.geometry.size.h)),
                Some(damage),
                1.0,
                &self.uniforms.list(),
            )
            .map_err(R::gles_error)
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
