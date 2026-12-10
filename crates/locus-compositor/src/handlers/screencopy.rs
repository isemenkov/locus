//! `zwlr_screencopy_manager_v1` v3 (`grim`, `wf-recorder`,
//! `xdg-desktop-portal-wlr`), on the generated server bindings: Smithay
//! has no implementation. A frame offers shm buffers (`Xrgb8888`,
//! `Argb8888`) and, with a GPU, a dmabuf at the output's pixel size (or
//! the region's); `copy` captures the output's next frame, `copy_with_damage`
//! the next frame that has damage, reported as the whole region. The
//! backend draws captures through the same element walk as the screen.
//! A locked session, an output that is off or gone, or a buffer of the
//! wrong size or format fails the frame.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use locus_core::OutputId;
use smithay::output::Output;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Physical, Rectangle, Size};
use tracing::debug;
use wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
};

use crate::capture::{self, Answer, Capture, Pending, SHM_FORMATS, Source};
use crate::convert;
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

pub(crate) fn create_global(display: &DisplayHandle) {
    display.create_global::<LocusState, ZwlrScreencopyManagerV1, ()>(VERSION, ());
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
        let Some(target) = capture::target(&buffer, data.region.size) else {
            debug!("screencopy buffer of the wrong size or format");
            frame.failed();
            return;
        };
        state.captures.pending.push(Pending {
            answer: Answer::Screencopy {
                frame: frame.clone(),
                damage,
            },
            source: Source::Output(output),
            capture: Capture {
                region: data.region,
                target,
                cursor: data.cursor,
            },
        });
        state.schedule_frame(output);
    }

    fn destroyed(
        state: &mut Self,
        _client: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ZwlrScreencopyFrameV1,
        _data: &FrameData,
    ) {
        state.forget_capture(&resource.id());
    }
}

pub(crate) fn send_ready(
    frame: &ZwlrScreencopyFrameV1,
    damage: Option<Size<i32, Physical>>,
    time: Duration,
) {
    if !frame.is_alive() {
        return;
    }
    frame.flags(Flags::empty());
    if let Some(size) = damage {
        frame.damage(
            0,
            0,
            u32::try_from(size.w).unwrap_or(0),
            u32::try_from(size.h).unwrap_or(0),
        );
    }
    let (high, low, nanos) = capture::timestamp(time);
    frame.ready(high, low, nanos);
}
