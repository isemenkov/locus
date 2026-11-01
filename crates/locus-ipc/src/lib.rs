#![forbid(unsafe_code)]
//! The IPC protocol between the compositor and its clients (`locusctl`,
//! the bar, scripts), and a blocking client.
//!
//! **Wire format.** One compact JSON object per `\n`-terminated UTF-8
//! line, at most [`MAX_LINE`] bytes. Clients send [`Envelope<Request>`],
//! the server sends [`Envelope<Message>`]; the envelope's `v` and `id` sit
//! beside the body's `type`:
//!
//! ```text
//! → {"v":1,"id":7,"type":"action","action":{"type":"focus_next"}}
//! ← {"v":1,"id":7,"type":"ok"}
//! ← {"v":1,"id":null,"type":"event","event":{"type":"focus_changed","window":3}}
//! ```
//!
//! A reply echoes its request's `id`; events carry `id: null`. Every
//! request must carry `v` equal to [`PROTOCOL_VERSION`]. Unknown fields are
//! ignored both ways, so adding one is not a version bump; an unknown
//! request `type` is answered with `unknown_request`, so clients can
//! feature-detect. Errors are [`IpcError`]s with a stable [`ErrorCode`].
//!
//! **Subscriptions.** `subscribe` adds [`Topic`]s; the connection stays
//! request-capable and receives replies and events interleaved, in order.
//! Nothing is sent on subscribe: to start from a consistent state, send
//! `subscribe` then `state` on the same connection. The `state` reply
//! reflects every change before it, and every later event is newer.
//!
//! **Socket.** `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock`
//! ([`socket_path`]) in a directory only the user can open, exported to
//! spawned processes as [`SOCKET_ENV`].

mod client;
mod codec;
mod envelope;
mod error;
mod message;
mod path;
mod request;
mod view;

pub use client::{Client, Events};
pub use codec::{
    Codec, JsonLines, LineBuffer, LineTooLong, MAX_LINE, RejectedRequest, decode_request,
};
pub use envelope::Envelope;
pub use error::{ClientError, CodecError, ErrorCode, IpcError};
pub use message::{
    Event, KeyboardLayout, Message, OutputFrameStats, Spread, ToplevelState, ToplevelStatus,
    WindowInfo, WindowKind, XwaylandStatus,
};
pub use path::{SOCKET_ENV, resolve, socket_path};
pub use request::{BAR_TEXT_MAX, BAR_TEXT_NAME_MAX, BAR_TEXTS_MAX, Request, Topic, check_bar_text};
pub use view::{windows, workspaces};

/// Bumped when a field is renamed or removed or a meaning changes.
pub const PROTOCOL_VERSION: u32 = 1;
