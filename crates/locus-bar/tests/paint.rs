#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{bar, disc, engine, handoff, model, name, system, text, tray_item};
use locus_bar::OutputView;
use locus_bar::engine::Engine;
use locus_bar::model::{
    BatteryState, BatteryStatus, NetworkKind, NetworkState, PlaybackStatus, SystemState,
    TrayStatus, View, VolumeState,
};
use locus_config::{
    BarConfig, ClickCommands, Color, Decoration, PowerlineDirection, WidgetConfig, WidgetStyle,
};
use locus_core::{Command, ScratchpadStatus};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

const WIDTH: u32 = 640;

fn png(engine: &mut Engine, view: &OutputView, scale: u32) -> Vec<u8> {
    engine
        .paint(view, WIDTH, scale)
        .unwrap()
        .encode_png()
        .unwrap()
}

fn edp() -> OutputView {
    OutputView::new(&model(), &name("eDP-1"))
}

fn only(widget: WidgetConfig) -> BarConfig {
    BarConfig {
        left: vec![widget],
        ..bar()
    }
}

#[test]
fn background_only() {
    let mut engine = engine(bar());
    insta::assert_binary_snapshot!(".png", png(&mut engine, &OutputView::default(), 1));
}

#[test]
fn workspaces() {
    let mut engine = engine(only(WidgetConfig::Workspaces));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn workspaces_at_scale_2() {
    let mut engine = engine(only(WidgetConfig::Workspaces));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 2));
}

#[test]
fn workspaces_without_empty_ones_or_minimap() {
    let mut config = only(WidgetConfig::Workspaces);
    config.widgets.workspaces.show_empty = false;
    config.widgets.workspaces.minimap = false;
    let mut engine = engine(config);
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn scratchpad_zone_in_every_status() {
    let mut view = edp();
    view.workspaces.truncate(1);
    view.track = None;
    let template = view.scratchpads[0].clone();
    view.scratchpads = [
        ScratchpadStatus::Closed,
        ScratchpadStatus::Pending,
        ScratchpadStatus::Open,
        ScratchpadStatus::Urgent,
    ]
    .into_iter()
    .map(|status| locus_bar::model::PadView {
        status,
        ..template.clone()
    })
    .collect();
    let mut engine = engine(only(WidgetConfig::Workspaces));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &view, 1));
}

#[test]
fn layout_and_title() {
    let config = BarConfig {
        left: vec![WidgetConfig::Layout, WidgetConfig::Title],
        ..bar()
    };
    let mut engine = engine(config);
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn long_title_is_cut_to_fit() {
    let mut view = edp();
    view.title = Some("a very long window title that cannot possibly fit in the room the bar leaves, so it ends early".into());
    let config = BarConfig {
        left: vec![WidgetConfig::Workspaces, WidgetConfig::Title],
        right: vec![WidgetConfig::Layout],
        ..bar()
    };
    let mut engine = engine(config);
    insta::assert_binary_snapshot!(".png", png(&mut engine, &view, 1));
}

fn decorated(decoration: Decoration) -> Vec<u8> {
    let style = WidgetStyle {
        decoration: Some(decoration),
        background: Some(Color::rgb(0x41, 0x48, 0x68)),
        ..WidgetStyle::default()
    };
    let mut config = BarConfig {
        left: vec![WidgetConfig::Workspaces, WidgetConfig::Layout],
        ..bar()
    };
    config.widgets.workspaces.style = style.clone();
    config.widgets.layout.style = style;
    let mut engine = engine(config);
    png(&mut engine, &edp(), 1)
}

#[test]
fn decoration_none_with_background() {
    insta::assert_binary_snapshot!(".png", decorated(Decoration::None));
}

#[test]
fn decoration_pill() {
    insta::assert_binary_snapshot!(".png", decorated(Decoration::Pill { radius: 8.0 }));
}

#[test]
fn decoration_box() {
    insta::assert_binary_snapshot!(".png", decorated(Decoration::Box { radius: 4.0 }));
}

#[test]
fn decoration_powerline_right() {
    insta::assert_binary_snapshot!(
        ".png",
        decorated(Decoration::Powerline {
            direction: PowerlineDirection::Right
        })
    );
}

#[test]
fn decoration_powerline_left() {
    insta::assert_binary_snapshot!(
        ".png",
        decorated(Decoration::Powerline {
            direction: PowerlineDirection::Left
        })
    );
}

fn segment(direction: PowerlineDirection, rgb: u8) -> WidgetStyle {
    WidgetStyle {
        decoration: Some(Decoration::Powerline { direction }),
        background: Some(Color::rgb(rgb, 0x48, 0x68)),
        ..WidgetStyle::default()
    }
}

fn chain(
    config: BarConfig,
    [workspaces, layout, title]: [PowerlineDirection; 3],
    spacing: f32,
) -> Vec<u8> {
    let mut config = config;
    config.style.spacing = spacing;
    config.widgets.workspaces.style = segment(workspaces, 0x41);
    config.widgets.layout.style = segment(layout, 0x81);
    config.widgets.title.style = segment(title, 0xc1);
    let mut engine = engine(config);
    png(&mut engine, &edp(), 1)
}

fn left_group() -> BarConfig {
    BarConfig {
        left: vec![
            WidgetConfig::Workspaces,
            WidgetConfig::Layout,
            WidgetConfig::Title,
        ],
        ..bar()
    }
}

const RIGHT: PowerlineDirection = PowerlineDirection::Right;
const LEFT: PowerlineDirection = PowerlineDirection::Left;

#[test]
fn powerline_chain_left_group() {
    insta::assert_binary_snapshot!(".png", chain(left_group(), [RIGHT; 3], 0.0));
}

#[test]
fn powerline_chain_right_group() {
    let config = BarConfig {
        left: Vec::new(),
        right: vec![WidgetConfig::Workspaces, WidgetConfig::Layout],
        ..bar()
    };
    insta::assert_binary_snapshot!(".png", chain(config, [LEFT; 3], 0.0));
}

#[test]
fn powerline_facing_and_back_to_back() {
    insta::assert_binary_snapshot!(".png", chain(left_group(), [RIGHT, LEFT, RIGHT], 0.0));
}

#[test]
fn powerline_chain_with_spacing() {
    insta::assert_binary_snapshot!(".png", chain(left_group(), [RIGHT; 3], 4.0));
}

#[test]
fn powerline_skips_hidden_neighbours() {
    let mut config = BarConfig {
        left: vec![
            WidgetConfig::Workspaces,
            WidgetConfig::IpcText {
                name: "unset".into(),
                style: segment(RIGHT, 0xc1),
                commands: ClickCommands::default(),
            },
            WidgetConfig::Layout,
        ],
        ..bar()
    };
    config.style.spacing = 0.0;
    config.widgets.workspaces.style = segment(RIGHT, 0x41);
    config.widgets.layout.style = segment(RIGHT, 0x81);
    let mut engine = engine(config);
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn painting_is_deterministic() {
    let mut engine = engine(bar());
    let view = edp();
    assert_eq!(png(&mut engine, &view, 1), png(&mut engine, &view, 1));
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_missing_family_falls_back_and_is_reported_once() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let mut config = bar();
        config.font = vec!["No Such Font".into(), "JetBrains Mono".into()];
        let mut engine = Engine::new(handoff(config), text()).unwrap();
        let view = edp();
        assert!(engine.paint(&view, WIDTH, 1).is_some());
        assert!(engine.paint(&view, WIDTH, 2).is_some());
    });
    let out = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert_eq!(out.matches("No Such Font").count(), 1, "{out}");

    let mut config = bar();
    config.font = vec!["No Such Font".into()];
    let err = Engine::new(handoff(config), text()).unwrap_err();
    assert_eq!(err.code(), "font");
}

/// One bar per state of `system`, stacked top to bottom.
fn rows(config: BarConfig, states: &[SystemState], scale: u32) -> Vec<u8> {
    let mut engine = engine(config);
    let view = OutputView::default();
    let bars: Vec<Pixmap> = states
        .iter()
        .map(|system| {
            let view = View {
                output: &view,
                system,
            };
            engine.paint(view, WIDTH, scale).unwrap()
        })
        .collect();
    let height = bars[0].height();
    let count = u32::try_from(bars.len()).unwrap();
    let mut out = Pixmap::new(bars[0].width(), height * count).unwrap();
    for (i, bar) in bars.iter().enumerate() {
        let y = i32::try_from(u32::try_from(i).unwrap() * height).unwrap();
        out.draw_pixmap(
            0,
            y,
            bar.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    out.encode_png().unwrap()
}

fn with(change: impl FnOnce(&mut SystemState)) -> SystemState {
    let mut state = system();
    change(&mut state);
    state
}

fn alone(widget: WidgetConfig) -> BarConfig {
    BarConfig {
        left: Vec::new(),
        center: vec![widget],
        ..bar()
    }
}

#[test]
fn clock_formats() {
    let mut config = alone(WidgetConfig::Clock);
    config.widgets.clock.alt_format = Some("%Y-%m-%d %T %:z".into());
    let alt = with(|s| {
        s.clock_alt.insert(0);
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), alt], 1));
}

#[test]
fn battery_levels() {
    let battery = |percent, status| {
        with(|s| {
            s.battery = Some(BatteryState {
                percent,
                status,
                minutes: Some(95),
            });
        })
    };
    let mut config = alone(WidgetConfig::Battery);
    config.widgets.battery.format = "{icon} {percent}% {time} {status}".into();
    let states = [
        battery(80, BatteryStatus::Discharging),
        battery(15, BatteryStatus::Discharging),
        battery(5, BatteryStatus::Discharging),
        battery(5, BatteryStatus::Charging),
        battery(100, BatteryStatus::Full),
    ];
    insta::assert_binary_snapshot!(".png", rows(config, &states, 1));
}

#[test]
fn volume_levels() {
    let volume = |percent, muted| with(|s| s.volume = Some(VolumeState { percent, muted }));
    let mut config = alone(WidgetConfig::Volume);
    config.widgets.volume.icons = vec!["v0".into(), "v1".into(), "v2".into()];
    let states = [volume(40, false), volume(100, false), volume(40, true)];
    insta::assert_binary_snapshot!(".png", rows(config, &states, 1));
}

#[test]
fn network_kinds() {
    let network = |kind, ssid: Option<&str>| {
        with(|s| {
            s.network = Some(NetworkState {
                kind,
                name: "Wired connection 1".into(),
                ssid: ssid.map(Into::into),
                strength: ssid.map(|_| 70),
            });
        })
    };
    let mut config = alone(WidgetConfig::Network);
    config.widgets.network.format_wifi = "{icon} {ssid} {strength}%".into();
    let states = [
        network(NetworkKind::Wifi, Some("home")),
        network(NetworkKind::Ethernet, None),
        network(NetworkKind::Other, None),
        network(NetworkKind::Disconnected, None),
    ];
    insta::assert_binary_snapshot!(".png", rows(config, &states, 1));
}

#[test]
fn tray_items() {
    insta::assert_binary_snapshot!(".png", rows(alone(WidgetConfig::Tray), &[system()], 1));
}

#[test]
fn tray_items_at_scale_2() {
    let state = with(|s| {
        s.tray[0] = tray_item(
            "a/item",
            "Alpha",
            TrayStatus::Active,
            Some(disc(32, [0x7a, 0xa2, 0xf7])),
        );
    });
    insta::assert_binary_snapshot!(".png", rows(alone(WidgetConfig::Tray), &[state], 2));
}

#[test]
fn mpris_playing_and_paused() {
    let paused = with(|s| {
        let player = s.mpris.as_mut().unwrap();
        player.status = PlaybackStatus::Paused;
        player.title = Some(
            "an extremely long song title that will never fit in sixty characters at all".into(),
        );
    });
    insta::assert_binary_snapshot!(
        ".png",
        rows(alone(WidgetConfig::Mpris), &[system(), paused], 1)
    );
}

#[test]
fn script_and_ipc_text() {
    let config = BarConfig {
        left: Vec::new(),
        center: vec![
            WidgetConfig::script(Command::new(["date"]).unwrap(), None),
            WidgetConfig::IpcText {
                name: "mode".into(),
                style: WidgetStyle {
                    foreground: Some(Color::rgb(0xe0, 0xaf, 0x68)),
                    decoration: Some(Decoration::Pill { radius: 6.0 }),
                    ..WidgetStyle::default()
                },
                commands: locus_config::ClickCommands::default(),
            },
        ],
        ..bar()
    };
    insta::assert_binary_snapshot!(".png", rows(config, &[system()], 1));
}

#[test]
fn native_widgets() {
    let config = BarConfig {
        left: vec![WidgetConfig::NetSpeed, WidgetConfig::Bluetooth],
        center: Vec::new(),
        right: vec![WidgetConfig::Microphone, WidgetConfig::Date],
        ..bar()
    };
    let off = with(|s| {
        s.bluetooth = Some(locus_bar::model::BluetoothState {
            powered: false,
            devices: Vec::new(),
        });
        s.microphone = Some(locus_bar::model::VolumeState {
            percent: 0,
            muted: true,
        });
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), off], 1));
}

#[test]
fn stats_widgets() {
    let config = BarConfig {
        left: Vec::new(),
        center: Vec::new(),
        right: vec![
            WidgetConfig::Temperature,
            WidgetConfig::Cpu,
            WidgetConfig::Memory,
        ],
        ..bar()
    };
    let hot = with(|s| {
        s.temperature = Some(vec![96.0]);
        s.cpu = None;
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), hot], 1));
}

#[test]
fn every_system_widget_and_hidden_ones_leave_no_gap() {
    let config = BarConfig {
        left: vec![
            WidgetConfig::Mpris,
            WidgetConfig::ipc_text("unset"),
            WidgetConfig::script(Command::new(["date"]).unwrap(), None),
        ],
        center: vec![WidgetConfig::Clock],
        right: vec![
            WidgetConfig::Tray,
            WidgetConfig::Network,
            WidgetConfig::Volume,
            WidgetConfig::Battery,
        ],
        ..bar()
    };
    let sparse = with(|s| {
        s.network = None;
        s.mpris = None;
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), sparse], 1));
}
