//! `ext_image_copy_capture_v1` (`xdg-desktop-portal-wlr`), on the
//! generated server bindings: Smithay has no implementation.
//!
//! A session captures one source (`image_capture_source`) and keeps a
//! `changed` flag: set when it is created and by every change of the
//! source, cleared by a capture. A `capture` with the flag set is served
//! at once, any other at the next change, so the last change before the
//! source goes idle is never lost. Every capture copies and reports the
//! whole buffer.
//!
//! Buffer constraints go out when a session is created and again when its
//! source changes size; a frame waiting with the old size fails after
//! them. While the session is locked, the output is off or the VT is in
//! the background a frame waits and hears nothing. A source that is gone
//! stops its sessions.
//!
//! A window is captured alone, whatever covers it or wherever it is, at
//! its geometry × the scale of its workspace's output. While a session
//! captures it, a hidden window is not told `suspended` and gets frame
//! callbacks after each capture and while one waits, or its client would
//! stop drawing.
//!
//! Cursor sessions are accepted and stopped at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use locus_core::{
    Logical, OutputId, OwnerSnapshot, Point, StateSnapshot, WindowId, WorkspaceSnapshot,
};
use smithay::desktop::find_popup_root_surface;
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1},
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::utils::{Physical, Rectangle, Size};
use smithay::wayland::compositor::{get_parent, is_sync_subsurface};
use tracing::debug;

use super::image_capture_source;
use crate::backend::AnyBackend;
use crate::capture::{self, Answer, Capture, Pending, SHM_FORMATS, Source};
use crate::convert;
use crate::frame::{self, CursorDraw};
use crate::state::{LocusState, OutputEntry};

/// Names a session's record: frames outlive the session object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SessionId(u64);

#[derive(Debug)]
struct Session {
    id: SessionId,
    resource: ExtImageCopyCaptureSessionV1,
    /// `None` once stopped.
    source: Option<Source>,
    cursor: bool,
    /// The buffer size last sent.
    size: Size<i32, Physical>,
    /// A window's scale; kept while no output is its own.
    scale: f64,
    changed: bool,
    /// The cursor over a captured window, as last seen.
    pointer: Option<(Point<Logical>, CursorImageStatus)>,
    frame: Option<SessionFrame>,
    /// The client destroyed the session object; the record goes with its
    /// frame.
    destroyed: bool,
}

#[derive(Debug)]
struct SessionFrame {
    resource: ExtImageCopyCaptureFrameV1,
    buffer: Option<WlBuffer>,
    captured: bool,
}

#[derive(Debug)]
pub(crate) struct ImageCopyState {
    sessions: Vec<Session>,
    next: u64,
}

impl ImageCopyState {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<LocusState, ExtImageCopyCaptureManagerV1, ()>(1, ());
        image_capture_source::create_globals(display);
        Self {
            sessions: Vec::new(),
            next: 0,
        }
    }

    fn next_id(&mut self) -> SessionId {
        self.next += 1;
        SessionId(self.next)
    }

    fn get_mut(&mut self, id: SessionId) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.id == id)
    }

    fn of_frame(&mut self, frame: &ObjectId) -> Option<&mut Session> {
        self.sessions
            .iter_mut()
            .find(|session| session.holds(frame))
    }

    /// `source` shows something new.
    pub(crate) fn source_changed(&mut self, source: Source) {
        for session in &mut self.sessions {
            session.changed |= session.source == Some(source);
        }
    }

    /// Something about the windows changed that names none of them.
    pub(crate) fn windows_changed(&mut self) {
        for session in &mut self.sessions {
            session.changed |= matches!(session.source, Some(Source::Window(_)));
        }
    }

    /// The cursor surface drew something new.
    pub(crate) fn cursor_changed(&mut self) {
        for session in &mut self.sessions {
            session.changed |= session.pointer.is_some();
        }
    }

    /// Whether a session captures window `id`.
    pub(crate) fn captures_window(&self, id: WindowId) -> bool {
        self.sessions
            .iter()
            .any(|session| !session.destroyed && session.source == Some(Source::Window(id)))
    }

    fn has_windows(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| matches!(session.source, Some(Source::Window(_))))
    }

    /// Captures may go on after a pause: every source may have changed.
    pub(crate) fn all_changed(&mut self) {
        for session in &mut self.sessions {
            session.changed = true;
        }
    }

    /// The session of `frame` was captured as it is now.
    pub(crate) fn captured(&mut self, frame: &ObjectId) {
        if let Some(session) = self.of_frame(frame) {
            session.changed = false;
        }
    }
}

impl Session {
    fn holds(&self, frame: &ObjectId) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|f| f.resource.id() == *frame)
    }
}

pub(crate) fn send_ready(
    frame: &ExtImageCopyCaptureFrameV1,
    size: Size<i32, Physical>,
    time: Duration,
) {
    if !frame.is_alive() {
        return;
    }
    frame.transform(Transform::Normal);
    frame.damage(0, 0, size.w, size.h);
    let (high, low, nanos) = capture::timestamp(time);
    frame.presentation_time(high, low, nanos);
    frame.ready();
}

pub(crate) fn send_failed(frame: &ExtImageCopyCaptureFrameV1) {
    frame.failed(FailureReason::Unknown);
}

/// One batch of buffer constraints.
fn send_constraints(
    session: &ExtImageCopyCaptureSessionV1,
    size: Size<i32, Physical>,
    backend: &AnyBackend,
) {
    session.buffer_size(
        u32::try_from(size.w).unwrap_or(0),
        u32::try_from(size.h).unwrap_or(0),
    );
    for format in SHM_FORMATS {
        session.shm_format(format);
    }
    if let Some(dmabuf) = backend.capture_dmabuf() {
        session.dmabuf_device(dmabuf.device.to_ne_bytes().to_vec());
        let modifiers = dmabuf
            .modifiers
            .iter()
            .flat_map(|modifier| modifier.to_ne_bytes())
            .collect();
        session.dmabuf_format(dmabuf.fourcc, modifiers);
    }
    session.done();
}

/// The size in pixels and the scale of what a session captures.
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    size: Size<i32, Physical>,
    scale: f64,
}

/// The output of `id`'s workspace, of the window or scratchpad a dialog
/// belongs to, or the one a scratchpad is open on.
fn home_output(snapshot: &StateSnapshot, id: WindowId) -> Option<OutputId> {
    let mut id = id;
    for _ in 0..=snapshot.overlays.len() {
        let owner = snapshot.overlays.iter().find(|o| o.window == id);
        match owner.map(|overlay| &overlay.owner) {
            Some(OwnerSnapshot::Window(parent)) => id = *parent,
            Some(OwnerSnapshot::Workspace { output, .. }) => return *output,
            Some(OwnerSnapshot::Scratchpad(name)) => {
                return snapshot
                    .scratchpads
                    .iter()
                    .find(|p| p.name == *name)?
                    .output;
            }
            None => {
                let on = |ws: &&WorkspaceSnapshot| ws.columns.iter().any(|c| c.window == id);
                if let Some(workspace) = snapshot.workspaces.iter().find(on) {
                    return workspace.output;
                }
                let pads = &snapshot.scratchpads;
                return pads.iter().find(|p| p.window == Some(id))?.output;
            }
        }
    }
    None
}

impl LocusState {
    /// Records a session on `source` and sends its constraints, or
    /// `stopped` when there is nothing to capture.
    fn start_session(
        &mut self,
        id: SessionId,
        resource: ExtImageCopyCaptureSessionV1,
        source: Option<Source>,
        cursor: bool,
    ) {
        let snapshot = matches!(source, Some(Source::Window(_))).then(|| self.wm.snapshot());
        let shape = source.and_then(|source| self.shape(source, snapshot.as_ref(), None));
        match shape {
            Some(shape) => send_constraints(&resource, shape.size, &self.backend),
            None => resource.stopped(),
        }
        let source = source.filter(|_| shape.is_some());
        let shape = shape.unwrap_or_default();
        self.image_copy.sessions.push(Session {
            id,
            resource,
            source,
            cursor,
            size: shape.size,
            scale: shape.scale,
            changed: true,
            pointer: None,
            frame: None,
            destroyed: false,
        });
        if let Some(Source::Window(window)) = source {
            self.update_suspended(window);
        }
    }

    /// What a capture of `source` looks like now; `None` when it is gone.
    /// A window has the scale of its workspace's output (`snapshot`), else
    /// of `last`, else of the focused output.
    fn shape(
        &self,
        source: Source,
        snapshot: Option<&StateSnapshot>,
        last: Option<f64>,
    ) -> Option<Shape> {
        let scale_of = |entry: &OutputEntry| entry.output.current_scale().fractional_scale();
        match source {
            Source::Output(id) => {
                let entry = self.outputs.iter().find(|entry| entry.id == id)?;
                let mode = entry.output.current_mode()?.size;
                Some(Shape {
                    size: (mode.w, mode.h).into(),
                    scale: scale_of(entry),
                })
            }
            Source::Window(id) => {
                let entry = self.windows.by_id(id).filter(|entry| entry.has_buffer)?;
                let scale = snapshot
                    .and_then(|snapshot| self.window_home(snapshot, id))
                    .map(scale_of)
                    .or(last)
                    .or_else(|| self.focused_output().map(scale_of))
                    .unwrap_or(1.0);
                let size = entry.window.geometry().size;
                let pixels = |v: i32| convert::round(f64::from(v) * scale).max(1);
                Some(Shape {
                    size: (pixels(size.w), pixels(size.h)).into(),
                    scale,
                })
            }
        }
    }

    /// The output window `id` belongs to, shown or not.
    fn window_home(&self, snapshot: &StateSnapshot, id: WindowId) -> Option<&OutputEntry> {
        let output = home_output(snapshot, id)?;
        self.outputs.iter().find(|entry| entry.id == output)
    }

    /// Stops sessions whose source is gone, sends new constraints to those
    /// whose source changed size and marks windows the cursor moved on.
    /// Runs each loop turn before frames render, so no capture is made
    /// into a buffer of the old size.
    pub(crate) fn update_image_copy(&mut self) {
        let snapshot = self.image_copy.has_windows().then(|| self.wm.snapshot());
        let cursor = snapshot.as_ref().and_then(|_| self.cursor_window());
        for index in 0..self.image_copy.sessions.len() {
            let session = &self.image_copy.sessions[index];
            let Some(source) = session.source else {
                continue;
            };
            let shape = self.shape(source, snapshot.as_ref(), Some(session.scale));
            let session = &mut self.image_copy.sessions[index];
            let frame = session.frame.as_ref().map(|frame| frame.resource.clone());
            let Some(shape) = shape else {
                session.source = None;
                if !session.destroyed {
                    session.resource.stopped();
                }
                if let Some(frame) = frame
                    && self.forget_capture(&frame.id())
                {
                    frame.failed(FailureReason::Stopped);
                }
                continue;
            };
            let pointer = cursor
                .filter(|(window, _)| session.cursor && source == Source::Window(*window))
                .map(|(_, at)| (at, self.cursor_status.clone()));
            if pointer != session.pointer {
                session.pointer = pointer;
                session.changed = true;
            }
            session.scale = shape.scale;
            if shape.size == session.size {
                continue;
            }
            debug!(?source, size = ?shape.size, "captured source resized");
            session.size = shape.size;
            session.changed = true;
            if !session.destroyed {
                send_constraints(&session.resource, shape.size, &self.backend);
            }
            if let Some(frame) = frame
                && self.captures.take_pending(&frame.id()).is_some()
            {
                frame.failed(FailureReason::BufferConstraints);
            }
        }
    }

    /// `surface` committed: the captured window it belongs to, itself or
    /// through a popup, changed.
    pub(crate) fn captured_window_commit(&mut self, surface: &WlSurface) {
        if !self.image_copy.has_windows() || is_sync_subsurface(surface) {
            return;
        }
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if let Some(popup) = self.popups.find_popup(&root) {
            let Ok(parent) = find_popup_root_surface(&popup) else {
                return;
            };
            root = parent;
        }
        if let Some(id) = self.windows.id_of(&root) {
            self.image_copy.source_changed(Source::Window(id));
        }
    }

    /// Makes the window captures that are due. Runs at the end of each
    /// loop turn: windows are drawn for them whether or not an output
    /// shows them.
    pub(crate) fn run_window_captures(&mut self) {
        let window = |pending: &Pending| match (&pending.answer, pending.source) {
            (Answer::ImageCopy(_), Source::Window(id)) => Some(id),
            _ => None,
        };
        if self.locked()
            || !self.backend.can_capture()
            || !self.captures.pending.iter().any(|p| window(p).is_some())
        {
            return;
        }
        let snapshot = self.wm.snapshot();
        let powered = |state: &Self, id: WindowId| {
            state
                .window_home(&snapshot, id)
                .is_none_or(|entry| entry.powered)
        };
        let ready = self.take_due(|state, pending| match &pending.answer {
            Answer::ImageCopy(frame) => {
                window(pending).is_some_and(|id| powered(state, id)) && state.image_copy_due(frame)
            }
            Answer::Screencopy { .. } => false,
        });
        // A window hidden after its last capture may still wait for a
        // callback no output will send; without it nothing would change.
        for id in self.captures.pending.iter().filter_map(window) {
            if powered(self, id) {
                self.hidden_window_frame(id, &snapshot);
            }
        }
        let background = self.shell.appearance.background;
        for pending in ready {
            let Source::Window(id) = pending.source else {
                continue;
            };
            let Answer::ImageCopy(frame) = &pending.answer else {
                continue;
            };
            let Some(session) = self.image_copy.of_frame(&frame.id()) else {
                continue;
            };
            let (scale, cursor) = (session.scale, session.pointer.as_ref().map(|(at, _)| *at));
            let Some(picture) = frame::window_picture(self, id, scale, cursor) else {
                self.captures.pending.push(pending);
                continue;
            };
            let result = self
                .backend
                .capture_window(background, &picture, &pending.capture);
            self.captured(pending, result);
            if picture.cursor.as_ref().is_some_and(CursorDraw::animated) {
                self.image_copy.source_changed(Source::Window(id));
            }
            self.hidden_window_frame(id, &snapshot);
        }
    }

    /// Frame callbacks for a captured window no output draws, so its
    /// client goes on drawing.
    fn hidden_window_frame(&self, id: WindowId, snapshot: &StateSnapshot) {
        let drawn = |entry: &OutputEntry| entry.powered && entry.drawn.contains(&id);
        if self.outputs.iter().any(drawn) {
            return;
        }
        let output = self
            .window_home(snapshot, id)
            .or_else(|| self.focused_output())
            .map(|entry| entry.output.clone());
        if let (Some(entry), Some(output)) = (self.windows.by_id(id), output) {
            let elapsed = self.started.elapsed();
            entry
                .window
                .send_frame(&output, elapsed, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
        }
    }

    /// Whether a frame its source shows now can answer `frame`.
    pub(crate) fn image_copy_due(&self, frame: &ExtImageCopyCaptureFrameV1) -> bool {
        !self.locked()
            && self.backend.can_capture()
            && self
                .image_copy
                .sessions
                .iter()
                .any(|session| session.changed && session.holds(&frame.id()))
    }

    fn capture_frame(&mut self, id: SessionId, frame: &ExtImageCopyCaptureFrameV1) {
        let Some(session) = self.image_copy.get_mut(id) else {
            return;
        };
        let Some(buffer) = session
            .frame
            .as_mut()
            .filter(|held| held.resource == *frame)
            .and_then(|held| {
                held.captured = held.buffer.is_some();
                held.buffer.clone()
            })
        else {
            frame.post_error(
                ext_image_copy_capture_frame_v1::Error::NoBuffer,
                "capture without a buffer",
            );
            return;
        };
        let Some(source) = session.source else {
            frame.failed(FailureReason::Stopped);
            return;
        };
        let Some(target) = capture::target(&buffer, session.size) else {
            debug!("image copy buffer of the wrong size or format");
            frame.failed(FailureReason::BufferConstraints);
            return;
        };
        let changed = session.changed;
        self.captures.pending.push(Pending {
            answer: Answer::ImageCopy(frame.clone()),
            source,
            capture: Capture {
                region: Rectangle::from_size(session.size),
                target,
                cursor: session.cursor,
            },
        });
        if let Source::Output(output) = source
            && changed
        {
            self.schedule_frame(output);
        }
    }
}

impl GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for LocusState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ExtImageCopyCaptureManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ExtImageCopyCaptureManagerV1,
        request: ext_image_copy_capture_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_image_copy_capture_manager_v1::Request::CreateSession {
                session,
                source,
                options,
            } => {
                let id = state.image_copy.next_id();
                let session = data_init.init(session, id);
                let WEnum::Value(options) = options else {
                    manager.post_error(
                        ext_image_copy_capture_manager_v1::Error::InvalidOption,
                        "unknown option",
                    );
                    return;
                };
                let source = image_capture_source::source(&source);
                state.start_session(id, session, source, options.contains(Options::PaintCursors));
            }
            ext_image_copy_capture_manager_v1::Request::CreatePointerCursorSession {
                session,
                ..
            } => {
                data_init.init(session, CursorSession::default());
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, SessionId> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ExtImageCopyCaptureSessionV1,
        request: ext_image_copy_capture_session_v1::Request,
        id: &SessionId,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let ext_image_copy_capture_session_v1::Request::CreateFrame { frame } = request else {
            return;
        };
        let frame = data_init.init(frame, *id);
        let Some(session) = state.image_copy.get_mut(*id) else {
            return;
        };
        if session.frame.is_some() {
            resource.post_error(
                ext_image_copy_capture_session_v1::Error::DuplicateFrame,
                "the previous frame still exists",
            );
            return;
        }
        session.frame = Some(SessionFrame {
            resource: frame,
            buffer: None,
            captured: false,
        });
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        _resource: &ExtImageCopyCaptureSessionV1,
        id: &SessionId,
    ) {
        let source = state.image_copy.get_mut(*id).and_then(|s| s.source);
        state.image_copy.sessions.retain_mut(|session| {
            session.destroyed |= session.id == *id;
            session.id != *id || session.frame.is_some()
        });
        if let Some(Source::Window(window)) = source {
            state.update_suspended(window);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, SessionId> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        frame: &ExtImageCopyCaptureFrameV1,
        request: ext_image_copy_capture_frame_v1::Request,
        id: &SessionId,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_frame_v1::{Error, Request};
        if matches!(request, Request::Destroy) {
            return;
        }
        let Some(held) = state
            .image_copy
            .get_mut(*id)
            .and_then(|session| session.frame.as_mut())
            .filter(|held| held.resource == *frame)
        else {
            return;
        };
        if held.captured {
            frame.post_error(Error::AlreadyCaptured, "frame already captured");
            return;
        }
        match request {
            Request::AttachBuffer { buffer } => held.buffer = Some(buffer),
            Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => {
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    frame.post_error(Error::InvalidBufferDamage, "damage outside the buffer");
                }
            }
            Request::Capture => state.capture_frame(*id, frame),
            _ => {}
        }
    }

    /// A picture that was made but never reached the client counts as not
    /// captured.
    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        frame: &ExtImageCopyCaptureFrameV1,
        id: &SessionId,
    ) {
        let object = frame.id();
        let unseen =
            state.captures.take_pending(&object).is_none() && state.forget_capture(&object);
        state.image_copy.sessions.retain_mut(|session| {
            if session.id != *id || !session.holds(&object) {
                return true;
            }
            session.frame = None;
            session.changed |= unseen;
            !session.destroyed
        });
    }
}

/// Whether a cursor session's capture session was handed out.
#[derive(Debug, Default)]
pub(crate) struct CursorSession(AtomicBool);

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, CursorSession> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ExtImageCopyCaptureCursorSessionV1,
        request: ext_image_copy_capture_cursor_session_v1::Request,
        data: &CursorSession,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let ext_image_copy_capture_cursor_session_v1::Request::GetCaptureSession { session } =
            request
        else {
            return;
        };
        let id = state.image_copy.next_id();
        let session = data_init.init(session, id);
        if data.0.swap(true, Ordering::Relaxed) {
            resource.post_error(
                ext_image_copy_capture_cursor_session_v1::Error::DuplicateSession,
                "the capture session was already created",
            );
            return;
        }
        state.start_session(id, session, None, false);
    }
}
