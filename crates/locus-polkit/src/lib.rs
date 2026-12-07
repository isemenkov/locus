#![forbid(unsafe_code)]
//! `locus-polkit`: Locus's polkit authentication agent, a separate
//! process supervised by the compositor.
//!
//! The compositor writes a [`PolkitHandoff`] as one JSON object to stdin
//! and closes it; `--config FILE` reads the same object from a file. The
//! agent registers with polkit for its login session on the system bus
//! ([`agent`]). Each request dims every output with a full-screen
//! `overlay` layer and shows a card on the focused output ([`ui`],
//! drawn by `locus-prompt`): the
//! message, what asks, and a password field that shows no characters,
//! only a padlock that pulses on each key. Enter checks the password
//! through polkit's helper ([`helper`]), Esc cancels, Tab picks another
//! user. Requests that arrive meanwhile wait in order ([`session`]).
//!
//! Exit codes: `0` when the compositor goes away, `1` on an error
//! (restarted), `3` when the hand-off speaks another IPC protocol,
//! another agent already serves the session, or there is no login
//! session (not restarted).

pub mod agent;
mod error;
pub mod helper;
pub mod identity;
pub mod session;
pub mod ui;

pub use locus_prompt::secret;

use std::io::Read;

pub use error::PolkitError;
pub use locus_config::PolkitHandoff;
use tracing::info;

/// Reads and checks a hand-off: a protocol other than this client's is
/// [`PolkitError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`PolkitError::Config`] for anything but a hand-off object,
/// [`PolkitError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<PolkitHandoff, PolkitError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| PolkitError::io("reading the hand-off", err))?;
    parse_handoff(&data)
}

/// # Errors
///
/// As [`read_handoff`].
pub fn parse_handoff(data: &[u8]) -> Result<PolkitHandoff, PolkitError> {
    let handoff: PolkitHandoff =
        serde_json::from_slice(data).map_err(|err| PolkitError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(PolkitError::Incompatible {
            client: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            polkit = version,
            "locus-polkit was built for another Locus version"
        );
    }
    Ok(handoff)
}

/// Registers the agent and runs the prompt until the compositor goes
/// away.
///
/// # Errors
///
/// See [`PolkitError`].
pub fn run(handoff: &PolkitHandoff) -> Result<(), PolkitError> {
    if !handoff.enabled {
        info!("the polkit agent is turned off");
        return Ok(());
    }
    let (events, channel) = calloop::channel::channel();
    let address = agent::system_bus(|name| std::env::var_os(name));
    let _agent = agent::AgentThread::start(address, events)?;
    ui::run(
        handoff,
        channel,
        helper::HelperPaths::from_env(|name| std::env::var_os(name)),
        locus_prompt::ui::text::Text::system(),
    )
}
