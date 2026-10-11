#![forbid(unsafe_code)]
//! Pure layout: from what is on a workspace to where each window goes.
//!
//! All geometry is in logical pixels. Nothing here keeps state, reads a
//! clock or fails: [`arrange`], [`place_overlay`], [`place_scratchpad`],
//! [`border_content`] and [`border_frame`] are total functions of their
//! inputs.

mod error;
mod grid;
mod place;
mod scroll;
mod stack;
mod style;
mod view;

pub use error::LayoutError;
pub use place::{border_content, border_frame, place_overlay, place_scratchpad};
pub use style::{LayoutStyle, resolve_width};
pub use view::{Arrangement, Column, Tile, WorkspaceView};

use locus_core::{LayoutKind, Logical, Rect};

/// Lays out `view` inside `area`, the output's usable region (bar zones
/// already excluded).
#[must_use]
pub fn arrange(kind: LayoutKind, view: &WorkspaceView<'_>, area: Rect<Logical>) -> Arrangement {
    match kind {
        LayoutKind::Scroll => scroll::arrange(view, area),
        LayoutKind::Stack => stack::arrange(view, area),
        LayoutKind::Grid => grid::arrange(view, area),
    }
}
