//! Pixel rectangles, and which of them each of a surface's buffers is
//! behind on.

use tiny_skia::{Pixmap, PremultipliedColorU8};

/// Past this many areas a buffer is copied whole.
const LIMIT: usize = 1024;

/// Physical pixels `x0..x1` by `y0..y1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Px {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Px {
    #[must_use]
    pub fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    #[must_use]
    pub fn whole(pixmap: &Pixmap) -> Self {
        Self::new(0, 0, pixmap.width(), pixmap.height())
    }

    /// The smallest one around these edges.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "float casts saturate, so an edge left of 0 is 0"
    )]
    pub fn around(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self::new(
            left.floor() as u32,
            top.floor() as u32,
            right.ceil() as u32,
            bottom.ceil() as u32,
        )
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// The part inside `width` by `height`.
    #[must_use]
    pub fn within(self, width: u32, height: u32) -> Self {
        Self::new(
            self.x0.min(width),
            self.y0.min(height),
            self.x1.min(width),
            self.y1.min(height),
        )
    }

    /// The smallest one around both; an empty one adds nothing.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self::new(
            self.x0.min(other.x0),
            self.y0.min(other.y0),
            self.x1.max(other.x1),
            self.y1.max(other.y1),
        )
    }

    #[must_use]
    pub fn meets(self, other: Self) -> bool {
        self.x0.max(other.x0) < self.x1.min(other.x1)
            && self.y0.max(other.y0) < self.y1.min(other.y1)
    }

    fn rows(self, width: u32) -> impl Iterator<Item = std::ops::Range<usize>> {
        let (from, to, width) = (self.x0 as usize, self.x1 as usize, width as usize);
        (self.y0 as usize..self.y1 as usize)
            .filter(move |_| from < to)
            .map(move |y| y * width + from..y * width + to)
    }
}

/// Sets every pixel of `area`, which is inside `pixmap`.
pub(super) fn fill(pixmap: &mut Pixmap, area: Px, color: PremultipliedColorU8) {
    let width = pixmap.width();
    let pixels = pixmap.pixels_mut();
    for row in area.rows(width) {
        pixels[row].fill(color);
    }
}

/// The areas in which a buffer differs from the picture.
#[derive(Clone, Debug)]
pub struct Stale(Vec<Px>);

impl Stale {
    /// A buffer that holds nothing of `picture` yet.
    #[must_use]
    pub fn all(picture: &Pixmap) -> Self {
        Self(vec![Px::whole(picture)])
    }

    /// `areas` of `picture` changed.
    pub fn add(&mut self, picture: &Pixmap, areas: &[Px]) {
        if self.0.len() + areas.len() > LIMIT {
            *self = Self::all(picture);
        } else {
            self.0.extend_from_slice(areas);
        }
    }

    /// Brings `canvas`, `wl_shm` `argb8888` bytes (little-endian BGRA)
    /// that may go on past the picture, up to date.
    pub fn copy(&mut self, picture: &Pixmap, canvas: &mut [u8]) {
        for area in self.0.drain(..) {
            for row in area.rows(picture.width()) {
                let bytes = row.start * 4..row.end * 4;
                let from = picture.data()[bytes.clone()].as_chunks::<4>().0;
                let to = canvas[bytes].as_chunks_mut::<4>().0;
                for (to, from) in to.iter_mut().zip(from) {
                    *to = [from[2], from[1], from[0], from[3]];
                }
            }
        }
    }
}
