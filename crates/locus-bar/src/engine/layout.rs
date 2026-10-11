//! Where each widget goes along the bar, from natural widths alone.

/// A widget's natural width and whether it may shrink to fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub width: f32,
    pub shrinkable: bool,
}

impl Slot {
    #[must_use]
    pub fn fixed(width: f32) -> Self {
        Self {
            width,
            shrinkable: false,
        }
    }

    #[must_use]
    pub fn shrinkable(width: f32) -> Self {
        Self {
            width,
            shrinkable: true,
        }
    }
}

/// A placed widget: `x` from the bar's left edge, logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub x: f32,
    pub width: f32,
}

impl Span {
    #[must_use]
    pub fn end(self) -> f32 {
        self.x + self.width
    }

    #[must_use]
    pub fn contains(self, x: f32) -> bool {
        x >= self.x && x < self.end()
    }
}

/// The three groups' spans, index-aligned with their slots; `None` for a
/// widget hidden for lack of space or with no width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placement {
    pub left: Vec<Option<Span>>,
    pub center: Vec<Option<Span>>,
    pub right: Vec<Option<Span>>,
}

/// Spacing between widgets and margin at the bar's edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gaps {
    pub spacing: f32,
    pub margin: f32,
}

/// Left from the left edge, right from the right edge, center centred on
/// the bar and shifted to clear both. When the groups do not fit, the
/// first shrinkable widget of the left group (else its last widget)
/// shrinks; if that is not enough, center widgets are hidden from the
/// last, then right widgets from the first, then left widgets from the
/// last. Spans never overlap and stay inside `[margin, width - margin]`.
#[must_use]
pub fn place(width: f32, gaps: Gaps, left: &[Slot], center: &[Slot], right: &[Slot]) -> Placement {
    let sanitize = |slots: &[Slot]| -> Vec<f32> {
        slots
            .iter()
            .map(|s| {
                if s.width.is_finite() {
                    s.width.max(0.0)
                } else {
                    0.0
                }
            })
            .collect()
    };
    let spacing = finite(gaps.spacing);
    let margin = finite(gaps.margin);
    let mut widths = [sanitize(left), sanitize(center), sanitize(right)];
    let available = (finite(width) - 2.0 * margin).max(0.0);
    let shrink = left
        .iter()
        .position(|s| s.shrinkable)
        .or_else(|| left.len().checked_sub(1));

    let need = |widths: &[Vec<f32>; 3]| {
        let groups: Vec<f32> = widths
            .iter()
            .map(|g| group_width(g, spacing))
            .filter(|&w| w > 0.0)
            .collect();
        let gaps = groups.len().saturating_sub(1);
        groups.iter().sum::<f32>() + spacing * count(gaps)
    };

    let overflow = need(&widths) - available;
    if overflow > 0.0
        && let Some(i) = shrink
    {
        widths[0][i] = (widths[0][i] - overflow).max(0.0);
    }
    for (group, from_end) in [(1, true), (2, false), (0, true)] {
        while need(&widths) > available {
            let mut visible = widths[group].iter().enumerate().filter(|(_, w)| **w > 0.0);
            let victim = if from_end {
                visible.next_back()
            } else {
                visible.next()
            };
            let Some((i, _)) = victim else {
                break;
            };
            widths[group][i] = 0.0;
        }
    }

    let left_spans = run(&widths[0], margin, spacing);
    let right_width = group_width(&widths[2], spacing);
    let right_spans = run(&widths[2], width.max(0.0) - margin - right_width, spacing);
    let center_width = group_width(&widths[1], spacing);
    let left_end = end_of(&left_spans).map_or(margin, |end| end + spacing);
    let right_start = start_of(&right_spans).map_or(width - margin, |start| start - spacing);
    let centred = (width - center_width) / 2.0;
    let center_x = centred.max(left_end).min(right_start - center_width);
    let center_spans = run(&widths[1], center_x.max(left_end), spacing);
    Placement {
        left: left_spans,
        center: center_spans,
        right: right_spans,
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[expect(clippy::cast_precision_loss, reason = "a handful of widgets")]
fn count(n: usize) -> f32 {
    n as f32
}

fn group_width(widths: &[f32], spacing: f32) -> f32 {
    let visible: Vec<f32> = widths.iter().copied().filter(|&w| w > 0.0).collect();
    visible.iter().sum::<f32>() + spacing * count(visible.len().saturating_sub(1))
}

fn run(widths: &[f32], start: f32, spacing: f32) -> Vec<Option<Span>> {
    let mut x = start;
    widths
        .iter()
        .map(|&width| {
            (width > 0.0).then(|| {
                let span = Span { x, width };
                x += width + spacing;
                span
            })
        })
        .collect()
}

fn end_of(spans: &[Option<Span>]) -> Option<f32> {
    spans.iter().flatten().map(|s| s.end()).reduce(f32::max)
}

fn start_of(spans: &[Option<Span>]) -> Option<f32> {
    spans.iter().flatten().map(|s| s.x).reduce(f32::min)
}
