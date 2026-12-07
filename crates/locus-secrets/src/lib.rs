#![forbid(unsafe_code)]
//! `locus-secrets`: Locus's Secret Service, a separate process supervised
//! by the compositor.
//!
//! The compositor writes a [`SecretsHandoff`] as one JSON object to
//! stdin and closes it; `--config FILE` reads the same object from a
//! file. The process first makes itself non-dumpable ([`harden`]). Then
//! the D-Bus thread ([`service`]) gives way to another keyring or takes
//! `org.freedesktop.secrets`; once it owns the name, `ready` goes to
//! stdout and the prompt overlay runs ([`ui`]). Keyrings live in
//! encrypted files ([`store`]); secrets travel to clients plain or
//! encrypted per session ([`session`]).
//!
//! Exit codes: `0` when the compositor goes away, `1` on an error
//! (restarted), `3` when the hand-off speaks another IPC protocol,
//! another keyring owns the name or can be started by D-Bus, or there is
//! no session bus (not restarted).

pub mod caller;
mod error;
pub mod prompts;
pub mod service;
pub mod session;
pub mod store;
pub mod ui;

use std::io::{Read, Write};

pub use error::SecretsError;
pub use locus_config::{SecretsHandoff, SecretsMode};
use tracing::info;

/// Makes this process non-dumpable: no core dumps, and other processes
/// of the user cannot `ptrace` it or read its memory.
///
/// # Errors
///
/// When the kernel refuses.
pub fn harden() -> Result<(), SecretsError> {
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .map_err(|err| SecretsError::io("making the process non-dumpable", err.into()))
}

/// Reads and checks a hand-off: a protocol other than this client's is
/// [`SecretsError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`SecretsError::Config`] for anything but a hand-off object,
/// [`SecretsError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<SecretsHandoff, SecretsError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| SecretsError::io("reading the hand-off", err))?;
    parse_handoff(&data)
}

/// # Errors
///
/// As [`read_handoff`].
pub fn parse_handoff(data: &[u8]) -> Result<SecretsHandoff, SecretsError> {
    let handoff: SecretsHandoff =
        serde_json::from_slice(data).map_err(|err| SecretsError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(SecretsError::Incompatible {
            client: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            secrets = version,
            "locus-secrets was built for another Locus version"
        );
    }
    Ok(handoff)
}

/// Serves the keyrings and runs the prompt until the compositor goes
/// away.
///
/// # Errors
///
/// See [`SecretsError`].
pub fn run(handoff: &SecretsHandoff) -> Result<(), SecretsError> {
    if handoff.mode == SecretsMode::Off {
        info!("the Secret Service is turned off");
        return Ok(());
    }
    let dir = store::fs::keyring_dir(|name| std::env::var_os(name)).ok_or_else(|| {
        SecretsError::Config("neither XDG_DATA_HOME nor HOME is set; no place for keyrings".into())
    })?;
    let (events, channel) = calloop::channel::channel();
    let (answers, answered) = async_channel::unbounded();
    let options = service::Options {
        mode: handoff.mode,
        dir,
        kdf: store::KdfParams::DEFAULT,
    };
    let sink: service::UiSink = Box::new(move |event| {
        let _ = events.send(event);
    });
    let _service = service::ServiceThread::start(None, options, sink, answered)?;
    let mut stdout = std::io::stdout().lock();
    if let Err(err) = stdout.write_all(b"ready\n").and_then(|()| stdout.flush()) {
        tracing::debug!(%err, "ready not written");
    }
    drop(stdout);
    ui::run(
        handoff,
        channel,
        answers,
        locus_prompt::ui::text::Text::system(),
    )
}
