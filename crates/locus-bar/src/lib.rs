#![forbid(unsafe_code)]
//! `locus-bar`: the navigator bar, a separate process.
//!
//! The compositor's supervisor writes a [`BarHandoff`] as one JSON object
//! to the bar's stdin and closes it; `--config FILE` reads the same object
//! from a file. The bar connects back over Locus IPC (`LOCUS_SOCKET`),
//! subscribes to every topic, then asks for the state; each burst of
//! events triggers one more `state` request, and the reply replaces the
//! [`BarModel`]'s snapshot. Each output gets one `zwlr_layer_shell_v1`
//! surface on the `top` layer with an exclusive zone of the bar's height.
//!
//! The pure half ([`engine`], [`model`], [`widgets`]) never touches
//! Wayland or the event loop: an [`OutputView`] is painted into a
//! `tiny_skia::Pixmap`, and clicks and wheel steps map to
//! [`Action`](locus_core::Action)s, sent in order over the one IPC
//! connection. Clicking the bar of an unfocused output focuses that output
//! first.
//!
//! Exit codes: `0` when the compositor goes away, `1` on an error, `3`
//! when the hand-off speaks another IPC protocol (do not restart).
//!
//! Fonts come from the system; `LOCUS_BAR_FONTS` (colon-separated font
//! files) replaces them, for tests.

pub mod engine;
mod error;
pub mod model;
pub mod providers;
pub mod transport;
pub mod widgets;

use std::io::Read;

pub use error::BarError;
pub use locus_config::BarHandoff;
pub use model::{BarModel, OutputView};
pub use transport::layer_shell::run;

/// Reads and checks a hand-off: a protocol other than this bar's is
/// [`BarError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`BarError::Config`] for anything but a hand-off object,
/// [`BarError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<BarHandoff, BarError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| BarError::io("reading the hand-off", err))?;
    parse_handoff(&data)
}

/// # Errors
///
/// As [`read_handoff`].
pub fn parse_handoff(data: &[u8]) -> Result<BarHandoff, BarError> {
    let handoff: BarHandoff =
        serde_json::from_slice(data).map_err(|err| BarError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(BarError::Incompatible {
            bar: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            bar = version,
            "locus-bar was built for another Locus version"
        );
    }
    Ok(handoff)
}
