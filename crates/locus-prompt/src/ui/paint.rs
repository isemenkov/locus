//! Drawing the overlay and the card into a pixmap of an output's
//! physical size. Layout is in logical pixels, multiplied by the scale.

use locus_config::{Color, PromptStyle};
use tiny_skia::{
    ColorU8, FillRule, LineCap, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Stroke, Transform,
};

use super::damage::Px;
use super::text::{Run, Text};
use crate::card::{Card, LockView};
use crate::logo::Logo;

const CARD_WIDTH: f32 = 460.0;
const MARGIN: f32 = 16.0;
const PADDING: f32 = 24.0;
const ICON: f32 = 40.0;
const ICON_GAP: f32 = 16.0;
const LOGO_WIDTH: f32 = 640.0;
const LOGO_GAP: f32 = 24.0;
const FIELD_HEIGHT: f32 = 40.0;
const FIELD_ICON: f32 = 16.0;
const MESSAGE: f32 = 17.0;
const DETAIL: f32 = 12.0;
const BODY: f32 = 14.0;
const PROMPT: f32 = 15.0;
const HINT: f32 = 11.0;
const LOCK_LOGO_WIDTH: f32 = 320.0;
const LOCK_FIELD_WIDTH: f32 = 380.0;
/// The clock and the date above the field, and on an output without it.
const LOCK_CLOCK: (f32, f32) = (43.0, 16.0);
const LOCK_CLOCK_ALONE: (f32, f32) = (128.0, 28.0);
const LOCK_FIELD_GAP: f32 = 20.0;
const FIELD_GAP: f32 = 8.0;
const STATUS_GAP: f32 = 6.0;
/// Around a lock screen note, over a backdrop that reaches under it.
const NOTE_PADDING: f32 = 4.0;

pub const CAPS_LOCK: &str = "Caps Lock is on";

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub font: Vec<String>,
    /// Overlay opacity.
    pub dim: f32,
    pub background: Color,
    pub text: Color,
    pub accent: Color,
    pub error: Color,
    /// Logical pixels.
    pub radius: f32,
}

impl Theme {
    #[must_use]
    pub fn new(style: &PromptStyle) -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "a corner radius")]
        let radius = style.corner_radius as f32;
        Self {
            font: style.font.clone(),
            dim: style.dim,
            background: style.background,
            text: style.text,
            accent: style.accent,
            error: style.error,
            radius,
        }
    }
}

/// What a surface shows on its base colour.
#[derive(Clone, Copy, Debug)]
pub enum Content<'a> {
    /// The prompt's overlay, with the card on one output.
    Card(Option<&'a Card>),
    /// The lock screen: the logo, the clock and the date, and the card's
    /// fields and notes under them on one output.
    Lock(&'a LockView, Option<&'a Card>),
}

/// Where [`draw`] painted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Every pixel touched is in here.
    pub painted: Px,
    /// What a backdrop keeps clear of: `painted` and the room kept for
    /// notes.
    pub reserved: Px,
}

/// The colour under everything: the overlay's dimming, or the lock
/// screen's opaque background.
#[must_use]
pub fn base(theme: &Theme, content: Content<'_>) -> tiny_skia::Color {
    match content {
        Content::Card(_) => tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, theme.dim.clamp(0.0, 1.0))
            .unwrap_or(tiny_skia::Color::BLACK),
        Content::Lock(..) => {
            let Color { r, g, b, .. } = theme.background;
            tiny_skia::Color::from_rgba8(r, g, b, 0xff)
        }
    }
}

/// Draws `content` over what `pixmap` holds.
pub fn draw(
    pixmap: &mut Pixmap,
    scale: f32,
    theme: &Theme,
    content: Content<'_>,
    text: &mut Text,
) -> Drawn {
    let mut painter = Painter {
        pixmap,
        scale,
        theme,
        text,
        drawn: Drawn::default(),
    };
    match content {
        Content::Card(None) => {}
        Content::Card(Some(card)) => painter.card(card),
        Content::Lock(view, card) => painter.lock(view, card),
    }
    painter.drawn
}

/// An output's surface: the overlay, and the card when `card` is set.
#[must_use]
pub fn paint(
    width: u32,
    height: u32,
    scale: f32,
    theme: &Theme,
    card: Option<&Card>,
    text: &mut Text,
) -> Option<Pixmap> {
    whole(width, height, scale, theme, Content::Card(card), text)
}

/// An output of a locked session, opaque: the logo, the clock and the
/// date, and `card`'s fields and notes under them when it is set.
#[must_use]
pub fn paint_lock(
    width: u32,
    height: u32,
    scale: f32,
    theme: &Theme,
    view: &LockView,
    card: Option<&Card>,
    text: &mut Text,
) -> Option<Pixmap> {
    whole(width, height, scale, theme, Content::Lock(view, card), text)
}

fn whole(
    width: u32,
    height: u32,
    scale: f32,
    theme: &Theme,
    content: Content<'_>,
    text: &mut Text,
) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)?;
    pixmap.fill(base(theme, content));
    draw(&mut pixmap, scale, theme, content, text);
    Some(pixmap)
}

struct Painter<'a> {
    pixmap: &'a mut Pixmap,
    scale: f32,
    theme: &'a Theme,
    text: &'a mut Text,
    drawn: Drawn,
}

/// One block of the card, top-down.
enum Block {
    Icon,
    Text {
        text: String,
        size: f32,
        color: Color,
        wrap: bool,
    },
    Field(usize),
    Status,
    Gap(f32),
}

impl Painter<'_> {
    /// Notes that `left..right` by `top..bottom`, in physical pixels, was
    /// painted.
    fn touch(&mut self, left: f32, top: f32, right: f32, bottom: f32) {
        let area =
            Px::around(left, top, right, bottom).within(self.pixmap.width(), self.pixmap.height());
        self.drawn.painted = self.drawn.painted.union(area);
        self.drawn.reserved = self.drawn.reserved.union(area);
    }

    fn measure(&mut self, text: &str, size: f32, width: f32, wrap: bool) -> (f32, f32) {
        let run = Run {
            text,
            stack: &self.theme.font,
            size: size * self.scale,
            width: width * self.scale,
            wrap,
        };
        let (w, h) = self.text.measure(run);
        (w / self.scale, h / self.scale)
    }

    fn write(
        &mut self,
        text: &str,
        size: f32,
        width: f32,
        wrap: bool,
        at: (f32, f32),
        color: Color,
    ) {
        let run = Run {
            text,
            stack: &self.theme.font,
            size: size * self.scale,
            width: width * self.scale,
            wrap,
        };
        let area = self.text.draw(
            self.pixmap,
            run,
            at.0 * self.scale,
            at.1 * self.scale,
            color,
        );
        self.drawn.painted = self.drawn.painted.union(area);
        self.drawn.reserved = self.drawn.reserved.union(area);
    }

    fn blocks(&self, card: &Card) -> Vec<Block> {
        let text = self.theme.text;
        let mut blocks = vec![Block::Text {
            text: card.title.clone(),
            size: MESSAGE,
            color: text,
            wrap: true,
        }];
        if let Some(message) = &card.message {
            blocks.push(Block::Gap(8.0));
            blocks.push(Block::Text {
                text: message.clone(),
                size: BODY,
                color: text,
                wrap: true,
            });
        }
        for (i, detail) in card.details.iter().enumerate() {
            blocks.push(Block::Gap(if i == 0 { 8.0 } else { 2.0 }));
            blocks.push(Block::Text {
                text: detail.clone(),
                size: DETAIL,
                color: faded(text, 0.6),
                wrap: false,
            });
        }
        blocks.push(Block::Gap(16.0));
        if let Some(identity) = &card.identity {
            blocks.push(Block::Text {
                text: identity.clone(),
                size: BODY,
                color: text,
                wrap: false,
            });
            blocks.push(Block::Gap(8.0));
        }
        for i in 0..card.fields.len() {
            if i > 0 {
                blocks.push(Block::Gap(FIELD_GAP));
            }
            blocks.push(Block::Field(i));
        }
        blocks.push(Block::Gap(STATUS_GAP));
        blocks.push(Block::Status);
        if let Some((note, color)) = self.note(card) {
            blocks.push(Block::Gap(STATUS_GAP));
            blocks.push(Block::Text {
                text: note.to_owned(),
                size: BODY,
                color,
                wrap: true,
            });
        }
        blocks.push(Block::Gap(14.0));
        blocks.push(Block::Text {
            text: card.hints.clone(),
            size: HINT,
            color: faded(text, 0.5),
            wrap: false,
        });
        blocks
    }

    /// The error, else the info, and its colour.
    fn note<'c>(&self, card: &'c Card) -> Option<(&'c str, Color)> {
        let error = card.error.as_deref().map(|e| (e, self.theme.error));
        error.or_else(|| card.info.as_deref().map(|i| (i, self.theme.text)))
    }

    fn height(&mut self, block: &Block, inner: f32) -> f32 {
        match block {
            Block::Icon => ICON,
            Block::Gap(gap) => *gap,
            Block::Field(_) => FIELD_HEIGHT,
            Block::Status => self.measure("Ag", DETAIL, inner, false).1,
            Block::Text {
                text, size, wrap, ..
            } => self.measure(text, *size, inner, *wrap).1,
        }
    }

    /// The output's logical size.
    #[expect(clippy::cast_precision_loss, reason = "output sizes")]
    fn output(&self) -> (f32, f32) {
        (
            self.pixmap.width() as f32 / self.scale,
            self.pixmap.height() as f32 / self.scale,
        )
    }

    /// Writes `text` in the middle of the output, wrapped at `width`.
    fn centred(&mut self, text: &str, size: f32, width: f32, y: f32, color: Color) {
        let (w, _) = self.measure(text, size, width, true);
        let x = (self.output().0 - w) / 2.0;
        // Room for a rounded-up measure, or the last word would wrap.
        self.write(text, size, w + 1.0, true, (x, y), color);
    }

    fn lock(&mut self, view: &LockView, card: Option<&Card>) {
        let (out_w, out_h) = self.output();
        let full = (out_w - 2.0 * MARGIN).max(1.0);
        let (clock, date) = if card.is_some() {
            LOCK_CLOCK
        } else {
            LOCK_CLOCK_ALONE
        };
        let clock_height = self.measure("0", clock, full, false).1;
        let date_height = self.measure("0", date, full, false).1;
        let status_height = self.measure("0", DETAIL, full, false).1;
        let note_height = self.measure("0", BODY, full, false).1;
        let mut height = clock_height + date_height;
        if let Some(card) = card {
            // The note's line is always kept free, so nothing moves when
            // one appears.
            height += LOCK_FIELD_GAP + 2.0 * STATUS_GAP + status_height + note_height;
            for i in 0..card.fields.len() {
                height += FIELD_HEIGHT + if i > 0 { FIELD_GAP } else { 0.0 };
            }
        }
        let logo = view.logo.as_deref().and_then(|logo| {
            let w = LOCK_LOGO_WIDTH.min(full);
            let h = w * logo.aspect();
            (h + LOGO_GAP + height + 2.0 * MARGIN <= out_h).then_some((logo, w, h))
        });
        if let Some((_, _, h)) = logo {
            height += h + LOGO_GAP;
        }
        let mut y = ((out_h - height) / 2.0).max(0.0).round();
        if let Some((logo, w, h)) = logo {
            self.logo(logo, (out_w - w) / 2.0, y, w, h);
            y = (y + h + LOGO_GAP).round();
        }
        let color = self.theme.text;
        self.centred(&view.clock, clock, full, y, color);
        y += clock_height;
        self.centred(&view.date, date, full, y, color);
        y += date_height;
        let Some(card) = card else {
            return;
        };
        let width = LOCK_FIELD_WIDTH.min(full);
        let left = ((out_w - width) / 2.0).round();
        y = (y + LOCK_FIELD_GAP).round();
        for i in 0..card.fields.len() {
            if i > 0 {
                y += FIELD_GAP;
            }
            self.field(card, i, left + card.shake, y, width);
            y += FIELD_HEIGHT;
        }
        y += STATUS_GAP;
        self.status(card, left, y, width);
        y += status_height + STATUS_GAP;
        let scale = self.scale;
        let line = Px::around(
            left * scale,
            y * scale,
            (left + width) * scale,
            (y + note_height) * scale,
        );
        let line = line.within(self.pixmap.width(), self.pixmap.height());
        self.drawn.reserved = self.drawn.reserved.union(line);
        if let Some((note, color)) = self.note(card) {
            let (w, h) = self.measure(note, BODY, full, true);
            self.plate((out_w - w) / 2.0, y, w, h);
            self.centred(note, BODY, full, y, color);
        }
    }

    /// The lock screen's plain background behind a note.
    fn plate(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (scale, pad) = (self.scale, NOTE_PADDING);
        let area = Px::around(
            (x - pad) * scale,
            y * scale,
            (x + w + pad) * scale,
            (y + h) * scale,
        )
        .within(self.pixmap.width(), self.pixmap.height());
        let color = Color {
            a: 0xff,
            ..self.theme.background
        };
        super::damage::fill(self.pixmap, area, solid(color));
        self.drawn.painted = self.drawn.painted.union(area);
        self.drawn.reserved = self.drawn.reserved.union(area);
    }

    fn card(&mut self, card: &Card) {
        let (out_w, out_h) = self.output();
        let width = CARD_WIDTH.min(out_w - 2.0 * MARGIN).max(1.0);
        let inner = (width - 2.0 * PADDING).max(1.0);
        let mut blocks = self.blocks(card);
        let mut heights: Vec<f32> = blocks.iter().map(|b| self.height(b, inner)).collect();
        let mut height = heights.iter().sum::<f32>() + 2.0 * PADDING;
        let left = ((out_w - width) / 2.0).round();
        let logo = card.logo.as_deref().and_then(|logo| {
            let w = LOGO_WIDTH.min(out_w - 2.0 * MARGIN).max(1.0);
            let h = w * logo.aspect();
            (h + LOGO_GAP + height + 2.0 * MARGIN <= out_h).then_some((logo, w, h))
        });
        let top = if let Some((logo, w, h)) = logo {
            let top = ((out_h - h - LOGO_GAP - height) / 2.0).round();
            self.logo(logo, (out_w - w) / 2.0, top, w, h);
            (top + h + LOGO_GAP).round()
        } else {
            blocks.splice(0..0, [Block::Icon, Block::Gap(ICON_GAP)]);
            heights.splice(0..0, [ICON, ICON_GAP]);
            height += ICON + ICON_GAP;
            ((out_h - height) / 2.0).max(0.0).round()
        };
        let radius = self.theme.radius.max(0.0) * 1.5;
        self.fill(
            rounded(left, top, width, height, radius),
            self.theme.background,
        );
        let x = left + PADDING;
        let mut y = top + PADDING;
        for (block, h) in blocks.iter().zip(heights) {
            match block {
                Block::Icon => {
                    let accent = self.theme.accent;
                    let background = self.theme.background;
                    self.padlock(left + width / 2.0, y + ICON / 2.0, ICON, accent, background);
                }
                Block::Gap(_) => {}
                Block::Text {
                    text,
                    size,
                    color,
                    wrap,
                } => self.write(text, *size, inner, *wrap, (x, y), *color),
                Block::Field(i) => self.field(card, *i, x + card.shake, y, inner),
                Block::Status => self.status(card, x, y, inner),
            }
            y += h;
        }
    }

    fn field(&mut self, card: &Card, index: usize, x: f32, y: f32, width: f32) {
        let theme = self.theme;
        let radius = theme.radius.max(0.0);
        let focused = index == card.focus;
        let outline = if card.busy || !focused {
            faded(theme.accent, 0.4)
        } else {
            theme.accent
        };
        self.fill(
            rounded(x, y, width, FIELD_HEIGHT, radius),
            mix(theme.background, theme.text, 0.06),
        );
        self.stroke(rounded(x, y, width, FIELD_HEIGHT, radius), outline, 1.5);
        let prompt_color = if card.busy {
            faded(theme.text, 0.5)
        } else {
            theme.text
        };
        let prompt = card.fields.get(index).map_or("", |f| f.prompt.as_str());
        let (pw, ph) = self.measure(prompt, PROMPT, width - 48.0, false);
        self.write(
            prompt,
            PROMPT,
            width - 48.0,
            false,
            (x + 12.0, y + (FIELD_HEIGHT - ph) / 2.0),
            prompt_color,
        );
        let pulse = if focused { card.pulse } else { 0.0 };
        let size = FIELD_ICON * (1.0 + 0.3 * pulse);
        let icon = mix(outline, Color::rgb(0xff, 0xff, 0xff), 0.5 * pulse);
        let background = mix(theme.background, theme.text, 0.06);
        self.padlock(
            x + 12.0 + pw + 8.0 + FIELD_ICON / 2.0,
            y + FIELD_HEIGHT / 2.0,
            size,
            icon,
            background,
        );
    }

    fn status(&mut self, card: &Card, x: f32, y: f32, width: f32) {
        if let Some(layout) = card.layout.as_deref() {
            let color = faded(self.theme.text, 0.6);
            self.write(layout, DETAIL, width / 2.0, false, (x, y), color);
        }
        if card.caps_lock {
            let (w, _) = self.measure(CAPS_LOCK, DETAIL, width / 2.0, false);
            let color = self.theme.error;
            self.write(
                CAPS_LOCK,
                DETAIL,
                width / 2.0,
                false,
                (x + width - w, y),
                color,
            );
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positions and sizes inside an output"
    )]
    fn logo(&mut self, logo: &Logo, x: f32, y: f32, width: f32, height: f32) {
        let scale = self.scale;
        let physical = |v: f32| (v * scale).round();
        self.touch(
            physical(x),
            physical(y),
            physical(x) + physical(width).max(1.0),
            physical(y) + physical(height).max(1.0),
        );
        logo.with_scaled(
            physical(width).max(1.0) as u32,
            physical(height).max(1.0) as u32,
            |image| {
                self.pixmap.draw_pixmap(
                    physical(x) as i32,
                    physical(y) as i32,
                    image.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            },
        );
    }

    /// A padlock centred on (`cx`, `cy`), `size` tall.
    fn padlock(&mut self, cx: f32, cy: f32, size: f32, color: Color, hole: Color) {
        let s = size;
        self.fill(
            rounded(cx - 0.36 * s, cy - 0.06 * s, 0.72 * s, 0.56 * s, 0.1 * s),
            color,
        );
        let mut shackle = PathBuilder::new();
        shackle.move_to(cx - 0.22 * s, cy - 0.06 * s);
        shackle.line_to(cx - 0.22 * s, cy - 0.22 * s);
        shackle.cubic_to(
            cx - 0.22 * s,
            cy - 0.52 * s,
            cx + 0.22 * s,
            cy - 0.52 * s,
            cx + 0.22 * s,
            cy - 0.22 * s,
        );
        shackle.line_to(cx + 0.22 * s, cy - 0.06 * s);
        self.stroke(shackle.finish(), color, 0.11 * s);
        self.fill(PathBuilder::from_circle(cx, cy + 0.18 * s, 0.07 * s), hole);
    }

    /// Notes `path` as painted, `grown` logical pixels past its bounds.
    fn touch_path(&mut self, path: &Path, grown: f32) {
        let (bounds, scale) = (path.bounds(), self.scale);
        // One more pixel for the soft edge.
        let grown = grown * scale + 1.0;
        self.touch(
            bounds.left() * scale - grown,
            bounds.top() * scale - grown,
            bounds.right() * scale + grown,
            bounds.bottom() * scale + grown,
        );
    }

    fn fill(&mut self, path: Option<Path>, color: Color) {
        if let Some(path) = path {
            self.touch_path(&path, 0.0);
            self.pixmap.fill_path(
                &path,
                &brush(color),
                FillRule::Winding,
                Transform::from_scale(self.scale, self.scale),
                None,
            );
        }
    }

    fn stroke(&mut self, path: Option<Path>, color: Color, width: f32) {
        if let Some(path) = path {
            self.touch_path(&path, width / 2.0);
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            self.pixmap.stroke_path(
                &path,
                &brush(color),
                &stroke,
                Transform::from_scale(self.scale, self.scale),
                None,
            );
        }
    }
}

fn brush(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    paint
}

#[expect(clippy::many_single_char_names, reason = "rectangle geometry")]
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn faded(color: Color, factor: f32) -> Color {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let a = (f32::from(color.a) * factor.clamp(0.0, 1.0)).round() as u8;
    Color { a, ..color }
}

/// `color` without its alpha, as a pixel.
pub(super) fn solid(color: Color) -> PremultipliedColorU8 {
    ColorU8::from_rgba(color.r, color.g, color.b, 0xff).premultiply()
}

/// `a` moved `t` of the way to `b`.
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between two u8 values"
    )]
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color::rgba(
        lerp(a.r, b.r),
        lerp(a.g, b.g),
        lerp(a.b, b.b),
        lerp(a.a, b.a),
    )
}
