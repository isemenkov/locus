use locus_config::{BarHandoff, ClickCommands, Color, KeyboardLayoutOptions, WidgetStyle};
use locus_core::Action;

use super::{Cx, Label};
use crate::engine::format::render;
use crate::engine::text::Line;
use crate::engine::{Button, Click};
use crate::model::View;

/// The compositor's keyboard layout; a click or the wheel switches it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyboardLayoutWidget {
    pub options: KeyboardLayoutOptions,
}

impl Label for KeyboardLayoutWidget {
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)> {
        let layout = view.system.keyboard.as_ref()?;
        let text = render(&self.options.format, |name| match name {
            "short" => layout.short.clone(),
            "name" => layout.name.clone(),
            "icon" => self
                .options
                .icons
                .get(&layout.short)
                .unwrap_or(&layout.short)
                .clone(),
            _ => String::new(),
        })
        .with_icon_size(self.options.icon_sizes.get(&layout.short).copied());
        Some((text, cx.resolve(&self.options.style).foreground))
    }

    fn style<'a>(&'a self, _: &'a BarHandoff) -> &'a WidgetStyle {
        &self.options.style
    }

    fn commands<'a>(&'a self, _: &'a BarHandoff) -> &'a ClickCommands {
        &self.options.commands
    }

    fn click(&self, view: View<'_>, _: &Cx<'_>, button: Button) -> Vec<Click> {
        if button == Button::Left && view.system.keyboard.is_some() {
            vec![Click::Wm(Action::NextKeyboardLayout)]
        } else {
            Vec::new()
        }
    }

    fn wheel(&self, view: View<'_>, _: &Cx<'_>, steps: i32) -> Vec<Click> {
        if view.system.keyboard.is_none() {
            return Vec::new();
        }
        let action = if steps > 0 {
            Action::NextKeyboardLayout
        } else {
            Action::PrevKeyboardLayout
        };
        let count = usize::try_from(steps.unsigned_abs()).unwrap_or(0);
        vec![Click::Wm(action); count]
    }
}
