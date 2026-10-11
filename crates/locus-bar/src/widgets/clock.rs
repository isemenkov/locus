use locus_config::{BarHandoff, ClickCommands, ClockOptions, Color, WidgetStyle};

use super::{Cx, Label};
use crate::engine::{Button, Click};
use crate::model::View;

/// The time; a left click flips between `format` and `alt_format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Among the bar's clocks; the alternate format is per instance.
    pub index: usize,
}

/// `now` in `format`; a format `jiff` cannot use is shown as written.
#[must_use]
pub fn clock_text(options: &ClockOptions, now: &jiff::Zoned, alt: bool) -> String {
    let format = match (&options.alt_format, alt) {
        (Some(alt), true) => alt,
        _ => &options.format,
    };
    jiff::fmt::strtime::format(format, now).unwrap_or_else(|_| format.clone())
}

impl Label for Clock {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)> {
        let now = view.system.clock.as_ref()?;
        let alt = view.system.clock_alt.contains(&self.index);
        let text = clock_text(&cx.handoff.bar.widgets.clock, now, alt);
        let look = cx.resolve(&cx.handoff.bar.widgets.clock.style);
        Some((text, look.foreground))
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle {
        &handoff.bar.widgets.clock.style
    }

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands {
        &handoff.bar.widgets.clock.commands
    }

    fn click(&self, _: View<'_>, cx: &Cx<'_>, button: Button) -> Vec<Click> {
        if button == Button::Left && cx.handoff.bar.widgets.clock.alt_format.is_some() {
            vec![Click::ToggleClock(self.index)]
        } else {
            Vec::new()
        }
    }
}
