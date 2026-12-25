//! Tray icons as premultiplied RGBA, resolved on the D-Bus thread:
//! `IconPixmap` data, or an icon name looked up in a theme and the item's
//! own `IconThemePath`, decoded from PNG or rasterised from SVG.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use resvg::{tiny_skia, usvg};
use tracing::debug;

use crate::model::TrayIcon;

/// One `IconPixmap` entry: width, height, ARGB32 in network byte order.
pub type RawPixmap = (i32, i32, Vec<u8>);

/// The entry to use for `size` physical pixels: the smallest at least
/// that big, else the biggest. Entries whose data does not match their
/// size are skipped.
#[must_use]
pub fn pick(pixmaps: &[RawPixmap], size: u32) -> Option<&RawPixmap> {
    let valid = pixmaps.iter().filter(|(w, h, data)| {
        *w > 0
            && *h > 0
            && usize::try_from(i64::from(*w) * i64::from(*h) * 4).is_ok_and(|n| n == data.len())
    });
    let edge = |(w, h, _): &&RawPixmap| u32::try_from((*w).min(*h)).unwrap_or(0);
    let (big, small): (Vec<_>, Vec<_>) = valid.partition(|p| edge(p) >= size);
    big.into_iter()
        .min_by_key(edge)
        .or_else(|| small.into_iter().max_by_key(edge))
}

/// ARGB32 big-endian to premultiplied RGBA.
#[must_use]
pub fn argb_to_rgba(argb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(argb.len());
    for &[alpha, red, green, blue] in argb.as_chunks::<4>().0 {
        let premultiply = |channel: u8| {
            let value = (u16::from(channel) * u16::from(alpha) + 127) / 255;
            u8::try_from(value).unwrap_or(u8::MAX)
        };
        out.extend_from_slice(&[
            premultiply(red),
            premultiply(green),
            premultiply(blue),
            alpha,
        ]);
    }
    out
}

/// The `IconPixmap` entry for `size`, converted.
#[must_use]
pub fn from_pixmaps(pixmaps: &[RawPixmap], size: u32) -> Option<TrayIcon> {
    let (w, h, data) = pick(pixmaps, size)?;
    Some(TrayIcon {
        width: u32::try_from(*w).ok()?,
        height: u32::try_from(*h).ok()?,
        rgba: Arc::from(argb_to_rgba(data)),
    })
}

/// The file for icon `name`: an absolute path as is, else the item's
/// `theme_path` (its top level, then any `…/<size>x<size>/…/name`), else
/// `theme` through the freedesktop lookup.
#[must_use]
pub fn find(name: &str, theme: &str, theme_path: Option<&Path>, size: u32) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_path_buf());
    }
    if let Some(dir) = theme_path.filter(|d| !d.as_os_str().is_empty())
        && let Some(found) = in_dir(dir, name, size)
    {
        return Some(found);
    }
    let size = u16::try_from(size).unwrap_or(u16::MAX);
    freedesktop_icons::lookup(name)
        .with_theme(theme)
        .with_size(size)
        .find()
}

fn in_dir(dir: &Path, name: &str, size: u32) -> Option<PathBuf> {
    for ext in ["png", "svg"] {
        let flat = dir.join(format!("{name}.{ext}"));
        if flat.is_file() {
            return Some(flat);
        }
    }
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    walk(dir, 0, &mut |path| {
        let stem = path.file_stem().and_then(|s| s.to_str());
        let ext = path.extension().and_then(|s| s.to_str());
        if stem == Some(name) && matches!(ext, Some("png" | "svg")) {
            let dir_size = path
                .ancestors()
                .filter_map(|a| a.file_name()?.to_str())
                .find_map(|part| part.split_once('x')?.0.parse::<u32>().ok())
                .unwrap_or(if ext == Some("svg") { u32::MAX } else { 0 });
            found.push((dir_size, path.to_path_buf()));
        }
    });
    let (big, small): (Vec<_>, Vec<_>) = found.into_iter().partition(|(s, _)| *s >= size);
    big.into_iter()
        .min_by_key(|(s, _)| *s)
        .or_else(|| small.into_iter().max_by_key(|(s, _)| *s))
        .map(|(_, p)| p)
}

fn walk(dir: &Path, depth: u32, visit: &mut impl FnMut(&Path)) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, depth + 1, visit);
        } else {
            visit(&path);
        }
    }
}

/// A PNG or SVG file at `size` physical pixels (SVG) or as drawn (PNG).
#[must_use]
pub fn load(path: &Path, size: u32) -> Option<TrayIcon> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(err) => {
            debug!(%err, path = %path.display(), "tray icon");
            return None;
        }
    };
    let pixmap = if path.extension().and_then(|e| e.to_str()) == Some("svg") {
        rasterise(&data, size)?
    } else {
        tiny_skia::Pixmap::decode_png(&data).ok()?
    };
    let (width, height) = (pixmap.width(), pixmap.height());
    Some(TrayIcon {
        width,
        height,
        rgba: Arc::from(pixmap.take()),
    })
}

fn rasterise(data: &[u8], size: u32) -> Option<tiny_skia::Pixmap> {
    let tree =
        usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size.max(1), size.max(1))?;
    let natural = tree.size();
    #[expect(clippy::cast_precision_loss, reason = "icon sizes")]
    let target = size as f32;
    let scale = (target / natural.width()).min(target / natural.height());
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

/// Icons by (name, theme path, size); cleared when it grows past
/// [`NameCache::LIMIT`], so changing icon names cannot grow it forever.
#[derive(Debug, Default)]
pub struct NameCache {
    icons: HashMap<(String, Option<PathBuf>, u32), Option<TrayIcon>>,
}

impl NameCache {
    pub const LIMIT: usize = 128;

    pub fn get(
        &mut self,
        name: &str,
        theme: &str,
        theme_path: Option<&Path>,
        size: u32,
    ) -> Option<TrayIcon> {
        let key = (name.to_owned(), theme_path.map(Path::to_path_buf), size);
        if let Some(icon) = self.icons.get(&key) {
            return icon.clone();
        }
        if self.icons.len() >= Self::LIMIT {
            self.icons.clear();
        }
        let icon = find(name, theme, theme_path, size).and_then(|path| load(&path, size));
        self.icons.insert(key, icon.clone());
        icon
    }

    pub fn clear(&mut self) {
        self.icons.clear();
    }
}
