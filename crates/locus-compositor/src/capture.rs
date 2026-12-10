//! What a capture asks of a backend, writing pixels into a client's shm
//! buffer, and the captures both protocols (`screencopy`,
//! `image_copy_capture`) have waiting: for a frame of their source, then
//! for the GPU fence of their buffer, so a dmabuf is only read once the
//! blit reached it.

use std::time::Duration;

use locus_core::{Logical, OutputId, Rect, WindowId};
use smithay::backend::allocator::Buffer;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::utils::{Clock, Monotonic, Physical, Rectangle, Size};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::{BufferData, with_buffer_contents, with_buffer_contents_mut};
use tracing::debug;
use wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1;

use crate::frame::Frame;
use crate::handlers::{image_copy_capture, screencopy};
use crate::state::LocusState;

/// Where captured pixels go.
#[derive(Debug)]
pub(crate) enum CaptureTarget {
    /// A `wl_shm` buffer in `Xrgb8888` or `Argb8888`, the region's size.
    Shm(WlBuffer),
    Dmabuf(Dmabuf),
}

/// One capture of an output's frame or of a window.
#[derive(Debug)]
pub(crate) struct Capture {
    /// The part of the source, in its pixels.
    pub(crate) region: Rectangle<i32, Physical>,
    pub(crate) target: CaptureTarget,
    /// Whether the cursor is in the picture.
    pub(crate) cursor: bool,
}

/// The dmabufs captures can be written into.
#[derive(Clone, Debug)]
pub(crate) struct CaptureDmabuf {
    /// The render node's `dev_t`.
    pub(crate) device: u64,
    pub(crate) fourcc: u32,
    /// Modifiers the renderer both draws into and imports.
    pub(crate) modifiers: Vec<u64>,
}

/// What a capture is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Output(OutputId),
    Window(WindowId),
}

/// Who hears how a capture went.
#[derive(Clone, Debug)]
pub(crate) enum Answer {
    Screencopy {
        frame: ZwlrScreencopyFrameV1,
        /// Waits for a frame with damage and reports it.
        damage: bool,
    },
    ImageCopy(ExtImageCopyCaptureFrameV1),
}

impl Answer {
    fn id(&self) -> ObjectId {
        match self {
            Self::Screencopy { frame, .. } => frame.id(),
            Self::ImageCopy(frame) => frame.id(),
        }
    }

    /// The buffer holds the source's `size` pixels as of `time`.
    fn ready(&self, size: Size<i32, Physical>, time: Duration) {
        match self {
            Self::Screencopy { frame, damage } => {
                screencopy::send_ready(frame, damage.then_some(size), time);
            }
            Self::ImageCopy(frame) => image_copy_capture::send_ready(frame, size, time),
        }
    }

    fn failed(&self) {
        match self {
            Self::Screencopy { frame, .. } => frame.failed(),
            Self::ImageCopy(frame) => image_copy_capture::send_failed(frame),
        }
    }
}

/// A capture waiting for its source's next frame.
#[derive(Debug)]
pub(crate) struct Pending {
    pub(crate) answer: Answer,
    pub(crate) source: Source,
    pub(crate) capture: Capture,
}

/// A capture whose `ready` waits for the GPU to finish its buffer.
#[derive(Debug)]
struct Fenced {
    answer: Answer,
    source: Source,
    size: Size<i32, Physical>,
    time: Duration,
    token: RegistrationToken,
}

#[derive(Debug, Default)]
pub(crate) struct Captures {
    pub(crate) pending: Vec<Pending>,
    fenced: Vec<Fenced>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptureError {
    #[error("this backend cannot capture")]
    Unsupported,
    #[error("the buffer is not a shm buffer of the right size and format")]
    Buffer,
    #[error("{0}")]
    Renderer(String),
}

/// The shm formats captures accept; the first is the one offered.
pub(crate) const SHM_FORMATS: [Format; 2] = [Format::Xrgb8888, Format::Argb8888];

/// `buffer` as a capture target when it is the capture's size and a
/// format it was offered in.
pub(crate) fn target(buffer: &WlBuffer, size: Size<i32, Physical>) -> Option<CaptureTarget> {
    if let Ok(dmabuf) = get_dmabuf(buffer) {
        let fits = dmabuf.width() == u32::try_from(size.w).ok()?
            && dmabuf.height() == u32::try_from(size.h).ok()?;
        return fits.then(|| CaptureTarget::Dmabuf(dmabuf.clone()));
    }
    let fits = with_buffer_contents(buffer, |_, _, data| {
        SHM_FORMATS.contains(&data.format)
            && data.width == size.w
            && data.height == size.h
            && data.stride >= size.w * 4
    })
    .ok()?;
    fits.then(|| CaptureTarget::Shm(buffer.clone()))
}

impl LocusState {
    /// Output `id` rendered `frame`: captures of it that are due are made.
    pub(crate) fn run_captures(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        frame: &Frame,
        damaged: bool,
    ) {
        if damaged {
            self.image_copy.source_changed(Source::Output(id));
        }
        let background = self.shell.appearance.background;
        let due = self.take_due(|state, pending| {
            pending.source == Source::Output(id)
                && match &pending.answer {
                    Answer::Screencopy { damage, .. } => damaged || !damage,
                    Answer::ImageCopy(frame) => state.image_copy_due(frame),
                }
        });
        for pending in due {
            let result =
                self.backend
                    .capture(id, output, rect, background, frame, &pending.capture);
            self.captured(pending, result);
        }
    }

    /// Takes the waiting captures `due` picks.
    pub(crate) fn take_due(&mut self, due: impl Fn(&Self, &Pending) -> bool) -> Vec<Pending> {
        let (ready, waiting) = std::mem::take(&mut self.captures.pending)
            .into_iter()
            .partition(|pending| due(self, pending));
        self.captures.pending = waiting;
        ready
    }

    /// Answers a capture the backend made: `ready` once its fence is
    /// reached, or `failed`.
    pub(crate) fn captured(&mut self, pending: Pending, result: Result<SyncPoint, CaptureError>) {
        match result {
            Ok(sync) => {
                if let Answer::ImageCopy(frame) = &pending.answer {
                    self.image_copy.captured(&frame.id());
                }
                self.ready_after(pending, &sync);
            }
            Err(err) => {
                debug!(%err, "capture failed");
                pending.answer.failed();
            }
        }
    }

    /// Sends `ready` once `sync` is reached: now, from a loop source on
    /// its fence, or after waiting for it when it has no fd.
    fn ready_after(&mut self, pending: Pending, sync: &SyncPoint) {
        let Pending {
            answer,
            source,
            capture,
        } = pending;
        let time: Duration = Clock::<Monotonic>::new().now().into();
        let size = capture.region.size;
        if sync.is_reached() {
            answer.ready(size, time);
            return;
        }
        let wait = || {
            if let Err(err) = sync.wait() {
                debug!(?err, "capture fence wait");
            }
        };
        let Some(fd) = sync.export() else {
            wait();
            answer.ready(size, time);
            return;
        };
        let id = answer.id();
        let inserted = self.handle.insert_source(
            Generic::new(fd, Interest::READ, Mode::OneShot),
            move |_, _, state| {
                if let Some(fenced) = state.captures.take_fenced(&id) {
                    fenced.answer.ready(fenced.size, fenced.time);
                }
                Ok(PostAction::Remove)
            },
        );
        match inserted {
            Ok(token) => self.captures.fenced.push(Fenced {
                answer,
                source,
                size,
                time,
                token,
            }),
            Err(err) => {
                debug!(%err, "capture fence source");
                wait();
                answer.ready(size, time);
            }
        }
    }

    /// Forgets the unanswered capture of frame object `id`; `false` when
    /// there is none.
    pub(crate) fn forget_capture(&mut self, id: &ObjectId) -> bool {
        if self.captures.take_pending(id).is_some() {
            return true;
        }
        let Some(fenced) = self.captures.take_fenced(id) else {
            return false;
        };
        self.handle.remove(fenced.token);
        true
    }

    /// Fails every waiting screencopy of output `id`, or of every output,
    /// and every captured one still waiting for its fence. Image copy
    /// captures wait or end with their session instead.
    pub(crate) fn fail_screencopies(&mut self, id: Option<OutputId>) {
        let hit = |answer: &Answer, source: Source| {
            matches!(answer, Answer::Screencopy { .. })
                && id.is_none_or(|id| source == Source::Output(id))
        };
        let captures = &mut self.captures;
        let answers: Vec<Answer> = captures
            .pending
            .iter()
            .map(|pending| (&pending.answer, pending.source))
            .chain(captures.fenced.iter().map(|f| (&f.answer, f.source)))
            .filter(|(answer, source)| hit(answer, *source))
            .map(|(answer, _)| answer.clone())
            .collect();
        for answer in answers {
            self.forget_capture(&answer.id());
            answer.failed();
        }
    }
}

impl Captures {
    /// Takes the capture of frame object `id` that still waits for its
    /// source.
    pub(crate) fn take_pending(&mut self, id: &ObjectId) -> Option<Pending> {
        let index = self.pending.iter().position(|p| p.answer.id() == *id)?;
        Some(self.pending.remove(index))
    }

    fn take_fenced(&mut self, id: &ObjectId) -> Option<Fenced> {
        let index = self.fenced.iter().position(|f| f.answer.id() == *id)?;
        Some(self.fenced.swap_remove(index))
    }
}

/// `time` as a protocol's high and low seconds and nanoseconds.
pub(crate) fn timestamp(time: Duration) -> (u32, u32, u32) {
    let secs = time.as_secs();
    (
        u32::try_from(secs >> 32).unwrap_or(0),
        u32::try_from(secs & 0xffff_ffff).unwrap_or(0),
        time.subsec_nanos(),
    )
}

/// Copies `rows` (`width × 4` bytes each, top first, in the buffer's
/// format) into `buffer`, honouring its stride.
pub(crate) fn write_shm(
    buffer: &WlBuffer,
    width: usize,
    rows: impl Iterator<Item = Vec<u8>>,
) -> Result<(), CaptureError> {
    let rows: Vec<Vec<u8>> = rows.collect();
    with_buffer_contents_mut(buffer, |ptr, len, data| {
        let offsets = row_offsets(data, width, rows.len(), len).ok_or(CaptureError::Buffer)?;
        for (row, offset) in rows.iter().zip(offsets) {
            let n = row.len().min(width * 4);
            // SAFETY: `row_offsets` keeps every write inside the pool's
            // `len` bytes, which Smithay maps for the duration of this
            // closure; the source is our own buffer, so they never
            // overlap. The client may write the same memory meanwhile,
            // which only garbles its own picture.
            #[allow(unsafe_code)]
            unsafe {
                std::ptr::copy_nonoverlapping(row.as_ptr(), ptr.add(offset), n);
            }
        }
        Ok(())
    })
    .map_err(|_| CaptureError::Buffer)?
}

/// Where each of `height` rows of `width` pixels starts in a pool of
/// `len` bytes; `None` when the buffer is too small for them.
fn row_offsets(data: BufferData, width: usize, height: usize, len: usize) -> Option<Vec<usize>> {
    let offset = usize::try_from(data.offset).ok()?;
    let stride = usize::try_from(data.stride).ok()?;
    let buffer_height = usize::try_from(data.height).ok()?;
    let buffer_width = usize::try_from(data.width).ok()?;
    if buffer_width < width || buffer_height < height || stride < width * 4 {
        return None;
    }
    let offsets: Vec<usize> = (0..height).map(|row| offset + row * stride).collect();
    let last = offsets.last().map_or(0, |start| start + width * 4);
    (last <= len).then_some(offsets)
}

/// A `width × 4` byte row of `[b, g, r, a]` pixels: `Xrgb8888` and
/// `Argb8888` in memory, little endian.
pub(crate) fn solid_row(width: usize, [r, g, b]: [u8; 3]) -> Vec<u8> {
    [b, g, r, 0xff].repeat(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(width: i32, height: i32, stride: i32, offset: i32) -> BufferData {
        BufferData {
            offset,
            width,
            height,
            stride,
            format: Format::Xrgb8888,
        }
    }

    #[test]
    fn rows_stay_inside_the_pool() {
        assert_eq!(
            row_offsets(data(2, 2, 12, 4), 2, 2, 4 + 12 + 8),
            Some(vec![4, 16])
        );
        assert_eq!(
            row_offsets(data(2, 2, 12, 4), 2, 2, 23),
            None,
            "pool too small"
        );
        assert_eq!(
            row_offsets(data(2, 2, 4, 0), 2, 2, 64),
            None,
            "stride too small"
        );
        assert_eq!(
            row_offsets(data(1, 2, 8, 0), 2, 2, 64),
            None,
            "buffer too narrow"
        );
    }

    #[test]
    fn solid_rows_are_bgra() {
        assert_eq!(solid_row(2, [1, 2, 3]), [3, 2, 1, 255, 3, 2, 1, 255]);
    }
}
