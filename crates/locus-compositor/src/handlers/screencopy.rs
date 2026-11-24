//! `zwlr_screencopy_manager_v1` v3 (`grim`, `wf-recorder`,
//! `xdg-desktop-portal-wlr`), on the generated server bindings: Smithay
//! has no implementation. A frame offers shm buffers (`Xrgb8888`,
//! `Argb8888`) and, with a GPU, a dmabuf at the output's pixel size (or
//! the region's); `copy` captures the output's next frame, `copy_with_damage`
//! the next frame that has damage, reported as the whole region. The
//! backend draws captures through the same element walk as the screen.
//! A locked session, an output that is off or gone, or a buffer of the
//! wrong size or format fails the frame. `ready` waits for the capture's
//! GPU fence on a loop source, so a dmabuf is only read once the blit
//! reached it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use locus_core::OutputId;
use smithay::backend::allocator::Buffer;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Clock, Monotonic, Physical, Rectangle, Size};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents;
use tracing::debug;
use wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
};

use crate::capture::{Capture, CaptureTarget, SHM_FORMATS};
use crate::convert;
use crate::frame::Frame;
use crate::state::LocusState;

const VERSION: u32 = 3;

/// A frame's output and region, fixed when it is created.
#[derive(Debug)]
pub(crate) struct FrameData {
    output: Option<OutputId>,
    /// In the output's pixels.
    region: Rectangle<i32, Physical>,
    cursor: bool,
    used: AtomicBool,
}

/// A `copy` waiting for its output's next frame.
#[derive(Debug)]
pub(crate) struct PendingCopy {
    frame: ZwlrScreencopyFrameV1,
    output: OutputId,
    capture: Capture,
    /// Waits for a frame with damage.
    damage: bool,
}

/// A captured frame whose `ready` waits for the GPU to finish its buffer.
#[derive(Debug)]
struct Fenced {
    frame: ZwlrScreencopyFrameV1,
    output: OutputId,
    ready: Ready,
    token: RegistrationToken,
}

/// What `ready` reports, fixed at capture.
#[derive(Clone, Copy, Debug)]
struct Ready {
    damage: Option<Size<i32, Physical>>,
    time: Duration,
}

#[derive(Debug, Default)]
pub(crate) struct ScreencopyState {
    pending: Vec<PendingCopy>,
    fenced: Vec<Fenced>,
}

impl ScreencopyState {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<LocusState, ZwlrScreencopyManagerV1, ()>(VERSION, ());
        Self::default()
    }
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, ()> for LocusState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrScreencopyManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, cursor, output, region) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (frame, overlay_cursor, output, None),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => (frame, overlay_cursor, output, Some((x, y, width, height))),
            _ => return,
        };
        let target = Output::from_resource(&output)
            .and_then(|output| state.outputs.iter().find(|e| e.output == output))
            .and_then(|entry| {
                let region = pixel_region(&entry.output, region)?;
                Some((entry.id, region))
            });
        let data = FrameData {
            output: target.map(|(id, _)| id),
            region: target.map_or_else(Rectangle::default, |(_, region)| region),
            cursor: cursor != 0,
            used: AtomicBool::new(false),
        };
        let size = data.region.size;
        let frame = data_init.init(frame, data);
        if target.is_none() {
            frame.failed();
            return;
        }
        let (width, height) = (
            u32::try_from(size.w).unwrap_or(0),
            u32::try_from(size.h).unwrap_or(0),
        );
        // The protocol allows one `buffer` event per frame; grim copies on
        // each one it gets.
        frame.buffer(SHM_FORMATS[0], width, height, width * 4);
        if frame.version() >= 3 {
            if let Some(fourcc) = state.backend.capture_dmabuf_format() {
                frame.linux_dmabuf(fourcc as u32, width, height);
            }
            frame.buffer_done();
        }
    }
}

/// The output's pixels a capture covers: all of them, or the logical
/// `region` scaled and cut to the output. `None` when nothing is left.
fn pixel_region(
    output: &Output,
    region: Option<(i32, i32, i32, i32)>,
) -> Option<Rectangle<i32, Physical>> {
    let mode = output.current_mode()?.size;
    let full = Rectangle::from_size(Size::from((mode.w, mode.h)));
    let Some((x, y, w, h)) = region else {
        return Some(full);
    };
    let scale = output.current_scale().fractional_scale();
    let px = |v: i32| convert::round(f64::from(v) * scale);
    let wanted = Rectangle::new((px(x), px(y)).into(), (px(w), px(h)).into());
    wanted.intersection(full).filter(|r| !r.is_empty())
}

impl Dispatch<ZwlrScreencopyFrameV1, FrameData> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        data: &FrameData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let (buffer, damage) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, false),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if data.used.swap(true, Ordering::Relaxed) {
            frame.post_error(
                zwlr_screencopy_frame_v1::Error::AlreadyUsed,
                "frame already used",
            );
            return;
        }
        let Some(output) = data.output else {
            frame.failed();
            return;
        };
        let powered = state
            .outputs
            .iter()
            .any(|entry| entry.id == output && entry.powered);
        if state.locked() || !powered {
            debug!(locked = state.locked(), powered, "screencopy refused");
            frame.failed();
            return;
        }
        let Some(target) = target(&buffer, data.region.size) else {
            debug!("screencopy buffer of the wrong size or format");
            frame.failed();
            return;
        };
        state.screencopy.pending.push(PendingCopy {
            frame: frame.clone(),
            output,
            capture: Capture {
                region: data.region,
                target,
                cursor: data.cursor,
            },
            damage,
        });
        state.schedule_frame(output);
    }

    fn destroyed(
        state: &mut Self,
        _client: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwlrScreencopyFrameV1,
        _data: &FrameData,
    ) {
        state
            .screencopy
            .pending
            .retain(|pending| pending.frame.id() != resource.id());
        if let Some(fenced) = state.take_fenced(&resource.id()) {
            state.handle.remove(fenced.token);
        }
    }
}

/// `buffer` as a capture target when it is the capture's size and a
/// format it was offered in.
fn target(buffer: &WlBuffer, size: Size<i32, Physical>) -> Option<CaptureTarget> {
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
    /// Output `id` rendered `frame`: copies waiting for it are captured
    /// (those waiting for damage only if it had some).
    pub(crate) fn run_captures(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: locus_core::Rect<locus_core::Logical>,
        frame: &Frame,
        damaged: bool,
    ) {
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.screencopy.pending)
            .into_iter()
            .partition(|pending| pending.output == id && (damaged || !pending.damage));
        self.screencopy.pending = waiting;
        let background = self.shell.appearance.background;
        for pending in ready {
            let result =
                self.backend
                    .capture(id, output, rect, background, frame, &pending.capture);
            match result {
                Ok(sync) => {
                    let time: Duration = Clock::<Monotonic>::new().now().into();
                    let ready = Ready {
                        damage: pending.damage.then_some(pending.capture.region.size),
                        time,
                    };
                    self.ready_after(pending.frame, id, ready, &sync);
                }
                Err(err) => {
                    debug!(%err, "screencopy failed");
                    pending.frame.failed();
                }
            }
        }
    }

    /// Sends `ready` on `frame` once `sync` is reached: now, from a loop
    /// source on its fence, or after waiting for it when it has no fd.
    fn ready_after(
        &mut self,
        frame: ZwlrScreencopyFrameV1,
        output: OutputId,
        ready: Ready,
        sync: &SyncPoint,
    ) {
        if sync.is_reached() {
            send_ready(&frame, ready);
            return;
        }
        let Some(fd) = sync.export() else {
            if let Err(err) = sync.wait() {
                debug!(?err, "screencopy fence wait");
            }
            send_ready(&frame, ready);
            return;
        };
        let id = frame.id();
        let inserted = self.handle.insert_source(
            Generic::new(fd, Interest::READ, Mode::OneShot),
            move |_, _, state| {
                if let Some(fenced) = state.take_fenced(&id) {
                    send_ready(&fenced.frame, fenced.ready);
                }
                Ok(PostAction::Remove)
            },
        );
        match inserted {
            Ok(token) => self.screencopy.fenced.push(Fenced {
                frame,
                output,
                ready,
                token,
            }),
            Err(err) => {
                debug!(%err, "screencopy fence source");
                if let Err(err) = sync.wait() {
                    debug!(?err, "screencopy fence wait");
                }
                send_ready(&frame, ready);
            }
        }
    }

    fn take_fenced(&mut self, id: &ObjectId) -> Option<Fenced> {
        let fenced = &mut self.screencopy.fenced;
        let index = fenced.iter().position(|f| f.frame.id() == *id)?;
        Some(fenced.swap_remove(index))
    }

    /// Fails every waiting copy of output `id`, or of every output, and
    /// every captured one still waiting for its fence.
    pub(crate) fn fail_captures(&mut self, id: Option<OutputId>) {
        self.screencopy.pending.retain(|pending| {
            let fail = id.is_none_or(|id| pending.output == id);
            if fail {
                pending.frame.failed();
            }
            !fail
        });
        let (failed, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.screencopy.fenced)
            .into_iter()
            .partition(|fenced| id.is_none_or(|id| fenced.output == id));
        self.screencopy.fenced = kept;
        for fenced in failed {
            self.handle.remove(fenced.token);
            fenced.frame.failed();
        }
    }
}

fn send_ready(frame: &ZwlrScreencopyFrameV1, ready: Ready) {
    if !frame.is_alive() {
        return;
    }
    frame.flags(Flags::empty());
    if let Some(size) = ready.damage {
        frame.damage(
            0,
            0,
            u32::try_from(size.w).unwrap_or(0),
            u32::try_from(size.h).unwrap_or(0),
        );
    }
    let secs = ready.time.as_secs();
    frame.ready(
        u32::try_from(secs >> 32).unwrap_or(0),
        u32::try_from(secs & 0xffff_ffff).unwrap_or(0),
        ready.time.subsec_nanos(),
    );
}
