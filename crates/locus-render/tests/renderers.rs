#![cfg(feature = "gles")]

use locus_render::gles::{Border, RoundedClip};
use smithay::backend::renderer::Renderer;
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::gles::GlesRenderer;

fn draws_on<R: Renderer, E: RenderElement<R>>() {}

#[test]
fn elements_draw_on_the_winit_renderer() {
    draws_on::<GlesRenderer, Border>();
    draws_on::<GlesRenderer, RoundedClip<GlesRenderer>>();
    draws_on::<GlesRenderer, SolidColorRenderElement>();
}

#[cfg(feature = "multi")]
#[test]
fn elements_draw_on_the_udev_renderer() {
    use locus_render::gles::GbmMultiRenderer;
    draws_on::<GbmMultiRenderer<'static, 'static>, Border>();
    draws_on::<GbmMultiRenderer<'static, 'static>, RoundedClip<GbmMultiRenderer<'static, 'static>>>(
    );
    draws_on::<GbmMultiRenderer<'static, 'static>, SolidColorRenderElement>();
}
