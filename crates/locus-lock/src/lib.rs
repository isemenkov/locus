//! `locus-lock`: Locus's lock screen, a client of `ext-session-lock-v1`.
//!
//! The compositor starts it for `Action::Lock`, writes a [`LockHandoff`]
//! as one JSON object to stdin and closes it; `--config FILE` reads the
//! same object from a file. The screen ([`ui`], drawn by `locus-prompt`)
//! shows the clock on every output and a password field on the focused
//! one. A second process, `locus-lock --check` ([`check`]), asks PAM
//! ([`pam`]); [`unlock`] decides what follows.
//!
//! The session is locked only once the check process is ready. After that
//! nothing but an accepted password unlocks it: when this process dies the
//! compositor keeps the session locked and starts another.
//!
//! Exit codes: `0` after an unlock or when the compositor goes away, `1` on
//! an error, `3` for another IPC protocol.

#![deny(unsafe_code)]

pub mod check;
pub mod clock;
mod error;
pub mod pam;
pub mod ui;
pub mod unlock;

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::Command;

pub use error::LockError;
pub use locus_config::LockHandoff;

/// Keeps other processes of the user, and core dumps, out of this
/// process's memory.
///
/// # Errors
///
/// When the kernel refuses.
pub fn harden() -> Result<(), LockError> {
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .map_err(|err| LockError::io("making the process non-dumpable", err.into()))
}

/// Reads and checks a hand-off: a protocol other than this client's is
/// [`LockError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`LockError::Config`] for anything but a hand-off object,
/// [`LockError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<LockHandoff, LockError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| LockError::io("reading the hand-off", err))?;
    let handoff: LockHandoff =
        serde_json::from_slice(&data).map_err(|err| LockError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(LockError::Incompatible {
            client: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            locker = version,
            "locus-lock was built for another Locus version"
        );
    }
    Ok(handoff)
}

/// The password check to run: `LOCUS_LOCK_CHECK`, else this program with
/// `--check`.
#[must_use]
pub fn check_command(var: impl Fn(&str) -> Option<OsString>) -> Command {
    if let Some(path) = var("LOCUS_LOCK_CHECK").filter(|path| !path.is_empty()) {
        return Command::new(path);
    }
    // The running file itself, also after an upgrade replaced or removed it.
    let mut command = Command::new("/proc/self/exe");
    command.arg0("locus-lock").arg("--check");
    command
}

/// Locks the session until the user unlocked it or the compositor goes
/// away.
///
/// # Errors
///
/// See [`LockError`].
pub fn run(handoff: &LockHandoff, var: impl Fn(&str) -> Option<OsString>) -> Result<(), LockError> {
    ui::run(
        handoff,
        check_command(var),
        locus_prompt::ui::text::Text::system(),
    )
}
