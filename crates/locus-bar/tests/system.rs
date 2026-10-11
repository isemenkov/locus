#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{bar, engine, model, name, system};
use locus_bar::OutputView;
use locus_bar::engine::{
    Button, Click, Engine, MprisAction, MprisCommand, TrayAction, TrayCommand, TrayMenuClick,
    VolumeCommand,
};
use locus_bar::model::{SystemState, SystemUpdate, View};
use locus_config::{BarConfig, WidgetConfig};
use locus_core::{Action, Command, OutputRef};

const WIDTH: f32 = 1920.0;

fn right(widgets: Vec<WidgetConfig>) -> BarConfig {
    BarConfig {
        left: Vec::new(),
        right: widgets,
        ..bar()
    }
}

/// The middle of the `index`th right widget.
fn middle(engine: &mut Engine, view: View<'_>, index: usize) -> f32 {
    let span = engine.place(view, WIDTH, 1.0).right[index].unwrap();
    span.x + span.width / 2.0
}

struct Fixture {
    edp: OutputView,
    dp: OutputView,
    system: SystemState,
}

impl Fixture {
    fn new() -> Self {
        let model = model();
        Self {
            edp: OutputView::new(&model, &name("eDP-1")),
            dp: OutputView::new(&model, &name("DP-1")),
            system: system(),
        }
    }

    fn edp(&self) -> View<'_> {
        View {
            output: &self.edp,
            system: &self.system,
        }
    }

    fn dp(&self) -> View<'_> {
        View {
            output: &self.dp,
            system: &self.system,
        }
    }
}

fn mpv(action: MprisAction) -> Click {
    Click::Mpris(MprisCommand {
        player: "org.mpris.MediaPlayer2.mpv".into(),
        action,
    })
}

#[test]
fn volume_mutes_on_click_and_steps_on_the_wheel() {
    let f = Fixture::new();
    let mut engine = engine(right(vec![WidgetConfig::Volume]));
    let x = middle(&mut engine, f.edp(), 0);
    assert_eq!(
        engine.click(f.edp(), WIDTH, x, Button::Left, 1.0),
        [Click::Volume(VolumeCommand::ToggleMute)]
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, x, 1, 1.0),
        [Click::Volume(VolumeCommand::Adjust {
            delta: -5,
            max: 100
        })]
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, x, -2, 1.0),
        [Click::Volume(VolumeCommand::Adjust {
            delta: 10,
            max: 100
        })]
    );
    assert_eq!(engine.click(f.edp(), WIDTH, x, Button::Middle, 1.0), []);
    assert_eq!(engine.click(f.edp(), WIDTH, x, Button::Right, 1.0), []);
}

#[test]
fn mpris_plays_and_skips() {
    let f = Fixture::new();
    let mut engine = engine(right(vec![WidgetConfig::Mpris]));
    let x = middle(&mut engine, f.edp(), 0);
    assert_eq!(
        engine.click(f.edp(), WIDTH, x, Button::Left, 1.0),
        [mpv(MprisAction::PlayPause)]
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, x, 1, 1.0),
        [mpv(MprisAction::Next)]
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, x, -2, 1.0),
        [mpv(MprisAction::Previous), mpv(MprisAction::Previous)]
    );
}

#[test]
fn tray_buttons_reach_the_item_under_the_pointer() {
    let f = Fixture::new();
    let config = right(vec![WidgetConfig::Tray]);
    let size = locus_bar::widgets::tray_icon_size(&common::handoff(config.clone()));
    let padding = config.style.padding;
    let config_height = i32::try_from(config.height).unwrap();
    let mut engine = engine(config);
    let span = engine.place(f.edp(), WIDTH, 1.0).right[0].unwrap();
    assert_eq!(
        span.width,
        padding + 3.0 * (size + padding),
        "passive item hidden"
    );
    let item_x = |i: f32| span.x + padding + i * (size + padding) + size / 2.0;
    #[expect(clippy::cast_possible_truncation, reason = "bar coordinates")]
    let below = |i: f32| TrayAction::ContextMenu {
        x: (item_x(i) - size / 2.0).round() as i32,
        y: config_height,
    };
    let tray = |item: &str, action| {
        vec![Click::Tray(TrayCommand {
            item: item.into(),
            action,
        })]
    };
    let mut click = |i, button| engine.click(f.edp(), WIDTH, item_x(i), button, 1.0);
    assert_eq!(
        click(0.0, Button::Left),
        tray("a/item", TrayAction::Activate)
    );
    assert_eq!(
        click(0.0, Button::Middle),
        tray("a/item", TrayAction::SecondaryActivate)
    );
    assert_eq!(
        click(0.0, Button::Right),
        tray("a/item", below(0.0)),
        "no dbusmenu: the item opens its own menu under itself"
    );
    assert_eq!(
        click(1.0, Button::Left),
        tray("b/item", below(1.0)),
        "ItemIsMenu"
    );
    assert_eq!(
        click(2.0, Button::Left),
        tray("c/item", TrayAction::Activate)
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, item_x(2.0), -1, 1.0),
        tray("c/item", TrayAction::Scroll(-1))
    );
    let mut system = f.system.clone();
    system.tray[0].menu = Some("/MenuBar".into());
    let view = View {
        output: &f.edp,
        system: &system,
    };
    assert_eq!(
        engine.click(view, WIDTH, item_x(0.0), Button::Right, 1.0),
        [Click::TrayMenu(TrayMenuClick {
            item: "a/item".into(),
            x: item_x(0.0) - size / 2.0,
            width: size,
        })],
        "a dbusmenu opens on the bar"
    );
}

#[test]
fn clock_toggles_only_with_an_alternate_format() {
    let f = Fixture::new();
    let mut engine_plain = engine(right(vec![WidgetConfig::Clock]));
    let x = middle(&mut engine_plain, f.edp(), 0);
    assert_eq!(engine_plain.click(f.edp(), WIDTH, x, Button::Left, 1.0), []);

    let mut config = right(vec![WidgetConfig::Clock, WidgetConfig::Clock]);
    config.widgets.clock.alt_format = Some("%Y-%m-%d".into());
    let mut engine = engine(config);
    let first = middle(&mut engine, f.edp(), 0);
    let second = middle(&mut engine, f.edp(), 1);
    assert_eq!(
        engine.click(f.edp(), WIDTH, first, Button::Left, 1.0),
        [Click::ToggleClock(0)]
    );
    assert_eq!(
        engine.click(f.edp(), WIDTH, second, Button::Left, 1.0),
        [Click::ToggleClock(1)]
    );
}

#[test]
fn a_configured_command_replaces_the_button_and_focuses_the_output() {
    let f = Fixture::new();
    let mut config = right(vec![WidgetConfig::Volume]);
    let pavucontrol = Command::new(["pavucontrol"]).unwrap();
    config.widgets.volume.commands.right = Some(pavucontrol.clone());
    let mut engine = engine(config);
    let x = middle(&mut engine, f.dp(), 0);
    let spawn = Click::Wm(Action::Spawn(pavucontrol));
    assert_eq!(
        engine.click(f.dp(), WIDTH, x, Button::Right, 1.0),
        [
            Click::Wm(Action::FocusOutput(OutputRef::Name(name("DP-1")))),
            spawn.clone()
        ]
    );
    assert_eq!(engine.click(f.edp(), WIDTH, x, Button::Right, 1.0), [spawn]);
    assert_eq!(
        engine.click(f.dp(), WIDTH, x, Button::Left, 1.0),
        [Click::Volume(VolumeCommand::ToggleMute)],
        "no FocusOutput before a click the compositor does not run"
    );
}

#[test]
fn scripts_and_ipc_text_click_only_through_commands() {
    let f = Fixture::new();
    let touch = Command::new(["touch", "x"]).unwrap();
    let up = Command::new(["up"]).unwrap();
    let mut script = WidgetConfig::script(Command::new(["date"]).unwrap(), None);
    if let WidgetConfig::CustomScript { commands, .. } = &mut script {
        commands.left = Some(touch.clone());
        commands.scroll_up = Some(up.clone());
    }
    let mut engine = engine(right(vec![script, WidgetConfig::ipc_text("mode")]));
    let script_x = middle(&mut engine, f.edp(), 0);
    let text_x = middle(&mut engine, f.edp(), 1);
    assert_eq!(
        engine.click(f.edp(), WIDTH, script_x, Button::Left, 1.0),
        [Click::Wm(Action::Spawn(touch))]
    );
    assert_eq!(
        engine.click(f.edp(), WIDTH, script_x, Button::Right, 1.0),
        []
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, script_x, -2, 1.0),
        [
            Click::Wm(Action::Spawn(up.clone())),
            Click::Wm(Action::Spawn(up))
        ]
    );
    assert_eq!(engine.scroll(f.edp(), WIDTH, script_x, 1, 1.0), []);
    assert_eq!(engine.click(f.edp(), WIDTH, text_x, Button::Left, 1.0), []);
}

#[test]
fn navigator_widgets_ignore_middle_and_right() {
    let f = Fixture::new();
    let mut engine = engine(bar());
    for x in (0..1920u16).step_by(3) {
        let x = f32::from(x) + 0.5;
        assert_eq!(engine.click(f.edp(), WIDTH, x, Button::Middle, 1.0), []);
        assert_eq!(engine.click(f.edp(), WIDTH, x, Button::Right, 1.0), []);
    }
}

#[test]
fn hidden_widgets_take_no_room() {
    let mut f = Fixture::new();
    let config = right(vec![
        WidgetConfig::Battery,
        WidgetConfig::Volume,
        WidgetConfig::Network,
        WidgetConfig::Mpris,
        WidgetConfig::Tray,
        WidgetConfig::script(Command::new(["x"]).unwrap(), None),
        WidgetConfig::ipc_text("unset"),
    ]);
    let mut engine = engine(config);
    let shown = engine.place(f.edp(), WIDTH, 1.0);
    assert!(shown.right[..6].iter().all(Option::is_some));
    assert!(shown.right[6].is_none(), "unset ipc_text");
    f.system = SystemState::default();
    let hidden = engine.place(f.edp(), WIDTH, 1.0);
    assert!(hidden.right.iter().all(Option::is_none), "{hidden:?}");
}

#[test]
fn apply_counts_real_changes_only() {
    let mut state = SystemState::default();
    let update = SystemUpdate::Script {
        index: 0,
        text: Some("a".into()),
    };
    assert!(state.apply(update.clone()));
    assert_eq!(state.generation, 1);
    assert!(!state.apply(update));
    assert_eq!(state.generation, 1);
    assert!(!state.apply(SystemUpdate::Script {
        index: 1,
        text: None
    }));
    assert!(state.apply(SystemUpdate::Text {
        name: "mode".into(),
        text: Some("x".into())
    }));
    assert!(!state.apply(SystemUpdate::Texts(
        [("mode".to_owned(), "x".to_owned())].into()
    )));
    assert!(state.apply(SystemUpdate::Texts(std::collections::BTreeMap::default())));
    assert!(state.apply(SystemUpdate::Clock(common::now())));
    assert!(!state.apply(SystemUpdate::Clock(common::now())));
    assert!(state.apply(SystemUpdate::ToggleClock(0)));
    assert!(state.clock_alt.contains(&0));
    assert!(state.apply(SystemUpdate::ToggleClock(0)));
    assert!(state.clock_alt.is_empty());
    assert!(!state.apply(SystemUpdate::Volume(None)));
    assert_eq!(state.generation, 6);
}
