use locus_config::{BarHandoff, Color, TrayOptions, WidgetConfig, WidgetStyle};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PixmapRef, Rect, Transform};

use super::{Cx, Widget, command_click, command_scroll};
use crate::engine::layout::Span;
use crate::engine::text::Line;
use crate::engine::{Button, Click, TrayAction, TrayCommand, TrayMenuClick};
use crate::model::{TrayItem, TrayStatus, View};

/// Logical pixels of the line under an item that needs attention but has
/// no attention icon.
const ATTENTION_LINE: f32 = 2.0;

/// `StatusNotifierItem` icons in registration order.
#[derive(Clone, Debug, PartialEq)]
pub struct Tray {
    pub options: TrayOptions,
}

/// Logical pixels of an icon: the tray's `icon_size`, else the bar's,
/// else the bar's height less the tray's padding on both sides; at
/// least 1.
#[must_use]
pub fn tray_icon_size(handoff: &BarHandoff) -> f32 {
    let bar = &handoff.bar;
    let own = bar
        .left
        .iter()
        .chain(&bar.center)
        .chain(&bar.right)
        .find_map(|widget| match widget {
            WidgetConfig::Tray(options) => Some(&options.style),
            _ => None,
        });
    let padding = own
        .and_then(|style| style.padding)
        .unwrap_or(bar.style.padding);
    #[expect(clippy::cast_precision_loss, reason = "a bar height")]
    let height = bar.height as f32;
    own.and_then(|style| style.icon_size)
        .or(bar.style.icon_size)
        .unwrap_or(height - 2.0 * padding)
        .max(1.0)
}

impl Tray {
    fn items<'v>(&self, view: View<'v>) -> impl Iterator<Item = &'v TrayItem> + use<'v> {
        let show_passive = self.options.show_passive;
        view.system
            .tray
            .iter()
            .filter(move |item| show_passive || item.status != TrayStatus::Passive)
    }

    /// Each shown item with its span's left edge from the widget's.
    fn layout<'v>(&self, view: View<'v>, cx: &Cx<'_>) -> Vec<(&'v TrayItem, f32)> {
        let size = tray_icon_size(cx.handoff);
        let padding = cx.resolve(&self.options.style).padding;
        let mut x = padding;
        self.items(view)
            .map(|item| {
                let at = x;
                x += size + padding;
                (item, at)
            })
            .collect()
    }

    /// The item at `x` and its left edge from the widget's.
    fn item_at<'v>(
        &self,
        view: View<'v>,
        cx: &Cx<'_>,
        span: Span,
        x: f32,
    ) -> Option<(&'v TrayItem, f32)> {
        let size = tray_icon_size(cx.handoff);
        let half = cx.resolve(&self.options.style).padding / 2.0;
        self.layout(view, cx).into_iter().find(|(_, at)| {
            Span {
                x: span.x + at - half,
                width: size + 2.0 * half,
            }
            .contains(x)
        })
    }
}

impl Widget for Tray {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let count = self.items(view).count();
        if count == 0 {
            return 0.0;
        }
        #[expect(clippy::cast_precision_loss, reason = "a handful of items")]
        let count = count as f32;
        let padding = cx.resolve(&self.options.style).padding;
        padding + count * (tray_icon_size(cx.handoff) + padding)
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let size = tray_icon_size(cx.handoff);
        let y = (cx.height - size) / 2.0;
        let look = cx.resolve(&self.options.style);
        let urgent = cx.urgent();
        for (item, at) in self.layout(view, cx) {
            let x = span.x + at;
            if let Some(icon) = &item.icon {
                draw_icon(pixmap, icon, (x, y, size), cx.scale);
            } else {
                let initial: Line = item
                    .title
                    .chars()
                    .next()
                    .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
                    .into();
                let width = cx.measure(&look, &initial);
                let tx = x + (size - width).max(0.0) / 2.0;
                cx.draw(pixmap, &look, &initial, tx, None, look.foreground);
            }
            if item.status == TrayStatus::NeedsAttention {
                let line = (x, y + size, size, ATTENTION_LINE);
                fill_rect(pixmap, line, urgent, cx.scale);
            }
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
        if let Some(clicks) = command_click(&self.options.commands, button) {
            return clicks;
        }
        let Some((item, at)) = self.item_at(view, cx, span, x) else {
            return Vec::new();
        };
        let menu = button == Button::Right || (button == Button::Left && item.item_is_menu);
        if menu && item.menu.is_some() {
            return vec![Click::TrayMenu(TrayMenuClick {
                item: item.id.clone(),
                x: span.x + at,
                width: tray_icon_size(cx.handoff),
            })];
        }
        #[expect(clippy::cast_possible_truncation, reason = "bar coordinates")]
        let below = TrayAction::ContextMenu {
            x: (span.x + at).round() as i32,
            y: cx.height.round() as i32,
        };
        let action = if menu {
            below
        } else if button == Button::Middle {
            TrayAction::SecondaryActivate
        } else {
            TrayAction::Activate
        };
        vec![Click::Tray(TrayCommand {
            item: item.id.clone(),
            action,
        })]
    }

    fn scroll(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        steps: i32,
    ) -> Vec<Click> {
        if let Some(clicks) = command_scroll(&self.options.commands, steps) {
            return clicks;
        }
        self.item_at(view, cx, span, x)
            .map(|(item, _)| {
                vec![Click::Tray(TrayCommand {
                    item: item.id.clone(),
                    action: TrayAction::Scroll(steps),
                })]
            })
            .unwrap_or_default()
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(&self.options.style)
    }
}

/// `icon` into the logical square `(x, y, size)`, scaled bilinearly when
/// its pixels are not the square's.
fn draw_icon(
    pixmap: &mut Pixmap,
    icon: &crate::model::TrayIcon,
    (x, y, size): (f32, f32, f32),
    scale: f32,
) {
    let Some(source) = PixmapRef::from_bytes(&icon.rgba, icon.width, icon.height) else {
        return;
    };
    let target = size * scale;
    #[expect(clippy::cast_precision_loss, reason = "icon sizes")]
    let (sx, sy) = (target / icon.width as f32, target / icon.height as f32);
    let paint = PixmapPaint {
        quality: if (sx - 1.0).abs() < f32::EPSILON && (sy - 1.0).abs() < f32::EPSILON {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        },
        ..PixmapPaint::default()
    };
    let transform = Transform::from_row(sx, 0.0, 0.0, sy, (x * scale).round(), (y * scale).round());
    pixmap.draw_pixmap(0, 0, source, &paint, transform, None);
}

fn fill_rect(pixmap: &mut Pixmap, (x, y, w, h): (f32, f32, f32, f32), color: Color, scale: f32) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(color.r, color.g, color.b, color.a);
        pixmap.fill_rect(rect, &paint, Transform::from_scale(scale, scale), None);
    }
}
