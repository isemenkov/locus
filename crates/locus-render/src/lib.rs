//! What Locus draws, and (feature `gles`) how.
//!
//! Two halves:
//!
//! - [`plan`] (always compiled, no Smithay): turns a [`Scene`] and the
//!   running animations into a bottom-to-top list of [`Layer`]s. It decides
//!   every geometry and colour: animated frames, borders, rounded clips,
//!   the dialog scrim, and ghosts (windows that left the scene but are
//!   still sliding out). Headless tests assert plans without a GPU.
//! - `gles` (feature `gles`): Smithay render elements for those layers on
//!   the GLES renderer: the border pixel shader, the rounded-clip texture
//!   shader, solids with stable ids, and the bookkeeping that keeps damage
//!   to what changed. All GPU code of Locus lives there.
//!
//! [`Scene`]: locus_wm::Scene

mod cache;
mod error;
#[cfg(feature = "gles")]
pub mod gles;
pub mod plan;
pub mod shaders;

pub use cache::{Cache, Lookup};
pub use error::RenderError;
pub use plan::{
    Layer, LayerItem, Live, Plan, Planner, ShellLevel, ShellSurfaceId, border_color, clamp_radius,
};
