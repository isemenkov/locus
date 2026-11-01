use locus_config::{BarHandoff, LayoutOptions, WidgetStyle};
use locus_core::{Action, LayoutKind};
use tiny_skia::Pixmap;

use super::{Cx, Widget};
use crate::engine::format::render;
use crate::engine::layout::Span;
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::View;

/// The active workspace's layout; a click cycles it.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutWidget {
    pub options: LayoutOptions,
}

fn name(layout: LayoutKind) -> &'static str {
    match layout {
        LayoutKind::Scroll => "scroll",
        LayoutKind::Stack => "stack",
        LayoutKind::Grid => "grid",
    }
}

impl LayoutWidget {
    /// `None` hides the widget.
    fn text(&self, view: View<'_>) -> Option<Line> {
        let layout = view.output.layout?;
        let (icons, sizes) = (&self.options.icons, &self.options.icon_sizes);
        let (icon, icon_size) = match layout {
            LayoutKind::Scroll => (&icons.scroll, sizes.scroll),
            LayoutKind::Stack => (&icons.stack, sizes.stack),
            LayoutKind::Grid => (&icons.grid, sizes.grid),
        };
        let text = render(&self.options.format, |key| match key {
            "name" => name(layout).to_owned(),
            "icon" => icon.clone(),
            _ => String::new(),
        })
        .with_icon_size(icon_size);
        (!text.is_empty()).then_some(text)
    }
}

impl Widget for LayoutWidget {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let Some(text) = self.text(view) else {
            return 0.0;
        };
        let look = cx.resolve(&self.options.style);
        cx.measure(&look, &text) + 2.0 * look.padding
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some(text) = self.text(view) else {
            return;
        };
        let look = cx.resolve(&self.options.style);
        let x = span.x + look.padding;
        cx.draw(pixmap, &look, &text, x, None, look.foreground);
    }

    fn hit(&self, view: View<'_>, _: &mut Cx<'_>, _: Span, _: f32, button: Button) -> Vec<Click> {
        if button == Button::Left && view.output.layout.is_some() {
            vec![Click::Wm(Action::CycleLayout)]
        } else {
            Vec::new()
        }
    }

    fn scroll(&self, _: View<'_>, _: &mut Cx<'_>, _: Span, _: f32, _: i32) -> Vec<Click> {
        Vec::new()
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(&self.options.style)
    }
}
