//! Shaping and drawing text with cosmic-text, in physical pixels. A font
//! stack resolves to its first installed family; missing glyphs fall
//! back over every loaded font.

use cosmic_text::fontdb::{self, Database};
use cosmic_text::{
    Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    SwashCache, Wrap,
};
use tiny_skia::Pixmap;
use tracing::warn;

use super::damage::Px;

pub struct Text {
    fonts: FontSystem,
    swash: SwashCache,
    warned: bool,
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Text")
            .field("faces", &self.fonts.db().len())
            .finish_non_exhaustive()
    }
}

/// What to draw: `text` in `stack`, `size` physical pixels, wrapped at
/// `width` when `wrap`, else cut there with `…`.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    pub text: &'a str,
    pub stack: &'a [String],
    pub size: f32,
    pub width: f32,
    pub wrap: bool,
}

impl Text {
    /// Every font installed on the system.
    #[must_use]
    pub fn system() -> Self {
        let mut db = Database::new();
        db.load_system_fonts();
        Self::with_db(db)
    }

    /// Only these font files.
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
            warned: false,
        }
    }

    fn family(&mut self, stack: &[String]) -> Option<String> {
        let db = self.fonts.db();
        let found = stack.iter().find_map(|name| installed(db, name));
        if found.is_none() && !self.warned {
            self.warned = true;
            warn!(?stack, "no font of the stack is installed");
        }
        found
    }

    fn shape(&mut self, run: Run<'_>) -> Option<Buffer> {
        if run.text.is_empty() || run.size <= 0.0 {
            return None;
        }
        let family = self.family(run.stack)?;
        let fonts = &mut self.fonts;
        let mut buffer = Buffer::new(fonts, Metrics::new(run.size, (run.size * 1.3).ceil()));
        buffer.set_size(Some(run.width.max(1.0)), None);
        if run.wrap {
            buffer.set_wrap(Wrap::WordOrGlyph);
        } else {
            buffer.set_wrap(Wrap::None);
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        }
        let attrs = Attrs::new().family(Family::Name(&family));
        buffer.set_text(run.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(fonts, false);
        Some(buffer)
    }

    /// Width and height `run` takes.
    pub fn measure(&mut self, run: Run<'_>) -> (f32, f32) {
        let Some(buffer) = self.shape(run) else {
            return (0.0, 0.0);
        };
        extent(&buffer)
    }

    /// Draws `run` with its top-left at (`x`, `y`); returns the pixels it
    /// may have touched.
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        run: Run<'_>,
        x: f32,
        y: f32,
        color: locus_config::Color,
    ) -> Px {
        let mut drawn = Px::default();
        let Some(mut buffer) = self.shape(run) else {
            return drawn;
        };
        let color = Color::rgba(color.r, color.g, color.b, color.a);
        let Self { fonts, swash, .. } = self;
        buffer.draw(fonts, swash, color, |gx, gy, w, h, c| {
            #[expect(clippy::cast_precision_loss, reason = "glyph pixel offsets are small")]
            let area = fill(pixmap, x + gx as f32, y + gy as f32, w, h, c);
            drawn = drawn.union(area);
        });
        drawn
    }
}

fn extent(buffer: &Buffer) -> (f32, f32) {
    let line_height = buffer.metrics().line_height;
    let mut width: f32 = 0.0;
    let mut lines = 0u16;
    for run in buffer.layout_runs() {
        width = width.max(run.line_w);
        lines += 1;
    }
    (width, line_height * f32::from(lines))
}

/// The installed family `name` stands for: itself, or the database's
/// choice for a generic name.
fn installed(db: &Database, name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let generic = match lower.as_str() {
        "monospace" => Some(db.family_name(&fontdb::Family::Monospace).to_owned()),
        "sans-serif" => Some(db.family_name(&fontdb::Family::SansSerif).to_owned()),
        "serif" => Some(db.family_name(&fontdb::Family::Serif).to_owned()),
        _ => None,
    };
    let candidate = generic.unwrap_or_else(|| name.to_owned());
    db.faces()
        .flat_map(|face| &face.families)
        .find(|(family, _)| family.eq_ignore_ascii_case(&candidate))
        .map(|(family, _)| family.clone())
}

/// Source-over of a straight-alpha colour onto premultiplied pixels.
/// Returns the pixels covered.
#[expect(clippy::many_single_char_names, reason = "pixel arithmetic")]
fn fill(pixmap: &mut Pixmap, x: f32, y: f32, w: u32, h: u32, color: Color) -> Px {
    let alpha = u32::from(color.a());
    if alpha == 0 {
        return Px::default();
    }
    let (width, height) = (pixmap.width(), pixmap.height());
    #[expect(clippy::cast_possible_truncation, reason = "pixel coordinates")]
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
    let edge = |v: i64| u32::try_from(v.max(0)).unwrap_or(u32::MAX);
    Px::new(
        edge(x0),
        edge(y0),
        edge(x0 + i64::from(w)),
        edge(y0 + i64::from(h)),
    )
    .within(width, height)
}

fn clamp_u8(v: u32) -> u8 {
    u8::try_from(v.min(255)).unwrap_or(u8::MAX)
}
