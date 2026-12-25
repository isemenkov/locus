#![forbid(unsafe_code)]

mod action;
mod change;
mod clock;
mod error;
mod geometry;
pub mod hash;
mod id;
mod layout;
mod names;
mod snapshot;
mod window;

pub use action::{
    Action, Command, Direction, OutputRef, ScaleChange, TrackDirection, WorkspaceRef,
};
pub use change::{ColumnInfo, OutputInfo, ScratchpadStatus, StateChange, TrackSnapshot};
pub use clock::{Clock, ManualClock, SystemClock};
pub use error::CoreError;
pub use geometry::{
    Logical, Physical, Point, Rect, SCALE_DENOMINATOR, SCALE_RANGE, Scale, Size, Vector,
    round_scale,
};
pub use id::{FromRawId, IdSequence, OutputId, WindowId, WorkspaceId, WorkspaceNumber};
pub use layout::{ColumnWidth, LayoutKind, Proportion, ScrollOffset, WidthDelta};
pub use names::{OutputName, PresetName, ScratchpadName};
pub use snapshot::{
    ColumnSnapshot, OutputSnapshot, OverlaySnapshot, OwnerSnapshot, ScratchpadSnapshot,
    StateSnapshot, WorkspaceSnapshot,
};
pub use window::{WindowProps, WindowRole};
