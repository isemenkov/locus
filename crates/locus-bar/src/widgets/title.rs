use locus_config::{BarHandoff, WidgetStyle};
use tiny_skia::Pixmap;

use super::{Cx, Widget};
use crate::engine::layout::Span;
use crate::engine::{Button, Click};
use crate::model::{OutputView, View};

/// The title of the window this output shows focused; cut with `…` to
/// `max_chars`, then to whatever room the bar leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Title;

impl Title {
    fn text(view: &OutputView, cx: &Cx<'_>) -> Option<String> {
        let title = view.title.as_deref().filter(|t| !t.is_empty())?;
        Some(crate::engine::format::clip(
            title,
            cx.handoff.bar.widgets.title.max_chars,
        ))
    }
}

impl Widget for Title {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let Some(text) = Self::text(view.output, cx) else {
            return 0.0;
        };
        let look = cx.resolve(&cx.handoff.bar.widgets.title.style);
        cx.measure(&look, &text) + 2.0 * cx.padding()
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some(text) = Self::text(view.output, cx) else {
            return;
        };
        let look = cx.resolve(&cx.handoff.bar.widgets.title.style);
        let padding = cx.padding();
        let room = (span.width - 2.0 * padding).max(0.0);
        let limit = (cx.measure(&look, &text) > room).then_some(room);
        cx.draw(
            pixmap,
            &look,
            &text,
            span.x + padding,
            limit,
            look.foreground,
        );
    }

    fn hit(&self, _: View<'_>, _: &mut Cx<'_>, _: Span, _: f32, _: Button) -> Vec<Click> {
        Vec::new()
    }

    fn scroll(&self, _: View<'_>, _: &mut Cx<'_>, _: Span, _: f32, _: i32) -> Vec<Click> {
        Vec::new()
    }

    fn shrinkable(&self) -> bool {
        true
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(&handoff.bar.widgets.title.style)
    }
}
