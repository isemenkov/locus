use locus_config::{BarHandoff, TitleOptions, WidgetStyle};
use tiny_skia::Pixmap;

use super::{Cx, Widget};
use crate::engine::layout::Span;
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::{OutputView, View};

/// The title of the window this output shows focused; cut with `…` to
/// `max_chars`, then to whatever room the bar leaves.
#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    pub options: TitleOptions,
}

impl Title {
    fn text(&self, view: &OutputView) -> Option<Line> {
        let title = view.title.as_deref().filter(|t| !t.is_empty())?;
        Some(Line::from(crate::engine::format::clip(
            title,
            self.options.max_chars,
        )))
    }
}

impl Widget for Title {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let Some(text) = self.text(view.output) else {
            return 0.0;
        };
        let look = cx.resolve(&self.options.style);
        cx.measure(&look, &text) + 2.0 * cx.padding()
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some(text) = self.text(view.output) else {
            return;
        };
        let look = cx.resolve(&self.options.style);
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

    fn style<'a>(&'a self, _: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(&self.options.style)
    }
}
