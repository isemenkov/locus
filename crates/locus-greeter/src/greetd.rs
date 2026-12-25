//! greetd's side: the messages of `greetd-ipc(7)`, their framing (a
//! 32-bit native-endian length, then JSON) and the thread that owns the
//! socket.
//!
//! greetd answers every request with one reply, in order, and may take
//! seconds to (PAM delays a failed login), so the thread blocks instead of
//! the prompt's event loop.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

use locus_prompt::secret::Secret;
use serde::{Deserialize, Serialize};
use tracing::debug;
use zeroize::Zeroizing;

/// Bytes of a reply at most; greetd's are a line of text.
pub const MAX_REPLY: usize = 64 * 1024;

#[derive(Debug)]
pub enum Request {
    CreateSession {
        username: String,
    },
    /// Answers an auth message; `None` for one that asks nothing.
    Respond(Option<Secret>),
    StartSession {
        cmd: Vec<String>,
        env: Vec<String>,
    },
    CancelSession,
}

/// What a reply answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Create,
    Respond,
    Start,
    Cancel,
}

impl Request {
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::CreateSession { .. } => Kind::Create,
            Self::Respond(_) => Kind::Respond,
            Self::StartSession { .. } => Kind::Start,
            Self::CancelSession => Kind::Cancel,
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Wire<'a> {
    CreateSession {
        username: &'a str,
    },
    PostAuthMessageResponse {
        #[serde(skip_serializing_if = "Option::is_none")]
        response: Option<&'a str>,
    },
    StartSession {
        cmd: &'a [String],
        env: &'a [String],
    },
    CancelSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// A question whose answer may show.
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The credentials were refused.
    AuthError,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Success,
    Error {
        error_type: ErrorKind,
        description: String,
    },
    AuthMessage {
        auth_message_type: MessageKind,
        auth_message: String,
    },
}

/// Room for `request` with every byte escaped as `\u00XX`, so encoding a
/// password never moves it to a bigger buffer and leaves a copy behind.
#[must_use]
pub fn capacity(request: &Request) -> usize {
    const ESCAPED: usize = 6;
    const FRAME: usize = 4 + 128;
    let list = |items: &[String]| {
        items
            .iter()
            .map(|item| item.len() * ESCAPED + 3)
            .sum::<usize>()
    };
    FRAME
        + match request {
            Request::CreateSession { username } => username.len() * ESCAPED,
            Request::Respond(Some(secret)) => secret.expose().len() * ESCAPED,
            Request::Respond(None) | Request::CancelSession => 0,
            Request::StartSession { cmd, env } => list(cmd) + list(env),
        }
}

/// The frame of `request`: length and JSON.
///
/// # Errors
///
/// When the request cannot be written as JSON.
pub fn encode(request: &Request) -> io::Result<Zeroizing<Vec<u8>>> {
    let wire = match request {
        Request::CreateSession { username } => Wire::CreateSession { username },
        Request::Respond(answer) => Wire::PostAuthMessageResponse {
            response: answer
                .as_ref()
                .map(|secret| std::str::from_utf8(secret.expose()))
                .transpose()
                .map_err(io::Error::other)?,
        },
        Request::StartSession { cmd, env } => Wire::StartSession { cmd, env },
        Request::CancelSession => Wire::CancelSession,
    };
    let mut frame = Zeroizing::new(Vec::with_capacity(capacity(request)));
    frame.extend_from_slice(&[0; 4]);
    serde_json::to_writer(&mut *frame, &wire)?;
    let length = u32::try_from(frame.len() - 4).map_err(io::Error::other)?;
    frame[..4].copy_from_slice(&length.to_ne_bytes());
    Ok(frame)
}

/// Reads one reply.
///
/// # Errors
///
/// When the socket closes or fails, or for a frame that is too long or
/// not a reply.
pub fn read_reply(mut reader: impl Read) -> io::Result<Reply> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = usize::try_from(u32::from_ne_bytes(length)).unwrap_or(usize::MAX);
    if length > MAX_REPLY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a reply of {length} bytes; the limit is {MAX_REPLY}"),
        ));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

/// A request of login attempt `attempt`.
#[derive(Debug)]
pub struct Message {
    pub attempt: u64,
    pub request: Request,
}

/// What the socket thread reports.
#[derive(Debug, PartialEq, Eq)]
pub enum FromGreetd {
    Reply {
        attempt: u64,
        to: Kind,
        reply: Reply,
    },
    Closed,
}

/// The way to the socket thread; dropping it ends the thread.
#[derive(Debug)]
pub struct Greetd {
    requests: mpsc::Sender<Message>,
}

impl Greetd {
    /// Sends requests over `stream` from a thread of their own; `on_event`
    /// runs on it and returns whether to go on.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub fn start(
        mut stream: UnixStream,
        on_event: impl Fn(FromGreetd) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, queue) = mpsc::channel::<Message>();
        std::thread::Builder::new()
            .name("locus-greeter-greetd".into())
            .spawn(move || {
                for Message { attempt, request } in queue {
                    let to = request.kind();
                    match exchange(&mut stream, request) {
                        Ok(reply) => {
                            if !on_event(FromGreetd::Reply { attempt, to, reply }) {
                                return;
                            }
                        }
                        Err(err) => {
                            debug!(%err, "greetd");
                            on_event(FromGreetd::Closed);
                            return;
                        }
                    }
                }
            })?;
        Ok(Self { requests })
    }

    /// Queues `message`. After the connection closed it is dropped: the
    /// close was already reported.
    pub fn send(&self, message: Message) {
        let _ = self.requests.send(message);
    }
}

fn exchange(stream: &mut UnixStream, request: Request) -> io::Result<Reply> {
    let frame = encode(&request)?;
    drop(request);
    stream.write_all(&frame)?;
    drop(frame);
    read_reply(stream)
}
