use locus_config::{BarHandoff, ClickCommands, ClockOptions, Color, WidgetStyle};

use super::{Cx, Label};
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::View;

/// The time; a left click flips between `format` and `alt_format`.
#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    /// Among the bar's clocks.
    pub index: usize,
    pub options: ClockOptions,
}

/// `now` in `format`; a format `jiff` cannot use is shown as written.
#[must_use]
pub fn clock_text(options: &ClockOptions, now: &jiff::ZonedDateTime, alt: bool) -> String {
    let format = match (&options.alt_format, alt) {
        (Some(alt), true) => alt,
        _ => &options.format,
    };
    jiff::fmt::strtime::format(format, now).unwrap_or_else(|_| format.clone())
}

impl Label for Clock {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let now = view.system.clock.get(&self.index)?;
        let alt = view.system.clock_alt.contains(&self.index);
        let text = clock_text(&self.options, now, alt);
        Some((Line::from(text), cx.resolve(&self.options.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }

    fn click(&self, _: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        if button == Button::Left && self.options.alt_format.is_some() {
            vec![Click::ToggleClock(self.index)]
        } else {
            Vec::new()
        }
    }
}
