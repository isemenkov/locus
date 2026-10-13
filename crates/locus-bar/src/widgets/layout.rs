use locus_config::{BarHandoff, LayoutOptions, WidgetStyle};
use locus_core::{Action, LayoutKind};
use tiny_skia::Pixmap;

use super::{Cx, Widget};
use crate::engine::layout::Span;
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

impl Widget for LayoutWidget {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let Some(layout) = view.output.layout else {
            return 0.0;
        };
        let look = cx.resolve(&self.options.style);
        cx.measure(&look, name(layout)) + 2.0 * cx.padding()
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some(layout) = view.output.layout else {
            return;
        };
        let look = cx.resolve(&self.options.style);
        let x = span.x + cx.padding();
        cx.draw(pixmap, &look, name(layout), x, None, look.foreground);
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
