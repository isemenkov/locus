//! Named cursor images: an xcursor theme (`XCURSOR_THEME`, default
//! `default`) at `XCURSOR_SIZE` (default 24) physical pixels, whatever the
//! output's scale, cached per name. An unknown name falls back to
//! `default`, a theme without `default` to a built-in arrow.

#![cfg_attr(
    not(any(feature = "winit", feature = "udev")),
    allow(dead_code, reason = "only GPU backends draw cursor images")
)]

use std::collections::HashMap;
use std::rc::Rc;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::Transform;
use tracing::{debug, warn};
use xcursor::parser::Image;

const DEFAULT_SIZE: u32 = 24;
const DEFAULT_NAME: &str = "default";

/// Reads every image of a named cursor from the theme.
type Loader = Box<dyn FnMut(&str) -> Option<Vec<Image>>>;

pub(crate) struct Cursors {
    load: Loader,
    /// Physical pixels.
    size: u32,
    icons: HashMap<String, Rc<Icon>>,
}

/// One cursor: a single frame or an animation.
#[derive(Debug)]
pub(crate) struct Icon {
    frames: Vec<IconFrame>,
}

#[derive(Debug)]
pub(crate) struct IconFrame {
    pub(crate) buffer: MemoryRenderBuffer,
    /// Physical pixels.
    pub(crate) size: (i32, i32),
    /// Physical pixels from the top-left corner.
    pub(crate) hotspot: (i32, i32),
    delay_ms: u32,
}

impl std::fmt::Debug for Cursors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cursors")
            .field("size", &self.size)
            .field("icons", &self.icons.len())
            .finish_non_exhaustive()
    }
}

impl Cursors {
    /// The theme and size the environment names.
    pub(crate) fn from_env() -> Self {
        let theme = std::env::var("XCURSOR_THEME")
            .ok()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| DEFAULT_NAME.into());
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|&s| s > 0)
            .unwrap_or(DEFAULT_SIZE);
        debug!(theme, size, "cursor theme");
        let theme = xcursor::CursorTheme::load(&theme);
        Self::new(
            Box::new(move |name| {
                let path = theme.load_icon(name)?;
                let bytes = std::fs::read(&path)
                    .inspect_err(|err| warn!(%err, path = %path.display(), "cursor unreadable"))
                    .ok()?;
                xcursor::parser::parse_xcursor(&bytes)
            }),
            size,
        )
    }

    pub(crate) fn new(load: Loader, size: u32) -> Self {
        Self {
            load,
            size,
            icons: HashMap::new(),
        }
    }

    /// The cursor `name`.
    pub(crate) fn get(&mut self, name: &str) -> Rc<Icon> {
        if let Some(icon) = self.icons.get(name) {
            return icon.clone();
        }
        let icon = self
            .load_icon(name)
            .or_else(|| {
                debug!(name, "cursor not in the theme; using default");
                self.load_icon(DEFAULT_NAME)
            })
            .unwrap_or_else(|| {
                warn!("cursor theme has no default cursor; using the built-in arrow");
                Icon::arrow()
            });
        let icon = Rc::new(icon);
        self.icons.insert(name.to_owned(), icon.clone());
        icon
    }

    fn load_icon(&mut self, name: &str) -> Option<Icon> {
        let images = (self.load)(name)?;
        Icon::from_images(&images, self.size)
    }
}

impl Icon {
    /// The images whose nominal size is nearest `pixels`, smaller ones
    /// losing ties; `None` when there are none.
    fn from_images(images: &[Image], pixels: u32) -> Option<Self> {
        let nominal = images
            .iter()
            .map(|image| image.size)
            .min_by_key(|&size| (size.abs_diff(pixels), std::cmp::Reverse(size)))?;
        let frames: Vec<IconFrame> = images
            .iter()
            .filter(|image| image.size == nominal)
            .filter_map(IconFrame::from_image)
            .collect();
        (!frames.is_empty()).then_some(Self { frames })
    }

    /// The frame shown `millis` into the animation.
    pub(crate) fn frame(&self, millis: u64) -> &IconFrame {
        let total: u64 = self.frames.iter().map(|f| u64::from(f.delay_ms)).sum();
        if total > 0 {
            let mut at = millis % total;
            for frame in &self.frames {
                if at < u64::from(frame.delay_ms) {
                    return frame;
                }
                at -= u64::from(frame.delay_ms);
            }
        }
        &self.frames[0]
    }

    pub(crate) fn animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// A black arrow with a white outline.
    fn arrow() -> Self {
        let h = u32::try_from(ARROW.len()).unwrap_or(0);
        let w = u32::try_from(ARROW.iter().map(|row| row.len()).max().unwrap_or(0)).unwrap_or(0);
        let mut argb = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let cell = ARROW[y as usize].as_bytes().get(x as usize).copied();
                let pixel: [u8; 4] = match cell {
                    Some(b'#') => [0, 0, 0, 0xff],
                    Some(b'.') => [0xff, 0xff, 0xff, 0xff],
                    _ => [0, 0, 0, 0],
                };
                let at = ((y * w + x) * 4) as usize;
                argb[at..at + 4].copy_from_slice(&pixel);
            }
        }
        let image = Image {
            size: h,
            width: w,
            height: h,
            xhot: 0,
            yhot: 0,
            delay: 0,
            pixels_rgba: argb,
            pixels_argb: Vec::new(),
        };
        Self {
            frames: IconFrame::from_image(&image).into_iter().collect(),
        }
    }
}

impl IconFrame {
    /// xcursor pixels are premultiplied ARGB words, little-endian in the
    /// file: DRM's `Argb8888` byte for byte.
    fn from_image(image: &Image) -> Option<Self> {
        let width = i32::try_from(image.width).ok()?;
        let height = i32::try_from(image.height).ok()?;
        if width == 0
            || height == 0
            || image.pixels_rgba.len() < (image.width * image.height * 4) as usize
        {
            return None;
        }
        let buffer = MemoryRenderBuffer::from_slice(
            &image.pixels_rgba,
            Fourcc::Argb8888,
            (width, height),
            1,
            Transform::Normal,
            None,
        );
        Some(Self {
            buffer,
            size: (width, height),
            hotspot: (
                i32::try_from(image.xhot).unwrap_or(0),
                i32::try_from(image.yhot).unwrap_or(0),
            ),
            delay_ms: image.delay,
        })
    }
}

/// `#` black, `.` white, anything else transparent; the hotspot is the
/// top-left corner.
const ARROW: [&str; 17] = [
    "#",
    "##",
    "#.#",
    "#..#",
    "#...#",
    "#....#",
    "#.....#",
    "#......#",
    "#.......#",
    "#........#",
    "#.....#####",
    "#..#..#",
    "#.# #..#",
    "##  #..#",
    "#    #..#",
    "     #..#",
    "      ##",
];

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn image(size: u32, delay: u32) -> Image {
        Image {
            size,
            width: size,
            height: size,
            xhot: size / 4,
            yhot: size / 8,
            delay,
            pixels_rgba: vec![0xff; (size * size * 4) as usize],
            pixels_argb: Vec::new(),
        }
    }

    fn theme(
        icons: &'static [(&'static str, &'static [(u32, u32)])],
    ) -> (Cursors, Rc<RefCell<Vec<String>>>) {
        let loads = Rc::new(RefCell::new(Vec::new()));
        let seen = loads.clone();
        let cursors = Cursors::new(
            Box::new(move |name| {
                seen.borrow_mut().push(name.to_owned());
                let (_, images) = icons.iter().find(|(n, _)| *n == name)?;
                Some(
                    images
                        .iter()
                        .map(|&(size, delay)| image(size, delay))
                        .collect(),
                )
            }),
            24,
        );
        (cursors, loads)
    }

    #[test]
    fn unknown_names_fall_back_to_default() {
        let (mut cursors, loads) = theme(&[("default", &[(24, 0)])]);
        let icon = cursors.get("wait");
        assert_eq!(icon.frame(0).size, (24, 24));
        assert_eq!(*loads.borrow(), ["wait", "default"]);
        cursors.get("wait");
        assert_eq!(loads.borrow().len(), 2, "cached per name");
    }

    #[test]
    fn a_theme_without_default_gets_the_builtin_arrow() {
        let (mut cursors, _) = theme(&[]);
        let icon = cursors.get("text");
        assert_eq!(icon.frame(0).hotspot, (0, 0));
        assert_eq!(icon.frame(0).size, (11, 17));
    }

    #[test]
    fn the_nearest_nominal_size_is_picked() {
        let (mut cursors, _) = theme(&[
            ("default", &[(16, 0), (24, 0), (32, 0), (48, 0)]),
            ("text", &[(16, 0), (30, 0), (48, 0)]),
        ]);
        let icon = cursors.get("default");
        assert_eq!(icon.frame(0).size, (24, 24));
        assert_eq!(icon.frame(0).hotspot, (6, 3));
        assert_eq!(cursors.get("text").frame(0).size, (30, 30));
    }

    #[test]
    fn animated_cursors_pick_the_frame_by_time() {
        let (mut cursors, _) = theme(&[("wait", &[(24, 100), (24, 50), (24, 50), (32, 10)])]);
        let icon = cursors.get("wait");
        assert!(icon.animated());
        let index = |ms| {
            let frame = icon.frame(ms);
            icon.frames
                .iter()
                .position(|f| std::ptr::eq(f, frame))
                .unwrap()
        };
        assert_eq!(
            [
                index(0),
                index(99),
                index(100),
                index(160),
                index(200),
                index(310)
            ],
            [0, 0, 1, 2, 0, 1]
        );
    }
}
