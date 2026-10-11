#![allow(clippy::unwrap_used, reason = "test fixtures")]

use image::{Rgba, RgbaImage};
use locus_config::{Color, WallpaperMode};
use locus_wallpaper::compose::{Placement, Recent, compose, place, xrgb};

const MODES: [WallpaperMode; 5] = [
    WallpaperMode::Fill,
    WallpaperMode::Fit,
    WallpaperMode::Stretch,
    WallpaperMode::Center,
    WallpaperMode::Tile,
];

#[test]
fn geometry_per_mode() {
    let cases = [
        (
            WallpaperMode::Fill,
            (400, 300),
            (1920, 1080),
            Placement {
                crop: (0, 37, 400, 225),
                size: (1920, 1080),
                at: (0, 0),
            },
        ),
        (
            WallpaperMode::Fill,
            (1000, 3000),
            (1920, 1080),
            Placement {
                crop: (0, 1218, 1000, 563),
                size: (1920, 1080),
                at: (0, 0),
            },
        ),
        (
            WallpaperMode::Fit,
            (400, 300),
            (1920, 1080),
            Placement {
                crop: (0, 0, 400, 300),
                size: (1440, 1080),
                at: (240, 0),
            },
        ),
        (
            WallpaperMode::Fit,
            (1080, 1920),
            (1920, 1080),
            Placement {
                crop: (0, 0, 1080, 1920),
                size: (608, 1080),
                at: (656, 0),
            },
        ),
        (
            WallpaperMode::Stretch,
            (3, 7),
            (1920, 1080),
            Placement {
                crop: (0, 0, 3, 7),
                size: (1920, 1080),
                at: (0, 0),
            },
        ),
        (
            WallpaperMode::Center,
            (4000, 100),
            (1920, 1080),
            Placement {
                crop: (1040, 0, 1920, 100),
                size: (1920, 100),
                at: (0, 490),
            },
        ),
        (
            WallpaperMode::Center,
            (101, 51),
            (200, 100),
            Placement {
                crop: (0, 0, 101, 51),
                size: (101, 51),
                at: (49, 24),
            },
        ),
        (
            WallpaperMode::Tile,
            (64, 32),
            (1920, 1080),
            Placement {
                crop: (0, 0, 64, 32),
                size: (64, 32),
                at: (0, 0),
            },
        ),
    ];
    for (mode, source, target, expected) in cases {
        assert_eq!(place(mode, source, target), expected, "{mode:?} {source:?}");
    }
}

#[test]
fn degenerate_sizes_stay_in_bounds() {
    let sizes = [
        (1, 1),
        (1, 10_000),
        (10_000, 1),
        (7, 3),
        (3840, 2160),
        (0, 0),
    ];
    for mode in MODES {
        for source in sizes {
            for target in sizes {
                let p = place(mode, source, target);
                let (sw, sh) = (source.0.max(1), source.1.max(1));
                let (left, top, width, height) = p.crop;
                assert!(
                    width >= 1 && height >= 1,
                    "{mode:?} {source:?} {target:?}: {p:?}"
                );
                assert!(
                    left + width <= sw && top + height <= sh,
                    "{mode:?} {source:?} {target:?}: {p:?}"
                );
                assert!(p.size.0 >= 1 && p.size.1 >= 1, "{mode:?}: {p:?}");
                assert!(p.at.0 >= 0 && p.at.1 >= 0, "{mode:?}: {p:?}");
                if mode != WallpaperMode::Tile {
                    let (tw, th) = (i64::from(target.0.max(1)), i64::from(target.1.max(1)));
                    assert!(p.at.0 + i64::from(p.size.0) <= tw, "{mode:?}: {p:?}");
                    assert!(p.at.1 + i64::from(p.size.1) <= th, "{mode:?}: {p:?}");
                }
            }
        }
    }
}

/// A 4×2 image: red left half, blue right half, a green top-left pixel.
fn halves() -> RgbaImage {
    RgbaImage::from_fn(4, 2, |x, y| match (x, y) {
        (0, 0) => Rgba([0, 255, 0, 255]),
        (0 | 1, _) => Rgba([255, 0, 0, 255]),
        _ => Rgba([0, 0, 255, 255]),
    })
}

/// `[r, g, b, a]` at `x, y` of an XRGB buffer `width` wide.
fn pixel(buffer: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = usize::try_from((y * width + x) * 4).unwrap();
    [buffer[i + 2], buffer[i + 1], buffer[i], buffer[i + 3]]
}

#[test]
fn colour_fills_what_the_image_leaves() {
    let grey = Color::rgba(0x40, 0x40, 0x40, 0x10);
    let fit = xrgb(&compose(Some(&halves()), WallpaperMode::Fit, grey, 8, 8).unwrap());
    assert_eq!(pixel(&fit, 8, 0, 0), [0x40, 0x40, 0x40, 0xff]);
    assert_eq!(pixel(&fit, 8, 1, 7), [0x40, 0x40, 0x40, 0xff]);
    assert_eq!(pixel(&fit, 8, 7, 4)[2], 255);
    let solid = xrgb(&compose(None, WallpaperMode::Fill, grey, 3, 2).unwrap());
    assert!(solid.chunks(4).all(|p| p == [0x40, 0x40, 0x40, 0xff]));
    assert!(compose(None, WallpaperMode::Fill, grey, 0, 2).is_none());
}

#[test]
fn center_and_tile_copy_pixels_exactly() {
    let black = Color::rgb(0, 0, 0);
    let center = xrgb(&compose(Some(&halves()), WallpaperMode::Center, black, 8, 4).unwrap());
    assert_eq!(pixel(&center, 8, 2, 1), [0, 255, 0, 255]);
    assert_eq!(pixel(&center, 8, 5, 2), [0, 0, 255, 255]);
    assert_eq!(pixel(&center, 8, 0, 0), [0, 0, 0, 255]);
    let tile = xrgb(&compose(Some(&halves()), WallpaperMode::Tile, black, 9, 5).unwrap());
    for (x, y) in [(0, 0), (4, 0), (8, 0), (0, 2), (4, 4)] {
        assert_eq!(pixel(&tile, 9, x, y), [0, 255, 0, 255], "{x},{y}");
    }
    assert_eq!(pixel(&tile, 9, 6, 3), [0, 0, 255, 255]);
}

#[test]
fn transparent_pixels_show_the_colour() {
    let image = RgbaImage::from_pixel(2, 2, Rgba([255, 255, 255, 0]));
    let out = xrgb(
        &compose(
            Some(&image),
            WallpaperMode::Stretch,
            Color::rgb(10, 20, 30),
            4,
            4,
        )
        .unwrap(),
    );
    assert!(out.chunks(4).all(|p| p == [30, 20, 10, 0xff]));
}

#[test]
fn recent_keeps_the_last_three() {
    let mut recent = Recent::new(3);
    let mut made = 0;
    let mut get = |recent: &mut Recent<u32, u32>, key| {
        *recent
            .get_or_insert_with(key, || {
                made += 1;
                Some(key * 10)
            })
            .unwrap()
    };
    for key in [1, 2, 3] {
        assert_eq!(get(&mut recent, key), key * 10);
    }
    assert_eq!(get(&mut recent, 1), 10);
    assert_eq!(get(&mut recent, 4), 40);
    assert_eq!(recent.keys().copied().collect::<Vec<_>>(), [4, 1, 3]);
    assert_eq!(get(&mut recent, 2), 20);
    assert_eq!(made, 5);
    assert!(recent.get_or_insert_with(9, || None).is_none());
    assert_eq!(recent.keys().copied().collect::<Vec<_>>(), [2, 4, 1]);
}

/// A gradient with a hard diagonal, so scaling and cropping show.
fn fixture(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let r = u8::try_from(x * 255 / width.max(2).saturating_sub(1).max(1)).unwrap_or(255);
        let g = u8::try_from(y * 255 / height.max(2).saturating_sub(1).max(1)).unwrap_or(255);
        let b = if x * height > y * width { 200 } else { 40 };
        Rgba([r, g, b, 255])
    })
}

fn png(mode: WallpaperMode, source: (u32, u32), logical: (u32, u32), scale: f64) -> Vec<u8> {
    let physical = |n: u32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "small test sizes"
        )]
        let p = (f64::from(n) * scale).round() as u32;
        p
    };
    compose(
        Some(&fixture(source.0, source.1)),
        mode,
        Color::rgb(0x24, 0x29, 0x33),
        physical(logical.0),
        physical(logical.1),
    )
    .unwrap()
    .encode_png()
    .unwrap()
}

#[test]
fn snapshot_fill_landscape_source() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Fill, (90, 40), (64, 36), 1.0));
}

#[test]
fn snapshot_fill_portrait_source_at_1_5() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Fill, (30, 70), (64, 36), 1.5));
}

#[test]
fn snapshot_fit_portrait_source() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Fit, (30, 70), (64, 36), 1.0));
}

#[test]
fn snapshot_fit_on_portrait_output_at_1_5() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Fit, (90, 40), (36, 64), 1.5));
}

#[test]
fn snapshot_stretch() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Stretch, (30, 70), (64, 36), 1.0));
}

#[test]
fn snapshot_center_at_1_5() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Center, (40, 30), (64, 36), 1.5));
}

#[test]
fn snapshot_tile() {
    insta::assert_binary_snapshot!(".png", png(WallpaperMode::Tile, (20, 15), (64, 36), 1.0));
}
