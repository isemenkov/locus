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

/// What borders a widget on one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Neighbor {
    /// The screen edge.
    Edge,
    /// The closest shown widget of the same group.
    Widget(Decoration),
    /// Empty bar.
    Empty,
}

/// The shape of one end of a powerline segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Flat,
    /// The arrow, pointing out of the widget.
    Tip,
    /// The arrow cut into the widget, around the neighbour's tip.
    Notch,
}

/// The `(left, right)` ends of a powerline pointing `direction` between
/// `left` and `right` neighbours.
#[must_use]
pub fn ends(direction: PowerlineDirection, left: Neighbor, right: Neighbor) -> (End, End) {
    let front = |neighbor| match neighbor {
        Neighbor::Edge => End::Flat,
        Neighbor::Widget(_) | Neighbor::Empty => End::Tip,
    };
    let back = |neighbor| match neighbor {
        Neighbor::Widget(Decoration::Powerline { direction: d }) if d == direction => End::Notch,
        _ => End::Flat,
    };
    match direction {
        PowerlineDirection::Right => (back(left), front(right)),
        PowerlineDirection::Left => (front(left), back(right)),
    }
}

/// Fills `decoration` over the widget span `x..x + width` of a bar
/// `height` tall, between `neighbors`; logical pixels, drawn at `scale`.
pub fn fill(
    pixmap: &mut Pixmap,
    decoration: Decoration,
    (x, width): (f32, f32),
    neighbors: (Neighbor, Neighbor),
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
        Decoration::Powerline { direction } => {
            let (left, right) = ends(direction, neighbors.0, neighbors.1);
            // Half a physical pixel into the neighbour's tip hides the
            // antialiased seam along the shared diagonal.
            powerline(x, width, height, (left, right), 0.5 / scale)
        }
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

/// A segment with `ends`, each tip or notch `height / 2` long; a notch
/// reaches `overlap` further over its neighbour.
fn powerline(x: f32, w: f32, h: f32, (left, right): (End, End), overlap: f32) -> Option<Path> {
    let tip = (h / 2.0).min(w);
    let x1 = x + w;
    let left_corner = match left {
        End::Flat => x,
        End::Tip => x + tip,
        End::Notch => x - tip - overlap,
    };
    let right_corner = match right {
        End::Flat => x1,
        End::Tip => x1 - tip,
        End::Notch => x1 + tip + overlap,
    };
    let mut pb = PathBuilder::new();
    pb.move_to(left_corner, 0.0);
    pb.line_to(right_corner, 0.0);
    match right {
        End::Flat => {}
        End::Tip => pb.line_to(x1, h / 2.0),
        End::Notch => pb.line_to(x1 + overlap, h / 2.0),
    }
    pb.line_to(right_corner, h);
    pb.line_to(left_corner, h);
    match left {
        End::Flat => {}
        End::Tip => pb.line_to(x, h / 2.0),
        End::Notch => pb.line_to(x - overlap, h / 2.0),
    }
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: PowerlineDirection = PowerlineDirection::Right;
    const LEFT: PowerlineDirection = PowerlineDirection::Left;

    fn pl(direction: PowerlineDirection) -> Neighbor {
        Neighbor::Widget(Decoration::Powerline { direction })
    }

    #[test]
    fn front_end_is_flat_only_at_the_screen_edge() {
        for neighbor in [
            Neighbor::Empty,
            Neighbor::Widget(Decoration::None),
            pl(RIGHT),
            pl(LEFT),
        ] {
            assert_eq!(ends(RIGHT, Neighbor::Empty, neighbor).1, End::Tip);
            assert_eq!(ends(LEFT, neighbor, Neighbor::Empty).0, End::Tip);
        }
        assert_eq!(ends(RIGHT, Neighbor::Empty, Neighbor::Edge).1, End::Flat);
        assert_eq!(ends(LEFT, Neighbor::Edge, Neighbor::Empty).0, End::Flat);
    }

    #[test]
    fn back_end_notches_only_around_a_same_way_tip() {
        assert_eq!(ends(RIGHT, pl(RIGHT), Neighbor::Empty).0, End::Notch);
        assert_eq!(ends(LEFT, Neighbor::Empty, pl(LEFT)).1, End::Notch);
        for neighbor in [
            Neighbor::Edge,
            Neighbor::Empty,
            Neighbor::Widget(Decoration::None),
            Neighbor::Widget(Decoration::Pill { radius: 4.0 }),
        ] {
            assert_eq!(ends(RIGHT, neighbor, Neighbor::Empty).0, End::Flat);
            assert_eq!(ends(LEFT, Neighbor::Empty, neighbor).1, End::Flat);
        }
        assert_eq!(ends(RIGHT, pl(LEFT), Neighbor::Empty).0, End::Flat);
        assert_eq!(ends(LEFT, Neighbor::Empty, pl(RIGHT)).1, End::Flat);
    }
}
