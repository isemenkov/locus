//! Drawing the overlay and the card into a pixmap of an output's
//! physical size. Layout is in logical pixels, multiplied by the scale.
//!
//! The card, top-down: the padlock, polkit's message, the action id and
//! the command line, the user, the password field (the PAM prompt and a
//! padlock, never the typed characters), the keyboard layout with a Caps
//! Lock warning, the error or PAM info text, and the key hints.

use locus_config::{Color, PolkitHandoff};
use tiny_skia::{FillRule, LineCap, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use super::text::{Run, Text};

const CARD_WIDTH: f32 = 460.0;
const MARGIN: f32 = 16.0;
const PADDING: f32 = 24.0;
const ICON: f32 = 40.0;
const FIELD_HEIGHT: f32 = 40.0;
const FIELD_ICON: f32 = 16.0;
const MESSAGE: f32 = 17.0;
const DETAIL: f32 = 12.0;
const BODY: f32 = 14.0;
const PROMPT: f32 = 15.0;
const HINT: f32 = 11.0;

pub const HINTS: &str = "Enter: authenticate \u{b7} Esc: cancel";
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
    pub fn new(handoff: &PolkitHandoff) -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "a corner radius")]
        let radius = handoff.corner_radius as f32;
        Self {
            font: handoff.font.clone(),
            dim: handoff.dim,
            background: handoff.background,
            text: handoff.text,
            accent: handoff.accent,
            error: handoff.error,
            radius,
        }
    }
}

/// What the card shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card<'a> {
    pub message: &'a str,
    pub action: &'a str,
    pub command: Option<&'a str>,
    pub user: &'a str,
    /// How many users Tab cycles through.
    pub users: usize,
    pub prompt: &'a str,
    /// Waiting for the helper: the field is dimmed.
    pub busy: bool,
    pub layout: Option<&'a str>,
    pub caps_lock: bool,
    pub info: Option<&'a str>,
    pub error: Option<&'a str>,
    /// `0..=1`.
    pub pulse: f32,
    /// Logical pixels.
    pub shake: f32,
}

/// An output's surface: the overlay, and the card when `card` is set.
#[must_use]
pub fn paint(
    width: u32,
    height: u32,
    scale: f32,
    theme: &Theme,
    card: Option<&Card<'_>>,
    text: &mut Text,
) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)?;
    pixmap.fill(tiny_skia::Color::from_rgba(
        0.0,
        0.0,
        0.0,
        theme.dim.clamp(0.0, 1.0),
    )?);
    if let Some(card) = card {
        Painter {
            pixmap: &mut pixmap,
            scale,
            theme,
            text,
        }
        .card(card);
    }
    Some(pixmap)
}

/// Premultiplied RGBA to `wl_shm` `argb8888` bytes (little-endian BGRA).
#[must_use]
pub fn argb(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.data().as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

struct Painter<'a> {
    pixmap: &'a mut Pixmap,
    scale: f32,
    theme: &'a Theme,
    text: &'a mut Text,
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
    Field,
    Status,
    Gap(f32),
}

impl Painter<'_> {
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
        self.text.draw(
            self.pixmap,
            run,
            at.0 * self.scale,
            at.1 * self.scale,
            color,
        );
    }

    fn blocks(&self, card: &Card<'_>) -> Vec<Block> {
        let text = self.theme.text;
        let mut blocks = vec![
            Block::Icon,
            Block::Gap(16.0),
            Block::Text {
                text: card.message.to_owned(),
                size: MESSAGE,
                color: text,
                wrap: true,
            },
            Block::Gap(8.0),
            Block::Text {
                text: card.action.to_owned(),
                size: DETAIL,
                color: faded(text, 0.6),
                wrap: false,
            },
        ];
        if let Some(command) = card.command {
            blocks.push(Block::Gap(2.0));
            blocks.push(Block::Text {
                text: command.to_owned(),
                size: DETAIL,
                color: faded(text, 0.6),
                wrap: false,
            });
        }
        let user = if card.users > 1 {
            format!("Authenticate as {}  (Tab: {} users)", card.user, card.users)
        } else {
            format!("Authenticate as {}", card.user)
        };
        blocks.extend([
            Block::Gap(16.0),
            Block::Text {
                text: user,
                size: BODY,
                color: text,
                wrap: false,
            },
            Block::Gap(8.0),
            Block::Field,
            Block::Gap(6.0),
            Block::Status,
        ]);
        let note = card
            .error
            .map(|e| (e, self.theme.error))
            .or_else(|| card.info.map(|i| (i, text)));
        if let Some((note, color)) = note {
            blocks.push(Block::Gap(6.0));
            blocks.push(Block::Text {
                text: note.to_owned(),
                size: BODY,
                color,
                wrap: true,
            });
        }
        blocks.push(Block::Gap(14.0));
        blocks.push(Block::Text {
            text: HINTS.to_owned(),
            size: HINT,
            color: faded(text, 0.5),
            wrap: false,
        });
        blocks
    }

    fn height(&mut self, block: &Block, inner: f32) -> f32 {
        match block {
            Block::Icon => ICON,
            Block::Gap(gap) => *gap,
            Block::Field => FIELD_HEIGHT,
            Block::Status => self.measure("Ag", DETAIL, inner, false).1,
            Block::Text {
                text, size, wrap, ..
            } => self.measure(text, *size, inner, *wrap).1,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "output sizes")]
    fn card(&mut self, card: &Card<'_>) {
        let (out_w, out_h) = (
            self.pixmap.width() as f32 / self.scale,
            self.pixmap.height() as f32 / self.scale,
        );
        let width = CARD_WIDTH.min(out_w - 2.0 * MARGIN).max(1.0);
        let inner = (width - 2.0 * PADDING).max(1.0);
        let blocks = self.blocks(card);
        let heights: Vec<f32> = blocks.iter().map(|b| self.height(b, inner)).collect();
        let height = heights.iter().sum::<f32>() + 2.0 * PADDING;
        let left = ((out_w - width) / 2.0).round();
        let top = ((out_h - height) / 2.0).max(0.0).round();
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
                Block::Field => self.field(card, x + card.shake, y, inner),
                Block::Status => self.status(card, x, y, inner),
            }
            y += h;
        }
    }

    fn field(&mut self, card: &Card<'_>, x: f32, y: f32, width: f32) {
        let theme = self.theme;
        let radius = theme.radius.max(0.0);
        let outline = if card.busy {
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
        let (pw, ph) = self.measure(card.prompt, PROMPT, width - 48.0, false);
        self.write(
            card.prompt,
            PROMPT,
            width - 48.0,
            false,
            (x + 12.0, y + (FIELD_HEIGHT - ph) / 2.0),
            prompt_color,
        );
        let size = FIELD_ICON * (1.0 + 0.3 * card.pulse);
        let icon = mix(outline, Color::rgb(0xff, 0xff, 0xff), 0.5 * card.pulse);
        let background = mix(theme.background, theme.text, 0.06);
        self.padlock(
            x + 12.0 + pw + 8.0 + FIELD_ICON / 2.0,
            y + FIELD_HEIGHT / 2.0,
            size,
            icon,
            background,
        );
    }

    fn status(&mut self, card: &Card<'_>, x: f32, y: f32, width: f32) {
        if let Some(layout) = card.layout {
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

    fn fill(&mut self, path: Option<Path>, color: Color) {
        if let Some(path) = path {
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

/// `a` moved `t` of the way to `b`.
fn mix(a: Color, b: Color, t: f32) -> Color {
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
