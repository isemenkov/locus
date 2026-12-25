//! The one walk from a frame's layers to Smithay render elements, shared
//! by every GPU backend so popups, clips, borders and the cursor look the
//! same nested and on hardware.

use std::collections::HashSet;

use locus_config::Color;
use locus_core::{Logical, Rect, WindowId};
use locus_render::gles::{Border, GlesBacked, RenderCache, RoundedClip, SolidKey};
use locus_render::{Layer, ShellLevel};
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::RescaleRenderElement;
use smithay::backend::renderer::element::{Element, Kind, render_elements};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{
    Bind, Blit, Color32F, ExportMem, Frame as _, ImportAll, ImportDma, ImportMem, Offscreen,
    Texture, TextureFilter,
};
use smithay::desktop::LayerSurface;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils;
use tracing::warn;

use crate::capture::{Capture, CaptureDmabuf, CaptureError, CaptureTarget, write_shm};
use crate::frame::{CursorDraw, CursorImage, Frame, WindowPicture};

render_elements! {
    pub(crate) OutputElement<R> where R: ImportAll + ImportMem + GlesBacked, R::TextureId: Texture + Send + Clone + 'static;
    Surface=WaylandSurfaceRenderElement<R>,
    Clipped=RoundedClip<R>,
    Solid=SolidColorRenderElement,
    Border=Border,
    Cursor=RescaleRenderElement<MemoryRenderBufferRenderElement<R>>,
    CursorSurface=RescaleRenderElement<WaylandSurfaceRenderElement<R>>,
}

/// What every GPU backend's renderer can do.
pub(crate) trait OutputRenderer: ImportAll + ImportMem + GlesBacked
where
    Self::TextureId: Texture + Send + Clone + 'static,
{
}

impl<R> OutputRenderer for R
where
    R: ImportAll + ImportMem + GlesBacked,
    R::TextureId: Texture + Send + Clone + 'static,
{
}

/// The dmabuf format captures are offered in.
pub(crate) const CAPTURE_FORMAT: Fourcc = Fourcc::Xrgb8888;

/// The capture dmabufs of `renderer` on the render node `device`: a
/// client's buffer is imported when it is created, then drawn into.
/// `None` when no modifier allows both.
pub(crate) fn capture_dmabuf(device: u64, renderer: &GlesRenderer) -> Option<CaptureDmabuf> {
    let imported = renderer.dmabuf_formats();
    let modifiers: Vec<u64> = renderer
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .filter(|format| format.code == CAPTURE_FORMAT && imported.contains(format))
        .map(|format| format.modifier.into())
        .collect();
    (!modifiers.is_empty()).then_some(CaptureDmabuf {
        device,
        fourcc: CAPTURE_FORMAT as u32,
        modifiers,
    })
}

pub(crate) fn color(color: Color) -> Color32F {
    let [r, g, b, a] = locus_render::gles::premultiplied(color);
    Color32F::new(r, g, b, a)
}

/// `frame`'s layers on the output at `rect` (global logical coordinates)
/// as elements, top first: the cursor, then each window's popups above
/// its border, surfaces clipped when their corners are rounded.
pub(crate) fn elements<R>(
    renderer: &mut R,
    cache: &mut RenderCache,
    frame: &Frame,
    rect: Rect<Logical>,
    scale: f64,
) -> Vec<OutputElement<R>>
where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    elements_with(renderer, cache, frame, rect, scale, true)
}

/// [`elements`], with the cursor only when `cursor`.
fn elements_with<R>(
    renderer: &mut R,
    cache: &mut RenderCache,
    frame: &Frame,
    rect: Rect<Logical>,
    scale: f64,
    cursor: bool,
) -> Vec<OutputElement<R>>
where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    let local = |r: Rect<Logical>| r.translate(-rect.origin.to_vector());
    let mut drawn: Vec<OutputElement<R>> = Vec::new();
    if let Some(image) = frame.cursor.as_ref().filter(|_| cursor) {
        cursor_elements(renderer, image, scale, &mut drawn);
    }
    if let Some((icon, at)) = &frame.dnd_icon {
        let at = at.to_physical_precise_round(scale);
        drawn.extend(
            tree(renderer, icon, at, scale, Kind::Unspecified)
                .into_iter()
                .map(OutputElement::from),
        );
    }
    let mut popups_drawn: HashSet<WindowId> = HashSet::new();
    let mut levels_drawn: HashSet<ShellLevel> = HashSet::new();
    for layer in frame.plan.layers.iter().rev() {
        match *layer {
            Layer::Border {
                window,
                frame: border,
                width,
                radius,
                color,
            } => {
                if popups_drawn.insert(window) {
                    popups(renderer, frame, window, scale, &mut drawn);
                }
                drawn.push(
                    cache
                        .border(window, local(border), width, radius, color, scale)
                        .into(),
                );
            }
            Layer::Surface {
                window,
                content,
                clip_radius,
            } => {
                let Some(surface) = frame.surfaces.get(&window) else {
                    continue;
                };
                let content = local(content);
                if popups_drawn.insert(window) {
                    popups(renderer, frame, window, scale, &mut drawn);
                }
                let at =
                    (origin(content) - surface.offset.to_f64()).to_physical_precise_round(scale);
                let elements = tree(renderer, &surface.surface, at, scale, Kind::Unspecified);
                if clip_radius > 0.0 {
                    drawn.extend(
                        elements
                            .into_iter()
                            .map(|element| cache.clip(element, content, clip_radius, scale).into()),
                    );
                } else {
                    drawn.extend(elements.into_iter().map(OutputElement::from));
                }
            }
            Layer::Solid {
                window,
                rect: fill,
                color,
            } => drawn.push(
                cache
                    .solid(SolidKey::Window(window), local(fill), color, scale)
                    .into(),
            ),
            Layer::Scrim { rect: fill, color } => {
                drawn.push(
                    cache
                        .solid(SolidKey::Scrim, local(fill), color, scale)
                        .into(),
                );
            }
            Layer::Shell {
                surface,
                rect: at,
                level,
            } => {
                if levels_drawn.insert(level) {
                    shell_popups(renderer, frame, level, scale, &mut drawn);
                }
                let root = if level == ShellLevel::Lock {
                    frame.lock.as_ref()
                } else {
                    frame.shell.get(&surface).map(LayerSurface::wl_surface)
                };
                if let Some(root) = root {
                    let at = origin(local(at)).to_physical_precise_round(scale);
                    let elements = tree(renderer, root, at, scale, Kind::Unspecified);
                    drawn.extend(elements.into_iter().map(OutputElement::from));
                }
            }
        }
    }
    drawn
}

/// Renders what `frame` shows on `output` (at `rect`, global logical
/// coordinates) offscreen, through the same elements as the screen, and
/// copies the capture's region into its buffer: read back into an shm
/// buffer, blitted into a dmabuf. The dmabuf holds the capture once the
/// returned point is reached.
pub(crate) fn capture<R>(
    renderer: &mut R,
    cache: &mut RenderCache,
    frame: &Frame,
    output: &Output,
    rect: Rect<Logical>,
    background: Color,
    capture: &Capture,
) -> Result<SyncPoint, CaptureError>
where
    R: OutputRenderer + Offscreen<GlesTexture> + Bind<Dmabuf> + ExportMem + Blit,
    R::TextureId: Texture + Send + Clone + 'static,
{
    let scale = output.current_scale().fractional_scale();
    let mode = output
        .current_mode()
        .ok_or(CaptureError::Renderer("the output has no mode".into()))?
        .size;
    let drawn = elements_with(renderer, cache, frame, rect, scale, capture.cursor);
    copy(
        renderer,
        &drawn,
        (mode.w, mode.h).into(),
        scale,
        background,
        capture,
    )
}

/// Renders `picture` offscreen at the capture's size, which cuts what
/// reaches past the window, and copies it as [`capture`] does.
pub(crate) fn capture_window<R>(
    renderer: &mut R,
    picture: &WindowPicture,
    background: Color,
    capture: &Capture,
) -> Result<SyncPoint, CaptureError>
where
    R: OutputRenderer + Offscreen<GlesTexture> + Bind<Dmabuf> + ExportMem + Blit,
    R::TextureId: Texture + Send + Clone + 'static,
{
    let scale = picture.scale;
    let mut drawn: Vec<OutputElement<R>> = Vec::new();
    if let Some(cursor) = &picture.cursor {
        cursor_elements(renderer, cursor, scale, &mut drawn);
    }
    let window = (
        picture.surface.surface.clone(),
        utils::Point::default() - picture.surface.offset.to_f64(),
    );
    for (surface, at) in picture.popups.iter().rev().chain([&window]) {
        let at = at.to_physical_precise_round(scale);
        drawn.extend(
            tree(renderer, surface, at, scale, Kind::Unspecified)
                .into_iter()
                .map(OutputElement::from),
        );
    }
    copy(
        renderer,
        &drawn,
        capture.region.size,
        scale,
        background,
        capture,
    )
}

/// Renders `drawn` into an offscreen texture of `size` and copies the
/// capture's region of it into the capture's buffer.
fn copy<R>(
    renderer: &mut R,
    drawn: &[OutputElement<R>],
    size: utils::Size<i32, utils::Physical>,
    scale: f64,
    background: Color,
    capture: &Capture,
) -> Result<SyncPoint, CaptureError>
where
    R: OutputRenderer + Offscreen<GlesTexture> + Bind<Dmabuf> + ExportMem + Blit,
    R::TextureId: Texture + Send + Clone + 'static,
{
    let failed = |err: &dyn std::fmt::Display| CaptureError::Renderer(err.to_string());
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .map_err(|err| failed(&err))?;
    let mut target = renderer.bind(&mut texture).map_err(|err| failed(&err))?;
    OutputDamageTracker::new(size, scale, utils::Transform::Normal)
        .render_output(renderer, &mut target, 0, drawn, color(background))
        .map_err(|err| CaptureError::Renderer(format!("{err:?}")))?;
    let region = capture.region;
    match &capture.target {
        CaptureTarget::Shm(buffer) => {
            let area = utils::Rectangle::new(
                (region.loc.x, region.loc.y).into(),
                (region.size.w, region.size.h).into(),
            );
            let mapping = renderer
                .copy_framebuffer(&target, area, Fourcc::Abgr8888)
                .map_err(|err| failed(&err))?;
            let bytes = renderer.map_texture(&mapping).map_err(|err| failed(&err))?;
            let width = usize::try_from(region.size.w).map_err(|_| CaptureError::Buffer)?;
            let rows = bytes.chunks_exact(width * 4).map(|row| {
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b, a]| [b, g, r, a])
                    .collect()
            });
            write_shm(buffer, width, rows)?;
            Ok(SyncPoint::signaled())
        }
        CaptureTarget::Dmabuf(dmabuf) => {
            let mut dmabuf = dmabuf.clone();
            let mut into = renderer.bind(&mut dmabuf).map_err(|err| failed(&err))?;
            renderer
                .blit(
                    &target,
                    &mut into,
                    region,
                    utils::Rectangle::from_size(region.size),
                    TextureFilter::Nearest,
                )
                .map_err(|err| failed(&err))?;
            // The blit is only queued; a fence comes from finishing a frame,
            // and an empty one on the same target is ordered after it.
            renderer
                .render(&mut into, region.size, utils::Transform::Normal)
                .map_err(|err| failed(&err))?
                .finish()
                .map_err(|err| failed(&err))
        }
    }
}

fn origin(r: Rect<Logical>) -> utils::Point<f64, utils::Logical> {
    (r.origin.x, r.origin.y).into()
}

/// The cursor image with its hotspot at the cursor, at scale 1 whatever
/// the output's.
fn cursor_elements<R>(
    renderer: &mut R,
    cursor: &CursorDraw,
    scale: f64,
    out: &mut Vec<OutputElement<R>>,
) where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    let at: utils::Point<i32, utils::Physical> = cursor.at.to_physical_precise_round(scale);
    match &cursor.image {
        CursorImage::Named { icon, millis, .. } => {
            let image = icon.frame(*millis);
            let corner = at - utils::Point::from(image.hotspot);
            match MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                corner.to_f64(),
                &image.buffer,
                None,
                None,
                Some(image.size.into()),
                Kind::Cursor,
            ) {
                Ok(element) => out.push(unscaled(element, corner, scale).into()),
                Err(err) => warn!(%err, "cursor image not uploaded"),
            }
        }
        CursorImage::Surface { surface, hotspot } => {
            let corner = at - utils::Point::from((hotspot.x, hotspot.y));
            out.extend(
                tree(renderer, surface, corner, scale, Kind::Cursor)
                    .into_iter()
                    .map(|element| unscaled(element, corner, scale).into()),
            );
        }
    }
}

/// `element`, drawn for an output at `scale`, at scale 1 around `corner`.
fn unscaled<E: Element>(
    element: E,
    corner: utils::Point<i32, utils::Physical>,
    scale: f64,
) -> RescaleRenderElement<E> {
    RescaleRenderElement::from_element(element, corner, 1.0 / scale)
}

/// Popups of the layer surfaces of `level`, top first.
fn shell_popups<R>(
    renderer: &mut R,
    frame: &Frame,
    level: ShellLevel,
    scale: f64,
    out: &mut Vec<OutputElement<R>>,
) where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    for popup in frame.shell_popups.iter().rev().filter(|p| p.level == level) {
        let at = popup.at.to_physical_precise_round(scale);
        out.extend(
            tree(renderer, &popup.surface, at, scale, Kind::Unspecified)
                .into_iter()
                .map(OutputElement::from),
        );
    }
}

/// Popups of `window` above it, top first.
fn popups<R>(
    renderer: &mut R,
    frame: &Frame,
    window: WindowId,
    scale: f64,
    out: &mut Vec<OutputElement<R>>,
) where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    for popup in frame
        .window_popups
        .iter()
        .rev()
        .filter(|p| p.window == window)
    {
        let at = popup.at.to_physical_precise_round(scale);
        out.extend(
            tree(renderer, &popup.surface, at, scale, Kind::Unspecified)
                .into_iter()
                .map(OutputElement::from),
        );
    }
}

/// A surface tree with its top-left at `at`.
fn tree<R>(
    renderer: &mut R,
    surface: &WlSurface,
    at: utils::Point<i32, utils::Physical>,
    scale: f64,
    kind: Kind,
) -> Vec<WaylandSurfaceRenderElement<R>>
where
    R: OutputRenderer,
    R::TextureId: Texture + Send + Clone + 'static,
{
    render_elements_from_surface_tree(renderer, surface, at, scale, 1.0, kind)
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::element::Id;
    use smithay::backend::renderer::utils::CommitCounter;

    use super::*;

    /// A 24x24 logical image at `at`, as big as the output's scale makes it.
    struct Image {
        id: Id,
        at: utils::Point<i32, utils::Physical>,
    }

    impl Element for Image {
        fn id(&self) -> &Id {
            &self.id
        }

        fn current_commit(&self) -> CommitCounter {
            CommitCounter::default()
        }

        fn src(&self) -> utils::Rectangle<f64, utils::Buffer> {
            utils::Rectangle::from_size((24.0, 24.0).into())
        }

        fn geometry(&self, scale: utils::Scale<f64>) -> utils::Rectangle<i32, utils::Physical> {
            let size = utils::Size::<i32, utils::Logical>::from((24, 24));
            utils::Rectangle::new(self.at, size.to_physical_precise_round(scale))
        }
    }

    #[test]
    fn a_cursor_has_one_size_at_every_scale() {
        for scale in [1.0, 1.25, 1.4, 1.5, 1.75, 2.0, 3.0] {
            let at = (301, 207).into();
            let image = Image { id: Id::new(), at };
            assert_eq!(
                unscaled(image, at, scale).geometry(scale.into()),
                utils::Rectangle::new(at, (24, 24).into()),
                "scale {scale}"
            );
        }
    }
}
