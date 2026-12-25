use std::collections::HashMap;
#[cfg(feature = "test-support")]
use std::io::{PipeReader, PipeWriter, Read, Write};
#[cfg(feature = "test-support")]
use std::os::fd::OwnedFd;
#[cfg(feature = "test-support")]
use std::sync::Arc;
#[cfg(feature = "test-support")]
use std::sync::atomic::{AtomicBool, Ordering};

use locus_config::Color;
use locus_core::{Logical, OutputId, Rect};
use locus_render::{Layer, ShellLevel};
use smithay::backend::renderer::sync::SyncPoint;
#[cfg(feature = "test-support")]
use smithay::backend::renderer::sync::{Fence, Interrupted};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};

use super::{Backend, Rendered};
use crate::CompositorError;
use crate::capture::{Capture, CaptureError, CaptureTarget, solid_row, write_shm};
use crate::frame::{CursorImage, Frame, WindowPicture};

/// No GPU: each render records the frame's layers and cursor. Frames
/// render at the end of the loop turn that asked for them.
#[derive(Debug, Default)]
pub(crate) struct Headless {
    pub(crate) frames: HashMap<OutputId, Vec<Layer>>,
    pub(crate) cursors: HashMap<OutputId, CursorShown>,
    /// Window popups drawn: protocol id and global top-left.
    pub(crate) window_popups: HashMap<OutputId, Vec<WindowPopupShown>>,
    /// Layer-surface popups drawn: protocol id, global top-left, level.
    pub(crate) shell_popups: HashMap<OutputId, Vec<ShellPopupShown>>,
    /// A drag icon drawn: protocol id and global top-left.
    pub(crate) dnd_icons: HashMap<OutputId, (u32, (f64, f64))>,
    /// What each output's last frame showed, to tell damage.
    shown: HashMap<OutputId, Shown>,
    /// The power each output was last set to.
    pub(crate) power: HashMap<OutputId, bool>,
    /// Pretends to run a session that switches VTs.
    pub(crate) session: bool,
    /// Pretends the session's VT is in the background.
    pub(crate) background: bool,
    /// Pretends a frame is on its way to each screen: none render.
    pub(crate) busy: bool,
    /// VTs switched to, in order.
    pub(crate) vt_switches: Vec<i32>,
    /// Captures made: output and region in its pixels.
    pub(crate) captures: Vec<(OutputId, (i32, i32, i32, i32))>,
    /// Window captures made, oldest first.
    #[cfg(feature = "test-support")]
    pub(crate) window_captures: Vec<WindowCapture>,
    pub(crate) renders: u64,
    /// Captures return a [`TestFence`], created signalled or not.
    #[cfg(feature = "test-support")]
    pub(crate) capture_fences: Option<bool>,
    /// The fences captures returned, oldest first.
    #[cfg(feature = "test-support")]
    pub(crate) fences: Vec<TestFence>,
    /// What each output's last damaged frame damaged, in global logical
    /// coordinates: the rects of layers that changed, appeared or went,
    /// of surfaces that committed, and of the cursor where it moved.
    /// Popups, drag icons and surfaces without a layer count as the whole
    /// output.
    pub(crate) damage: HashMap<OutputId, Vec<Rect<Logical>>>,
}

/// A window capture the headless backend made.
#[cfg(feature = "test-support")]
#[derive(Clone, Debug, PartialEq)]
pub struct WindowCapture {
    pub window: locus_core::WindowId,
    /// In pixels.
    pub size: (i32, i32),
    /// Where the cursor was drawn, in the window's logical coordinates.
    pub cursor: Option<(f64, f64)>,
    /// Popups drawn: protocol id and top-left in the window.
    pub popups: Vec<(u32, (f64, f64))>,
}

/// A window popup a headless frame drew: protocol id, global top-left.
pub(crate) type WindowPopupShown = (u32, (f64, f64));

/// A layer-surface popup a headless frame drew: protocol id, global
/// top-left, level.
pub(crate) type ShellPopupShown = (u32, (f64, f64), ShellLevel);

/// Everything a frame shows that could change: layers, cursor, popups,
/// drag icon and each surface's commit.
#[derive(Debug, PartialEq)]
struct Shown {
    layers: Vec<Layer>,
    cursor: Option<CursorShown>,
    popups: Vec<ShellPopupShown>,
    window_popups: Vec<WindowPopupShown>,
    dnd_icon: Option<(u32, (f64, f64))>,
    commits: Vec<(ObjectId, CommitCounter)>,
}

/// The cursor a headless frame drew, in global logical coordinates.
#[cfg_attr(
    not(feature = "test-support"),
    allow(unreachable_pub, reason = "exported for tests only")
)]
#[derive(Clone, Debug, PartialEq)]
pub enum CursorShown {
    /// A theme cursor with its hotspot at `at`.
    Named { name: String, at: (f64, f64) },
    /// A client surface (by protocol id) with its top-left corner at `at`.
    Surface { id: u32, at: (f64, f64) },
}

impl Headless {
    /// Fills a capture's shm buffer with the background.
    fn fill(&mut self, background: Color, capture: &Capture) -> Result<SyncPoint, CaptureError> {
        let CaptureTarget::Shm(buffer) = &capture.target else {
            return Err(CaptureError::Unsupported);
        };
        let size = capture.region.size;
        let width = usize::try_from(size.w).map_err(|_| CaptureError::Buffer)?;
        let height = usize::try_from(size.h).map_err(|_| CaptureError::Buffer)?;
        let row = solid_row(width, [background.r, background.g, background.b]);
        write_shm(buffer, width, std::iter::repeat_n(row, height))?;
        #[cfg(feature = "test-support")]
        if let Some(signalled) = self.capture_fences {
            let fence =
                TestFence::new(signalled).map_err(|err| CaptureError::Renderer(err.to_string()))?;
            self.fences.push(fence.clone());
            return Ok(SyncPoint::from(fence));
        }
        Ok(SyncPoint::signaled())
    }
}

impl Backend for Headless {
    fn kind(&self) -> &'static str {
        "headless"
    }

    fn render(
        &mut self,
        id: OutputId,
        output: &Output,
        rect: Rect<Logical>,
        _background: Color,
        frame: &Frame,
    ) -> Result<Rendered, CompositorError> {
        self.renders += 1;
        self.frames.insert(id, frame.plan.layers.clone());
        let popups = frame
            .shell_popups
            .iter()
            .map(|popup| {
                (
                    popup.surface.id().protocol_id(),
                    (popup.at.x + rect.origin.x, popup.at.y + rect.origin.y),
                    popup.level,
                )
            })
            .collect();
        self.shell_popups.insert(id, popups);
        let window_popups = frame
            .window_popups
            .iter()
            .map(|popup| {
                (
                    popup.surface.id().protocol_id(),
                    (popup.at.x + rect.origin.x, popup.at.y + rect.origin.y),
                )
            })
            .collect();
        self.window_popups.insert(id, window_popups);
        match &frame.dnd_icon {
            Some((surface, at)) => self.dnd_icons.insert(
                id,
                (
                    surface.id().protocol_id(),
                    (at.x + rect.origin.x, at.y + rect.origin.y),
                ),
            ),
            None => self.dnd_icons.remove(&id),
        };
        let shown = frame.cursor.as_ref().map(|cursor| {
            let at = |p: smithay::utils::Point<f64, smithay::utils::Logical>| {
                (p.x + rect.origin.x, p.y + rect.origin.y)
            };
            match &cursor.image {
                CursorImage::Named { name, .. } => CursorShown::Named {
                    name: (*name).to_owned(),
                    at: at(cursor.at),
                },
                CursorImage::Surface { surface, hotspot } => CursorShown::Surface {
                    id: surface.id().protocol_id(),
                    at: at(cursor.at
                        - hotspot
                            .to_f64()
                            .downscale(output.current_scale().fractional_scale())),
                },
            }
        });
        match shown.clone() {
            Some(shown) => self.cursors.insert(id, shown),
            None => self.cursors.remove(&id),
        };
        let now = Shown {
            layers: frame.plan.layers.clone(),
            cursor: shown,
            popups: self.shell_popups.get(&id).cloned().unwrap_or_default(),
            window_popups: self.window_popups.get(&id).cloned().unwrap_or_default(),
            dnd_icon: self.dnd_icons.get(&id).copied(),
            commits: frame.commits(),
        };
        let rects = match self.shown.get(&id) {
            None => vec![rect],
            Some(old) if *old == now => Vec::new(),
            Some(old) => damage(old, &now, &surface_rects(frame), rect),
        };
        self.shown.insert(id, now);
        let damaged = !rects.is_empty();
        let area = union_area(&rects, rect);
        if damaged {
            self.damage.insert(id, rects);
        }
        Ok(Rendered::from_area(
            damaged,
            area,
            rect.size.width,
            rect.size.height,
        ))
    }

    fn schedule_frame(&mut self, _id: OutputId) -> bool {
        !self.busy
    }

    fn set_power(&mut self, id: OutputId, on: bool) {
        self.power.insert(id, on);
    }

    /// Fills an shm buffer with the background: there are no pixels.
    fn capture(
        &mut self,
        id: OutputId,
        _output: &Output,
        _rect: Rect<Logical>,
        background: Color,
        _frame: &Frame,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        let sync = self.fill(background, capture)?;
        let region = capture.region;
        self.captures.push((
            id,
            (region.loc.x, region.loc.y, region.size.w, region.size.h),
        ));
        Ok(sync)
    }

    fn capture_window(
        &mut self,
        background: Color,
        picture: &WindowPicture,
        capture: &Capture,
    ) -> Result<SyncPoint, CaptureError> {
        let sync = self.fill(background, capture)?;
        #[cfg(feature = "test-support")]
        self.window_captures.push(WindowCapture {
            window: picture.window,
            size: (capture.region.size.w, capture.region.size.h),
            cursor: picture.cursor.as_ref().map(|c| (c.at.x, c.at.y)),
            popups: picture
                .popups
                .iter()
                .map(|(surface, at)| (surface.id().protocol_id(), (at.x, at.y)))
                .collect(),
        });
        #[cfg(not(feature = "test-support"))]
        let _ = picture;
        Ok(sync)
    }

    fn can_capture(&self) -> bool {
        !self.background
    }

    fn switches_vt(&self) -> bool {
        self.session
    }

    fn change_vt(&mut self, vt: i32) {
        self.vt_switches.push(vt);
    }

    fn output_removed(&mut self, id: OutputId) {
        self.frames.remove(&id);
        self.cursors.remove(&id);
        self.shell_popups.remove(&id);
        self.window_popups.remove(&id);
        self.dnd_icons.remove(&id);
        self.shown.remove(&id);
        self.damage.remove(&id);
    }
}

/// A fence a test signals: a pipe that turns readable.
#[cfg(feature = "test-support")]
#[derive(Clone, Debug)]
pub(crate) struct TestFence {
    signalled: Arc<AtomicBool>,
    reader: Arc<PipeReader>,
    writer: Arc<PipeWriter>,
}

#[cfg(feature = "test-support")]
impl TestFence {
    fn new(signalled: bool) -> std::io::Result<Self> {
        let (reader, writer) = std::io::pipe()?;
        let fence = Self {
            signalled: Arc::new(AtomicBool::new(false)),
            reader: Arc::new(reader),
            writer: Arc::new(writer),
        };
        if signalled {
            fence.signal();
        }
        Ok(fence)
    }

    pub(crate) fn signal(&self) {
        if !self.signalled.swap(true, Ordering::SeqCst) {
            let _ = (&*self.writer).write_all(&[0]);
        }
    }
}

#[cfg(feature = "test-support")]
impl Fence for TestFence {
    fn is_signaled(&self) -> bool {
        self.signalled.load(Ordering::SeqCst)
    }

    fn wait(&self) -> Result<(), Interrupted> {
        if self.is_signaled() {
            return Ok(());
        }
        let mut byte = [0];
        (&*self.reader)
            .read_exact(&mut byte)
            .map_err(|_| Interrupted)
    }

    fn is_exportable(&self) -> bool {
        true
    }

    fn export(&self) -> Option<OwnedFd> {
        self.reader.try_clone().ok().map(OwnedFd::from)
    }
}

/// A cursor's damage: a theme cursor's size around where it was drawn.
const CURSOR: f64 = 64.0;

fn layer_rect(layer: &Layer) -> Rect<Logical> {
    match *layer {
        Layer::Solid { rect, .. } | Layer::Scrim { rect, .. } | Layer::Shell { rect, .. } => rect,
        Layer::Border { frame, .. } => frame,
        Layer::Surface { content, .. } => content,
    }
}

/// The rect of the layer each surface of `frame` is drawn in, by surface.
fn surface_rects(frame: &Frame) -> HashMap<ObjectId, Rect<Logical>> {
    let mut rects = HashMap::new();
    for layer in &frame.plan.layers {
        let root: Option<WlSurface> = match layer {
            Layer::Surface { window, .. } => frame.surfaces.get(window).map(|s| s.surface.clone()),
            Layer::Shell { surface, .. } => {
                frame.shell.get(surface).map(|l| l.wl_surface().clone())
            }
            Layer::Solid { .. } | Layer::Border { .. } | Layer::Scrim { .. } => None,
        };
        let Some(root) = root else { continue };
        let at = layer_rect(layer);
        with_surface_tree_downward(
            &root,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, _, ()| {
                rects.insert(surface.id(), at);
            },
            |_, _, ()| true,
        );
    }
    rects
}

fn damage(
    old: &Shown,
    new: &Shown,
    surfaces: &HashMap<ObjectId, Rect<Logical>>,
    output: Rect<Logical>,
) -> Vec<Rect<Logical>> {
    let mut rects: Vec<Rect<Logical>> = Vec::new();
    let mut add = |rect: Rect<Logical>| {
        if !rects.contains(&rect) {
            rects.push(rect);
        }
    };
    for layer in new.layers.iter().filter(|l| !old.layers.contains(l)) {
        add(layer_rect(layer));
    }
    for layer in old.layers.iter().filter(|l| !new.layers.contains(l)) {
        add(layer_rect(layer));
    }
    for (surface, commit) in &new.commits {
        let before = old
            .commits
            .iter()
            .find(|(s, _)| s == surface)
            .map(|(_, c)| c);
        if before != Some(commit) {
            add(surfaces.get(surface).copied().unwrap_or(output));
        }
    }
    if old.cursor != new.cursor {
        for cursor in [&old.cursor, &new.cursor].into_iter().flatten() {
            let (CursorShown::Named { at, .. } | CursorShown::Surface { at, .. }) = cursor;
            add(Rect::new(
                locus_core::Point::new(at.0 - CURSOR / 2.0, at.1 - CURSOR / 2.0),
                locus_core::Size::new(CURSOR, CURSOR),
            ));
        }
    }
    if old.popups != new.popups
        || old.window_popups != new.window_popups
        || old.dnd_icon != new.dnd_icon
    {
        add(output);
    }
    rects
}

/// The area of the union of `rects` inside `output`.
fn union_area(rects: &[Rect<Logical>], output: Rect<Logical>) -> f64 {
    let clipped: Vec<(f64, f64, f64, f64)> = rects
        .iter()
        .filter_map(|r| {
            let x0 = r.origin.x.max(output.origin.x);
            let y0 = r.origin.y.max(output.origin.y);
            let x1 = (r.origin.x + r.size.width).min(output.origin.x + output.size.width);
            let y1 = (r.origin.y + r.size.height).min(output.origin.y + output.size.height);
            (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
        })
        .collect();
    let mut xs: Vec<f64> = clipped.iter().flat_map(|r| [r.0, r.2]).collect();
    xs.sort_unstable_by(f64::total_cmp);
    xs.dedup();
    let mut area = 0.0;
    for pair in xs.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        let mut spans: Vec<(f64, f64)> = clipped
            .iter()
            .filter(|r| r.0 <= left && r.2 >= right)
            .map(|r| (r.1, r.3))
            .collect();
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = 0.0;
        let mut reach = f64::NEG_INFINITY;
        for (top, bottom) in spans {
            let top = top.max(reach);
            if bottom > top {
                covered += bottom - top;
                reach = bottom;
            }
        }
        area += covered * (right - left);
    }
    area
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "exact areas")]

    use locus_core::{Point, Size};

    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
        Rect::new(Point::new(x, y), Size::new(w, h))
    }

    #[test]
    fn union_area_counts_overlaps_once_and_clips_to_the_output() {
        let output = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(union_area(&[], output), 0.0);
        assert_eq!(union_area(&[rect(10.0, 10.0, 20.0, 20.0)], output), 400.0);
        let overlapping = [rect(0.0, 0.0, 20.0, 20.0), rect(10.0, 10.0, 20.0, 20.0)];
        assert_eq!(union_area(&overlapping, output), 700.0);
        assert_eq!(union_area(&[rect(90.0, 90.0, 20.0, 20.0)], output), 100.0);
        assert_eq!(union_area(&[rect(200.0, 0.0, 20.0, 20.0)], output), 0.0);
        let offset = rect(1920.0, 0.0, 100.0, 100.0);
        assert_eq!(union_area(&[rect(1900.0, 0.0, 40.0, 10.0)], offset), 200.0);
    }
}
