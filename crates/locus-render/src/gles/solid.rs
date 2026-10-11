use locus_config::Color;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Physical, Rectangle, Size};

use super::{KIND, SolidKey, premultiplied};
use crate::Cache;

#[derive(Debug, PartialEq)]
pub(super) struct Params {
    size: Size<i32, Physical>,
    color: Color,
}

/// Keeps the id across frames; the counter bumps when size or colour
/// change, never on a move.
pub(super) fn element(
    cache: &mut Cache<SolidKey, Params, (Id, CommitCounter)>,
    key: SolidKey,
    geometry: Rectangle<i32, Physical>,
    color: Color,
) -> SolidColorRenderElement {
    let params = Params {
        size: geometry.size,
        color,
    };
    let (&mut (ref id, commit), _) = cache.get(
        key,
        params,
        |_| (Id::new(), CommitCounter::default()),
        |(_, commit), _| commit.increment(),
    );
    SolidColorRenderElement::new(id.clone(), geometry, commit, premultiplied(color), KIND)
}
