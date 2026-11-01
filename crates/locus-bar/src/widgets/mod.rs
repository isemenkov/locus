//! The widgets. Each measures, paints and maps a click or a wheel step
//! inside its span to [`Click`]s; the engine places them and adds the
//! leading `FocusOutput`.
//!
//! The system widgets show one line of text each through [`Label`]; a
//! configured click command replaces the built-in action of its button.

mod clock;
mod keyboard;
mod layout;
mod system;
mod title;
mod tray;
mod workspaces;

use std::borrow::Cow;

use locus_config::{
    BarHandoff, BatteryOptions, ClickCommands, ClockOptions, Color, CpuOptions, Decoration,
    MemoryOptions, MprisOptions, NetSpeedOptions, TemperatureOptions, TrayOptions, WidgetConfig,
    WidgetStyle,
};
use locus_core::{Action, Command};
use tiny_skia::Pixmap;

use crate::engine::layout::Span;
use crate::engine::text::{Line, Run, Text};
use crate::engine::{Button, Click};
use crate::model::View;

pub use clock::{Clock, clock_text};
pub use keyboard::KeyboardLayoutWidget;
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
    /// The pointer's logical x on this bar while it is over it.
    pub pointer: Option<f32>,
}

impl Cx<'_> {
    /// Text size for a bar this tall.
    #[must_use]
    pub fn font_size(&self) -> f32 {
        (self.height * 0.5).round().max(1.0)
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
            icon_size: style.icon_size.or(bar.style.icon_size),
            icon_gap: style.icon_gap.unwrap_or(bar.style.icon_gap),
            padding: style.padding.unwrap_or(bar.style.padding),
        }
    }

    /// `line` as (text, size, gap before) runs: one per piece, icons at
    /// the line's icon size, else the look's, and the rest at the text
    /// size, the icon gap between them; one run when both sizes are equal
    /// and there is no gap.
    fn runs<'t>(&self, look: &Look, line: &'t Line) -> Vec<(Cow<'t, str>, f32, f32)> {
        let size = self.font_size();
        let icon_size = line.icon_size().or(look.icon_size).unwrap_or(size);
        if icon_size.to_bits() == size.to_bits() && look.icon_gap <= 0.0 {
            let mut pieces = line.pieces();
            return match (pieces.next(), pieces.next()) {
                (None, _) => Vec::new(),
                (Some((text, _)), None) => vec![(Cow::Borrowed(text), size, 0.0)],
                _ => vec![(Cow::Owned(line.to_string()), size, 0.0)],
            };
        }
        line.pieces()
            .enumerate()
            .map(|(i, (text, icon))| {
                let gap = if i == 0 { 0.0 } else { look.icon_gap };
                (
                    Cow::Borrowed(text),
                    if icon { icon_size } else { size },
                    gap,
                )
            })
            .collect()
    }

    pub fn measure(&mut self, look: &Look, text: &Line) -> f32 {
        self.runs(look, text)
            .iter()
            .map(|(text, size, gap)| {
                let run = Run {
                    text,
                    stack: &look.stack,
                    size: *size,
                };
                gap + self.text.measure(run, self.scale)
            })
            .sum()
    }

    /// The limit to draw `text` with in `room` logical pixels: `None`
    /// when it fits.
    pub fn limit(&mut self, look: &Look, text: &Line, room: f32) -> Option<f32> {
        overflows(self.measure(look, text), room).then_some(room)
    }

    /// `text` from `x`, each run vertically centred, cut to `limit` with
    /// `…`.
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        look: &Look,
        text: &Line,
        x: f32,
        limit: Option<f32>,
        color: Color,
    ) {
        let centre = self.height / 2.0;
        self.draw_at(pixmap, look, text, (x, centre), limit, color);
    }

    /// [`Cx::draw`] with each run centred on `centre` instead of the
    /// bar's middle.
    pub fn draw_at(
        &mut self,
        pixmap: &mut Pixmap,
        look: &Look,
        text: &Line,
        (x, centre): (f32, f32),
        limit: Option<f32>,
        color: Color,
    ) {
        let mut x = x;
        let mut room = limit;
        for (text, size, gap) in self.runs(look, text) {
            x += gap;
            room = room.map(|room| room - gap);
            if room.is_some_and(|room| room <= 0.0) {
                break;
            }
            let run = Run {
                text: &text,
                stack: &look.stack,
                size,
            };
            let width = self.text.measure(run, self.scale);
            let cut = room.filter(|room| overflows(width, *room));
            self.text
                .draw(pixmap, run, x, centre, cut, color, self.scale);
            if cut.is_some() {
                break;
            }
            x += width;
            room = room.map(|room| room - width);
        }
    }
}

/// Whether `width` does not fit in `room`. Rooms are rebuilt from
/// measured widths by adding and subtracting padding and decoration, so
/// a widget given exactly its width can come out an ulp short; that
/// must not cut it to `…`.
fn overflows(width: f32, room: f32) -> bool {
    const SLACK: f32 = 0.01;
    width > room + SLACK
}

/// A widget's resolved style.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub stack: Vec<String>,
    pub foreground: Color,
    pub background: Option<Color>,
    pub decoration: Decoration,
    /// `None`: the text size.
    pub icon_size: Option<f32>,
    /// Logical pixels between an icon and its neighbouring text.
    pub icon_gap: f32,
    /// Logical pixels left and right inside the widget.
    pub padding: f32,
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

    /// Which of its parts is under `x`, for widgets with a hover look;
    /// a change of part repaints the bar.
    fn hover(&self, _view: View<'_>, _cx: &mut Cx<'_>, _span: Span, _x: f32) -> Option<usize> {
        None
    }

    /// Whether the layout may cut it to fit.
    fn shrinkable(&self) -> bool {
        false
    }

    /// Its style overrides.
    fn style<'a>(&'a self, handoff: &'a BarHandoff) -> Option<&'a WidgetStyle>;
}

/// A widget showing one line of text.
pub trait Label {
    /// The line and its colour; `None` hides the widget.
    fn label(&self, view: View<'_>, cx: &Cx<'_>) -> Option<(Line, Color)>;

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
        cx.measure(&look, &text) + 2.0 * look.padding
    }

    fn paint(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, pixmap: &mut Pixmap) {
        let Some((text, color)) = self.label(view, cx) else {
            return;
        };
        let look = cx.resolve(Label::style(self, cx.handoff));
        let padding = look.padding;
        let room = (span.width - 2.0 * padding).max(0.0);
        let limit = cx.limit(&look, &text, room);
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
    pub clocks: usize,
    pub batteries: usize,
    pub net_speeds: usize,
    pub temperatures: usize,
    pub cpus: usize,
    pub memories: usize,
    pub scripts: usize,
}

impl Instances {
    fn next(count: &mut usize) -> usize {
        *count += 1;
        *count - 1
    }
}

/// A `custom_script` widget's index and what to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptSpec {
    pub index: usize,
    pub command: Command,
    pub interval_ms: Option<u32>,
}

/// What the bar's widgets need providers for: the per-instance kinds by
/// instance index, the shared ones once.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per shared provider"
)]
pub struct Sources {
    pub clocks: Vec<ClockOptions>,
    pub batteries: Vec<BatteryOptions>,
    pub net_speeds: Vec<NetSpeedOptions>,
    pub temperatures: Vec<TemperatureOptions>,
    pub cpus: Vec<CpuOptions>,
    pub memories: Vec<MemoryOptions>,
    pub scripts: Vec<ScriptSpec>,
    pub volume: bool,
    pub microphone: bool,
    pub network: bool,
    pub bluetooth: bool,
    pub tray: Option<TrayOptions>,
    pub mpris: Option<MprisOptions>,
}

impl Sources {
    #[must_use]
    pub fn of(handoff: &BarHandoff) -> Self {
        let bar = &handoff.bar;
        let mut sources = Self::default();
        for widget in bar.left.iter().chain(&bar.center).chain(&bar.right) {
            match widget {
                WidgetConfig::Clock(o) => sources.clocks.push(o.clone()),
                WidgetConfig::Battery(o) => sources.batteries.push(o.clone()),
                WidgetConfig::NetSpeed(o) => sources.net_speeds.push(o.clone()),
                WidgetConfig::Temperature(o) => sources.temperatures.push(o.clone()),
                WidgetConfig::Cpu(o) => sources.cpus.push(o.clone()),
                WidgetConfig::Memory(o) => sources.memories.push(o.clone()),
                WidgetConfig::CustomScript {
                    command,
                    interval_ms,
                    ..
                } => sources.scripts.push(ScriptSpec {
                    index: sources.scripts.len(),
                    command: command.clone(),
                    interval_ms: *interval_ms,
                }),
                WidgetConfig::Volume(_) => sources.volume = true,
                WidgetConfig::Microphone(_) => sources.microphone = true,
                WidgetConfig::Network(_) => sources.network = true,
                WidgetConfig::Bluetooth(_) => sources.bluetooth = true,
                WidgetConfig::Tray(o) => sources.tray = Some(o.clone()),
                WidgetConfig::Mpris(o) => sources.mpris = Some(o.clone()),
                _ => {}
            }
        }
        sources
    }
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
    KeyboardLayout(KeyboardLayoutWidget),
    Script(Script),
    IpcText(IpcText),
}

impl AnyWidget {
    #[must_use]
    pub fn new(config: &WidgetConfig, instances: &mut Instances) -> Self {
        let next = Instances::next;
        match config {
            WidgetConfig::Workspaces(o) => Self::Workspaces(Workspaces { options: o.clone() }),
            WidgetConfig::Layout(o) => Self::Layout(LayoutWidget { options: o.clone() }),
            WidgetConfig::Title(o) => Self::Title(Title { options: o.clone() }),
            WidgetConfig::Clock(o) => Self::Clock(Clock {
                index: next(&mut instances.clocks),
                options: o.clone(),
            }),
            WidgetConfig::Battery(o) => Self::Battery(Battery {
                index: next(&mut instances.batteries),
                options: o.clone(),
            }),
            WidgetConfig::Volume(o) => Self::Volume(Volume { options: o.clone() }),
            WidgetConfig::Microphone(o) => Self::Microphone(Microphone { options: o.clone() }),
            WidgetConfig::Network(o) => Self::Network(Network { options: o.clone() }),
            WidgetConfig::NetSpeed(o) => Self::NetSpeed(NetSpeedWidget {
                index: next(&mut instances.net_speeds),
                options: o.clone(),
            }),
            WidgetConfig::Bluetooth(o) => Self::Bluetooth(Bluetooth { options: o.clone() }),
            WidgetConfig::Temperature(o) => Self::Temperature(Temperature {
                index: next(&mut instances.temperatures),
                options: o.clone(),
            }),
            WidgetConfig::Cpu(o) => Self::Cpu(Cpu {
                index: next(&mut instances.cpus),
                options: o.clone(),
            }),
            WidgetConfig::Memory(o) => Self::Memory(Memory {
                index: next(&mut instances.memories),
                options: o.clone(),
            }),
            WidgetConfig::Tray(o) => Self::Tray(Tray { options: o.clone() }),
            WidgetConfig::Mpris(o) => Self::Mpris(Mpris { options: o.clone() }),
            WidgetConfig::KeyboardLayout(o) => {
                Self::KeyboardLayout(KeyboardLayoutWidget { options: o.clone() })
            }
            WidgetConfig::CustomScript {
                style, commands, ..
            } => Self::Script(Script {
                index: next(&mut instances.scripts),
                style: style.clone(),
                commands: commands.clone(),
            }),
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
            Self::KeyboardLayout(w) => w,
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

    pub fn hover(&self, view: View<'_>, cx: &mut Cx<'_>, span: Span, x: f32) -> Option<usize> {
        self.inner().hover(view, cx, span, x)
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
