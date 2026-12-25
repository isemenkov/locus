//! The compositor's IPC as a non-blocking source of the focused output,
//! the keyboard layout and, when asked for, the session lock.
//!
//! On connect: `subscribe [focus, outputs, keyboard]` (and `lock`), then
//! `state`;
//! replies after the subscription are race-free. A keyboard layout event
//! carries the layout; other events are only triggers: each read that
//! brought some sends one `state` request once the previous one is
//! answered. On close or error the connection is
//! dropped and [`Update::Disconnected`] reported; the caller reconnects
//! after [`Ipc::retry_delay`], 250 ms doubling to 5 s and reset by the
//! next snapshot.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use locus_core::{Action, StateSnapshot};
use locus_ipc::{
    Codec, Envelope, Event, JsonLines, KeyboardLayout, LineBuffer, Message, Request, Topic,
};
use tracing::{debug, warn};

const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(5);

/// The topics that can change the focused output or the layout.
const TOPICS: [Topic; 3] = [Topic::Focus, Topic::Outputs, Topic::Keyboard];

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Snapshot(StateSnapshot, Option<KeyboardLayout>),
    Layout(KeyboardLayout),
    /// Only with [`Ipc::with_lock`]: from each `state` reply and each
    /// `lock_changed` event.
    Locked(bool),
    Disconnected,
}

#[derive(Debug)]
struct Connection {
    stream: UnixStream,
    lines: LineBuffer,
    out: Vec<u8>,
}

#[derive(Debug)]
pub struct Ipc {
    socket: PathBuf,
    connection: Option<Connection>,
    next_id: u64,
    state_in_flight: Option<u64>,
    stale: bool,
    retry: Duration,
    generation: u64,
    lock: bool,
}

impl Ipc {
    #[must_use]
    pub fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            connection: None,
            next_id: 1,
            state_in_flight: None,
            stale: false,
            retry: FIRST_RETRY,
            generation: 0,
            lock: false,
        }
    }

    /// Also follows the session lock.
    #[must_use]
    pub fn with_lock(mut self) -> Self {
        self.lock = true;
        self
    }

    /// Counts successful connects: a watcher of an older connection's
    /// socket can tell it is stale.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    #[must_use]
    pub fn stream(&self) -> Option<&UnixStream> {
        self.connection.as_ref().map(|c| &c.stream)
    }

    /// How long to wait before the next [`Ipc::connect`] after a failure;
    /// each call doubles the following one.
    pub fn retry_delay(&mut self) -> Duration {
        let delay = self.retry;
        self.retry = (self.retry * 2).min(LAST_RETRY);
        delay
    }

    /// Connects and sends the subscription and `state`. `false` when the
    /// compositor cannot be reached.
    pub fn connect(&mut self) -> bool {
        let stream = match UnixStream::connect(&self.socket) {
            Ok(stream) => stream,
            Err(err) => {
                debug!(%err, "IPC connect");
                return false;
            }
        };
        if let Err(err) = stream.set_nonblocking(true) {
            warn!(%err, "IPC socket");
            return false;
        }
        self.connection = Some(Connection {
            stream,
            lines: LineBuffer::default(),
            out: Vec::new(),
        });
        self.generation += 1;
        let mut topics = TOPICS.to_vec();
        if self.lock {
            topics.push(Topic::Lock);
        }
        self.send(&Request::Subscribe { topics });
        self.request_state();
        self.flush();
        true
    }

    /// Asks the compositor to quit; `false` when it is not connected.
    pub fn quit(&mut self) -> bool {
        if self.connection.is_none() {
            return false;
        }
        self.send(&Request::Action {
            action: Action::Quit,
        });
        true
    }

    /// Reads everything available and handles it.
    pub fn read(&mut self) -> Vec<Update> {
        let mut updates = Vec::new();
        let Some(connection) = &mut self.connection else {
            return updates;
        };
        let mut closed = false;
        let mut chunk = [0u8; 16384];
        loop {
            match (&connection.stream).read(&mut chunk) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => connection.lines.push(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    debug!(%err, "IPC read");
                    closed = true;
                    break;
                }
            }
        }
        let mut lines = Vec::new();
        loop {
            match connection.lines.pop() {
                Ok(Some(line)) => lines.push(line),
                Ok(None) => break,
                Err(err) => {
                    warn!(%err, "IPC stream");
                    closed = true;
                    break;
                }
            }
        }
        for line in lines {
            match JsonLines.decode::<Envelope<Message>>(&line) {
                Ok(envelope) => self.handle(envelope, &mut updates),
                Err(err) => warn!(%err, "IPC message not understood"),
            }
        }
        if closed {
            self.disconnect(&mut updates);
            return updates;
        }
        if self.stale && self.state_in_flight.is_none() {
            self.request_state();
        }
        updates.extend(self.flush());
        updates
    }

    /// Writes what is queued; a write error drops the connection.
    pub fn flush(&mut self) -> Vec<Update> {
        let mut updates = Vec::new();
        let Some(connection) = &mut self.connection else {
            return updates;
        };
        while !connection.out.is_empty() {
            match (&connection.stream).write(&connection.out) {
                Ok(0) => break,
                Ok(n) => {
                    connection.out.drain(..n);
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    debug!(%err, "IPC write");
                    self.disconnect(&mut updates);
                    break;
                }
            }
        }
        updates
    }

    /// Whether bytes wait for the socket to drain.
    #[must_use]
    pub fn pending_output(&self) -> bool {
        self.connection.as_ref().is_some_and(|c| !c.out.is_empty())
    }

    fn handle(&mut self, envelope: Envelope<Message>, updates: &mut Vec<Update>) {
        match envelope.body {
            Message::Event {
                event: Event::KeyboardLayoutChanged { layout },
            } => updates.push(Update::Layout(layout)),
            Message::Event {
                event: Event::LockChanged { locked },
            } => {
                if self.lock {
                    updates.push(Update::Locked(locked));
                }
            }
            Message::Event { .. } => self.stale = true,
            Message::State {
                state,
                keyboard,
                locked,
                ..
            } if envelope.id == self.state_in_flight => {
                self.state_in_flight = None;
                self.retry = FIRST_RETRY;
                updates.push(Update::Snapshot(state, keyboard));
                if self.lock {
                    updates.push(Update::Locked(locked));
                }
            }
            Message::Error(err) => warn!(code = err.code.as_str(), "{}", err.message),
            _ => {}
        }
    }

    fn request_state(&mut self) {
        self.stale = false;
        self.state_in_flight = Some(self.send(&Request::State));
    }

    fn send(&mut self, request: &Request) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        if let Some(connection) = &mut self.connection
            && let Err(err) =
                JsonLines.encode(&Envelope::new(Some(id), request), &mut connection.out)
        {
            warn!(%err, "IPC request not encoded");
        }
        id
    }

    fn disconnect(&mut self, updates: &mut Vec<Update>) {
        if self.connection.take().is_some() {
            debug!("IPC connection closed");
            updates.push(Update::Disconnected);
        }
        self.state_in_flight = None;
        self.stale = false;
    }
}
