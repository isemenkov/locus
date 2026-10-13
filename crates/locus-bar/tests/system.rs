#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

mod common;

use common::{bar, engine, handoff, model, name, system, text};
use locus_bar::OutputView;
use locus_bar::engine::{
    Button, Click, Engine, MprisAction, MprisCommand, TrayAction, TrayCommand, TrayMenuClick,
    VolumeCommand,
};
use locus_bar::model::{BluetoothState, SystemState, SystemUpdate, View, VolumeState};
use locus_bar::widgets::{
    Bluetooth, Clock, Cpu, Cx, Label, Memory, Microphone, NetSpeedWidget, Sources, Temperature,
};
use locus_config::{
    BarConfig, BarHandoff, BluetoothOptions, ClockOptions, Color, CpuOptions, MemoryOptions,
    NetSpeedOptions, TemperatureOptions, VolumeOptions, WidgetConfig,
};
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
    let mut engine = engine(right(vec![WidgetConfig::Volume(
        locus_config::VolumeOptions::default(),
    )]));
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
    let mut engine = engine(right(vec![WidgetConfig::Mpris(
        locus_config::MprisOptions::default(),
    )]));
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
    let config = right(vec![WidgetConfig::Tray(
        locus_config::TrayOptions::default(),
    )]);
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
fn microphone_mutes_on_click_and_steps_on_the_wheel() {
    let mut f = Fixture::new();
    let mut config = right(vec![
        WidgetConfig::Volume(locus_config::VolumeOptions::default()),
        WidgetConfig::Microphone(VolumeOptions::microphone()),
    ]);
    widget!(config, Microphone).step = 2;
    widget!(config, Microphone).max = 150;
    let mut engine = engine(config);
    let x = middle(&mut engine, f.edp(), 1);
    assert_eq!(
        engine.click(f.edp(), WIDTH, x, Button::Left, 1.0),
        [Click::Microphone(VolumeCommand::ToggleMute)]
    );
    assert_eq!(
        engine.scroll(f.edp(), WIDTH, x, -3, 1.0),
        [Click::Microphone(VolumeCommand::Adjust {
            delta: 6,
            max: 150
        })]
    );
    f.system.microphone = None;
    assert!(engine.place(f.edp(), WIDTH, 1.0).right[1].is_none());
}

/// The text and colour `widget` shows in `system` under `config`.
fn label(widget: &impl Label, config: BarConfig, system: &SystemState) -> Option<(String, Color)> {
    let handoff: BarHandoff = handoff(config);
    let mut text = text();
    let cx = Cx {
        text: &mut text,
        handoff: &handoff,
        height: 28.0,
        scale: 1.0,
    };
    let output = OutputView::default();
    let view = View {
        output: &output,
        system,
    };
    widget.label(view, &cx)
}

fn shows(widget: &impl Label, config: BarConfig, system: &SystemState) -> Option<String> {
    label(widget, config, system).map(|(text, _)| text)
}

#[test]
fn native_widgets_fill_their_placeholders() {
    let system = system();
    let config = bar();
    let net_speed = NetSpeedWidget {
        index: 0,
        options: NetSpeedOptions {
            format: "{down} | {up}".into(),
            ..NetSpeedOptions::default()
        },
    };
    assert_eq!(
        shows(&net_speed, config.clone(), &system).as_deref(),
        Some("1.50 MB/s | 2.00 kB/s")
    );
    let temperature = Temperature {
        index: 0,
        options: TemperatureOptions {
            format: "{icon} {temp} [{temps}]".into(),
            ..TemperatureOptions::default()
        },
    };
    assert_eq!(
        shows(&temperature, config.clone(), &system).as_deref(),
        Some("TEMP 52°C [52°C / 41°C]")
    );
    let cpu = Cpu {
        index: 0,
        options: CpuOptions {
            format: "{icon} {usage}%".into(),
            ..CpuOptions::default()
        },
    };
    assert_eq!(
        shows(&cpu, config.clone(), &system).as_deref(),
        Some("CPU 12.3%")
    );
    let memory = Memory {
        index: 0,
        options: MemoryOptions {
            format: "{used}% {swap}% {used_gib}/{total_gib}".into(),
            ..MemoryOptions::default()
        },
    };
    assert_eq!(
        shows(&memory, config.clone(), &system).as_deref(),
        Some("37.5% 25.0% 6.0/16.0")
    );
    let bluetooth = Bluetooth {
        options: BluetoothOptions {
            format: "{icon} {count}: {devices}".into(),
            ..BluetoothOptions::default()
        },
    };
    assert_eq!(
        shows(&bluetooth, config.clone(), &system).as_deref(),
        Some("BT 2: Buds, Keyboard")
    );
    let microphone = Microphone {
        options: VolumeOptions {
            format: "{icon} {percent}%".into(),
            ..VolumeOptions::microphone()
        },
    };
    assert_eq!(
        shows(&microphone, config.clone(), &system).as_deref(),
        Some("MIC 65%")
    );
    let date = |format: &str| Clock {
        index: 1,
        options: ClockOptions {
            format: format.into(),
            ..ClockOptions::date()
        },
    };
    assert_eq!(
        shows(&date("%d.%m.%Y"), config.clone(), &system).as_deref(),
        Some("09.10.2026")
    );
    assert_eq!(
        shows(&date("%a, %d %b %y"), config.clone(), &system).as_deref(),
        Some("Fri, 09 Oct 26")
    );
    let clock = Clock {
        index: 0,
        options: ClockOptions::default(),
    };
    assert_eq!(
        shows(&clock, config, &system).as_deref(),
        Some("Fri 09 Oct  14:05")
    );
}

#[test]
fn instances_of_a_kind_show_their_own_state() {
    let mut system = system();
    system.temperature.insert(1, vec![70.0]);
    system.cpu.insert(1, 99.0);
    let temperature = |index| Temperature {
        index,
        options: TemperatureOptions {
            format: "{temp}".into(),
            ..TemperatureOptions::default()
        },
    };
    assert_eq!(
        shows(&temperature(0), bar(), &system).as_deref(),
        Some("52°C")
    );
    assert_eq!(
        shows(&temperature(1), bar(), &system).as_deref(),
        Some("70°C")
    );
    let cpu = |index, format: &str| Cpu {
        index,
        options: CpuOptions {
            format: format.into(),
            ..CpuOptions::default()
        },
    };
    assert_eq!(
        shows(&cpu(0, "{usage}"), bar(), &system).as_deref(),
        Some("12.3")
    );
    assert_eq!(
        shows(&cpu(1, "load {usage}"), bar(), &system).as_deref(),
        Some("load 99.0")
    );
    assert_eq!(shows(&cpu(2, "{usage}"), bar(), &system), None);
}

#[test]
fn native_widgets_hide_without_state() {
    let empty = SystemState::default();
    let net_speed = NetSpeedWidget {
        index: 0,
        options: NetSpeedOptions::default(),
    };
    let temperature = Temperature {
        index: 0,
        options: TemperatureOptions::default(),
    };
    let cpu = Cpu {
        index: 0,
        options: CpuOptions::default(),
    };
    let memory = Memory {
        index: 0,
        options: MemoryOptions::default(),
    };
    let bluetooth = Bluetooth {
        options: BluetoothOptions::default(),
    };
    let microphone = Microphone {
        options: VolumeOptions::microphone(),
    };
    let date = Clock {
        index: 0,
        options: ClockOptions::date(),
    };
    assert_eq!(shows(&net_speed, bar(), &empty), None);
    assert_eq!(shows(&temperature, bar(), &empty), None);
    assert_eq!(shows(&cpu, bar(), &empty), None);
    assert_eq!(shows(&memory, bar(), &empty), None);
    assert_eq!(shows(&bluetooth, bar(), &empty), None);
    assert_eq!(shows(&microphone, bar(), &empty), None);
    assert_eq!(shows(&date, bar(), &empty), None);
    let mut temps = system();
    temps.temperature.insert(0, Vec::new());
    assert_eq!(shows(&temperature, bar(), &temps), None);
}

#[test]
fn bluetooth_formats_follow_power_and_devices() {
    let config = bar();
    let bluetooth = Bluetooth {
        options: BluetoothOptions {
            format_none: "{icon} none".into(),
            format_off: "off".into(),
            icons: vec!["0".into(), "1".into(), "2+".into()],
            ..BluetoothOptions::default()
        },
    };
    let with = |powered, devices: &[&str]| {
        let mut system = system();
        system.bluetooth = Some(BluetoothState {
            powered,
            devices: devices.iter().map(|&d| d.to_owned()).collect(),
        });
        system
    };
    let at = |system: &SystemState| shows(&bluetooth, config.clone(), system);
    assert_eq!(at(&with(false, &[])).as_deref(), Some("off"));
    assert_eq!(at(&with(true, &[])).as_deref(), Some("0 none"));
    assert_eq!(at(&with(true, &["A"])).as_deref(), Some("1 A"));
    assert_eq!(
        at(&with(true, &["A", "B", "C"])).as_deref(),
        Some("2+ A, B, C")
    );
    let (_, off) = label(&bluetooth, config.clone(), &with(false, &[])).unwrap();
    assert_eq!(off, config.style.dim);
}

#[test]
fn temperature_and_microphone_colours() {
    let config = bar();
    let handoff = handoff(config.clone());
    let accent = handoff.bar.style.accent(&handoff.appearance);
    let urgent = handoff.bar.style.urgent(&handoff.appearance);
    let colour = |temps: Vec<f64>| {
        let mut system = system();
        system.temperature.insert(0, temps);
        let temperature = Temperature {
            index: 0,
            options: TemperatureOptions::default(),
        };
        label(&temperature, config.clone(), &system).unwrap().1
    };
    assert_eq!(colour(vec![40.0]), config.style.foreground);
    assert_eq!(colour(vec![40.0, 80.0]), accent);
    assert_eq!(colour(vec![95.0]), urgent);

    let mut system = system();
    system.microphone = Some(VolumeState {
        percent: 30,
        muted: true,
    });
    assert_eq!(
        label(
            &Microphone {
                options: VolumeOptions::microphone()
            },
            config.clone(),
            &system
        ),
        Some(("MIC OFF".to_owned(), config.style.dim))
    );
}

#[test]
fn toggle_indexes_count_every_clock() {
    let f = Fixture::new();
    let mut config = right(vec![
        WidgetConfig::Clock(locus_config::ClockOptions::default()),
        WidgetConfig::Clock(locus_config::ClockOptions::date()),
    ]);
    widget!(config, Clock, 1).alt_format = Some("%Y".into());
    let mut engine = engine(config);
    let clock = middle(&mut engine, f.edp(), 0);
    let date = middle(&mut engine, f.edp(), 1);
    assert_eq!(engine.click(f.edp(), WIDTH, clock, Button::Left, 1.0), []);
    assert_eq!(
        engine.click(f.edp(), WIDTH, date, Button::Left, 1.0),
        [Click::ToggleClock(1)]
    );
}

#[test]
fn clock_toggles_only_with_an_alternate_format() {
    let f = Fixture::new();
    let mut engine_plain = engine(right(vec![WidgetConfig::Clock(
        locus_config::ClockOptions::default(),
    )]));
    let x = middle(&mut engine_plain, f.edp(), 0);
    assert_eq!(engine_plain.click(f.edp(), WIDTH, x, Button::Left, 1.0), []);

    let mut config = right(vec![
        WidgetConfig::Clock(locus_config::ClockOptions::default()),
        WidgetConfig::Clock(locus_config::ClockOptions::default()),
    ]);
    widget!(config, Clock).alt_format = Some("%Y-%m-%d".into());
    widget!(config, Clock, 1).alt_format = Some("%Y".into());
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
    let mut config = right(vec![WidgetConfig::Volume(
        locus_config::VolumeOptions::default(),
    )]);
    let pavucontrol = Command::new(["pavucontrol"]).unwrap();
    widget!(config, Volume).commands.right = Some(pavucontrol.clone());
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
        WidgetConfig::Battery(locus_config::BatteryOptions::default()),
        WidgetConfig::Volume(locus_config::VolumeOptions::default()),
        WidgetConfig::Network(locus_config::NetworkOptions::default()),
        WidgetConfig::Mpris(locus_config::MprisOptions::default()),
        WidgetConfig::Tray(locus_config::TrayOptions::default()),
        WidgetConfig::Microphone(VolumeOptions::microphone()),
        WidgetConfig::NetSpeed(locus_config::NetSpeedOptions::default()),
        WidgetConfig::Bluetooth(locus_config::BluetoothOptions::default()),
        WidgetConfig::Temperature(locus_config::TemperatureOptions::default()),
        WidgetConfig::Cpu(locus_config::CpuOptions::default()),
        WidgetConfig::Memory(locus_config::MemoryOptions::default()),
        WidgetConfig::Clock(locus_config::ClockOptions::date()),
        WidgetConfig::script(Command::new(["x"]).unwrap(), None),
        WidgetConfig::ipc_text("unset"),
    ]);
    let mut engine = engine(config);
    let shown = engine.place(f.edp(), WIDTH, 1.0);
    assert!(shown.right[..13].iter().all(Option::is_some), "{shown:?}");
    assert!(shown.right[13].is_none(), "unset ipc_text");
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
    assert!(state.apply(SystemUpdate::Clock(0, common::now())));
    assert!(!state.apply(SystemUpdate::Clock(0, common::now())));
    assert!(state.apply(SystemUpdate::ToggleClock(0)));
    assert!(state.clock_alt.contains(&0));
    assert!(state.apply(SystemUpdate::ToggleClock(0)));
    assert!(state.clock_alt.is_empty());
    assert!(!state.apply(SystemUpdate::Volume(None)));
    assert!(state.apply(SystemUpdate::Cpu(0, Some(5.0))));
    assert!(!state.apply(SystemUpdate::Cpu(0, Some(5.0))));
    assert!(state.apply(SystemUpdate::Clock(1, common::now())));
    assert!(!state.apply(SystemUpdate::Microphone(None)));
    assert!(state.apply(SystemUpdate::Temperature(0, Some(vec![50.0]))));
    assert!(state.apply(SystemUpdate::Cpu(1, Some(5.0))));
    assert!(state.apply(SystemUpdate::Cpu(0, None)));
    assert!(!state.apply(SystemUpdate::Cpu(0, None)));
    assert_eq!(state.cpu.len(), 1);
    assert_eq!(state.generation, 11);
}

#[test]
fn sources_index_instances_like_the_widgets() {
    let cpu = |interval_ms| {
        WidgetConfig::Cpu(CpuOptions {
            interval_ms,
            ..CpuOptions::default()
        })
    };
    let config = BarConfig {
        left: vec![cpu(500), WidgetConfig::Clock(ClockOptions::date())],
        center: vec![WidgetConfig::Volume(VolumeOptions::default())],
        right: vec![
            cpu(3000),
            WidgetConfig::Clock(ClockOptions::default()),
            WidgetConfig::Tray(locus_config::TrayOptions::default()),
        ],
        ..bar()
    };
    let sources = Sources::of(&handoff(config));
    let intervals: Vec<u32> = sources.cpus.iter().map(|c| c.interval_ms).collect();
    assert_eq!(intervals, [500, 3000]);
    assert_eq!(
        sources.clocks,
        [ClockOptions::date(), ClockOptions::default()]
    );
    assert!(sources.volume && !sources.microphone);
    assert!(sources.tray.is_some() && sources.mpris.is_none());
}
