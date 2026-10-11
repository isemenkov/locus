//! Scaling an image to an output's buffer, and the buffers kept per
//! output.

use std::collections::VecDeque;

use image::RgbaImage;
use image::imageops::{self, FilterType};
use locus_config::{Color, WallpaperMode};
use tiny_skia::{
    FilterQuality, IntSize, Paint, Pattern, Pixmap, PixmapPaint, Rect, SpreadMode, Transform,
};

/// Where a non-tiled image lands in a buffer: the `crop` of the source
/// (`x, y, width, height` in image pixels) scaled to `size` and drawn with
/// its top-left at `at`. The rest of the buffer shows the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub crop: (u32, u32, u32, u32),
    pub size: (u32, u32),
    pub at: (i64, i64),
}

/// How `mode` places a `source`-sized image in a `target`-sized buffer.
/// Every size is at least 1×1. `Tile` places one copy at the top-left.
#[must_use]
pub fn place(mode: WallpaperMode, source: (u32, u32), target: (u32, u32)) -> Placement {
    let (sw, sh) = (source.0.max(1), source.1.max(1));
    let (tw, th) = (target.0.max(1), target.1.max(1));
    let full = (0, 0, sw, sh);
    let ratio = |t: u32, s: u32| f64::from(t) / f64::from(s);
    let span = |len: f64, max: u32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=max"
        )]
        let n = len.round().clamp(1.0, f64::from(max)) as u32;
        n
    };
    let centre = |outer: u32, inner: u32| (i64::from(outer) - i64::from(inner)) / 2;
    match mode {
        WallpaperMode::Fill => {
            let scale = ratio(tw, sw).max(ratio(th, sh));
            let (cw, ch) = (
                span(f64::from(tw) / scale, sw),
                span(f64::from(th) / scale, sh),
            );
            Placement {
                crop: ((sw - cw) / 2, (sh - ch) / 2, cw, ch),
                size: (tw, th),
                at: (0, 0),
            }
        }
        WallpaperMode::Fit => {
            let scale = ratio(tw, sw).min(ratio(th, sh));
            let (w, h) = (
                span(f64::from(sw) * scale, tw),
                span(f64::from(sh) * scale, th),
            );
            Placement {
                crop: full,
                size: (w, h),
                at: (centre(tw, w), centre(th, h)),
            }
        }
        WallpaperMode::Stretch => Placement {
            crop: full,
            size: (tw, th),
            at: (0, 0),
        },
        WallpaperMode::Center => {
            let (cw, ch) = (sw.min(tw), sh.min(th));
            Placement {
                crop: ((sw - cw) / 2, (sh - ch) / 2, cw, ch),
                size: (cw, ch),
                at: (centre(tw, cw).max(0), centre(th, ch).max(0)),
            }
        }
        WallpaperMode::Tile => Placement {
            crop: full,
            size: (sw, sh),
            at: (0, 0),
        },
    }
}

/// A `width × height` buffer of `image` placed by `mode` over `colour`
/// (made opaque), or only the colour without an image. `None` for a zero
/// size.
#[must_use]
pub fn compose(
    image: Option<&RgbaImage>,
    mode: WallpaperMode,
    colour: Color,
    width: u32,
    height: u32,
) -> Option<Pixmap> {
    let mut canvas = Pixmap::new(width, height)?;
    canvas.fill(tiny_skia::Color::from_rgba8(
        colour.r, colour.g, colour.b, 0xff,
    ));
    let Some(image) = image else {
        return Some(canvas);
    };
    if mode == WallpaperMode::Tile {
        let tile = premultiplied(image.clone())?;
        let paint = Paint {
            shader: Pattern::new(
                tile.as_ref(),
                SpreadMode::Repeat,
                FilterQuality::Nearest,
                1.0,
                Transform::identity(),
            ),
            ..Paint::default()
        };
        #[expect(clippy::cast_precision_loss, reason = "buffer sizes")]
        let rect = Rect::from_xywh(0.0, 0.0, width as f32, height as f32)?;
        canvas.fill_rect(rect, &paint, Transform::identity(), None);
        return Some(canvas);
    }
    let placement = place(mode, image.dimensions(), (width, height));
    let (left, top, w, h) = placement.crop;
    let cropped = imageops::crop_imm(image, left, top, w, h);
    let (sw, sh) = placement.size;
    let scaled = if (sw, sh) == (w, h) {
        cropped.to_image()
    } else {
        imageops::resize(&*cropped, sw, sh, FilterType::CatmullRom)
    };
    let scaled = premultiplied(scaled)?;
    let (Ok(x), Ok(y)) = (i32::try_from(placement.at.0), i32::try_from(placement.at.1)) else {
        return Some(canvas);
    };
    canvas.draw_pixmap(
        x,
        y,
        scaled.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    Some(canvas)
}

/// Straight RGBA as tiny-skia's premultiplied pixmap, in place.
fn premultiplied(image: RgbaImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(image.width(), image.height())?;
    let mut data = image.into_raw();
    for px in data.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a != 0xff {
            for c in &mut px[..3] {
                #[expect(clippy::cast_possible_truncation, reason = "≤ 255")]
                let v = ((u16::from(*c) * a + 127) / 255) as u8;
                *c = v;
            }
        }
    }
    Pixmap::from_vec(data, size)
}

/// An opaque pixmap as `wl_shm` XRGB8888 bytes (little-endian B, G, R, X).
#[must_use]
pub fn xrgb(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = vec![0; pixmap.data().len()];
    for (src, dst) in pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0)
    {
        *dst = [src[2], src[1], src[0], 0xff];
    }
    out
}

/// The last few values by key, most recent first; inserting past the
/// capacity drops the least recently used.
#[derive(Debug)]
pub struct Recent<K, V> {
    capacity: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V> Recent<K, V> {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }

    /// The value for `key`, made with `make` when absent. A `None` from
    /// `make` is not kept.
    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> Option<V>) -> Option<&V> {
        if let Some(i) = self.entries.iter().position(|(k, _)| *k == key) {
            let entry = self.entries.remove(i)?;
            self.entries.push_front(entry);
        } else {
            let value = make()?;
            self.entries.push_front((key, value));
            self.entries.truncate(self.capacity);
        }
        self.entries.front().map(|(_, v)| v)
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.iter().map(|(k, _)| k)
    }
}
