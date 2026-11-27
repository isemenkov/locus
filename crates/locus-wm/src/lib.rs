#![forbid(unsafe_code)]
//! The window-management core: a deterministic state machine with no I/O.
//!
//! The compositor feeds every input to [`State::handle`] as an [`Event`]
//! and executes the [`Effect`]s it returns. Handlers only change the model;
//! one reconcile pass at the end of each `handle` re-arranges the
//! workspaces and diffs what the compositor and IPC subscribers can observe
//! against the previous state, so every change produces its effects the same
//! way whatever triggered it.
//!
//! Behaviour fixed here:
//!
//! - **No wrap.** Focus and workspace navigation stop at the ends; an action
//!   with nothing to do returns no effects.
//! - **Append at end.** New windows open as the last column of their track.
//! - **Map on the first buffer.** [`Event::WindowPending`] only configures a
//!   window at the size and visibility it would get if it mapped now;
//!   [`Event::WindowMapped`] places it.
//! - **Rules at map only.** [`RuleSet`](locus_rules::RuleSet) placement is
//!   resolved once when a window maps; later property changes never move it.
//! - **Close is a request.** [`Action::Close`](locus_core::Action::Close)
//!   only asks the client; the model changes on
//!   [`Event::WindowUnmapped`]. If the window still holds the focus it
//!   took from another column when it mapped, that column gets the focus
//!   back; else the right neighbour (else the left one) takes it. The
//!   track slides to the new focus.
//! - **One pool per output.** Every connected output has its own
//!   workspaces; the oldest is the primary. Removing an output appends each
//!   workspace's columns to the same-index workspace of the primary; the
//!   last output parks its pool with its memory. Workspace and track
//!   actions apply to the focused output.
//! - **Dialogs** (rule `as_dialog`, else role, parent or fixed size) float
//!   above the track, centred on their parent. Each has an owner: its
//!   parent, else the keyboard focus at map time, else the focused
//!   workspace. A dialog is drawn exactly when its owner is; when the owner
//!   unmaps, its dialogs pass to the owner's owner, else its workspace or
//!   scratchpad.
//! - **Focus stack.** Keyboard focus is derived, never stored: on the
//!   focused output, the open scratchpad's newest dialog, else the open
//!   scratchpad, else the newest dialog owned by the active workspace, else
//!   the track focus; each redirected to its newest drawn dialog.
//! - **Scratchpads** go closed → pending (spawned) → open or hidden when a
//!   window a rule assigns to them maps → closed when it unmaps. A pending
//!   pad expires on the first event (usually [`Event::Tick`]) after
//!   `scratchpad_timeout` at which no pending window would claim it. At
//!   most one is open per output.
//! - **Fullscreen** is a window state: a tile that is its workspace's
//!   track focus and asks for it ([`Event::WindowFullscreen`]) keeps its
//!   column but is drawn alone over the whole output, without border,
//!   until it leaves fullscreen, unmaps or loses the track focus.
//! - **Animation**: [`Effect::StartAnimation`] for windows that move on the
//!   output they stay on, and for scratchpads sliding in and out.
//! - **Borders** take space: a tile's or scratchpad's rect is its frame and
//!   the client is configured to the content inside the border; a dialog
//!   keeps its client size and the frame grows around it
//!   ([`WmConfig::border_width`]). Animations move frames.
//! - **Effect order** within one `handle` is documented on [`Effect`].

mod config;
mod effect;
mod event;
mod focus;
mod invariants;
pub mod log;
mod model;
mod output;
mod place;
mod preset;
mod reconcile;
mod scene;
mod scratchpad;
mod snapshot;
mod state;
mod track;
mod workspace;

pub use locus_anim as anim;
pub use locus_layout as layout;
pub use locus_rules as rules;

pub use config::{PresetApp, PresetDef, ScratchpadDef, WmConfig};
pub use effect::{AnimationRequest, Effect};
pub use event::Event;
pub use scene::{Scene, SceneItem, SceneKind};
pub use state::State;
