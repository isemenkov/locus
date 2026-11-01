use locus_config::{BarHandoff, Decoration, PowerlineDirection};
use locus_core::{Action, OutputRef};
use tiny_skia::{Color, Pixmap};

use super::decor;
use super::layout::{Gaps, Placement, Slot, Span, place};
use super::text::Text;
use crate::BarError;
use crate::model::View;
use crate::widgets::{AnyWidget, Cx, Instances};

/// Logical pixels of smooth scrolling that make one wheel step.
pub const SCROLL_STEP: f64 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// What a click or a wheel step on the bar asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// Sent to the compositor; spawned commands open on the clicked
    /// output.
    Wm(Action),
    Volume(VolumeCommand),
    /// For the default source.
    Microphone(VolumeCommand),
    Mpris(MprisCommand),
    Tray(TrayCommand),
    /// Opens a tray item's `dbusmenu` under it.
    TrayMenu(TrayMenuClick),
    /// Flips a clock instance between its formats.
    ToggleClock(usize),
}

/// For the default sink or source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeCommand {
    ToggleMute,
    /// By `delta` percent, clamped to `0..=max`.
    Adjust {
        delta: i32,
        max: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MprisCommand {
    /// The player's bus name.
    pub player: String,
    pub action: MprisAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MprisAction {
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayCommand {
    /// [`TrayItem::id`](crate::model::TrayItem::id).
    pub item: String,
    pub action: TrayAction,
}

/// A click on a tray item that has a `dbusmenu`: where the item sits on
/// the bar surface, in logical pixels, so the menu opens under it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrayMenuClick {
    pub item: String,
    pub x: f32,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Activate,
    SecondaryActivate,
    /// For items without a `dbusmenu`: they open their own menu at this
    /// bar-surface position.
    ContextMenu {
        x: i32,
        y: i32,
    },
    /// Wheel steps, positive down.
    Scroll(i32),
}

/// A hovered widget part: group (left, center, right), widget index in
/// it, and the widget's own part number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HoverKey {
    pub group: usize,
    pub widget: usize,
    pub part: usize,
}

/// The configured widgets and the fonts; paints any output's view.
#[derive(Debug)]
pub struct Engine {
    handoff: BarHandoff,
    text: Text,
    groups: [Vec<AnyWidget>; 3],
}

impl Engine {
    /// # Errors
    ///
    /// [`BarError::Font`] when no family of the bar's stack, or of a
    /// widget's own stack, is installed.
    pub fn new(handoff: BarHandoff, mut text: Text) -> Result<Self, BarError> {
        text.check(&handoff.bar.font)?;
        let mut instances = Instances::default();
        let mut build = |configs: &[locus_config::WidgetConfig]| -> Vec<AnyWidget> {
            configs
                .iter()
                .map(|config| AnyWidget::new(config, &mut instances))
                .collect()
        };
        let groups = [
            build(&handoff.bar.left),
            build(&handoff.bar.center),
            build(&handoff.bar.right),
        ];
        for widget in groups.iter().flatten() {
            if let Some(stack) = widget.style(&handoff).and_then(|s| s.font.as_ref()) {
                text.check(stack)?;
            }
        }
        Ok(Self {
            handoff,
            text,
            groups,
        })
    }

    /// Physical pixels of a tray icon at `scale`.
    #[must_use]
    pub fn tray_icon_size(&self, scale: u32) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive icon size"
        )]
        let size = crate::widgets::tray_icon_size(&self.handoff).round() as u32;
        size * scale
    }

    #[must_use]
    pub fn handoff(&self) -> &BarHandoff {
        &self.handoff
    }

    pub(crate) fn text_mut(&mut self) -> &mut Text {
        &mut self.text
    }

    /// Logical pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.handoff.bar.height
    }

    fn split(&mut self, scale: f32) -> (&[Vec<AnyWidget>; 3], Cx<'_>) {
        #[expect(clippy::cast_precision_loss, reason = "a bar height")]
        let height = self.handoff.bar.height as f32;
        (
            &self.groups,
            Cx {
                text: &mut self.text,
                handoff: &self.handoff,
                height,
                scale,
                pointer: None,
            },
        )
    }

    /// Every widget's span on a bar `width` logical pixels wide.
    pub fn place<'v>(&mut self, view: impl Into<View<'v>>, width: f32, scale: f32) -> Placement {
        let view = view.into();
        let (groups, mut cx) = self.split(scale);
        let gaps = Gaps {
            spacing: cx.handoff.bar.style.spacing,
            margin: cx.handoff.bar.style.margin,
        };
        let mut slots: [Vec<Slot>; 3] = Default::default();
        for (group, out) in groups.iter().zip(&mut slots) {
            for widget in group {
                let mut width = widget.measure(view, &mut cx);
                if width > 0.0 {
                    width += decor::extra_width(widget.look(&cx).decoration, cx.height);
                }
                out.push(Slot {
                    width,
                    shrinkable: widget.shrinkable(),
                });
            }
        }
        place(width, gaps, &slots[0], &slots[1], &slots[2])
    }

    /// The bar for `view`, `width` logical pixels wide, at integer `scale`,
    /// with the pointer at logical `pointer` when it is over the bar.
    #[must_use]
    pub fn paint<'v>(
        &mut self,
        view: impl Into<View<'v>>,
        width: u32,
        scale: u32,
        pointer: Option<f32>,
    ) -> Option<Pixmap> {
        let view = view.into();
        #[expect(clippy::cast_precision_loss, reason = "output sizes")]
        let (fwidth, fscale) = (width as f32, scale as f32);
        let placement = self.place(view, fwidth, fscale);
        let mut pixmap = Pixmap::new(width * scale, self.height() * scale)?;
        let bg = self.handoff.bar.style.background;
        pixmap.fill(Color::from_rgba8(bg.r, bg.g, bg.b, bg.a));
        let (groups, mut cx) = self.split(fscale);
        cx.pointer = pointer;
        for (index, (group, spans)) in groups.iter().zip(spans(&placement)).enumerate() {
            let shown: Vec<_> = group
                .iter()
                .zip(spans)
                .filter_map(|(widget, span)| span.map(|span| (widget, span, widget.look(&cx))))
                .collect();
            for (i, (widget, span, look)) in shown.iter().enumerate() {
                let neighbor = |at: Option<usize>, edge: bool| match at.and_then(|j| shown.get(j)) {
                    Some((_, _, look)) => decor::Neighbor::Widget(look.decoration),
                    None if edge => decor::Neighbor::Edge,
                    None => decor::Neighbor::Empty,
                };
                let neighbors = (
                    neighbor(i.checked_sub(1), index == 0),
                    neighbor(Some(i + 1), index == 2),
                );
                if let Some(fill) = look.fill() {
                    decor::fill(
                        &mut pixmap,
                        look.decoration,
                        (span.x, span.width),
                        neighbors,
                        cx.height,
                        fill,
                        fscale,
                    );
                }
                let content = content(*span, look.decoration, cx.height);
                widget.paint(view, &mut cx, content, &mut pixmap);
            }
        }
        self.text.sweep();
        Some(pixmap)
    }

    /// The widget part under logical `x` that has a hover look; `None`
    /// off every widget and on widgets without one.
    pub fn hover<'v>(
        &mut self,
        view: impl Into<View<'v>>,
        width: f32,
        scale: f32,
        x: f32,
    ) -> Option<HoverKey> {
        let view = view.into();
        let placement = self.place(view, width, scale);
        let (groups, mut cx) = self.split(scale);
        let (group, index, widget, span) = groups
            .iter()
            .zip(spans(&placement))
            .enumerate()
            .flat_map(|(group, (widgets, spans))| {
                widgets
                    .iter()
                    .zip(spans)
                    .enumerate()
                    .map(move |(index, (widget, span))| (group, index, widget, *span))
            })
            .find_map(|(group, index, widget, span)| {
                span.filter(|s| s.contains(x))
                    .map(|span| (group, index, widget, span))
            })?;
        let span = content(span, widget.look(&cx).decoration, cx.height);
        let part = widget.hover(view, &mut cx, span, x)?;
        Some(HoverKey {
            group,
            widget: index,
            part,
        })
    }

    /// What a `button` click at `x` (logical) does. When it asks the
    /// compositor for something and this bar's output is not focused,
    /// `FocusOutput` comes first.
    pub fn click<'v>(
        &mut self,
        view: impl Into<View<'v>>,
        width: f32,
        x: f32,
        button: Button,
        scale: f32,
    ) -> Vec<Click> {
        self.at(view.into(), width, x, scale, |widget, view, cx, span| {
            widget.hit(view, cx, span, x, button)
        })
    }

    /// What `steps` wheel steps at `x` do, with the same leading
    /// `FocusOutput` as a click.
    pub fn scroll<'v>(
        &mut self,
        view: impl Into<View<'v>>,
        width: f32,
        x: f32,
        steps: i32,
        scale: f32,
    ) -> Vec<Click> {
        if steps == 0 {
            return Vec::new();
        }
        self.at(view.into(), width, x, scale, |widget, view, cx, span| {
            widget.scroll(view, cx, span, x, steps)
        })
    }

    fn at(
        &mut self,
        view: View<'_>,
        width: f32,
        x: f32,
        scale: f32,
        act: impl FnOnce(&AnyWidget, View<'_>, &mut Cx<'_>, Span) -> Vec<Click>,
    ) -> Vec<Click> {
        let placement = self.place(view, width, scale);
        let (groups, mut cx) = self.split(scale);
        let found = groups
            .iter()
            .zip(spans(&placement))
            .flat_map(|(group, spans)| group.iter().zip(spans))
            .find_map(|(widget, span)| span.filter(|s| s.contains(x)).map(|s| (widget, s)));
        let Some((widget, span)) = found else {
            return Vec::new();
        };
        let span = content(span, widget.look(&cx).decoration, cx.height);
        let clicks = act(widget, view, &mut cx, span);
        let wm = clicks.iter().any(|c| matches!(c, Click::Wm(_)));
        if !wm || view.output.focused {
            return clicks;
        }
        let Some(output) = &view.output.output else {
            return clicks;
        };
        let mut out = Vec::with_capacity(clicks.len() + 1);
        out.push(Click::Wm(Action::FocusOutput(OutputRef::Name(
            output.clone(),
        ))));
        out.extend(clicks);
        out
    }
}

/// The part of a widget's span its content uses: all of it, less a
/// powerline's tip.
fn content(span: Span, decoration: Decoration, height: f32) -> Span {
    let width = span.width - decor::extra_width(decoration, height);
    match decoration {
        Decoration::Powerline {
            direction: PowerlineDirection::Left,
        } => Span {
            x: span.end() - width,
            width,
        },
        _ => Span { x: span.x, width },
    }
}

fn spans(placement: &Placement) -> [&[Option<Span>]; 3] {
    [&placement.left, &placement.center, &placement.right]
}

/// Turns wheel input into whole steps: discrete steps pass through,
/// smooth scrolling adds up to one step per [`SCROLL_STEP`] pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollAccumulator {
    pending: f64,
}

impl ScrollAccumulator {
    /// `discrete` is in wheel steps (v120 / 120); `delta` in logical
    /// pixels, used only without `discrete`.
    pub fn feed(&mut self, discrete: Option<i32>, delta: f64) -> i32 {
        if let Some(steps) = discrete.filter(|&s| s != 0) {
            self.pending = 0.0;
            return steps;
        }
        if !delta.is_finite() {
            return 0;
        }
        self.pending += delta;
        let steps = (self.pending / SCROLL_STEP).trunc();
        self.pending -= steps * SCROLL_STEP;
        #[expect(clippy::cast_possible_truncation, reason = "a few steps per event")]
        let steps = steps as i32;
        steps
    }
}
