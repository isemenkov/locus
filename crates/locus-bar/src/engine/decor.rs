//! Shapes drawn behind widgets, in physical pixels.

use locus_config::{Color, Decoration, PowerlineDirection};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Transform};

/// Logical pixels a pill keeps from the bar's top and bottom edges.
pub const PILL_INSET: f32 = 3.0;

/// Logical pixels a decoration adds to a widget's width: a powerline's
/// arrow tip.
#[must_use]
pub fn extra_width(decoration: Decoration, height: f32) -> f32 {
    match decoration {
        Decoration::Powerline { .. } => height / 2.0,
        Decoration::None | Decoration::Pill { .. } | Decoration::Box { .. } => 0.0,
    }
}

/// Fills `decoration` over the widget span `x..x + width` of a bar
/// `height` tall; logical pixels, drawn at `scale`.
pub fn fill(
    pixmap: &mut Pixmap,
    decoration: Decoration,
    (x, width): (f32, f32),
    height: f32,
    color: Color,
    scale: f32,
) {
    let path = match decoration {
        Decoration::None => Rect::from_xywh(x, 0.0, width, height).map(PathBuilder::from_rect),
        Decoration::Pill { radius } => {
            let h = (height - 2.0 * PILL_INSET).max(0.0);
            rounded(x, PILL_INSET, width, h, radius)
        }
        Decoration::Box { radius } => rounded(x, 0.0, width, height, radius),
        Decoration::Powerline { direction } => powerline(x, width, height, direction),
    };
    let Some(path) = path else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_scale(scale, scale),
        None,
    );
}

/// A rectangle with corners of `radius`, clamped to half the smaller side.
#[expect(clippy::many_single_char_names, reason = "rectangle geometry")]
fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    let r = radius.clamp(0.0, w.min(h) / 2.0);
    if r <= 0.0 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    // Circle quarter as a cubic: control points at 0.5523 of the radius.
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// A segment whose `direction` end is an arrow tip `height / 2` long.
fn powerline(x: f32, w: f32, h: f32, direction: PowerlineDirection) -> Option<Path> {
    let tip = (h / 2.0).min(w);
    let mut pb = PathBuilder::new();
    match direction {
        PowerlineDirection::Right => {
            pb.move_to(x, 0.0);
            pb.line_to(x + w - tip, 0.0);
            pb.line_to(x + w, h / 2.0);
            pb.line_to(x + w - tip, h);
            pb.line_to(x, h);
        }
        PowerlineDirection::Left => {
            pb.move_to(x + w, 0.0);
            pb.line_to(x + tip, 0.0);
            pb.line_to(x, h / 2.0);
            pb.line_to(x + tip, h);
            pb.line_to(x + w, h);
        }
    }
    pb.close();
    pb.finish()
}
