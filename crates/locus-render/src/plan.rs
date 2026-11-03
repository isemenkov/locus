//! From a scene to the layers of one frame, without a GPU.

use std::fmt;
use std::time::Instant;

use locus_config::{Appearance, Color};
use locus_core::hash::FastSet;
use locus_core::{Logical, Rect, WindowId};
use locus_wm::anim::AnimationSet;
use locus_wm::layout::border_content;
use locus_wm::{Scene, SceneKind};

const BLACK: Color = Color::rgb(0, 0, 0);

/// One thing drawn on an output, in global logical coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    /// A window without a buffer yet: its content filled with its border
    /// colour. Behind a fullscreen window: its frame filled with black.
    Solid {
        window: WindowId,
        rect: Rect<Logical>,
        color: Color,
    },
    /// A ring between `frame` and `frame` inset by `width`. `radius` is the
    /// outer corner radius; the inner one is `radius - width`.
    Border {
        window: WindowId,
        frame: Rect<Logical>,
        width: f64,
        radius: f64,
        color: Color,
    },
    /// The client's surface tree, its window geometry at `content`'s
    /// origin, clipped to `content` with rounded corners (`0` = no clip).
    /// Popups are drawn above it, unclipped.
    Surface {
        window: WindowId,
        content: Rect<Logical>,
        clip_radius: f64,
    },
    /// Dims everything below it.
    Scrim { rect: Rect<Logical>, color: Color },
    /// A layer-shell surface tree (a bar, a wallpaper) at `rect`.
    Shell {
        surface: ShellSurfaceId,
        rect: Rect<Logical>,
        level: ShellLevel,
    },
}

/// A layer-shell surface, by an id the compositor assigns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShellSurfaceId(pub u64);

/// The `zwlr_layer_shell_v1` layer: `Background` and `Bottom` below the
/// scene, `Top` and `Overlay` above it; a fullscreen window and what the
/// scene puts above it go between `Top` and `Overlay`. `Lock` is an `ext_session_lock_v1`
/// surface, the only thing a locked output draws; the planner never sees
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShellLevel {
    Background,
    Bottom,
    Top,
    Overlay,
    Lock,
}

/// A mapped layer-shell surface of the output, in global logical
/// coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerItem {
    pub surface: ShellSurfaceId,
    pub rect: Rect<Logical>,
    pub level: ShellLevel,
}

impl Layer {
    /// The window this layer belongs to; `None` for the scrim and
    /// layer-shell surfaces.
    #[must_use]
    pub fn window(&self) -> Option<WindowId> {
        match self {
            Self::Solid { window, .. }
            | Self::Border { window, .. }
            | Self::Surface { window, .. } => Some(*window),
            Self::Scrim { .. } | Self::Shell { .. } => None,
        }
    }
}

/// What a frame needs besides the scene: the instant it shows, the running
/// animations, and which windows have a buffer.
pub struct Live<'a> {
    pub now: Instant,
    pub animations: &'a AnimationSet<WindowId>,
    pub buffered: &'a dyn Fn(WindowId) -> bool,
}

impl fmt::Debug for Live<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Live")
            .field("now", &self.now)
            .field("animations", &self.animations.len())
            .finish_non_exhaustive()
    }
}

/// One frame of one output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Bottom to top.
    pub layers: Vec<Layer>,
    /// Every window drawn, bottom to top, once each.
    pub windows: Vec<WindowId>,
    /// Whether something drawn is still moving: the output needs another
    /// frame.
    pub animating: bool,
}

/// Plans the frames of one output. Remembers what the previous frame drew
/// so a window that left the scene while its animation runs (a hidden
/// scratchpad sliding out, a tile panned off the output) keeps being drawn
/// at its animated rect, at the same position in the stack, until the
/// animation ends or the rect leaves the output.
#[derive(Debug, Default)]
pub struct Planner {
    last: Vec<(WindowId, SceneKind)>,
    in_scene: FastSet<WindowId>,
}

struct Drawn {
    window: WindowId,
    kind: SceneKind,
    frame: Rect<Logical>,
    moving: bool,
}

impl Planner {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `Background` and `Bottom` layer-shell surfaces; scene items in scene
    /// order, each at its animated frame when its animation heads for the
    /// frame the scene has, then ghosts; then `Top` and `Overlay`
    /// surfaces, with a fullscreen window and every item after it between
    /// the two. For each window: its surface (or a solid until it has a
    /// buffer), then its border; a fullscreen window has no border and is
    /// drawn on black filling its frame. The scrim goes right below the
    /// lowest dialog. `shell` is in each level's stacking order, bottom
    /// first.
    pub fn build(
        &mut self,
        scene: &Scene,
        shell: &[LayerItem],
        appearance: &Appearance,
        live: &Live<'_>,
    ) -> Plan {
        let drawn = self.drawn(scene, live);

        let border = &appearance.border;
        let scrim_at = (appearance.scrim.a > 0)
            .then(|| drawn.iter().position(|d| d.kind == SceneKind::Dialog))
            .flatten();
        let mut layers = Vec::with_capacity(drawn.len() * 2 + 1 + shell.len());
        let push_shell = |layers: &mut Vec<Layer>, levels: &[ShellLevel]| {
            for level in levels {
                layers.extend(
                    shell
                        .iter()
                        .filter(|item| item.level == *level)
                        .map(|item| Layer::Shell {
                            surface: item.surface,
                            rect: item.rect,
                            level: item.level,
                        }),
                );
            }
        };
        let above_top = drawn
            .iter()
            .position(|d| d.kind == SceneKind::Fullscreen)
            .unwrap_or(drawn.len());
        push_shell(&mut layers, &[ShellLevel::Background, ShellLevel::Bottom]);
        for (index, d) in drawn.iter().enumerate() {
            if index == above_top {
                push_shell(&mut layers, &[ShellLevel::Top]);
            }
            if d.kind == SceneKind::Fullscreen {
                layers.push(Layer::Solid {
                    window: d.window,
                    rect: d.frame,
                    color: BLACK,
                });
                if (live.buffered)(d.window)
                    && let Some(item) = scene.item(d.window)
                {
                    layers.push(Layer::Surface {
                        window: d.window,
                        content: item.content,
                        clip_radius: 0.0,
                    });
                }
                continue;
            }
            if scrim_at == Some(index) {
                layers.push(Layer::Scrim {
                    rect: drawn
                        .get(above_top)
                        .map_or(scene.area, |fullscreen| fullscreen.frame.union(&scene.area)),
                    color: appearance.scrim,
                });
            }
            let content = border_content(d.frame, border.width);
            let color = border_color(scene, appearance, d.window);
            layers.push(if (live.buffered)(d.window) {
                Layer::Surface {
                    window: d.window,
                    content,
                    clip_radius: clamp_radius(appearance.corner_radius, content),
                }
            } else {
                Layer::Solid {
                    window: d.window,
                    rect: content,
                    color,
                }
            });
            if border.width > 0.0 {
                layers.push(Layer::Border {
                    window: d.window,
                    frame: d.frame,
                    width: border.width,
                    radius: clamp_radius(appearance.corner_radius + border.width, d.frame),
                    color,
                });
            }
        }
        if above_top == drawn.len() {
            push_shell(&mut layers, &[ShellLevel::Top]);
        }
        push_shell(&mut layers, &[ShellLevel::Overlay]);
        Plan {
            layers,
            windows: drawn.iter().map(|d| d.window).collect(),
            animating: drawn.iter().any(|d| d.moving),
        }
    }

    /// The scene's items at their animated frames, with the windows of the
    /// last frame that left the scene but still animate on the output kept
    /// at their old stack positions; remembered for the next frame. The
    /// last frame is usually the scene in the same order, so a cursor over
    /// the scene settles most windows; the rest are looked up in a set
    /// filled only when one of them still animates.
    fn drawn(&mut self, scene: &Scene, live: &Live<'_>) -> Vec<Drawn> {
        let now = live.now;
        let mut drawn: Vec<Drawn> = scene
            .items
            .iter()
            .map(|item| {
                let animation = live
                    .animations
                    .get(&item.window)
                    .filter(|a| a.to() == item.frame);
                Drawn {
                    window: item.window,
                    kind: item.kind,
                    frame: animation.map_or(item.frame, |a| a.current(now)),
                    moving: animation.is_some_and(|a| !a.is_finished(now)),
                }
            })
            .collect();
        let mut in_order = scene.items.iter().map(|item| item.window).peekable();
        let mut in_scene_filled = false;
        for (index, &(window, kind)) in self.last.iter().enumerate() {
            if in_order.next_if_eq(&window).is_some() {
                continue;
            }
            let Some(animation) = live.animations.get(&window) else {
                continue;
            };
            if animation.is_finished(now) {
                continue;
            }
            if !in_scene_filled {
                self.in_scene.clear();
                self.in_scene
                    .extend(scene.items.iter().map(|item| item.window));
                in_scene_filled = true;
            }
            let frame = animation.current(now);
            if self.in_scene.contains(&window) || !frame.intersects(&scene.area) {
                continue;
            }
            drawn.insert(
                index.min(drawn.len()),
                Drawn {
                    window,
                    kind,
                    frame,
                    moving: true,
                },
            );
        }
        self.last.clear();
        self.last.extend(drawn.iter().map(|d| (d.window, d.kind)));
        drawn
    }
}

/// `urgent` for an urgent window, else `active` for the focus, else
/// `inactive`.
#[must_use]
pub fn border_color(scene: &Scene, appearance: &Appearance, window: WindowId) -> Color {
    let border = &appearance.border;
    if scene.urgent.contains(&window) {
        border.urgent
    } else if scene.focus == Some(window) {
        border.active
    } else {
        border.inactive
    }
}

/// `radius` clamped to `[0, half the smaller side of rect]`.
#[must_use]
pub fn clamp_radius(radius: f64, rect: Rect<Logical>) -> f64 {
    let max = (rect.size.width.min(rect.size.height) / 2.0).max(0.0);
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, max)
    }
}
