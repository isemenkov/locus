use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::{
    ClientError, Codec, CodecError, Envelope, Event, JsonLines, LineBuffer, Message, Request, Topic,
};

/// A blocking connection to the compositor.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    lines: LineBuffer,
    next_id: u64,
    /// Events that arrived while waiting for a reply.
    queued: VecDeque<Event>,
}

impl Client {
    /// # Errors
    ///
    /// [`ClientError::Connect`] when nothing listens at `path`.
    pub fn connect(path: &Path) -> Result<Self, ClientError> {
        let stream = UnixStream::connect(path).map_err(|source| ClientError::Connect {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self::from_stream(stream))
    }

    /// Connects to `socket`, else to the socket the environment names (see
    /// [`resolve`](crate::resolve)).
    ///
    /// # Errors
    ///
    /// [`ClientError::SocketNotFound`] when neither names one, or as
    /// [`Client::connect`].
    pub fn from_env(socket: Option<&Path>) -> Result<Self, ClientError> {
        let path = crate::resolve(socket, |name| std::env::var_os(name))
            .ok_or(ClientError::SocketNotFound)?;
        Self::connect(&path)
    }

    /// Over an already connected stream.
    #[must_use]
    pub fn from_stream(stream: UnixStream) -> Self {
        Self {
            stream,
            lines: LineBuffer::default(),
            next_id: 1,
            queued: VecDeque::new(),
        }
    }

    /// Sends `request` and waits for its reply. Events received meanwhile
    /// are kept for [`Client::events`].
    ///
    /// # Errors
    ///
    /// [`ClientError::Remote`] for an error reply; [`ClientError::Closed`]
    /// when the server hangs up first; I/O and decoding failures.
    pub fn request(&mut self, request: &Request) -> Result<Message, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut line = Vec::new();
        JsonLines.encode(&Envelope::new(Some(id), request), &mut line)?;
        self.stream.write_all(&line)?;
        loop {
            let envelope = self.read()?.ok_or(ClientError::Closed)?;
            match (envelope.id, envelope.body) {
                (None, Message::Event { event }) => self.queued.push_back(event),
                (reply, Message::Error(err)) if reply.is_none() || reply == Some(id) => {
                    return Err(ClientError::Remote(err));
                }
                (reply, message) if reply.is_none() || reply == Some(id) => return Ok(message),
                _ => {}
            }
        }
    }

    /// Adds `topics` to the subscription and streams events.
    ///
    /// # Errors
    ///
    /// As [`Client::request`].
    pub fn subscribe(&mut self, topics: Vec<Topic>) -> Result<Events<'_>, ClientError> {
        self.request(&Request::Subscribe { topics })?;
        Ok(self.events())
    }

    /// Events in arrival order, queued ones first; ends when the server
    /// closes the connection.
    pub fn events(&mut self) -> Events<'_> {
        Events { client: self }
    }

    /// The next event, a queued one first; `None` when none arrives within
    /// `limit`.
    ///
    /// # Errors
    ///
    /// [`ClientError::Closed`] when the server hangs up first; I/O and
    /// decoding failures.
    pub fn event_within(&mut self, limit: Duration) -> Result<Option<Event>, ClientError> {
        if let Some(event) = self.queued.pop_front() {
            return Ok(Some(event));
        }
        let event = self.event_before(Instant::now() + limit);
        self.stream.set_read_timeout(None)?;
        event
    }

    fn event_before(&mut self, deadline: Instant) -> Result<Option<Event>, ClientError> {
        let mut chunk = [0u8; 8192];
        loop {
            while let Some(line) = self.lines.pop().map_err(CodecError::from)? {
                let envelope: Envelope<Message> = JsonLines.decode(&line)?;
                if let Message::Event { event } = envelope.body {
                    return Ok(Some(event));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.stream.set_read_timeout(Some(left))?;
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(ClientError::Closed),
                Ok(n) => self.lines.push(&chunk[..n]),
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => return Err(err.into()),
            }
        }
    }

    fn read(&mut self) -> Result<Option<Envelope<Message>>, ClientError> {
        let mut chunk = [0u8; 8192];
        loop {
            if let Some(line) = self.lines.pop().map_err(CodecError::from)? {
                return Ok(Some(JsonLines.decode(&line)?));
            }
            let n = self.stream.read(&mut chunk)?;
            if n == 0 {
                return Ok(None);
            }
            self.lines.push(&chunk[..n]);
        }
    }
}

/// Iterator over a subscribed connection's events.
#[derive(Debug)]
pub struct Events<'a> {
    client: &'a mut Client,
}

impl Iterator for Events<'_> {
    type Item = Result<Event, ClientError>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(event) = self.client.queued.pop_front() {
            return Some(Ok(event));
        }
        loop {
            match self.client.read() {
                Ok(Some(Envelope {
                    body: Message::Event { event },
                    ..
                })) => return Some(Ok(event)),
                Ok(Some(_)) => {}
                Ok(None) => return None,
                Err(err) => return Some(Err(err)),
            }
        }
    }
}
