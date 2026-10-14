use locus_config::{BarHandoff, Color, WidgetStyle, WorkspacesOptions};
use locus_core::{Action, ScratchpadName, ScratchpadStatus, TrackSnapshot, WorkspaceRef};
use tiny_skia::{Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::{Cx, Look, Widget};
use crate::engine::layout::Span;
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::{OutputView, View};

/// Logical pixels: the minimap strip's height, its distance from the
/// bar's bottom edge, and the narrowest the active workspace gets while
/// it shows one.
const MINIMAP_HEIGHT: f32 = 3.0;
const MINIMAP_BOTTOM: f32 = 2.0;
const MINIMAP_MIN_WIDTH: f32 = 36.0;

/// Workspace numbers (or labels, or icons), the active track's minimap
/// under the active one, then the scratchpad zone.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspaces {
    pub options: WorkspacesOptions,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    Workspace(locus_core::WorkspaceNumber),
    Pad(ScratchpadName),
}

#[derive(Clone, Debug)]
struct Item {
    target: Target,
    text: Line,
    color: Color,
    /// From the widget's left edge.
    x: f32,
    width: f32,
    /// The active workspace with a minimap under it.
    track: Option<TrackSnapshot>,
}

impl Workspaces {
    fn look(&self, cx: &Cx<'_>) -> Look {
        cx.resolve(&self.options.style)
    }

    /// Every item with its offset; the total width is the last item's end
    /// plus padding.
    fn items(&self, view: &OutputView, cx: &mut Cx<'_>) -> (Vec<Item>, f32) {
        let options = &self.options;
        let look = self.look(cx);
        let style = &cx.handoff.bar.style;
        let (dim, accent, urgent) = (style.dim, cx.accent(), cx.urgent());
        let padding = cx.padding();
        let mut items = Vec::new();
        let mut x = padding;
        for ws in &view.workspaces {
            if !(options.show_empty || !ws.empty || ws.active) {
                continue;
            }
            let text = match (&ws.icon, &ws.label) {
                (Some(icon), _) => Line::icon(icon),
                (None, Some(label)) => Line::from(label.as_str()),
                (None, None) => Line::from(ws.number.to_string()),
            };
            let color = if ws.urgent {
                urgent
            } else if ws.active {
                accent
            } else if ws.empty {
                dim
            } else {
                look.foreground
            };
            let track = view
                .track
                .clone()
                .filter(|track| options.minimap && ws.active && !track.columns.is_empty());
            let mut width = cx.measure(&look, &text) + 2.0 * padding;
            if track.is_some() {
                width = width.max(MINIMAP_MIN_WIDTH);
            }
            items.push(Item {
                target: Target::Workspace(ws.number),
                text,
                color,
                x,
                width,
                track,
            });
            x += width;
        }
        if options.scratchpads && !view.scratchpads.is_empty() {
            x += cx.handoff.bar.style.spacing;
            for pad in &view.scratchpads {
                let text = pad
                    .name
                    .as_str()
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().collect::<String>())
                    .map(Line::from)
                    .unwrap_or_default();
                let color = match pad.status {
                    ScratchpadStatus::Closed => dim,
                    ScratchpadStatus::Pending | ScratchpadStatus::Open => accent,
                    ScratchpadStatus::Urgent => urgent,
                };
                let width = cx.measure(&look, &text) + 2.0 * padding;
                items.push(Item {
                    target: Target::Pad(pad.name.clone()),
                    text,
                    color,
                    x,
                    width,
                    track: None,
                });
                x += width;
            }
        }
        let total = if items.is_empty() { 0.0 } else { x + padding };
        (items, total)
    }

    fn item_at(&self, view: &OutputView, cx: &mut Cx<'_>, span: Span, x: f32) -> Option<Item> {
        let (items, _) = self.items(view, cx);
        items.into_iter().find(|item| {
            Span {
                x: span.x + item.x,
                width: item.width,
            }
            .contains(x)
        })
    }
}

/// The strip's spans: each column's `(x, width)` from the item's left
/// edge, and the viewport's.
fn minimap(track: &TrackSnapshot, width: f32) -> (Vec<(f32, f32)>, (f32, f32)) {
    let inner = (width - 4.0).max(0.0);
    let total: f64 = track.columns.iter().map(|c| c.width.max(0.0)).sum();
    if total <= 0.0 {
        return (Vec::new(), (2.0, 0.0));
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "fractions of a bar-sized strip"
    )]
    let fraction = |v: f64| ((v / total) as f32) * inner;
    let mut x = 0.0;
    let segments = track
        .columns
        .iter()
        .map(|c| {
            let w = fraction(c.width.max(0.0));
            let segment = (2.0 + x, w);
            x += w;
            segment
        })
        .collect();
    let start = fraction(track.scroll.0.max(0.0)).min(inner);
    let end = fraction(track.scroll.0.max(0.0) + track.viewport_width.max(0.0)).min(inner);
    (segments, (2.0 + start, (end - start).max(0.0)))
}

impl Widget for Workspaces {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        self.items(view.output, cx).1
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let (items, _) = self.items(view.output, cx);
        let look = self.look(cx);
        let accent = cx.accent();
        let dim = cx.handoff.bar.style.dim;
        let (height, scale) = (cx.height, cx.scale);
        for item in items {
            let left = span.x + item.x;
            let text_width = cx.measure(&look, &item.text);
            let text_x = left + (item.width - text_width).max(0.0) / 2.0;
            cx.draw(pixmap, &look, &item.text, text_x, None, item.color);
            let Some(track) = &item.track else {
                continue;
            };
            let y = height - MINIMAP_BOTTOM - MINIMAP_HEIGHT;
            let (segments, viewport) = minimap(track, item.width);
            for ((x, w), column) in segments.iter().zip(&track.columns) {
                let color = if track.focused == Some(column.window) {
                    accent
                } else {
                    dim
                };
                fill_rect(
                    pixmap,
                    (left + x + 0.5, y, (w - 1.0).max(0.5), MINIMAP_HEIGHT),
                    color,
                    scale,
                );
            }
            stroke_rect(
                pixmap,
                (left + viewport.0, y - 1.0, viewport.1, MINIMAP_HEIGHT + 2.0),
                look.foreground,
                scale,
            );
        }
    }

    fn hit(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        button: Button,
    ) -> Vec<Click> {
        if button != Button::Left {
            return Vec::new();
        }
        let Some(item) = self.item_at(view.output, cx, span, x) else {
            return Vec::new();
        };
        if let Some(track) = &item.track {
            let local = x - span.x - item.x;
            let (segments, _) = minimap(track, item.width);
            let hit = segments
                .iter()
                .zip(&track.columns)
                .find(|((sx, w), _)| local >= *sx && local < sx + w)
                .or_else(|| {
                    if local < 2.0 {
                        segments.iter().zip(&track.columns).next()
                    } else {
                        segments.iter().zip(&track.columns).next_back()
                    }
                });
            if let Some((_, column)) = hit {
                return vec![Click::Wm(Action::FocusWindow(column.window))];
            }
        }
        let action = match item.target {
            Target::Workspace(n) => Action::FocusWorkspace(WorkspaceRef::Number(n)),
            Target::Pad(name) => Action::ToggleScratchpad(name),
        };
        vec![Click::Wm(action)]
    }

    fn scroll(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        steps: i32,
    ) -> Vec<Click> {
        let on_minimap = self
            .item_at(view.output, cx, span, x)
            .is_some_and(|item| item.track.is_some());
        let action = match (on_minimap, steps > 0) {
            (true, true) => Action::FocusNext,
            (true, false) => Action::FocusPrev,
            (false, true) => Action::FocusWorkspace(WorkspaceRef::Next),
            (false, false) => Action::FocusWorkspace(WorkspaceRef::Prev),
        };
        let count = usize::try_from(steps.unsigned_abs()).unwrap_or(0);
        vec![Click::Wm(action); count]
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(&self.options.style)
    }
}

fn paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    paint
}

fn fill_rect(pixmap: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), color: Color, scale: f32) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        pixmap.fill_rect(
            rect,
            &paint(color),
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

fn stroke_rect(pixmap: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), color: Color, scale: f32) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let path = PathBuilder::from_rect(rect);
    let stroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };
    pixmap.stroke_path(
        &path,
        &paint(color),
        &stroke,
        Transform::from_scale(scale, scale),
        None,
    );
}
