use locus_config::{
    BarHandoff, Color, ItemStyle, ScratchpadStates, WidgetStyle, WorkspaceStates, WorkspacesOptions,
};
use locus_core::{Action, ScratchpadName, ScratchpadStatus, TrackSnapshot, WorkspaceRef};
use tiny_skia::{Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::{Cx, Look, Widget};
use crate::engine::layout::Span;
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::{OutputView, PadView, View, WorkspaceView};

/// Logical pixels: the narrowest the active workspace gets while it
/// shows a minimap.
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

/// An item's resolved look.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    foreground: Color,
    background: Option<Color>,
    underline: Option<Color>,
}

impl Colors {
    fn under(self, style: ItemStyle) -> Self {
        Self {
            foreground: style.foreground.unwrap_or(self.foreground),
            background: style.background.or(self.background),
            underline: style.underline.or(self.underline),
        }
    }
}

/// An item's painted look: `hover` over its state when hovered, and no
/// underline under a minimap.
fn item_colors(colors: Colors, hover: ItemStyle, hovered: bool, minimap: bool) -> Colors {
    let colors = if hovered { colors.under(hover) } else { colors };
    Colors {
        underline: colors.underline.filter(|_| !minimap),
        ..colors
    }
}

/// The built-in text colours the states fall back to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Palette {
    foreground: Color,
    dim: Color,
    accent: Color,
    urgent: Color,
}

/// A workspace's look: `active` over its base state, `urgent` over both,
/// field by field.
fn workspace_colors(states: &WorkspaceStates, palette: Palette, ws: &WorkspaceView) -> Colors {
    let (base, base_foreground) = if ws.empty {
        (states.empty, palette.dim)
    } else {
        (states.occupied, palette.foreground)
    };
    let foreground = if ws.urgent {
        states.urgent.foreground.unwrap_or(palette.urgent)
    } else if ws.active {
        states.active.foreground.unwrap_or(palette.accent)
    } else {
        base.foreground.unwrap_or(base_foreground)
    };
    let mut layered = base;
    if ws.active {
        layered = states.active.over(layered);
    }
    if ws.urgent {
        layered = states.urgent.over(layered);
    }
    Colors {
        foreground,
        background: layered.background,
        underline: layered.underline,
    }
}

/// The pad's icon, else its label, else its name's first letter
/// uppercased.
fn pad_text(pad: &PadView) -> Line {
    match (&pad.icon, &pad.label) {
        (Some(icon), _) => Line::icon(icon),
        (None, Some(label)) => Line::from(label.as_str()),
        (None, None) => pad
            .name
            .as_str()
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
            .map(Line::from)
            .unwrap_or_default(),
    }
}

/// A scratchpad's look by status; `pending` takes `open`'s unset fields.
fn scratchpad_colors(
    looks: &ScratchpadStates,
    palette: Palette,
    status: ScratchpadStatus,
) -> Colors {
    let (style, foreground) = match status {
        ScratchpadStatus::Closed => (looks.closed, palette.dim),
        ScratchpadStatus::Pending => (looks.pending.over(looks.open), palette.accent),
        ScratchpadStatus::Open => (looks.open, palette.accent),
        ScratchpadStatus::Urgent => (looks.urgent, palette.urgent),
    };
    Colors {
        foreground: style.foreground.unwrap_or(foreground),
        background: style.background,
        underline: style.underline,
    }
}

#[derive(Clone, Debug)]
struct Item {
    target: Target,
    text: Line,
    colors: Colors,
    /// Its kind's `hover` look.
    hover: ItemStyle,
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
        let palette = Palette {
            foreground: look.foreground,
            dim: cx.dim(),
            accent: cx.accent(),
            urgent: cx.urgent(),
        };
        let padding = look.padding;
        let item_padding = options.item_padding.unwrap_or(padding);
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
            let track = view
                .track
                .clone()
                .filter(|track| options.minimap && ws.active && !track.columns.is_empty());
            let mut width = cx.measure(&look, &text) + 2.0 * item_padding;
            if track.is_some() {
                width = width.max(MINIMAP_MIN_WIDTH);
            }
            items.push(Item {
                target: Target::Workspace(ws.number),
                text,
                colors: workspace_colors(&options.workspace, palette, ws),
                hover: options.workspace.hover,
                x,
                width,
                track,
            });
            x += width;
        }
        if options.scratchpads && !view.scratchpads.is_empty() {
            x += cx.handoff.bar.style.spacing;
            for pad in &view.scratchpads {
                let text = pad_text(pad);
                let width = cx.measure(&look, &text) + 2.0 * item_padding;
                items.push(Item {
                    target: Target::Pad(pad.name.clone()),
                    text,
                    colors: scratchpad_colors(&options.scratchpad, palette, pad.status),
                    hover: options.scratchpad.hover,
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

    fn index_at(items: &[Item], span: Span, x: f32) -> Option<usize> {
        items.iter().position(|item| {
            Span {
                x: span.x + item.x,
                width: item.width,
            }
            .contains(x)
        })
    }

    fn item_at(&self, view: &OutputView, cx: &mut Cx<'_>, span: Span, x: f32) -> Option<Item> {
        let (mut items, _) = self.items(view, cx);
        let index = Self::index_at(&items, span, x)?;
        Some(items.swap_remove(index))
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
        let minimap_style = self.options.minimap_style;
        let focused_color = minimap_style.focused.unwrap_or_else(|| cx.accent());
        let column_color = minimap_style.column.unwrap_or(cx.handoff.bar.style.dim);
        let viewport_color = minimap_style.viewport.unwrap_or(look.foreground);
        let (height, scale) = (cx.height, cx.scale);
        let underline_width = self.options.underline_width.min(height);
        let hovered = cx.pointer.and_then(|x| Self::index_at(&items, span, x));
        for (index, item) in items.into_iter().enumerate() {
            let left = span.x + item.x;
            let has_minimap = item.track.is_some();
            let colors = item_colors(item.colors, item.hover, hovered == Some(index), has_minimap);
            if let Some(background) = colors.background {
                fill_block(pixmap, (left, 0.0, item.width, height), background, scale);
            }
            if let Some(underline) = colors.underline {
                fill_block(
                    pixmap,
                    (left, height - underline_width, item.width, underline_width),
                    underline,
                    scale,
                );
            }
            let text_width = cx.measure(&look, &item.text);
            let text_x = left + (item.width - text_width).max(0.0) / 2.0;
            let lined = item.colors.underline.is_some() || item.hover.underline.is_some();
            let line = if lined && !has_minimap {
                underline_width
            } else {
                0.0
            };
            let strip_height = minimap_style.height;
            let y = height - line - minimap_style.bottom - strip_height;
            let centre = match (&item.track, minimap_style.label_gap) {
                (Some(_), Some(gap)) => ((y - gap) / 2.0).max(0.0),
                _ => height / 2.0,
            };
            cx.draw_at(
                pixmap,
                &look,
                &item.text,
                (text_x, centre),
                None,
                colors.foreground,
            );
            let Some(track) = &item.track else {
                continue;
            };
            if let Some(background) = minimap_style.background {
                fill_rect(
                    pixmap,
                    (
                        left + 1.0,
                        y - 1.0,
                        (item.width - 2.0).max(0.0),
                        strip_height + 2.0,
                    ),
                    background,
                    scale,
                );
            }
            let (segments, viewport) = minimap(track, item.width);
            for ((x, w), column) in segments.iter().zip(&track.columns) {
                let color = if track.focused == Some(column.window) {
                    focused_color
                } else {
                    column_color
                };
                fill_rect(
                    pixmap,
                    (left + x + 0.5, y, (w - 1.0).max(0.5), strip_height),
                    color,
                    scale,
                );
            }
            stroke_rect(
                pixmap,
                (left + viewport.0, y - 0.5, viewport.1, strip_height + 1.0),
                viewport_color,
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

    fn hover(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, x: f32) -> Option<usize> {
        let (items, _) = self.items(view.output, cx);
        Self::index_at(&items, span, x)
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

/// Without anti-aliasing, so neighbouring items' fills meet without a
/// seam or an overlap at fractional edges.
fn fill_block(pixmap: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), color: Color, scale: f32) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        let mut paint = paint(color);
        paint.anti_alias = false;
        pixmap.fill_rect(rect, &paint, Transform::from_scale(scale, scale), None);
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

#[cfg(test)]
mod tests {
    use super::*;

    const PALETTE: Palette = Palette {
        foreground: Color::rgb(1, 1, 1),
        dim: Color::rgb(2, 2, 2),
        accent: Color::rgb(3, 3, 3),
        urgent: Color::rgb(4, 4, 4),
    };

    fn c(n: u8) -> Color {
        Color::rgb(n, n, 0)
    }

    fn style(n: u8) -> ItemStyle {
        ItemStyle {
            foreground: Some(c(n)),
            background: Some(c(n + 100)),
            underline: Some(c(n + 200)),
        }
    }

    fn ws(active: bool, urgent: bool, empty: bool) -> WorkspaceView {
        WorkspaceView {
            number: locus_core::WorkspaceNumber::new(1).unwrap(),
            active,
            urgent,
            empty,
            label: None,
            icon: None,
        }
    }

    fn plain(foreground: Color) -> Colors {
        Colors {
            foreground,
            background: None,
            underline: None,
        }
    }

    fn colors(style: ItemStyle) -> Colors {
        Colors {
            foreground: style.foreground.unwrap(),
            background: style.background,
            underline: style.underline,
        }
    }

    #[test]
    fn unset_workspace_states_keep_the_built_in_colours() {
        let states = WorkspaceStates::default();
        let of =
            |active, urgent, empty| workspace_colors(&states, PALETTE, &ws(active, urgent, empty));
        assert_eq!(of(false, false, false), plain(PALETTE.foreground));
        assert_eq!(of(false, false, true), plain(PALETTE.dim));
        assert_eq!(of(true, false, false), plain(PALETTE.accent));
        assert_eq!(of(true, false, true), plain(PALETTE.accent));
        assert_eq!(of(false, true, true), plain(PALETTE.urgent));
        assert_eq!(of(true, true, false), plain(PALETTE.urgent));
    }

    #[test]
    fn each_workspace_state_applies_its_fields() {
        let states = WorkspaceStates {
            occupied: style(1),
            empty: style(2),
            active: style(3),
            urgent: style(4),
            hover: style(5),
        };
        let of =
            |active, urgent, empty| workspace_colors(&states, PALETTE, &ws(active, urgent, empty));
        assert_eq!(of(false, false, false), colors(style(1)));
        assert_eq!(of(false, false, true), colors(style(2)));
        assert_eq!(of(true, false, true), colors(style(3)));
        assert_eq!(of(true, true, false), colors(style(4)));
    }

    #[test]
    fn workspace_states_layer_field_by_field() {
        let mut states = WorkspaceStates {
            empty: ItemStyle {
                underline: Some(c(9)),
                ..ItemStyle::default()
            },
            active: ItemStyle {
                background: Some(c(3)),
                ..ItemStyle::default()
            },
            urgent: ItemStyle {
                foreground: Some(c(4)),
                ..ItemStyle::default()
            },
            ..WorkspaceStates::default()
        };
        let active_empty = workspace_colors(&states, PALETTE, &ws(true, false, true));
        assert_eq!(
            active_empty,
            Colors {
                foreground: PALETTE.accent,
                background: Some(c(3)),
                underline: Some(c(9)),
            }
        );
        let urgent_active = workspace_colors(&states, PALETTE, &ws(true, true, false));
        assert_eq!(
            urgent_active,
            Colors {
                foreground: c(4),
                background: Some(c(3)),
                underline: None,
            }
        );
        states.urgent.background = Some(c(5));
        let urgent_active = workspace_colors(&states, PALETTE, &ws(true, true, false));
        assert_eq!(urgent_active.background, Some(c(5)));
        let urgent_empty = workspace_colors(&states, PALETTE, &ws(false, true, true));
        assert_eq!(urgent_empty.underline, Some(c(9)));
        states.occupied.foreground = Some(c(6));
        let active = workspace_colors(&states, PALETTE, &ws(true, false, false));
        assert_eq!(active.foreground, PALETTE.accent);
    }

    #[test]
    fn pad_text_prefers_icon_then_label_then_initial() {
        let mut pad = PadView {
            name: ScratchpadName::new("term").unwrap(),
            status: ScratchpadStatus::Closed,
            icon: Some("x".into()),
            label: Some("y".into()),
        };
        assert_eq!(pad_text(&pad), Line::icon("x"));
        pad.icon = None;
        assert_eq!(pad_text(&pad), Line::from("y"));
        pad.label = None;
        assert_eq!(pad_text(&pad), Line::from("T"));
    }

    #[test]
    fn scratchpad_states_by_status() {
        let unset = ScratchpadStates::default();
        let of = |states: &ScratchpadStates, status| scratchpad_colors(states, PALETTE, status);
        assert_eq!(of(&unset, ScratchpadStatus::Closed), plain(PALETTE.dim));
        assert_eq!(of(&unset, ScratchpadStatus::Pending), plain(PALETTE.accent));
        assert_eq!(of(&unset, ScratchpadStatus::Open), plain(PALETTE.accent));
        assert_eq!(of(&unset, ScratchpadStatus::Urgent), plain(PALETTE.urgent));
        let set = ScratchpadStates {
            closed: style(1),
            pending: style(2),
            open: style(3),
            urgent: style(4),
            hover: style(5),
        };
        assert_eq!(of(&set, ScratchpadStatus::Closed), colors(style(1)));
        assert_eq!(of(&set, ScratchpadStatus::Pending), colors(style(2)));
        assert_eq!(of(&set, ScratchpadStatus::Open), colors(style(3)));
        assert_eq!(of(&set, ScratchpadStatus::Urgent), colors(style(4)));
    }

    #[test]
    fn pending_falls_back_to_open_field_by_field() {
        let states = ScratchpadStates {
            pending: ItemStyle {
                underline: Some(c(2)),
                ..ItemStyle::default()
            },
            open: style(3),
            ..ScratchpadStates::default()
        };
        assert_eq!(
            scratchpad_colors(&states, PALETTE, ScratchpadStatus::Pending),
            Colors {
                foreground: c(3),
                background: Some(c(103)),
                underline: Some(c(2)),
            }
        );
    }

    #[test]
    fn hover_goes_over_the_state_field_by_field() {
        let base = colors(style(1));
        let hover = ItemStyle {
            background: Some(c(7)),
            ..ItemStyle::default()
        };
        assert_eq!(
            base.under(hover),
            Colors {
                background: Some(c(7)),
                ..base
            }
        );
        assert_eq!(base.under(ItemStyle::default()), base);
        assert_eq!(base.under(style(5)), colors(style(5)));
    }

    #[test]
    fn minimap_items_draw_no_underline() {
        let active = ItemStyle {
            underline: Some(c(9)),
            ..ItemStyle::default()
        };
        let hover = ItemStyle {
            background: Some(c(7)),
            underline: Some(c(8)),
            ..ItemStyle::default()
        };
        let base = colors(style(1)).under(active);
        assert_eq!(item_colors(base, hover, false, true).underline, None);
        let hovered = item_colors(base, hover, true, true);
        assert_eq!(hovered.underline, None);
        assert_eq!(hovered.background, Some(c(7)));
        assert_eq!(item_colors(base, hover, false, false), base);
        assert_eq!(
            item_colors(plain(PALETTE.accent), hover, true, false).underline,
            Some(c(8))
        );
    }
}
