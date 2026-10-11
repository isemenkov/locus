use locus_core::{Logical, Point, Rect, Size, Vector};

/// Centers a dialog of size `dialog` on `parent` (or on `area` without a
/// parent), shrinking it to fit `area` and shifting it to lie fully inside.
#[must_use]
pub fn place_overlay(
    dialog: Size<Logical>,
    parent: Option<Rect<Logical>>,
    area: Rect<Logical>,
) -> Rect<Logical> {
    let fit = |want: f64, max: f64| {
        if want.is_nan() {
            0.0
        } else {
            want.clamp(0.0, max.max(0.0))
        }
    };
    let size = Size::new(
        fit(dialog.width, area.size.width),
        fit(dialog.height, area.size.height),
    );
    let center = parent.unwrap_or(area).center();
    let origin = center - size.to_vector() / 2.0;
    let x = origin
        .x
        .clamp(area.min_x(), (area.max_x() - size.width).max(area.min_x()));
    let y = origin
        .y
        .clamp(area.min_y(), (area.max_y() - size.height).max(area.min_y()));
    Rect::new(Point::new(x, y), size)
}

/// Where the slide-down scratchpad sits at `progress` through its show
/// animation: `0` is fully above `area` (its bottom edge on `area`'s top),
/// `1` is `area` itself, linear in between. `progress` is clamped to
/// `[0, 1]`; NaN counts as `0`. Easing belongs to the caller.
#[must_use]
pub fn place_scratchpad(area: Rect<Logical>, progress: f64) -> Rect<Logical> {
    let progress = if progress.is_nan() {
        0.0
    } else {
        progress.clamp(0.0, 1.0)
    };
    area.translate(Vector::new(0.0, -(1.0 - progress) * area.size.height))
}

/// The content inside a frame with a border of `width` on every side. An
/// axis narrower than two borders collapses to size 0 at its centre;
/// `width` below 0 or NaN counts as 0.
#[must_use]
pub fn border_content(frame: Rect<Logical>, width: f64) -> Rect<Logical> {
    let width = if width.is_nan() { 0.0 } else { width.max(0.0) };
    let axis = |origin: f64, size: f64| {
        let inset = width.min(size.max(0.0) / 2.0);
        (origin + inset, (size - 2.0 * width).max(0.0))
    };
    let (x, w) = axis(frame.origin.x, frame.size.width);
    let (y, h) = axis(frame.origin.y, frame.size.height);
    Rect::new(Point::new(x, y), Size::new(w, h))
}

/// The frame around `content` with a border of `width` on every side;
/// `width` below 0 or NaN counts as 0.
#[must_use]
pub fn border_frame(content: Rect<Logical>, width: f64) -> Rect<Logical> {
    let width = if width.is_nan() { 0.0 } else { width.max(0.0) };
    content.inflate(width, width)
}
