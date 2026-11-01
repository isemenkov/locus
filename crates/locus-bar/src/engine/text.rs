//! Font stacks, shaping and glyph rasterisation.
//!
//! A stack resolves to its first installed family; glyphs that family lacks
//! fall back through cosmic-text's own per-glyph fallback over every loaded
//! font. Each missing family is warned about once. Shaped buffers are kept
//! per (text, family, size, width limit) and reused across frames.

use std::collections::{HashMap, HashSet};

use cosmic_text::fontdb::{self, Database};
use cosmic_text::{
    Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    SwashCache, Wrap,
};
use tiny_skia::Pixmap;
use tracing::warn;

use crate::BarError;

/// The fonts the bar can draw with.
pub struct Text {
    fonts: FontSystem,
    swash: SwashCache,
    buffers: HashMap<Key, Buffer>,
    /// Families resolved per stack.
    resolved: HashMap<Vec<String>, Option<String>>,
    warned: HashSet<String>,
    /// Buffers used since the last [`Text::sweep`].
    used: HashSet<Key>,
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Text")
            .field("faces", &self.fonts.db().len())
            .field("buffers", &self.buffers.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    family: String,
    /// `f32::to_bits` of the physical font size and width limit.
    size: u32,
    limit: Option<u32>,
}

/// What to draw: `text` in the first installed family of `stack`, `size`
/// logical pixels tall.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    pub text: &'a str,
    pub stack: &'a [String],
    pub size: f32,
}

/// Whether `c` is drawn as an icon: Nerd Font glyphs live in the Private
/// Use Areas; flags and pictographs in the emoji blocks.
#[must_use]
pub fn is_icon(c: char) -> bool {
    matches!(
        u32::from(c),
        0xE000..=0xF8FF
            | 0xF_0000..=0x10_FFFD
            | 0x1_F1E6..=0x1_F1FF
            | 0x1_F300..=0x1_FAFF
            | 0x2600..=0x27BF
    )
}

/// `text` cut into its longest runs of icons and of other characters, in
/// order; `true` marks icons.
#[must_use]
pub fn pieces(text: &str) -> Vec<(&str, bool)> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut icon = None;
    for (i, c) in text.char_indices() {
        let this = is_icon(c);
        if icon.is_some_and(|icon| icon != this) {
            pieces.push((&text[start..i], !this));
            start = i;
        }
        icon = Some(this);
    }
    if let Some(icon) = icon {
        pieces.push((&text[start..], icon));
    }
    pieces
}

/// One line of a widget: text and icon pieces in order, each icon drawn
/// at the icon size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pieces: Vec<(String, bool)>,
    icon_size: Option<f32>,
}

impl Line {
    /// `icon` as one icon piece, whatever its characters.
    #[must_use]
    pub fn icon(icon: &str) -> Self {
        let mut line = Self::default();
        line.push_icon(icon);
        line
    }

    /// Its icons drawn at `size` logical pixels instead of the widget's
    /// icon size; `None` keeps the widget's.
    #[must_use]
    pub fn with_icon_size(self, size: Option<f32>) -> Self {
        Self {
            icon_size: size,
            ..self
        }
    }

    #[must_use]
    pub fn icon_size(&self) -> Option<f32> {
        self.icon_size
    }

    /// Appends `text`, its icon characters as icons.
    pub fn push_text(&mut self, text: &str) {
        for (piece, icon) in pieces(text) {
            self.push(piece, icon);
        }
    }

    /// Appends `icon` as an icon piece.
    pub fn push_icon(&mut self, icon: &str) {
        self.push(icon, true);
    }

    fn push(&mut self, piece: &str, icon: bool) {
        if piece.is_empty() {
            return;
        }
        match self.pieces.last_mut() {
            Some((last, last_icon)) if *last_icon == icon => last.push_str(piece),
            _ => self.pieces.push((piece.to_owned(), icon)),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The pieces in order; `true` marks icons.
    pub fn pieces(&self) -> impl Iterator<Item = (&str, bool)> {
        self.pieces
            .iter()
            .map(|(piece, icon)| (piece.as_str(), *icon))
    }
}

impl From<&str> for Line {
    fn from(text: &str) -> Self {
        let mut line = Self::default();
        line.push_text(text);
        line
    }
}

impl From<String> for Line {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.pieces
            .iter()
            .try_for_each(|(piece, _)| f.write_str(piece))
    }
}

impl Text {
    /// Every font installed on the system.
    #[must_use]
    pub fn system() -> Self {
        let mut db = Database::new();
        db.load_system_fonts();
        Self::with_db(db)
    }

    /// Only these font files: tests stay independent of the machine.
    #[must_use]
    pub fn from_fonts(fonts: impl IntoIterator<Item = Vec<u8>>) -> Self {
        let mut db = Database::new();
        for data in fonts {
            db.load_font_data(data);
        }
        Self::with_db(db)
    }

    fn with_db(mut db: Database) -> Self {
        let first = |mono: bool| {
            db.faces()
                .find(|face| !mono || face.monospaced)
                .and_then(|face| face.families.first())
                .map(|(name, _)| name.clone())
        };
        let (mono, any) = (first(true).or_else(|| first(false)), first(false));
        if let Some(mono) = mono {
            db.set_monospace_family(mono);
        }
        if let Some(any) = any {
            db.set_sans_serif_family(any.clone());
            db.set_serif_family(any);
        }
        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            swash: SwashCache::new(),
            buffers: HashMap::new(),
            resolved: HashMap::new(),
            warned: HashSet::new(),
            used: HashSet::new(),
        }
    }

    /// # Errors
    ///
    /// [`BarError::Font`] when no family of `stack` is installed.
    pub fn check(&mut self, stack: &[String]) -> Result<(), BarError> {
        self.family(stack).map(drop).ok_or_else(|| BarError::Font {
            stack: stack.to_vec(),
        })
    }

    fn family(&mut self, stack: &[String]) -> Option<String> {
        resolve(&mut self.resolved, &mut self.warned, self.fonts.db(), stack)
    }

    /// The width `run` takes, logical pixels.
    pub fn measure(&mut self, run: Run<'_>, scale: f32) -> f32 {
        self.buffer(run, scale, None)
            .map_or(0.0, |buffer| width(buffer) / scale)
    }

    /// Draws `run` with its left edge at `x` and centred on `center_y`
    /// (logical), cut to `limit` logical pixels with `…`.
    #[expect(
        clippy::too_many_arguments,
        reason = "a draw call: target, run, place, limit, colour, scale"
    )]
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        run: Run<'_>,
        x: f32,
        center_y: f32,
        limit: Option<f32>,
        color: locus_config::Color,
        scale: f32,
    ) {
        let Some(key) = self.key(run, scale, limit) else {
            return;
        };
        let Self {
            fonts,
            swash,
            buffers,
            ..
        } = self;
        let buffer = buffers
            .entry(key.clone())
            .or_insert_with(|| shape(fonts, &key));
        let line_height = buffer.metrics().line_height;
        let top = center_y * scale - line_height / 2.0;
        let left = x * scale;
        let color = Color::rgba(color.r, color.g, color.b, color.a);
        buffer.draw(fonts, swash, color, |gx, gy, w, h, c| {
            #[expect(clippy::cast_precision_loss, reason = "glyph pixel offsets are small")]
            let (px, py) = (left + gx as f32, top + gy as f32);
            fill(pixmap, px, py, w, h, c);
        });
    }

    /// Drops buffers not drawn or measured since the last sweep.
    pub fn sweep(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.buffers.retain(|key, _| used.contains(key));
    }

    fn key(&mut self, run: Run<'_>, scale: f32, limit: Option<f32>) -> Option<Key> {
        let family = self.family(run.stack)?;
        if run.text.is_empty() {
            return None;
        }
        let key = Key {
            text: run.text.to_owned(),
            family,
            size: (run.size * scale).to_bits(),
            limit: limit.map(|l| (l * scale).max(0.0).to_bits()),
        };
        self.used.insert(key.clone());
        Some(key)
    }

    fn buffer(&mut self, run: Run<'_>, scale: f32, limit: Option<f32>) -> Option<&mut Buffer> {
        let key = self.key(run, scale, limit)?;
        let fonts = &mut self.fonts;
        Some(
            self.buffers
                .entry(key.clone())
                .or_insert_with(|| shape(fonts, &key)),
        )
    }
}

/// The installed family `name` stands for: itself, or the database's
/// choice for a generic name.
fn installed(db: &Database, name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let family = match lower.as_str() {
        "monospace" => Some(db.family_name(&fontdb::Family::Monospace).to_owned()),
        "sans-serif" => Some(db.family_name(&fontdb::Family::SansSerif).to_owned()),
        "serif" => Some(db.family_name(&fontdb::Family::Serif).to_owned()),
        _ => None,
    };
    let candidate = family.unwrap_or_else(|| name.to_owned());
    db.faces()
        .flat_map(|face| &face.families)
        .find(|(family, _)| family.eq_ignore_ascii_case(&candidate))
        .map(|(family, _)| family.clone())
}

/// The first installed family of `stack`, cached; every family before it
/// is warned about once.
fn resolve(
    resolved: &mut HashMap<Vec<String>, Option<String>>,
    warned: &mut HashSet<String>,
    db: &Database,
    stack: &[String],
) -> Option<String> {
    if let Some(family) = resolved.get(stack) {
        return family.clone();
    }
    let mut found = None;
    for name in stack {
        if let Some(family) = installed(db, name) {
            found = Some(family);
            break;
        }
        if warned.insert(name.clone()) {
            warn!(family = name, "font family not installed; falling back");
        }
    }
    resolved.insert(stack.to_vec(), found.clone());
    found
}

fn shape(fonts: &mut FontSystem, key: &Key) -> Buffer {
    let size = f32::from_bits(key.size);
    let mut buffer = Buffer::new(fonts, Metrics::new(size, (size * 1.25).ceil()));
    buffer.set_wrap(Wrap::None);
    if let Some(limit) = key.limit {
        buffer.set_size(Some(f32::from_bits(limit)), None);
        buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
    }
    let attrs = Attrs::new().family(Family::Name(&key.family));
    buffer.set_text(&key.text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    buffer
}

fn width(buffer: &Buffer) -> f32 {
    buffer
        .layout_runs()
        .map(|run| run.line_w)
        .fold(0.0, f32::max)
}

/// Source-over of a straight-alpha colour onto premultiplied pixels.
#[expect(clippy::many_single_char_names, reason = "pixel arithmetic")]
fn fill(pixmap: &mut Pixmap, x: f32, y: f32, w: u32, h: u32, color: Color) {
    let alpha = u32::from(color.a());
    if alpha == 0 {
        return;
    }
    let (width, height) = (pixmap.width(), pixmap.height());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "pixel coordinates inside a bar"
    )]
    let (x0, y0) = (x.round() as i64, y.round() as i64);
    let data = pixmap.data_mut();
    for dy in 0..i64::from(h) {
        for dx in 0..i64::from(w) {
            let (px, py) = (x0 + dx, y0 + dy);
            if px < 0 || py < 0 || px >= i64::from(width) || py >= i64::from(height) {
                continue;
            }
            #[expect(
                clippy::cast_sign_loss,
                clippy::cast_possible_truncation,
                reason = "checked non-negative and inside the pixmap"
            )]
            let i = ((py as usize) * (width as usize) + px as usize) * 4;
            let src = [color.r(), color.g(), color.b()];
            for c in 0..3 {
                let s = u32::from(src[c]) * alpha / 255;
                let d = u32::from(data[i + c]);
                data[i + c] = clamp_u8(s + d * (255 - alpha) / 255);
            }
            let d = u32::from(data[i + 3]);
            data[i + 3] = clamp_u8(alpha + d * (255 - alpha) / 255);
        }
    }
}

fn clamp_u8(v: u32) -> u8 {
    u8::try_from(v.min(255)).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_split_icons_from_text() {
        assert_eq!(pieces(""), []);
        assert_eq!(pieces("cpu 5%"), [("cpu 5%", false)]);
        assert_eq!(pieces("\u{f0db}"), [("\u{f0db}", true)]);
        assert_eq!(
            pieces("\u{f028} 50%"),
            [("\u{f028}", true), (" 50%", false)]
        );
        assert_eq!(
            pieces("a\u{1f1fa}\u{1f1e6}b\u{f0001}"),
            [
                ("a", false),
                ("\u{1f1fa}\u{1f1e6}", true),
                ("b", false),
                ("\u{f0001}", true)
            ]
        );
        assert!(is_icon('\u{2600}'));
        assert!(!is_icon('\u{2026}'));
    }

    #[test]
    fn lines_keep_marked_icons_apart_from_text() {
        let mut line = Line::from("a \u{f028}");
        line.push_icon("BAT");
        line.push_text(" 5% \u{2193}");
        let pieces: Vec<_> = line.pieces().collect();
        assert_eq!(
            pieces,
            [
                ("a ", false),
                ("\u{f028}BAT", true),
                (" 5% \u{2193}", false)
            ]
        );
        assert_eq!(line.to_string(), "a \u{f028}BAT 5% \u{2193}");
        assert!(Line::from("").is_empty());
        assert!(Line::icon("").is_empty());
        assert_eq!(Line::icon("x").pieces().collect::<Vec<_>>(), [("x", true)]);
    }
}
