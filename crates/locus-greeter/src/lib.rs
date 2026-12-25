#![forbid(unsafe_code)]
//! `locus-greeter`: Locus's login screen, a client of
//! [greetd](https://git.sr.ht/~kennylevinsen/greetd).
//!
//! greetd starts Locus in greeter mode (`LOCUS_GREETER=1`), whose only
//! client this is. The compositor writes a [`GreeterHandoff`] as one JSON
//! object to stdin and closes it; `--config FILE` reads the same object
//! from a file. The card ([`ui`], drawn by `locus-prompt`) asks for the
//! password of one of the machine's users ([`users`]); the answers go to
//! greetd over `GREETD_SOCK` ([`greetd`], [`login`]), which checks them
//! with PAM. Once greetd accepts them and has its orders to start
//! `locus-session`, the greeter asks the compositor to quit: greetd starts
//! the session when both are gone.
//!
//! Exit codes: `0` after a login or when the compositor goes away, `1` on
//! an error (restarted), `3` when a restart could not help: another IPC
//! protocol, no greetd, no user who can log in, or a session launcher path
//! a shell could misread.

mod error;
pub mod greetd;
pub mod login;
pub mod ui;
pub mod users;

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::Path;

pub use error::GreeterError;
pub use locus_config::GreeterHandoff;

use crate::login::Session;

const SESSION: &str = "locus-session";

/// Makes this process non-dumpable: no core dumps, and other processes
/// of the user cannot `ptrace` it or read its memory.
///
/// # Errors
///
/// When the kernel refuses.
pub fn harden() -> Result<(), GreeterError> {
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .map_err(|err| GreeterError::io("making the process non-dumpable", err.into()))
}

/// Reads and checks a hand-off: a protocol other than this client's is
/// [`GreeterError::Incompatible`]; another crate version only warns.
///
/// # Errors
///
/// [`GreeterError::Config`] for anything but a hand-off object,
/// [`GreeterError::Io`] when reading fails.
pub fn read_handoff(mut reader: impl Read) -> Result<GreeterHandoff, GreeterError> {
    let mut data = Vec::new();
    reader
        .read_to_end(&mut data)
        .map_err(|err| GreeterError::io("reading the hand-off", err))?;
    let handoff: GreeterHandoff =
        serde_json::from_slice(&data).map_err(|err| GreeterError::Config(err.to_string()))?;
    if handoff.protocol != locus_ipc::PROTOCOL_VERSION {
        return Err(GreeterError::Incompatible {
            client: locus_ipc::PROTOCOL_VERSION,
            compositor: handoff.protocol,
        });
    }
    let version = env!("CARGO_PKG_VERSION");
    if handoff.locus != version {
        tracing::warn!(
            compositor = handoff.locus,
            greeter = version,
            "locus-greeter was built for another Locus version"
        );
    }
    Ok(handoff)
}

/// What greetd starts for the user: `locus-session` beside `exe`, else by
/// name.
///
/// # Errors
///
/// [`GreeterError::SessionPath`] for a path with characters outside
/// `[A-Za-z0-9/._-]`: greetd hands the command to a shell.
pub fn session(exe: Option<&Path>) -> Result<Session, GreeterError> {
    let beside = exe
        .map(|exe| exe.with_file_name(SESSION))
        .filter(|path| path.is_file());
    let command = beside.map_or_else(
        || SESSION.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    if !command.chars().all(plain) {
        return Err(GreeterError::SessionPath(command));
    }
    Ok(Session {
        cmd: vec![command],
        env: [
            "XDG_SESSION_TYPE=wayland",
            "XDG_SESSION_DESKTOP=locus",
            "XDG_CURRENT_DESKTOP=locus",
        ]
        .map(str::to_owned)
        .to_vec(),
    })
}

/// Shows the login screen until a user has logged in or the compositor
/// goes away.
///
/// # Errors
///
/// See [`GreeterError`].
pub fn run(
    handoff: &GreeterHandoff,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<(), GreeterError> {
    let socket = var("GREETD_SOCK")
        .filter(|path| !path.is_empty())
        .ok_or(GreeterError::NoGreetd)?;
    let users = users::system()?;
    let session = session(std::env::current_exe().ok().as_deref())?;
    let greetd = UnixStream::connect(&socket)
        .map_err(|err| GreeterError::io("connecting to greetd", err))?;
    ui::run(
        handoff,
        greetd,
        users,
        session,
        host_name(),
        locus_prompt::ui::text::Text::system(),
    )
}

fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|name| name.trim().to_owned())
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Locus".to_owned())
}
