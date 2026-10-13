//! The compositor's IPC as a non-blocking source of snapshots.
//!
//! On connect: `subscribe [all]`, then `state` and `bar_texts`; replies
//! after the subscription are race-free (§11). State events are only
//! triggers: each read that brought them sends one `state` request once
//! the previous one is answered. `bar_text_changed` events update the
//! texts directly, `keyboard_layout_changed` the layout, which a `state`
//! reply also carries. Actions go out one request at a time, in order, each after
//! the previous reply; an error reply is logged. On close or error the
//! connection is dropped and [`Update::Disconnected`] reported; the caller
//! reconnects after [`IpcProvider::retry_delay`], 250 ms doubling to 5 s
//! and reset by the next snapshot.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use locus_core::{Action, StateSnapshot};
use locus_ipc::{Codec, Envelope, Event, JsonLines, LineBuffer, Message, Request, Topic};
use tracing::{debug, warn};

use crate::model::SystemUpdate;

const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(5);

/// Opens a connection to the compositor.
pub trait Connector {
    /// # Errors
    ///
    /// When the compositor cannot be reached.
    fn connect(&mut self) -> io::Result<UnixStream>;
}

/// The socket at a path (`LOCUS_SOCKET`).
#[derive(Clone, Debug)]
pub struct SocketConnector(pub PathBuf);

impl Connector for SocketConnector {
    fn connect(&mut self) -> io::Result<UnixStream> {
        UnixStream::connect(&self.0)
    }
}

/// What the provider learned.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Snapshot(StateSnapshot),
    /// Bar texts: all of them after connecting, then each change.
    System(SystemUpdate),
    /// The connection is gone: the bar shows an empty navigator until the
    /// next snapshot. Preceded by clearing the bar texts.
    Disconnected,
}

#[derive(Debug)]
struct Connection {
    stream: UnixStream,
    lines: LineBuffer,
    out: Vec<u8>,
}

#[derive(Debug)]
pub struct IpcProvider<C> {
    connector: C,
    connection: Option<Connection>,
    next_id: u64,
    /// The `state` request waiting for its reply.
    state_in_flight: Option<u64>,
    /// Events arrived since the last `state` request went out.
    stale: bool,
    actions: VecDeque<Action>,
    action_in_flight: Option<u64>,
    retry: Duration,
    generation: u64,
}

impl<C: Connector> IpcProvider<C> {
    pub fn new(connector: C) -> Self {
        Self {
            connector,
            connection: None,
            next_id: 1,
            state_in_flight: None,
            stale: false,
            actions: VecDeque::new(),
            action_in_flight: None,
            retry: FIRST_RETRY,
            generation: 0,
        }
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

    /// The socket to watch for readability.
    #[must_use]
    pub fn stream(&self) -> Option<&UnixStream> {
        self.connection.as_ref().map(|c| &c.stream)
    }

    /// How long to wait before the next [`IpcProvider::connect`] after a
    /// failure; each call doubles the following one.
    pub fn retry_delay(&mut self) -> Duration {
        let delay = self.retry;
        self.retry = (self.retry * 2).min(LAST_RETRY);
        delay
    }

    /// Connects and sends `subscribe all` then `state`. `false` when the
    /// compositor cannot be reached.
    pub fn connect(&mut self) -> bool {
        let stream = match self.connector.connect() {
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
        self.state_in_flight = None;
        self.action_in_flight = None;
        self.stale = false;
        self.send(&Request::Subscribe {
            topics: vec![Topic::All],
        });
        self.request_state();
        self.send(&Request::BarTexts);
        self.flush();
        true
    }

    /// Queues `actions` behind those already waiting.
    pub fn send_actions(&mut self, actions: impl IntoIterator<Item = Action>) {
        self.actions.extend(actions);
        self.pump();
        self.flush();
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
        self.pump();
        self.flush();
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
                event: Event::BarTextChanged { name, text },
            } => updates.push(Update::System(SystemUpdate::Text { name, text })),
            Message::Event {
                event: Event::KeyboardLayoutChanged { layout },
            } => updates.push(Update::System(SystemUpdate::Keyboard(Some(layout)))),
            Message::Event { .. } => self.stale = true,
            Message::BarTexts { texts } => updates.push(Update::System(SystemUpdate::Texts(texts))),
            Message::State {
                state, keyboard, ..
            } if envelope.id == self.state_in_flight => {
                self.state_in_flight = None;
                self.retry = FIRST_RETRY;
                updates.push(Update::System(SystemUpdate::Keyboard(keyboard)));
                updates.push(Update::Snapshot(state));
            }
            body if envelope.id.is_some() && envelope.id == self.action_in_flight => {
                self.action_in_flight = None;
                if let Message::Error(err) = body {
                    warn!(code = err.code.as_str(), "{}", err.message);
                }
            }
            Message::Error(err) => warn!(code = err.code.as_str(), "{}", err.message),
            _ => {}
        }
    }

    fn pump(&mut self) {
        if self.action_in_flight.is_some() || self.connection.is_none() {
            return;
        }
        if let Some(action) = self.actions.pop_front() {
            self.action_in_flight = Some(self.send(&Request::Action { action }));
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
            updates.push(Update::System(SystemUpdate::Texts(
                std::collections::BTreeMap::default(),
            )));
            updates.push(Update::System(SystemUpdate::Keyboard(None)));
            updates.push(Update::Disconnected);
        }
        self.state_in_flight = None;
        self.action_in_flight = None;
        self.actions.clear();
        self.stale = false;
    }
}
