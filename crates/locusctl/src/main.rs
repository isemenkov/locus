#![forbid(unsafe_code)]
//! `locusctl`: query and drive a running Locus session over its IPC
//! socket. Exit status 0 on success, 1 on an error (`error[code]: message`
//! on stderr), 2 on a usage error.

mod action;
mod print;

use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use locus_core::Action;
use locus_ipc::{Client, ClientError, ErrorCode, Event, Message, Request, Topic};

use crate::action::ActionCmd;

/// How long `lock` waits for every output to show the lock screen.
const LOCK_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Parser)]
#[command(
    name = "locusctl",
    version,
    about = "Query and control a running Locus session"
)]
struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "IPC socket [default: $LOCUS_SOCKET, else $XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock]"
    )]
    socket: Option<PathBuf>,
    /// Print each reply as its JSON message
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Compositor and protocol version
    Version,
    /// The whole window-management state as JSON
    State,
    /// Workspaces, one per line
    Workspaces,
    /// Windows, one per line
    Windows,
    /// Run an action, as a key binding would
    Action {
        #[command(subcommand)]
        action: ActionCmd,
    },
    /// Lock the screen and return once every display shows it, or at once
    /// when it is locked already
    ///
    /// For `swayidle`'s `before-sleep`. Exit status 1 when the screen is
    /// not locked within 5 seconds.
    Lock,
    /// Print events as JSON lines until the session ends
    Subscribe {
        #[arg(
            required = true,
            help = "workspace, layout, focus, title, track, scratchpad, urgent, outputs, bar_text or all"
        )]
        topics: Vec<Topic>,
    },
    /// Set the text of the bar's `ipc_text` widgets named NAME; no TEXT clears it
    BarText {
        name: String,
        /// Joined by spaces
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Every bar text that is set, `NAME TEXT` per line
    BarTexts,
    /// Diagnostics for bug reports
    Debug {
        #[command(subcommand)]
        what: DebugCmd,
    },
}

#[derive(Debug, Subcommand)]
enum DebugCmd {
    /// The whole state as pretty JSON, with every toplevel's map status
    State,
    /// Frame times, damage and layer counts per output over the last 600
    /// frames
    ///
    /// Times are in microseconds: `cpu_us` is the wall time of a frame up
    /// to its submission, `build_us` the part that plans it and builds its
    /// elements, `render_us` the rest (GL calls and submission), `busy_us`
    /// the CPU time really used. `cpu_us` far over `busy_us` means the
    /// frame waited for a CPU, the driver or the kernel.
    Frames {
        /// Empty the record after printing it
        #[arg(long)]
        reset: bool,
    },
    /// Print the log filter; with FILTER (`RUST_LOG` syntax, e.g.
    /// `locus=info,locus_compositor=debug`) replace it until Locus exits
    Log { filter: Option<String> },
}

#[derive(Debug)]
enum Error {
    Client(ClientError),
    /// The server answered with a message the request does not expect.
    UnexpectedReply(&'static str),
    /// `lock` saw no locked screen in time.
    NotLocked,
    Stdout(io::Error),
}

impl Error {
    fn code(&self) -> &'static str {
        match self {
            Self::Client(err) => err.code(),
            Self::UnexpectedReply(_) => "unexpected_reply",
            Self::NotLocked => "not_locked",
            Self::Stdout(_) => "stdout",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(err) => err.fmt(f),
            Self::UnexpectedReply(kind) => write!(f, "the server replied with {kind:?}"),
            Self::NotLocked => write!(
                f,
                "the screen was not locked within {} seconds; the log of Locus says why",
                LOCK_LIMIT.as_secs()
            ),
            Self::Stdout(err) => write!(f, "writing to stdout: {err}"),
        }
    }
}

impl From<ClientError> for Error {
    fn from(err: ClientError) -> Self {
        Self::Client(err)
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Stdout(err)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    match run(cli, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::Stdout(err)) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => {
            let _ = out.flush();
            eprintln!("error[{}]: {err}", err.code());
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, out: &mut impl Write) -> Result<(), Error> {
    let mut client = Client::from_env(cli.socket.as_deref())?;
    let json = cli.json;
    match cli.command {
        Cmd::Version => match client.request(&Request::Version)? {
            message if json => print::message(out, &message)?,
            Message::Version {
                protocol,
                compositor,
            } => print::version(out, protocol, &compositor)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::State => match client.request(&Request::State)? {
            message if json => print::message(out, &message)?,
            Message::State { state, .. } => print::json_line(out, &state)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Debug {
            what: DebugCmd::State,
        } => match client.request(&Request::State)? {
            Message::State {
                state,
                xwayland,
                keyboard,
                toplevels,
                ..
            } => {
                print::debug_state(
                    out,
                    &state,
                    xwayland.as_ref(),
                    keyboard.as_ref(),
                    &toplevels,
                )?;
            }
            other => return Err(unexpected(&other)),
        },
        Cmd::Debug {
            what: DebugCmd::Log { filter },
        } => match client.request(&Request::LogFilter { filter })? {
            message if json => print::message(out, &message)?,
            Message::LogFilter { filter } => print::log_filter(out, &filter)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Debug {
            what: DebugCmd::Frames { reset },
        } => match client.request(&Request::FrameStats { reset })? {
            message if json => print::message(out, &message)?,
            Message::FrameStats { outputs } => print::frame_stats(out, &outputs)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Workspaces => match client.request(&Request::Workspaces)? {
            message if json => print::message(out, &message)?,
            Message::Workspaces { workspaces } => print::workspaces(out, &workspaces)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Windows => match client.request(&Request::Windows)? {
            message if json => print::message(out, &message)?,
            Message::Windows { windows } => print::windows(out, &windows)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Action { action } => {
            let action = Action::from(action);
            match client.request(&Request::Action { action })? {
                message if json => print::message(out, &message)?,
                Message::Ok => {}
                other => return Err(unexpected(&other)),
            }
        }
        Cmd::Lock => lock(&mut client, LOCK_LIMIT)?,
        Cmd::BarText { name, text } => {
            let text = (!text.is_empty()).then(|| text.join(" "));
            match client.request(&Request::SetBarText { name, text })? {
                message if json => print::message(out, &message)?,
                Message::Ok => {}
                other => return Err(unexpected(&other)),
            }
        }
        Cmd::BarTexts => match client.request(&Request::BarTexts)? {
            message if json => print::message(out, &message)?,
            Message::BarTexts { texts } => print::bar_texts(out, &texts)?,
            other => return Err(unexpected(&other)),
        },
        Cmd::Subscribe { topics } => {
            for event in client.subscribe(topics)? {
                let event = event?;
                if json {
                    print::message(out, &Message::Event { event })?;
                } else {
                    print::event(out, &event)?;
                }
            }
        }
    }
    Ok(())
}

/// Subscribes first, so the event cannot be missed. The compositor refuses
/// the action with `locked` only once every output shows the lock.
fn lock(client: &mut Client, limit: Duration) -> Result<(), Error> {
    let deadline = Instant::now() + limit;
    client.request(&Request::Subscribe {
        topics: vec![Topic::Lock],
    })?;
    let action = Action::Lock;
    match client.request(&Request::Action { action }) {
        Ok(Message::Ok) => {}
        Ok(other) => return Err(unexpected(&other)),
        Err(ClientError::Remote(err)) if err.code == ErrorCode::Locked => return Ok(()),
        Err(err) => return Err(err.into()),
    }
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match client.event_within(left)? {
            Some(Event::LockChanged { locked: true }) => return Ok(()),
            Some(_) => {}
            None => return Err(Error::NotLocked),
        }
    }
}

fn unexpected(message: &Message) -> Error {
    Error::UnexpectedReply(message.type_name())
}

#[cfg(test)]
mod tests;
