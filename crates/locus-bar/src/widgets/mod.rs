//! The widgets. Each measures, paints and maps a click or a wheel step
//! inside its span to [`Click`]s; the engine places them and adds the
//! leading `FocusOutput`.
//!
//! The system widgets show one line of text each through [`Label`]; a
//! configured click command replaces the built-in action of its button.

mod clock;
mod layout;
mod system;
mod title;
mod tray;
mod workspaces;

use locus_config::{BarHandoff, ClickCommands, Color, Decoration, WidgetConfig, WidgetStyle};
use locus_core::{Action, Command};
use tiny_skia::Pixmap;

use crate::engine::layout::Span;
use crate::engine::text::{Run, Text};
use crate::engine::{Button, Click};
use crate::model::View;

pub use clock::{Clock, clock_text};
pub use layout::LayoutWidget;
pub use system::{
    Battery, Bluetooth, Cpu, IpcText, Memory, Microphone, Mpris, NetSpeedWidget, Network, Script,
    Temperature, Volume,
};
pub use title::Title;
pub use tray::{Tray, tray_icon_size};
pub use workspaces::Workspaces;

/// What widgets share while measuring, painting and hit-testing.
#[derive(Debug)]
pub struct Cx<'a> {
    pub text: &'a mut Text,
    pub handoff: &'a BarHandoff,
    /// Logical pixels.
    pub height: f32,
    /// Buffer scale.
    pub scale: f32,
}

impl Cx<'_> {
    /// Text size for a bar this tall.
    #[must_use]
    pub fn font_size(&self) -> f32 {
        (self.height * 0.5).round().max(1.0)
    }

    #[must_use]
    pub fn padding(&self) -> f32 {
        self.handoff.bar.style.padding
    }

    #[must_use]
    pub fn accent(&self) -> Color {
        self.handoff.bar.style.accent(&self.handoff.appearance)
    }

    #[must_use]
    pub fn urgent(&self) -> Color {
        self.handoff.bar.style.urgent(&self.handoff.appearance)
    }

    #[must_use]
    pub fn dim(&self) -> Color {
        self.handoff.bar.style.dim
    }

    /// `style` over the bar's defaults.
    #[must_use]
    pub fn resolve(&self, style: &WidgetStyle) -> Look {
        let bar = &self.handoff.bar;
        Look {
            stack: style.font.clone().unwrap_or_else(|| bar.font.clone()),
            foreground: style.foreground.unwrap_or(bar.style.foreground),
            background: style.background,
            decoration: style.decoration.unwrap_or(bar.style.decoration),
        }
    }

    pub fn measure(&mut self, look: &Look, text: &str) -> f32 {
        let run = Run {
            text,
            stack: &look.stack,
            size: self.font_size(),
        };
        self.text.measure(run, self.scale)
    }

    /// `text` from `x`, vertically centred, cut to `limit` with `…`.
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        look: &Look,
        text: &str,
        x: f32,
        limit: Option<f32>,
        color: Color,
    ) {
        let run = Run {
            text,
            stack: &look.stack,
            size: self.font_size(),
        };
        self.text
            .draw(pixmap, run, x, self.height / 2.0, limit, color, self.scale);
    }
}

/// A widget's resolved style.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub stack: Vec<String>,
    pub foreground: Color,
    pub background: Option<Color>,
    pub decoration: Decoration,
}

impl Look {
    /// What fills the decoration: the background, else a faint wash of the
    /// foreground. `None`: nothing is drawn behind the widget.
    #[must_use]
    pub fn fill(&self) -> Option<Color> {
        match (self.decoration, self.background) {
            (_, Some(color)) => Some(color),
            (Decoration::None, None) => None,
            (_, None) => Some(Color {
                a: 0x33,
                ..self.foreground
            }),
        }
    }
}

/// §12's widget trait. `span` is the widget's place on the bar and `x`
/// a logical position on the bar.
pub trait Widget {
    /// Natural width in logical pixels, padding included; `0` hides it.
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32;

    /// Draws the content; the engine has drawn the decoration.
    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap);

    /// What a `button` click at `x` does.
    fn hit(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        button: Button,
    ) -> Vec<Click>;

    /// What `steps` wheel steps at `x` do; positive scrolls down.
    fn scroll(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, x: f32, steps: i32)
    -> Vec<Click>;

    /// Whether the layout may cut it to fit.
    fn shrinkable(&self) -> bool {
        false
    }

    /// Its style overrides.
    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> Option<&'a WidgetStyle>;
}

/// A widget showing one line of text.
pub trait Label {
    /// The text and its colour; `None` hides the widget.
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(String, Color)>;

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> &'a WidgetStyle;

    fn commands<'a>(&'a self, handoff: &'a BarHandoff) -> &'a ClickCommands;

    /// The built-in action of `button`.
    fn click(&self, _view: View<'_>, _cx: &Cx<'_>, _button: Button) -> Vec<Click> {
        Vec::new()
    }

    /// The built-in action of `steps` wheel steps, positive down.
    fn wheel(&self, _view: View<'_>, _cx: &Cx<'_>, _steps: i32) -> Vec<Click> {
        Vec::new()
    }

    fn shrinkable(&self) -> bool {
        false
    }
}

/// The configured command for `button`, as a spawn.
fn command_click(commands: &ClickCommands, button: Button) -> Option<Vec<Click>> {
    let command = match button {
        Button::Left => &commands.left,
        Button::Middle => &commands.middle,
        Button::Right => &commands.right,
    };
    command.as_ref().map(|c| vec![spawn(c)])
}

/// The configured wheel command, once per step.
fn command_scroll(commands: &ClickCommands, steps: i32) -> Option<Vec<Click>> {
    let command = if steps > 0 {
        &commands.scroll_down
    } else {
        &commands.scroll_up
    };
    let count = usize::try_from(steps.unsigned_abs()).unwrap_or(0);
    command.as_ref().map(|c| vec![spawn(c); count])
}

fn spawn(command: &Command) -> Click {
    Click::Wm(Action::Spawn(command.clone()))
}

impl<T: Label> Widget for T {
    fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        let Some((text, _)) = self.label(view, cx).filter(|(t, _)| !t.is_empty()) else {
            return 0.0;
        };
        let look = cx.resolve(Label::style(self, cx.handoff));
        cx.measure(&look, &text) + 2.0 * cx.padding()
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some((text, color)) = self.label(view, cx) else {
            return;
        };
        let look = cx.resolve(Label::style(self, cx.handoff));
        let padding = cx.padding();
        let room = (span.width - 2.0 * padding).max(0.0);
        let limit = (cx.measure(&look, &text) > room).then_some(room);
        cx.draw(pixmap, &look, &text, span.x + padding, limit, color);
    }

    fn hit(&self, view: View<'_>, cx: &mut Cx<'_>, _: Span, _: f32, button: Button) -> Vec<Click> {
        command_click(self.commands(cx.handoff), button)
            .unwrap_or_else(|| self.click(view, cx, button))
    }

    fn scroll(&self, view: View<'_>, cx: &mut Cx<'_>, _: Span, _: f32, steps: i32) -> Vec<Click> {
        command_scroll(self.commands(cx.handoff), steps)
            .unwrap_or_else(|| self.wheel(view, cx, steps))
    }

    fn shrinkable(&self) -> bool {
        Label::shrinkable(self)
    }

    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        Some(Label::style(self, handoff))
    }
}

/// Counts instances of the kinds whose state is per instance, in the
/// order the bar lists them (left, center, right).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Instances {
    /// Clocks and dates together.
    pub clocks: usize,
    pub scripts: usize,
}

/// A `custom_script` widget's index and what to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptSpec {
    pub index: usize,
    pub command: Command,
    pub interval_ms: Option<u32>,
}

/// Every `custom_script` of the bar, with the index its widget reads.
#[must_use]
pub fn scripts(handoff: &BarHandoff) -> Vec<ScriptSpec> {
    let bar = &handoff.bar;
    bar.left
        .iter()
        .chain(&bar.center)
        .chain(&bar.right)
        .filter_map(|w| match w {
            WidgetConfig::CustomScript {
                command,
                interval_ms,
                ..
            } => Some((command.clone(), *interval_ms)),
            _ => None,
        })
        .enumerate()
        .map(|(index, (command, interval_ms))| ScriptSpec {
            index,
            command,
            interval_ms,
        })
        .collect()
}

/// The configured widgets, enum-dispatched.
#[derive(Clone, Debug, PartialEq)]
pub enum AnyWidget {
    Workspaces(Workspaces),
    Layout(LayoutWidget),
    Title(Title),
    Clock(Clock),
    Battery(Battery),
    Volume(Volume),
    Microphone(Microphone),
    Network(Network),
    NetSpeed(NetSpeedWidget),
    Bluetooth(Bluetooth),
    Temperature(Temperature),
    Cpu(Cpu),
    Memory(Memory),
    Tray(Tray),
    Mpris(Mpris),
    Script(Script),
    IpcText(IpcText),
}

impl AnyWidget {
    #[must_use]
    pub fn new(config: &WidgetConfig, instances: &mut Instances) -> Self {
        match config {
            WidgetConfig::Workspaces => Self::Workspaces(Workspaces),
            WidgetConfig::Layout => Self::Layout(LayoutWidget),
            WidgetConfig::Title => Self::Title(Title),
            WidgetConfig::Clock | WidgetConfig::Date => {
                instances.clocks += 1;
                Self::Clock(Clock {
                    index: instances.clocks - 1,
                    date: matches!(config, WidgetConfig::Date),
                })
            }
            WidgetConfig::Battery => Self::Battery(Battery),
            WidgetConfig::Volume => Self::Volume(Volume),
            WidgetConfig::Microphone => Self::Microphone(Microphone),
            WidgetConfig::Network => Self::Network(Network),
            WidgetConfig::NetSpeed => Self::NetSpeed(NetSpeedWidget),
            WidgetConfig::Bluetooth => Self::Bluetooth(Bluetooth),
            WidgetConfig::Temperature => Self::Temperature(Temperature),
            WidgetConfig::Cpu => Self::Cpu(Cpu),
            WidgetConfig::Memory => Self::Memory(Memory),
            WidgetConfig::Tray => Self::Tray(Tray),
            WidgetConfig::Mpris => Self::Mpris(Mpris),
            WidgetConfig::CustomScript {
                style, commands, ..
            } => {
                instances.scripts += 1;
                Self::Script(Script {
                    index: instances.scripts - 1,
                    style: style.clone(),
                    commands: commands.clone(),
                })
            }
            WidgetConfig::IpcText {
                name,
                style,
                commands,
            } => Self::IpcText(IpcText {
                name: name.clone(),
                style: style.clone(),
                commands: commands.clone(),
            }),
            _ => {
                tracing::debug!(widget = config.kind(), "widget unknown to this bar; hidden");
                Self::IpcText(IpcText {
                    name: String::new(),
                    style: WidgetStyle::default(),
                    commands: ClickCommands::default(),
                })
            }
        }
    }

    fn inner(&self) -> &dyn Widget {
        match self {
            Self::Workspaces(w) => w,
            Self::Layout(w) => w,
            Self::Title(w) => w,
            Self::Clock(w) => w,
            Self::Battery(w) => w,
            Self::Volume(w) => w,
            Self::Microphone(w) => w,
            Self::Network(w) => w,
            Self::NetSpeed(w) => w,
            Self::Bluetooth(w) => w,
            Self::Temperature(w) => w,
            Self::Cpu(w) => w,
            Self::Memory(w) => w,
            Self::Tray(w) => w,
            Self::Mpris(w) => w,
            Self::Script(w) => w,
            Self::IpcText(w) => w,
        }
    }

    pub fn measure(&self, view: View<'_>, cx: &mut Cx<'_>) -> f32 {
        self.inner().measure(view, cx)
    }

    pub fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        self.inner().paint(view, cx, span, pixmap);
    }

    pub fn hit(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        button: Button,
    ) -> Vec<Click> {
        self.inner().hit(view, cx, span, x, button)
    }

    pub fn scroll(
        &self,
        view: View<'_>,
        cx: &mut Cx<'_>,
        span: Span,
        x: f32,
        steps: i32,
    ) -> Vec<Click> {
        self.inner().scroll(view, cx, span, x, steps)
    }

    #[must_use]
    pub fn shrinkable(&self) -> bool {
        self.inner().shrinkable()
    }

    #[must_use]
    pub fn style<'a>(&'a self, handoff: &'a BarHandoff) -> Option<&'a WidgetStyle> {
        self.inner().style(handoff)
    }

    #[must_use]
    pub fn look(&self, cx: &Cx<'_>) -> Look {
        let default = WidgetStyle::default();
        let style = self.style(cx.handoff).unwrap_or(&default);
        cx.resolve(style)
    }
}
