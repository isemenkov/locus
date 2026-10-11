use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{GlesTexProgram, Uniform};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{ImportAll, Renderer, Texture};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};

use super::GlesBacked;
use crate::Cache;

/// A client surface drawn through the rounded-clip shader: only what lies
/// inside `clip`, with rounded corners, is visible.
///
/// Its id changes whenever the clip changes relative to the surface, so the
/// damage tracker redraws the whole surface then even if the client did not
/// commit; otherwise it is stable and damage is the surface's own.
#[derive(Debug)]
pub struct RoundedClip<R: Renderer> {
    inner: WaylandSurfaceRenderElement<R>,
    id: Id,
    program: GlesTexProgram,
    clip: Rectangle<i32, Physical>,
    radius: f64,
}

/// What a clip's id is kept by: its rect relative to the surface, and its
/// radius.
#[derive(Debug, PartialEq)]
pub(super) struct Params {
    offset: Point<i32, Physical>,
    size: Size<i32, Physical>,
    radius: f64,
}

impl<R: GlesBacked + ImportAll> RoundedClip<R> {
    pub(super) fn new(
        cache: &mut Cache<Id, Params, Id>,
        inner: WaylandSurfaceRenderElement<R>,
        program: GlesTexProgram,
        clip: Rectangle<i32, Physical>,
        radius: f64,
        scale: f64,
    ) -> Self {
        let params = Params {
            offset: clip.loc - inner.geometry(Scale::from(scale)).loc,
            size: clip.size,
            radius,
        };
        let id = cache
            .get(
                inner.id().clone(),
                params,
                |_| Id::new(),
                |id, _| *id = Id::new(),
            )
            .0
            .clone();
        Self {
            inner,
            id,
            program,
            clip,
            radius,
        }
    }

    /// The size of the texture the surface samples; `None` when it is
    /// drawn without one (a solid-colour buffer).
    fn texture_size(&self) -> Option<Size<i32, Buffer>> {
        match self.inner.texture() {
            WaylandSurfaceTexture::Texture(texture) => Some(texture.size()),
            WaylandSurfaceTexture::SolidColor(_) => None,
        }
    }
}

impl<R: GlesBacked + ImportAll> Element for RoundedClip<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let clip = self.clip;
        let inset = rounded_up(self.radius).min(clip.size.w.min(clip.size.h) / 2);
        let core = [
            Rectangle::new(
                (clip.loc.x + inset, clip.loc.y).into(),
                (clip.size.w - 2 * inset, clip.size.h).into(),
            ),
            Rectangle::new(
                (clip.loc.x, clip.loc.y + inset).into(),
                (clip.size.w, clip.size.h - 2 * inset).into(),
            ),
        ];
        let location = self.location(scale);
        self.inner
            .opaque_regions(scale)
            .into_iter()
            .flat_map(|region| {
                let region = Rectangle::new(region.loc + location, region.size);
                core.iter()
                    .filter_map(move |c| region.intersection(*c))
                    .map(move |r| Rectangle::new(r.loc - location, r.size))
            })
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<R> RenderElement<R> for RoundedClip<R>
where
    R: GlesBacked + ImportAll,
    R::TextureId: Texture + 'static,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), R::Error> {
        let texture = self
            .texture_size()
            .filter(|_| self.inner.transform() == Transform::Normal);
        let Some(texture) = texture.filter(|_| src.size.w > 0.0 && src.size.h > 0.0) else {
            return self.inner.draw(frame, src, dst, damage, opaque_regions);
        };
        // The shader's v_coords are texture coordinates of the whole buffer;
        // with a viewporter crop `src` covers only part of it.
        let sx = f64::from(dst.size.w) / src.size.w;
        let sy = f64::from(dst.size.h) / src.size.h;
        let offset = dst.loc - self.clip.loc;
        let uniforms = vec![
            Uniform::new(
                "geo_size",
                (to_f32(self.clip.size.w), to_f32(self.clip.size.h)),
            ),
            Uniform::new(
                "input_to_geo",
                (
                    narrow(f64::from(texture.w) * sx),
                    narrow(f64::from(texture.h) * sy),
                    narrow(f64::from(offset.x) - src.loc.x * sx),
                    narrow(f64::from(offset.y) - src.loc.y * sy),
                ),
            ),
            Uniform::new("radius", narrow(self.radius)),
        ];
        R::gles_frame(frame).override_default_tex_program(self.program.clone(), uniforms);
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions);
        R::gles_frame(frame).clear_tex_program_override();
        result
    }

    fn underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

#[expect(clippy::cast_precision_loss, reason = "pixel coordinates")]
fn to_f32(v: i32) -> f32 {
    v as f32
}

#[expect(clippy::cast_possible_truncation, reason = "shader uniforms are f32")]
fn narrow(v: f64) -> f32 {
    v as f32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "corner radii are a few pixels"
)]
fn rounded_up(v: f64) -> i32 {
    v.ceil() as i32
}
