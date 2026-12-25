//! A brand image above the card. The transparent margin of the file is
//! cropped once; the scaled copy is kept, since every animation frame
//! draws it at the same size.

use std::cell::RefCell;

use tiny_skia::{IntSize, Pixmap};

/// Alpha below this counts as the transparent margin.
const VISIBLE: u8 = 8;

pub struct Logo {
    source: Pixmap,
    scaled: RefCell<Option<Pixmap>>,
}

impl Logo {
    /// `None` for bytes that are not a PNG or an image with nothing
    /// visible in it.
    #[must_use]
    pub fn from_png(data: &[u8]) -> Option<Self> {
        let source = crop(&Pixmap::decode_png(data).ok()?)?;
        Some(Self {
            source,
            scaled: RefCell::new(None),
        })
    }

    /// Height over width of the cropped image.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "image sizes")]
    pub fn aspect(&self) -> f32 {
        self.source.height() as f32 / self.source.width() as f32
    }

    /// Runs `draw` with the image `width` by `height` physical pixels.
    pub(crate) fn with_scaled(&self, width: u32, height: u32, draw: impl FnOnce(&Pixmap)) {
        let mut scaled = self.scaled.borrow_mut();
        if scaled
            .as_ref()
            .is_none_or(|p| (p.width(), p.height()) != (width, height))
        {
            *scaled = resample(&self.source, width, height);
        }
        if let Some(scaled) = &*scaled {
            draw(scaled);
        }
    }
}

impl PartialEq for Logo {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl std::fmt::Debug for Logo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logo")
            .field("width", &self.source.width())
            .field("height", &self.source.height())
            .finish_non_exhaustive()
    }
}

fn crop(image: &Pixmap) -> Option<Pixmap> {
    let width = usize::try_from(image.width()).ok()?;
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    for (i, pixel) in image.pixels().iter().enumerate() {
        if pixel.alpha() >= VISIBLE {
            let (x, y) = (i % width, i / width);
            left = left.min(x);
            right = right.max(x + 1);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right {
        return None;
    }
    let mut data = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for row in image.data().chunks_exact(width * 4).take(bottom).skip(top) {
        data.extend_from_slice(&row[left * 4..right * 4]);
    }
    let size = IntSize::from_wh(
        u32::try_from(right - left).ok()?,
        u32::try_from(bottom - top).ok()?,
    )?;
    Pixmap::from_vec(data, size)
}

/// The source pixels each of `to` output pixels covers, with their
/// weights, which sum to 1.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "image sizes"
)]
fn coverage(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (start, end) = (i as f64 * step, (i + 1) as f64 * step);
            (start as usize..(end.ceil() as usize).min(from))
                .map(|s| {
                    let covered = end.min((s + 1) as f64) - start.max(s as f64);
                    (s, (covered / step) as f32)
                })
                .collect()
        })
        .collect()
}

/// Averages the premultiplied source over each output pixel's area:
/// `tiny_skia` filters look at a few neighbours only, which drops the thin
/// lines of an image drawn at a third of its size.
fn resample(source: &Pixmap, width: u32, height: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(width, height)?;
    let from_w = usize::try_from(source.width()).ok()?;
    let from_h = usize::try_from(source.height()).ok()?;
    let to_w = usize::try_from(width).ok()?;
    let columns = coverage(from_w, to_w);
    let rows = coverage(from_h, usize::try_from(height).ok()?);
    let data = source.data();
    for (line, row) in out.data_mut().chunks_exact_mut(to_w * 4).zip(&rows) {
        for (pixel, column) in line.as_chunks_mut::<4>().0.iter_mut().zip(&columns) {
            let mut sum = [0.0f32; 4];
            for &(y, wy) in row {
                for &(x, wx) in column {
                    let at = (y * from_w + x) * 4;
                    for (sum, &value) in sum.iter_mut().zip(&data[at..at + 4]) {
                        *sum += f32::from(value) * wx * wy;
                    }
                }
            }
            let alpha = byte(sum[3]);
            *pixel = [
                byte(sum[0]).min(alpha),
                byte(sum[1]).min(alpha),
                byte(sum[2]).min(alpha),
                alpha,
            ];
        }
    }
    Some(out)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255"
)]
fn byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use tiny_skia::Color;

    use super::*;

    fn image(width: u32, height: u32, visible: (u32, u32, u32, u32)) -> Pixmap {
        let mut image = Pixmap::new(width, height).unwrap();
        let (left, top, w, h) = visible;
        let mut fill = Pixmap::new(w, h).unwrap();
        fill.fill(Color::from_rgba8(0, 200, 0, 128));
        image.draw_pixmap(
            i32::try_from(left).unwrap(),
            i32::try_from(top).unwrap(),
            fill.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        image
    }

    #[test]
    fn the_transparent_margin_is_cropped() {
        let png = image(20, 10, (4, 2, 12, 3)).encode_png().unwrap();
        let logo = Logo::from_png(&png).unwrap();
        assert_eq!((logo.source.width(), logo.source.height()), (12, 3));
        assert!((logo.aspect() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn garbage_and_empty_images_are_no_logo() {
        assert!(Logo::from_png(b"not a png").is_none());
        let empty = Pixmap::new(4, 4).unwrap().encode_png().unwrap();
        assert!(Logo::from_png(&empty).is_none());
    }

    #[test]
    fn scaling_averages_premultiplied_pixels() {
        let mut source = Pixmap::new(4, 1).unwrap();
        source.pixels_mut()[0] = Color::WHITE.premultiply().to_color_u8();
        for (width, first) in [(2, 128), (1, 64), (4, 255)] {
            let scaled = resample(&source, width, 1).unwrap();
            assert_eq!(scaled.data()[..4], [first; 4], "{width}");
        }
        let flat = image(7, 5, (0, 0, 7, 5));
        for (w, h) in [(3, 2), (7, 5), (16, 9)] {
            let scaled = resample(&flat, w, h).unwrap();
            assert!(scaled.pixels().iter().all(|p| *p == flat.pixels()[0]));
        }
    }
}
