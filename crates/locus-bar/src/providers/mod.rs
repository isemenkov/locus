//! Where the bar's data comes from: the compositor's IPC, and the
//! system providers feeding [`SystemState`](crate::model::SystemState).

pub mod backoff;
pub mod clock;
#[cfg(feature = "dbus")]
pub mod dbus;
pub mod locus_ipc;
#[cfg(feature = "pipewire")]
pub mod pipewire;
pub mod script;
pub mod stats;
pub mod sysfs;
pub mod volume;
