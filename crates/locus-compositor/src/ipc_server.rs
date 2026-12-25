use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use locus_core::{Action, StateChange};
use locus_ipc::{
    Codec, Envelope, ErrorCode, Event, IpcError, JsonLines, LineBuffer, Message, Request, Topic,
    ToplevelState, ToplevelStatus,
};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_server::Resource;
use tracing::{debug, error, info, warn};

use crate::CompositorError;
use crate::state::LocusState;

/// Outgoing bytes a connection may have queued before it is dropped as a
/// client that stopped reading.
pub(crate) const OUT_CAP: usize = 4 << 20;

/// Bytes read from one connection per wakeup, so one busy client cannot
/// starve the loop.
const READ_BUDGET: usize = 64 << 10;

/// The listening socket; its file is removed on drop.
struct Listener {
    path: PathBuf,
    socket: UnixListener,
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_file(&self.path) {
            warn!(path = %self.path.display(), %err, "removing the IPC socket");
        }
    }
}

struct Conn {
    stream: UnixStream,
    lines: LineBuffer,
    out: Vec<u8>,
    topics: BTreeSet<Topic>,
    read: Option<RegistrationToken>,
    write: Option<RegistrationToken>,
    /// No more requests are read; dropped once its output is written,
    /// unless it is subscribed.
    read_closed: bool,
    /// Dropped once its output is written, subscribed or not.
    closing: bool,
}

impl Conn {
    fn wants(&self, topic: Topic) -> bool {
        self.topics.contains(&Topic::All) || self.topics.contains(&topic)
    }
}

/// The IPC side of [`LocusState`]: the listener and every connection.
/// Sources are registered on duplicated descriptors, so the sockets stay
/// here and every callback only names a connection id.
#[derive(Default)]
pub(crate) struct IpcServer {
    listener: Option<Listener>,
    conns: BTreeMap<u64, Conn>,
    next_id: u64,
    /// Sources to remove at the end of the loop turn, outside dispatch.
    retired: Vec<RegistrationToken>,
    /// Bar texts set over IPC; kept here so a restarted bar gets them.
    bar_texts: BTreeMap<String, String>,
}

impl IpcServer {
    pub(crate) fn path(&self) -> Option<&Path> {
        self.listener.as_ref().map(|l| l.path.as_path())
    }

    #[cfg_attr(
        not(feature = "test-support"),
        allow(dead_code, reason = "tests count connections")
    )]
    pub(crate) fn len(&self) -> usize {
        self.conns.len()
    }

    fn drop_conn(&mut self, id: u64) {
        if let Some(conn) = self.conns.remove(&id) {
            self.retired.extend(conn.read);
            self.retired.extend(conn.write);
            debug!(conn = id, "ipc connection closed");
        }
    }

    /// Appends one line to `id`'s output, dropping the connection past
    /// [`OUT_CAP`].
    fn queue(&mut self, id: u64, line: &[u8]) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        conn.out.extend_from_slice(line);
        if conn.out.len() > OUT_CAP {
            warn!(
                conn = id,
                queued = conn.out.len(),
                "ipc client is not reading; disconnected"
            );
            self.drop_conn(id);
        }
    }

    fn send(&mut self, id: u64, envelope: &Envelope<Message>) {
        let mut line = Vec::new();
        match JsonLines.encode(envelope, &mut line) {
            Ok(()) => self.queue(id, &line),
            Err(err) => error!(conn = id, %err, "encoding an ipc message"),
        }
    }
}

/// `dir` exists, is a directory owned by this user and closed to everyone
/// else; it is created `0700` if missing.
fn prepare_dir(dir: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    // std exposes no getuid; /proc/self belongs to the effective uid.
    let uid = fs::metadata("/proc/self")?.uid();
    if meta.uid() != uid {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!("{} belongs to uid {}, not {uid}", dir.display(), meta.uid()),
        ));
    }
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "{} has mode {mode:o}; other users could connect (expected 700)",
                dir.display()
            ),
        ));
    }
    Ok(())
}

/// Binds `path`, replacing a socket file nobody listens on.
fn bind(path: &Path) -> io::Result<UnixListener> {
    match UnixStream::connect(path) {
        Ok(_) => {
            return Err(io::Error::new(
                ErrorKind::AddrInUse,
                "another Locus is listening on it",
            ));
        }
        Err(err) if err.kind() == ErrorKind::ConnectionRefused => {
            info!(path = %path.display(), "removing a stale IPC socket");
            fs::remove_file(path)?;
        }
        Err(_) => {}
    }
    let socket = UnixListener::bind(path)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

fn dup(fd: &impl AsFd) -> io::Result<OwnedFd> {
    fd.as_fd().try_clone_to_owned()
}

impl LocusState {
    /// Listens for IPC clients at `path`.
    pub(crate) fn ipc_listen(&mut self, path: &Path) -> Result<(), CompositorError> {
        let fail = |source| CompositorError::Ipc {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            prepare_dir(dir).map_err(fail)?;
        }
        let socket = bind(path).map_err(fail)?;
        let fd = dup(&socket).map_err(fail)?;
        self.ipc.listener = Some(Listener {
            path: path.to_path_buf(),
            socket,
        });
        self.handle
            .insert_source(
                Generic::new(fd, Interest::READ, Mode::Level),
                |_, _, state| {
                    state.ipc_accept();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|err| fail(io::Error::other(err.to_string())))?;
        Ok(())
    }

    fn ipc_accept(&mut self) {
        loop {
            let Some(listener) = &self.ipc.listener else {
                return;
            };
            match listener.socket.accept() {
                Ok((stream, _)) => self.ipc_insert(stream),
                Err(err) if err.kind() == ErrorKind::WouldBlock => return,
                Err(err) => {
                    warn!(%err, "accepting an ipc connection");
                    return;
                }
            }
        }
    }

    /// Serves `stream` as a new connection.
    pub(crate) fn ipc_insert(&mut self, stream: UnixStream) {
        let id = self.ipc.next_id;
        self.ipc.next_id += 1;
        let source = stream
            .set_nonblocking(true)
            .and_then(|()| dup(&stream))
            .map_err(|err| err.to_string())
            .and_then(|fd| {
                self.handle
                    .insert_source(
                        Generic::new(fd, Interest::READ, Mode::Level),
                        move |_, _, state| {
                            state.ipc_readable(id);
                            Ok(PostAction::Continue)
                        },
                    )
                    .map_err(|err| err.to_string())
            });
        let read = match source {
            Ok(token) => token,
            Err(err) => {
                warn!(%err, "ipc connection rejected");
                return;
            }
        };
        debug!(conn = id, "ipc connection opened");
        self.ipc.conns.insert(
            id,
            Conn {
                stream,
                lines: LineBuffer::default(),
                out: Vec::new(),
                topics: BTreeSet::new(),
                read: Some(read),
                write: None,
                read_closed: false,
                closing: false,
            },
        );
    }

    fn ipc_readable(&mut self, id: u64) {
        let mut lines: Vec<Vec<u8>> = Vec::new();
        let mut too_long = false;
        {
            let Some(conn) = self.ipc.conns.get_mut(&id) else {
                return;
            };
            if conn.read_closed {
                return;
            }
            let mut chunk = [0u8; 8192];
            let mut budget = READ_BUDGET;
            while budget > 0 {
                match (&conn.stream).read(&mut chunk) {
                    Ok(0) => {
                        conn.read_closed = true;
                        break;
                    }
                    Ok(n) => {
                        conn.lines.push(&chunk[..n]);
                        budget = budget.saturating_sub(n);
                    }
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    Err(err) => {
                        debug!(conn = id, %err, "ipc read failed");
                        self.ipc.drop_conn(id);
                        return;
                    }
                }
            }
            loop {
                match conn.lines.pop() {
                    Ok(Some(line)) => lines.push(line),
                    Ok(None) => break,
                    Err(_) => {
                        too_long = true;
                        break;
                    }
                }
            }
            if too_long {
                conn.read_closed = true;
                conn.closing = true;
            }
            if conn.read_closed {
                self.ipc.retired.extend(conn.read.take());
            }
        }
        for line in lines {
            if !self.ipc.conns.contains_key(&id) {
                return;
            }
            self.ipc_request(id, &line);
        }
        if too_long {
            let error = IpcError::new(
                ErrorCode::RequestTooLarge,
                format!(
                    "a request line exceeds {} bytes; closing the connection",
                    locus_ipc::MAX_LINE
                ),
            );
            self.ipc
                .send(id, &Envelope::new(None, Message::Error(error)));
        }
    }

    /// Runs one request line from connection `id` and queues the reply.
    fn ipc_request(&mut self, id: u64, line: &[u8]) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let request = match locus_ipc::decode_request(line) {
            Ok(request) => request,
            Err(rejected) => {
                debug!(conn = id, error = %rejected.error, "ipc request rejected");
                self.ipc.send(
                    id,
                    &Envelope::new(rejected.id, Message::Error(rejected.error)),
                );
                return;
            }
        };
        debug!(conn = id, request = request.body.type_name(), "ipc request");
        let reply = match request.body {
            Request::Version => Message::Version {
                protocol: locus_ipc::PROTOCOL_VERSION,
                compositor: env!("CARGO_PKG_VERSION").to_owned(),
            },
            Request::State => Message::State {
                state: self.wm.snapshot(),
                xwayland: self.xwayland_status(),
                keyboard: self.keyboard_layout.clone(),
                toplevels: self.toplevel_statuses(),
                locked: self.locked(),
            },
            Request::Workspaces => Message::Workspaces {
                workspaces: locus_ipc::workspaces(&self.wm.snapshot()),
            },
            Request::Windows => Message::Windows {
                windows: locus_ipc::windows(&self.wm.snapshot()),
            },
            Request::Action { action } => self.ipc_action(action),
            Request::Subscribe { topics } => self.ipc_topics(id, |set| set.extend(topics)),
            Request::Unsubscribe { topics } => self.ipc_topics(id, |set| {
                if topics.contains(&Topic::All) {
                    set.clear();
                } else {
                    set.retain(|topic| !topics.contains(topic));
                }
            }),
            Request::SetBarText { name, text } => self.ipc_set_bar_text(name, text),
            Request::BarTexts => Message::BarTexts {
                texts: self.ipc.bar_texts.clone(),
            },
            Request::FrameStats { reset } => self.ipc_frame_stats(reset),
            Request::LogFilter { filter } => self.ipc_log_filter(filter.as_deref()),
            _ => Message::Error(IpcError::new(
                ErrorCode::Internal,
                "request not implemented by this server",
            )),
        };
        self.ipc.send(id, &Envelope::new(request.id, reply));
    }

    fn ipc_log_filter(&mut self, filter: Option<&str>) -> Message {
        if let Some(filter) = filter {
            if let Err(err) = self.log_control.set_filter(filter) {
                return Message::Error(IpcError::new(
                    ErrorCode::InvalidRequest,
                    format!("log filter {filter:?} not valid: {err}"),
                ));
            }
            info!(filter = %self.log_control.filter(), "log filter changed");
        }
        Message::LogFilter {
            filter: self.log_control.filter(),
        }
    }

    /// Every toplevel, placed ones by window id first.
    fn toplevel_statuses(&self) -> Vec<ToplevelStatus> {
        let mut toplevels: Vec<ToplevelStatus> = self
            .windows
            .all()
            .filter_map(|entry| {
                let toplevel = entry.toplevel()?;
                let surface = toplevel.wl_surface();
                let props = self.windows.props(toplevel);
                let pid = surface
                    .client()
                    .and_then(|client| client.get_credentials(&self.display).ok())
                    .and_then(|credentials| u32::try_from(credentials.pid).ok());
                let buffer = smithay::backend::renderer::utils::with_renderer_surface_state(
                    surface,
                    |state| state.buffer().is_some(),
                )
                .unwrap_or(false);
                let status = match entry.id {
                    None => ToplevelState::Unannounced,
                    Some(_) if entry.has_buffer => ToplevelState::Mapped,
                    Some(_) => ToplevelState::Pending,
                };
                Some(ToplevelStatus {
                    window: entry.id,
                    app_id: props.app_id,
                    title: props.title,
                    pid,
                    status,
                    configured: toplevel.is_initial_configure_sent(),
                    buffer,
                })
            })
            .collect();
        toplevels.sort_by(|a, b| {
            (a.window.is_none(), a.window, a.pid, &a.app_id).cmp(&(
                b.window.is_none(),
                b.window,
                b.pid,
                &b.app_id,
            ))
        });
        toplevels
    }

    fn ipc_frame_stats(&mut self, reset: bool) -> Message {
        let outputs = self
            .outputs
            .iter_mut()
            .filter_map(|entry| {
                let name = locus_core::OutputName::new(entry.output.name()).ok()?;
                let summary = entry.stats.summary(name);
                if reset {
                    entry.stats.reset();
                }
                Some(summary)
            })
            .collect();
        Message::FrameStats { outputs }
    }

    /// Runs `action` like a key binding; the reply follows its effects.
    /// While the session is locked only `power_outputs` runs (idle daemons
    /// blank a locked screen); nothing else may act behind the lock. `lock`
    /// is accepted until every output shows the lock, so `ok` always means
    /// that a `lock_changed` event is still to come.
    fn ipc_action(&mut self, action: Action) -> Message {
        let allowed = match action {
            Action::PowerOutputs(_) => true,
            Action::Lock => !self.lock_confirmed(),
            _ => !self.locked(),
        };
        if !allowed {
            return Message::Error(IpcError::new(ErrorCode::Locked, "the session is locked"));
        }
        let lock = action == Action::Lock;
        let needs_output = !matches!(
            action,
            Action::Spawn(_)
                | Action::Quit
                | Action::PowerOutputs(_)
                | Action::NextKeyboardLayout
                | Action::PrevKeyboardLayout
                | Action::Lock
        );
        if needs_output && self.outputs.is_empty() {
            return Message::Error(IpcError::new(ErrorCode::NoOutput, "no output is connected"));
        }
        self.handle(locus_wm::Event::Action(action));
        if lock && !self.locked() && self.locker.pid().is_none() {
            return Message::Error(IpcError::new(
                ErrorCode::Internal,
                "the lock screen could not be started; the log of Locus says why",
            ));
        }
        Message::Ok
    }

    fn ipc_topics(&mut self, id: u64, change: impl FnOnce(&mut BTreeSet<Topic>)) -> Message {
        let Some(conn) = self.ipc.conns.get_mut(&id) else {
            return Message::Ok;
        };
        change(&mut conn.topics);
        Message::Subscribed {
            topics: conn.topics.iter().copied().collect(),
        }
    }

    /// Stores or clears a bar text; subscribers hear only real changes.
    fn ipc_set_bar_text(&mut self, name: String, text: Option<String>) -> Message {
        if let Err(rule) = locus_ipc::check_bar_text(&name, text.as_deref()) {
            return Message::Error(IpcError::new(ErrorCode::InvalidRequest, rule));
        }
        let texts = &mut self.ipc.bar_texts;
        let changed = match &text {
            Some(text) => {
                if texts.get(&name) == Some(text) {
                    false
                } else {
                    if !texts.contains_key(&name) && texts.len() >= locus_ipc::BAR_TEXTS_MAX {
                        return Message::Error(IpcError::new(
                            ErrorCode::InvalidRequest,
                            format!(
                                "at most {} bar texts can be set; clear one first",
                                locus_ipc::BAR_TEXTS_MAX
                            ),
                        ));
                    }
                    texts.insert(name.clone(), text.clone());
                    true
                }
            }
            None => texts.remove(&name).is_some(),
        };
        if changed {
            self.ipc_send_event(Event::BarTextChanged { name, text });
        }
        Message::Ok
    }

    /// Sends `change` to every connection subscribed to its topic.
    pub(crate) fn ipc_broadcast(&mut self, change: StateChange) {
        self.ipc_send_event(Event::from(change));
    }

    pub(crate) fn ipc_send_event(&mut self, event: Event) {
        let topic = event.topic();
        let subscribers: Vec<u64> = self
            .ipc
            .conns
            .iter()
            .filter(|(_, conn)| conn.wants(topic))
            .map(|(&id, _)| id)
            .collect();
        if subscribers.is_empty() {
            return;
        }
        let mut line = Vec::new();
        if let Err(err) =
            JsonLines.encode(&Envelope::new(None, Message::Event { event }), &mut line)
        {
            error!(%err, "encoding an ipc event");
            return;
        }
        for id in subscribers {
            self.ipc.queue(id, &line);
        }
    }

    /// End of a loop turn: writes what every connection has queued, waits
    /// for writability where the socket is full, closes connections that
    /// are done and removes retired sources.
    pub(crate) fn ipc_flush(&mut self) {
        let ids: Vec<u64> = self.ipc.conns.keys().copied().collect();
        for id in ids {
            self.ipc_write(id);
            let Some(conn) = self.ipc.conns.get_mut(&id) else {
                continue;
            };
            if conn.out.is_empty() {
                self.ipc.retired.extend(conn.write.take());
                if conn.closing || (conn.read_closed && conn.topics.is_empty()) {
                    self.ipc.drop_conn(id);
                }
            } else if conn.write.is_none() {
                let source = dup(&conn.stream)
                    .map_err(|err| err.to_string())
                    .and_then(|fd| {
                        self.handle
                            .insert_source(
                                Generic::new(fd, Interest::WRITE, Mode::Level),
                                move |_, _, state| {
                                    state.ipc_write(id);
                                    Ok(PostAction::Continue)
                                },
                            )
                            .map_err(|err| err.to_string())
                    });
                match source {
                    Ok(token) => conn.write = Some(token),
                    Err(err) => {
                        warn!(conn = id, %err, "ipc write source not registered");
                        self.ipc.drop_conn(id);
                    }
                }
            }
        }
        for token in std::mem::take(&mut self.ipc.retired) {
            self.handle.remove(token);
        }
    }

    /// Writes as much of `id`'s output as the socket takes.
    fn ipc_write(&mut self, id: u64) {
        let Some(conn) = self.ipc.conns.get_mut(&id) else {
            return;
        };
        let mut written = 0;
        while written < conn.out.len() {
            match (&conn.stream).write(&conn.out[written..]) {
                Ok(0) => break,
                Ok(n) => written += n,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    debug!(conn = id, %err, "ipc write failed");
                    self.ipc.drop_conn(id);
                    return;
                }
            }
        }
        conn.out.drain(..written);
    }
}
