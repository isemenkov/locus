#![forbid(unsafe_code)]
//! `locus-wallpaper`: the wallpaper, a separate process.
//!
//! The compositor's supervisor writes a [`WallpaperHandoff`] as one JSON
//! object to stdin and closes it; `--config FILE` reads the same object
//! from a file. Each output whose image (its active workspace's, else the
//! default) is set gets one `zwlr_layer_shell_v1` surface on the
//! `background` layer, covering the output, taking no input and moving
//! for no exclusive zone. The client follows the outputs' active
//! workspaces over Locus IPC (`LOCUS_SOCKET`): it subscribes to workspace
//! and output events, and each burst of them triggers one more `state`
//! request. A surface commits only when its image, mode, size or scale
//! changed.
//!
//! Images are decoded once per path ([`image::Sources`]) and scaled into
//! buffers of the output's physical size ([`compose`]), sharp at
//! fractional scales through `wp_fractional_scale_v1` and `wp_viewporter`.
//! An image that cannot be read is logged once and its outputs show the
//! colour instead.
//!
//! Exit codes: `0` when the compositor goes away, `1` on an error, `3`
//! when the hand-off speaks another IPC protocol (do not restart).

pub mod choice;
pub mod compose;
mod error;
pub mod image;
pub mod ipc;
mod transport;

use std::io::Read;

pub use error::WallpaperError;
pub use locus_config::WallpaperHandoff;
pub use transport::run;

/// Reads and checks a hand-off: a protocol other than this client's is
/// [`WallpaperError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`WallpaperError::Config`] for anything but a hand-off object,
/// [`WallpaperError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<WallpaperHandoff, WallpaperError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| WallpaperError::io("reading the hand-off", err))?;
    parse_handoff(&data)
}

/// # Errors
///
/// As [`read_handoff`].
pub fn parse_handoff(data: &[u8]) -> Result<WallpaperHandoff, WallpaperError> {
    let handoff: WallpaperHandoff =
        serde_json::from_slice(data).map_err(|err| WallpaperError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(WallpaperError::Incompatible {
            client: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            wallpaper = version,
            "locus-wallpaper was built for another Locus version"
        );
    }
    Ok(handoff)
}
