#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

use std::fmt::Write;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::{Duration, Instant};

use locus_config::{Appearance, Color};
use locus_core::{
    Action, LayoutKind, Logical, OutputId, OutputName, Point, Rect, Scale, ScratchpadName, Size,
    WindowId, WindowProps, WorkspaceRef,
};
use locus_render::{
    Layer, LayerItem, Live, Plan, Planner, ShellLevel, ShellSurfaceId, clamp_radius,
};
use locus_wm::anim::{AnimationConfig, AnimationSet};
use locus_wm::rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleName, RuleSet};
use locus_wm::{Effect, Event, Scene, SceneKind, ScratchpadDef, State, WmConfig};

const OUTPUT: OutputId = OutputId::from_raw(NonZeroU32::MIN);

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
    Rect::new(Point::new(x, y), Size::new(w, h))
}

fn appearance() -> Appearance {
    Appearance::default()
}

struct Desk {
    state: State,
    clock: Instant,
    animations: AnimationSet<WindowId>,
    next: u64,
    unbuffered: Vec<WindowId>,
}

impl Desk {
    fn new(config: &WmConfig, rules: RuleSet) -> Self {
        let mut desk = Self {
            state: State::new(config, rules),
            clock: Instant::now(),
            animations: AnimationSet::new(),
            next: 1,
            unbuffered: Vec::new(),
        };
        desk.send(Event::OutputAdded {
            id: OUTPUT,
            name: OutputName::new("DP-1").unwrap(),
            area: rect(0.0, 0.0, 1600.0, 1000.0),
            bounds: None,
            scale: Scale::new(1.0),
        });
        desk
    }

    fn bordered() -> Self {
        Self::new(
            &WmConfig {
                border_width: appearance().border.width,
                default_width: locus_core::ColumnWidth::Proportion(
                    locus_core::Proportion::new(0.5).unwrap(),
                ),
                ..WmConfig::default()
            },
            RuleSet::empty(),
        )
    }

    fn send(&mut self, event: Event) {
        struct At(Instant);
        impl locus_core::Clock for At {
            fn now(&self) -> Instant {
                self.0
            }
        }
        let config = self.state.animation_config();
        for effect in self.state.handle(event, &At(self.clock)) {
            if let Effect::StartAnimation(request) = effect {
                self.animations.animate(
                    request.window,
                    request.from,
                    request.to,
                    self.clock,
                    &config,
                );
            }
        }
    }

    fn map(&mut self, app: &str) -> WindowId {
        self.map_props(WindowProps::toplevel(app))
    }

    fn map_props(&mut self, props: WindowProps) -> WindowId {
        let id = WindowId::from_raw(NonZeroU64::new(self.next).unwrap());
        self.next += 1;
        self.send(Event::WindowMapped { id, props });
        id
    }

    fn dialog(&mut self, parent: WindowId, w: f64, h: f64) -> WindowId {
        let id = self.map_props(WindowProps::toplevel("dialog").with_parent(parent));
        self.send(Event::WindowSizeChanged {
            id,
            size: Size::new(w, h),
        });
        id
    }

    fn act(&mut self, action: Action) {
        self.send(Event::Action(action));
    }

    fn advance(&mut self, by: Duration) {
        self.clock += by;
    }

    fn scene(&self) -> Scene {
        self.state.scene(OUTPUT).unwrap()
    }

    fn plan_with(&self, planner: &mut Planner, appearance: &Appearance) -> Plan {
        self.plan_shell(planner, appearance, &[])
    }

    fn plan_shell(
        &self,
        planner: &mut Planner,
        appearance: &Appearance,
        shell: &[LayerItem],
    ) -> Plan {
        let unbuffered = self.unbuffered.clone();
        let buffered = move |w: WindowId| !unbuffered.contains(&w);
        planner.build(
            &self.scene(),
            shell,
            appearance,
            &Live {
                now: self.clock,
                animations: &self.animations,
                buffered: &buffered,
            },
        )
    }

    fn plan(&self, planner: &mut Planner) -> Plan {
        self.plan_with(planner, &appearance())
    }
}

fn term_rule(name: &ScratchpadName) -> Rule {
    Rule::new(
        RuleName::new("term").unwrap(),
        Matcher::app_id(Pattern::exact("term")),
        RuleEffects::default().with_scratchpad(name.clone()),
    )
    .example(RuleExample::matches(WindowProps::toplevel("term")))
}

fn color_name(color: Color) -> String {
    let a = appearance();
    let named = [
        (a.border.active, "active"),
        (a.border.inactive, "inactive"),
        (a.border.urgent, "urgent"),
        (a.scrim, "scrim"),
    ];
    named
        .iter()
        .find(|(c, _)| *c == color)
        .map_or_else(|| color.to_string(), |(_, name)| (*name).to_owned())
}

fn r(rect: Rect<Logical>) -> String {
    format!(
        "{},{} {}x{}",
        rect.origin.x, rect.origin.y, rect.size.width, rect.size.height
    )
}

fn render(plan: &Plan) -> String {
    let mut out = String::new();
    for layer in &plan.layers {
        let line = match layer {
            Layer::Solid {
                window,
                rect,
                color,
            } => format!("solid   #{window} {} {}", r(*rect), color_name(*color)),
            Layer::Border {
                window,
                frame,
                width,
                radius,
                color,
            } => format!(
                "border  #{window} {} w{width} r{radius} {}",
                r(*frame),
                color_name(*color)
            ),
            Layer::Surface {
                window,
                content,
                clip_radius,
            } => format!("surface #{window} {} r{clip_radius}", r(*content)),
            Layer::Scrim { rect, color } => format!("scrim   {} {}", r(*rect), color_name(*color)),
            Layer::Shell {
                surface,
                rect,
                level,
            } => format!("shell   {} {} {level:?}", surface.0, r(*rect)),
        };
        let _ = writeln!(out, "{line}");
    }
    let _ = writeln!(out, "animating: {}", plan.animating);
    out
}

fn borders(plan: &Plan) -> Vec<(WindowId, Rect<Logical>)> {
    plan.layers
        .iter()
        .filter_map(|layer| match layer {
            Layer::Border { window, frame, .. } => Some((*window, *frame)),
            _ => None,
        })
        .collect()
}

#[test]
fn scroll_track() {
    let mut desk = Desk::bordered();
    for app in ["a", "b", "c"] {
        desk.map(app);
    }
    desk.advance(Duration::from_secs(1));
    insta::assert_snapshot!(render(&desk.plan(&mut Planner::new())));
}

#[test]
fn stack() {
    let mut desk = Desk::bordered();
    for app in ["a", "b", "c"] {
        desk.map(app);
    }
    desk.act(Action::SetLayout(LayoutKind::Stack));
    desk.advance(Duration::from_secs(1));
    insta::assert_snapshot!(render(&desk.plan(&mut Planner::new())));
}

#[test]
fn grid() {
    let mut desk = Desk::bordered();
    for app in ["a", "b", "c", "d"] {
        desk.map(app);
    }
    desk.act(Action::SetLayout(LayoutKind::Grid));
    desk.advance(Duration::from_secs(1));
    insta::assert_snapshot!(render(&desk.plan(&mut Planner::new())));
}

#[test]
fn dialog_with_scrim() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.map("b");
    desk.act(Action::FocusPrev);
    let d = desk.dialog(a, 400.0, 300.0);
    desk.advance(Duration::from_secs(1));
    let plan = desk.plan(&mut Planner::new());
    let scrim = plan
        .layers
        .iter()
        .position(|l| matches!(l, Layer::Scrim { .. }))
        .unwrap();
    assert!(plan.layers[..scrim].iter().all(|l| l.window() != Some(d)));
    assert!(
        plan.layers[scrim + 1..]
            .iter()
            .all(|l| l.window() == Some(d))
    );
    insta::assert_snapshot!(render(&plan));
}

#[test]
fn scrim_goes_under_the_lowest_dialog_only() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    let first = desk.dialog(a, 400.0, 300.0);
    let second = desk.dialog(first, 200.0, 100.0);
    desk.advance(Duration::from_secs(1));
    let plan = desk.plan(&mut Planner::new());
    let windows: Vec<Option<WindowId>> = plan.layers.iter().map(Layer::window).collect();
    assert_eq!(
        windows,
        [
            Some(a),
            Some(a),
            None,
            Some(first),
            Some(first),
            Some(second),
            Some(second)
        ]
    );
}

#[test]
fn transparent_scrim_is_not_drawn() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.dialog(a, 400.0, 300.0);
    let appearance = Appearance {
        scrim: Color::rgba(0, 0, 0, 0),
        ..appearance()
    };
    let plan = desk.plan_with(&mut Planner::new(), &appearance);
    assert!(plan.layers.iter().all(|l| l.window().is_some()));
}

#[test]
fn open_scratchpad() {
    let name = ScratchpadName::new("term").unwrap();
    let rule = term_rule(&name);
    let mut desk = Desk::new(
        &WmConfig {
            border_width: 2.0,
            scratchpads: vec![ScratchpadDef {
                name: name.clone(),
                command: locus_core::Command::new(["foot"]).unwrap(),
                output: None,
                icon: None,
                label: None,
            }],
            ..WmConfig::default()
        },
        RuleSet::compile(vec![rule]).unwrap(),
    );
    desk.map("a");
    desk.act(Action::ToggleScratchpad(name));
    desk.map("term");
    desk.advance(Duration::from_secs(1));
    insta::assert_snapshot!(render(&desk.plan(&mut Planner::new())));
}

#[test]
fn shell_layers_stack_around_the_scene() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.dialog(a, 300.0, 200.0);
    desk.advance(Duration::from_secs(1));
    let item = |n, level| LayerItem {
        surface: ShellSurfaceId(n),
        rect: rect(0.0, 0.0, 1600.0, 28.0),
        level,
    };
    let shell = [
        item(1, ShellLevel::Overlay),
        item(2, ShellLevel::Top),
        item(3, ShellLevel::Background),
        item(4, ShellLevel::Bottom),
        item(5, ShellLevel::Top),
    ];
    let plan = desk.plan_shell(&mut Planner::new(), &appearance(), &shell);
    let order: Vec<Option<u64>> = plan
        .layers
        .iter()
        .map(|layer| match layer {
            Layer::Shell { surface, .. } => Some(surface.0),
            _ => None,
        })
        .collect();
    let first_scene = order.iter().position(Option::is_none).unwrap();
    let last_scene = order.iter().rposition(Option::is_none).unwrap();
    assert_eq!(order[..first_scene], [Some(3), Some(4)]);
    assert_eq!(order[last_scene + 1..], [Some(2), Some(5), Some(1)]);
    assert!(
        plan.layers[first_scene..=last_scene]
            .iter()
            .any(|layer| matches!(layer, Layer::Scrim { .. }))
    );
    assert_eq!(plan.windows.len(), 2);
}

#[test]
fn a_fullscreen_window_and_its_dialogs_go_between_top_and_overlay() {
    let mut desk = Desk::bordered();
    desk.map("a");
    let b = desk.map("b");
    desk.send(Event::WindowFullscreen { id: b, on: true });
    let d = desk.dialog(b, 300.0, 200.0);
    let item = |n, level| LayerItem {
        surface: ShellSurfaceId(n),
        rect: rect(0.0, 0.0, 1600.0, 28.0),
        level,
    };
    let shell = [
        item(1, ShellLevel::Overlay),
        item(2, ShellLevel::Top),
        item(3, ShellLevel::Bottom),
    ];
    let plan = desk.plan_shell(&mut Planner::new(), &appearance(), &shell);
    let at = |pred: &dyn Fn(&Layer) -> bool| plan.layers.iter().position(pred).unwrap();
    let shell_at = |n| at(&|l| matches!(l, Layer::Shell { surface, .. } if surface.0 == n));
    let black = at(&|l| matches!(l, Layer::Solid { window, .. } if *window == b));
    let surface = at(&|l| matches!(l, Layer::Surface { window, .. } if *window == b));
    let dialog = at(&|l| matches!(l, Layer::Surface { window, .. } if *window == d));
    assert!(shell_at(3) < shell_at(2));
    assert!(shell_at(2) < black && black < surface && surface < dialog);
    assert!(dialog < shell_at(1));
    assert_eq!(plan.windows, [b, d]);
    assert!(
        !plan
            .layers
            .iter()
            .any(|l| matches!(l, Layer::Border { window, .. } if *window == b)),
        "no border"
    );
    assert_eq!(
        plan.layers[black],
        Layer::Solid {
            window: b,
            rect: rect(0.0, 0.0, 1600.0, 1000.0),
            color: Color::rgb(0, 0, 0),
        }
    );
}

#[test]
fn a_lifted_fullscreen_window_is_drawn_over_the_scratchpad_below_overlay() {
    let name = ScratchpadName::new("term").unwrap();
    let shot = Rule::new(
        RuleName::new("shot").unwrap(),
        Matcher::app_id(Pattern::exact("shot")),
        RuleEffects::default().above_scratchpad(true),
    )
    .example(RuleExample::matches(WindowProps::toplevel("shot")));
    let mut desk = Desk::new(
        &WmConfig {
            scratchpads: vec![ScratchpadDef {
                name: name.clone(),
                command: locus_core::Command::new(["foot"]).unwrap(),
                output: None,
                icon: None,
                label: None,
            }],
            ..WmConfig::default()
        },
        RuleSet::compile(vec![term_rule(&name), shot]).unwrap(),
    );
    desk.act(Action::ToggleScratchpad(name));
    let term = desk.map("term");
    let shot = desk.map("shot");
    desk.send(Event::WindowFullscreen { id: shot, on: true });
    desk.advance(Duration::from_secs(1));
    let shell = [
        LayerItem {
            surface: ShellSurfaceId(1),
            rect: rect(0.0, 0.0, 1600.0, 28.0),
            level: ShellLevel::Overlay,
        },
        LayerItem {
            surface: ShellSurfaceId(2),
            rect: rect(0.0, 0.0, 1600.0, 28.0),
            level: ShellLevel::Top,
        },
    ];
    let plan = desk.plan_shell(&mut Planner::new(), &appearance(), &shell);
    let at = |pred: &dyn Fn(&Layer) -> bool| plan.layers.iter().position(pred).unwrap();
    let shell_at = |n| at(&|l| matches!(l, Layer::Shell { surface, .. } if surface.0 == n));
    let pad = at(&|l| matches!(l, Layer::Surface { window, .. } if *window == term));
    let surface = at(&|l| matches!(l, Layer::Surface { window, .. } if *window == shot));
    assert!(pad < shell_at(2) && shell_at(2) < surface);
    assert_eq!(surface + 1, shell_at(1));
    assert_eq!(plan.windows, [term, shot]);
}

#[test]
fn a_smaller_fullscreen_buffer_is_centred_on_black() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.send(Event::WindowFullscreen { id: a, on: true });
    desk.send(Event::WindowSizeChanged {
        id: a,
        size: Size::new(800.0, 600.0),
    });
    let plan = desk.plan(&mut Planner::new());
    assert_eq!(
        plan.layers,
        [
            Layer::Solid {
                window: a,
                rect: rect(0.0, 0.0, 1600.0, 1000.0),
                color: Color::rgb(0, 0, 0),
            },
            Layer::Surface {
                window: a,
                content: rect(400.0, 200.0, 800.0, 600.0),
                clip_radius: 0.0,
            },
        ]
    );
}

#[test]
fn a_fullscreen_window_without_a_buffer_is_black() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.unbuffered.push(a);
    desk.send(Event::WindowFullscreen { id: a, on: true });
    let plan = desk.plan(&mut Planner::new());
    assert_eq!(
        plan.layers,
        [Layer::Solid {
            window: a,
            rect: rect(0.0, 0.0, 1600.0, 1000.0),
            color: Color::rgb(0, 0, 0),
        }]
    );
}

#[test]
fn urgent_tile() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    let b = desk.map("b");
    desk.send(Event::Urgent(a));
    desk.advance(Duration::from_secs(1));
    let plan = desk.plan(&mut Planner::new());
    let colors: Vec<_> = plan
        .layers
        .iter()
        .filter_map(|layer| match layer {
            Layer::Border { window, color, .. } => Some((*window, color_name(*color))),
            _ => None,
        })
        .collect();
    assert_eq!(colors, [(a, "urgent".to_owned()), (b, "active".to_owned())]);
    insta::assert_snapshot!(render(&plan));
}

#[test]
fn unfocused_windows_get_the_inactive_colour() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    let b = desk.map("b");
    desk.act(Action::FocusPrev);
    desk.advance(Duration::from_secs(1));
    let plan = desk.plan(&mut Planner::new());
    let active = appearance().border.active;
    let inactive = appearance().border.inactive;
    assert!(plan.layers.contains(&Layer::Border {
        window: a,
        frame: desk.scene().item(a).unwrap().frame,
        width: 2.0,
        radius: 10.0,
        color: active,
    }));
    assert!(plan.layers.iter().any(|l| matches!(
        l,
        Layer::Border { window, color, .. } if *window == b && *color == inactive
    )));
}

#[test]
fn windows_without_a_buffer_are_solids_in_their_border_colour() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    desk.unbuffered.push(a);
    let plan = desk.plan(&mut Planner::new());
    let content = desk.scene().item(a).unwrap().content;
    assert_eq!(
        plan.layers[0],
        Layer::Solid {
            window: a,
            rect: content,
            color: appearance().border.active,
        }
    );
}

#[test]
fn radius_is_clamped_on_tiny_windows() {
    assert_eq!(clamp_radius(8.0, rect(0.0, 0.0, 10.0, 6.0)), 3.0);
    assert_eq!(clamp_radius(8.0, rect(0.0, 0.0, 100.0, 60.0)), 8.0);
    assert_eq!(clamp_radius(-1.0, rect(0.0, 0.0, 100.0, 60.0)), 0.0);
    assert_eq!(clamp_radius(f64::NAN, rect(0.0, 0.0, 100.0, 60.0)), 0.0);
    assert_eq!(clamp_radius(8.0, rect(0.0, 0.0, 0.0, 60.0)), 0.0);

    let mut desk = Desk::bordered();
    let a = desk.map("a");
    let d = desk.dialog(a, 6.0, 4.0);
    let plan = desk.plan(&mut Planner::new());
    assert!(plan.layers.iter().any(|l| matches!(
        l,
        Layer::Surface { window, clip_radius, .. } if *window == d && *clip_radius == 2.0
    )));
    assert!(plan.layers.iter().any(|l| matches!(
        l,
        Layer::Border { window, radius, .. } if *window == d && *radius == 4.0
    )));
}

#[test]
fn no_border_and_square_corners() {
    let mut desk = Desk::new(&WmConfig::default(), RuleSet::empty());
    let a = desk.map("a");
    let appearance = Appearance {
        border: locus_config::Border {
            width: 0.0,
            ..appearance().border
        },
        corner_radius: 0.0,
        ..appearance()
    };
    let plan = desk.plan_with(&mut Planner::new(), &appearance);
    assert_eq!(
        plan.layers,
        [Layer::Surface {
            window: a,
            content: rect(0.0, 0.0, 1600.0, 1000.0),
            clip_radius: 0.0,
        }]
    );
}

#[test]
fn focus_pan_is_drawn_halfway_and_settles_exactly() {
    let mut desk = Desk::new(
        &WmConfig {
            border_width: 2.0,
            animation: AnimationConfig {
                curve: locus_wm::anim::Easing::Linear,
                ..AnimationConfig::default()
            },
            ..WmConfig::default()
        },
        RuleSet::empty(),
    );
    let a = desk.map("a");
    let b = desk.map("b");
    desk.advance(Duration::from_secs(1));
    let mut planner = Planner::new();
    let plan = desk.plan(&mut planner);
    assert!(!plan.animating);
    assert_eq!(borders(&plan), [(b, rect(0.0, 0.0, 1600.0, 1000.0))]);

    desk.act(Action::FocusPrev);
    desk.advance(Duration::from_millis(75));
    let plan = desk.plan(&mut planner);
    assert!(plan.animating);
    assert_eq!(
        borders(&plan),
        [
            (b, rect(800.0, 0.0, 1600.0, 1000.0)),
            (a, rect(-800.0, 0.0, 1600.0, 1000.0)),
        ],
        "b left the scene and slides out as a ghost at its old place"
    );

    desk.advance(Duration::from_millis(75));
    let plan = desk.plan(&mut planner);
    assert!(!plan.animating);
    assert_eq!(borders(&plan), [(a, rect(0.0, 0.0, 1600.0, 1000.0))]);
}

#[test]
fn disabled_animations_settle_on_the_first_frame() {
    let mut desk = Desk::new(
        &WmConfig {
            animation: AnimationConfig {
                enabled: false,
                ..AnimationConfig::default()
            },
            ..WmConfig::default()
        },
        RuleSet::empty(),
    );
    let a = desk.map("a");
    desk.map("b");
    let mut planner = Planner::new();
    desk.plan(&mut planner);
    desk.act(Action::FocusPrev);
    let plan = desk.plan(&mut planner);
    assert!(!plan.animating);
    assert_eq!(plan.windows, [a]);
}

#[test]
fn hidden_scratchpad_slides_out_as_a_ghost_then_disappears() {
    let name = ScratchpadName::new("term").unwrap();
    let rule = term_rule(&name);
    let mut desk = Desk::new(
        &WmConfig {
            border_width: 2.0,
            scratchpads: vec![ScratchpadDef {
                name: name.clone(),
                command: locus_core::Command::new(["foot"]).unwrap(),
                output: None,
                icon: None,
                label: None,
            }],
            animation: AnimationConfig {
                curve: locus_wm::anim::Easing::Linear,
                ..AnimationConfig::default()
            },
            ..WmConfig::default()
        },
        RuleSet::compile(vec![rule]).unwrap(),
    );
    let a = desk.map("a");
    desk.act(Action::ToggleScratchpad(name.clone()));
    let term = desk.map("term");
    let mut planner = Planner::new();
    desk.advance(Duration::from_millis(75));
    let plan = desk.plan(&mut planner);
    assert_eq!(plan.windows, [a, term]);
    assert!(plan.animating, "sliding in");
    desk.advance(Duration::from_millis(75));
    assert!(!desk.plan(&mut planner).animating);

    desk.act(Action::ToggleScratchpad(name));
    assert!(desk.scene().item(term).is_none());
    desk.advance(Duration::from_millis(75));
    let plan = desk.plan(&mut planner);
    assert_eq!(plan.windows, [a, term], "the ghost keeps its place on top");
    assert!(plan.layers.contains(&Layer::Surface {
        window: term,
        content: rect(2.0, -498.0, 1596.0, 996.0),
        clip_radius: 8.0,
    }));
    assert!(plan.animating);

    desk.advance(Duration::from_millis(75));
    let plan = desk.plan(&mut planner);
    assert_eq!(plan.windows, [a]);
    assert!(!plan.animating);
}

#[test]
fn a_fresh_planner_draws_no_ghosts() {
    let mut desk = Desk::new(&WmConfig::default(), RuleSet::empty());
    desk.map("a");
    let b = desk.map("b");
    desk.act(Action::FocusPrev);
    desk.advance(Duration::from_millis(10));
    let plan = desk.plan(&mut Planner::new());
    assert!(!plan.windows.contains(&b), "b was never drawn here");
}

#[test]
fn overlapping_ghosts_keep_their_order() {
    let desk = Desk::new(&WmConfig::default(), RuleSet::empty());
    let [a, b, c] = [1, 2, 3].map(|n| WindowId::from_raw(NonZeroU64::new(n).unwrap()));
    let full = rect(0.0, 0.0, 1600.0, 1000.0);
    let scene = Scene {
        items: [a, b, c]
            .iter()
            .map(|&window| locus_wm::SceneItem {
                window,
                kind: SceneKind::Scratchpad,
                frame: full,
                content: full,
            })
            .collect(),
        ..desk.scene()
    };
    let now = desk.clock;
    let mut animations = AnimationSet::new();
    let mut planner = Planner::new();
    planner_build(&mut planner, &scene, &animations, now);
    for window in [a, b] {
        animations.animate(
            window,
            full,
            rect(0.0, -1000.0, 1600.0, 1000.0),
            now,
            &AnimationConfig::default(),
        );
    }
    let only_c = scene_without(&scene, &[a, b]);
    for (after, expected) in [(10, vec![a, b, c]), (20, vec![a, b, c]), (1000, vec![c])] {
        let plan = planner_build(
            &mut planner,
            &only_c,
            &animations,
            now + Duration::from_millis(after),
        );
        assert_eq!(plan.windows, expected, "after {after} ms");
    }
}

#[test]
fn a_reordered_scene_draws_each_window_once_and_keeps_ghosts_in_place() {
    let desk = Desk::new(&WmConfig::default(), RuleSet::empty());
    let [a, b, c] = [1, 2, 3].map(|n| WindowId::from_raw(NonZeroU64::new(n).unwrap()));
    let full = rect(0.0, 0.0, 1600.0, 1000.0);
    let item = |window| locus_wm::SceneItem {
        window,
        kind: SceneKind::Scratchpad,
        frame: full,
        content: full,
    };
    let scene = Scene {
        items: vec![item(a), item(b), item(c)],
        ..desk.scene()
    };
    let now = desk.clock;
    let mut animations = AnimationSet::new();
    let mut planner = Planner::new();
    planner_build(&mut planner, &scene, &animations, now);
    for window in [a, c] {
        animations.animate(
            window,
            rect(40.0, 0.0, 1600.0, 1000.0),
            full,
            now,
            &AnimationConfig::default(),
        );
    }
    animations.animate(
        b,
        full,
        rect(0.0, -500.0, 1600.0, 1000.0),
        now,
        &AnimationConfig::default(),
    );
    let reordered = Scene {
        items: vec![item(c), item(a)],
        ..scene.clone()
    };
    let later = now + Duration::from_millis(10);
    let plan = planner_build(&mut planner, &reordered, &animations, later);
    assert_eq!(plan.windows, [c, b, a]);
    let plan = planner_build(&mut planner, &scene, &animations, later);
    assert_eq!(plan.windows, [a, b, c]);
}

fn scene_without(scene: &Scene, gone: &[WindowId]) -> Scene {
    Scene {
        items: scene
            .items
            .iter()
            .filter(|item| !gone.contains(&item.window))
            .copied()
            .collect(),
        ..scene.clone()
    }
}

fn planner_build(
    planner: &mut Planner,
    scene: &Scene,
    animations: &AnimationSet<WindowId>,
    now: Instant,
) -> Plan {
    planner.build(
        scene,
        &[],
        &appearance(),
        &Live {
            now,
            animations,
            buffered: &|_| true,
        },
    )
}

#[test]
fn an_animation_heading_elsewhere_is_ignored() {
    let mut desk = Desk::bordered();
    let a = desk.map("a");
    let frame = desk.scene().item(a).unwrap().frame;
    desk.animations.clear();
    desk.animations.animate(
        a,
        rect(0.0, 0.0, 10.0, 10.0),
        rect(5.0, 5.0, 10.0, 10.0),
        desk.clock,
        &AnimationConfig::default(),
    );
    let plan = desk.plan(&mut Planner::new());
    assert_eq!(borders(&plan), [(a, frame)]);
    assert!(!plan.animating);
}

#[test]
fn workspace_switch_is_not_animated() {
    let mut desk = Desk::bordered();
    desk.map("a");
    desk.act(Action::FocusWorkspace(WorkspaceRef::Number(
        locus_core::WorkspaceNumber::new(2).unwrap(),
    )));
    let b = desk.map("b");
    desk.advance(Duration::from_secs(1));
    let plan = desk.plan(&mut Planner::new());
    assert_eq!(plan.windows, [b]);
}
