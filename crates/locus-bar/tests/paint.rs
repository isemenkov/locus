#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{bar, disc, engine, handoff, model, name, system, text, tray_item};
use locus_bar::OutputView;
use locus_bar::engine::{Engine, HoverKey};
use locus_bar::model::{
    BatteryState, BatteryStatus, NetworkKind, NetworkState, PlaybackStatus, SystemState,
    TrayStatus, View, VolumeState,
};
use locus_config::{
    BarConfig, ClickCommands, Color, Decoration, ItemStyle, MinimapStyle, PowerlineDirection,
    WidgetConfig, WidgetStyle, WorkspacesOptions,
};
use locus_core::{Command, ScratchpadStatus};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

const WIDTH: u32 = 640;

fn png(engine: &mut Engine, view: &OutputView, scale: u32) -> Vec<u8> {
    engine
        .paint(view, WIDTH, scale, None)
        .unwrap()
        .encode_png()
        .unwrap()
}

fn png_at(engine: &mut Engine, view: &OutputView, pointer: Option<f32>) -> Vec<u8> {
    engine
        .paint(view, WIDTH, 1, pointer)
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
    let mut engine = engine(only(WidgetConfig::Workspaces(
        locus_config::WorkspacesOptions::default(),
    )));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn workspaces_at_scale_2() {
    let mut engine = engine(only(WidgetConfig::Workspaces(
        locus_config::WorkspacesOptions::default(),
    )));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 2));
}

#[test]
fn workspaces_without_empty_ones_or_minimap() {
    let mut config = only(WidgetConfig::Workspaces(
        locus_config::WorkspacesOptions::default(),
    ));
    widget!(config, Workspaces).show_empty = false;
    widget!(config, Workspaces).minimap = false;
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
    let mut engine = engine(only(WidgetConfig::Workspaces(
        locus_config::WorkspacesOptions::default(),
    )));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &view, 1));
}

#[test]
fn layout_and_title() {
    let config = BarConfig {
        left: vec![
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
            WidgetConfig::Title(locus_config::TitleOptions::default()),
        ],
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
        left: vec![
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::Title(locus_config::TitleOptions::default()),
        ],
        right: vec![WidgetConfig::Layout(locus_config::LayoutOptions::default())],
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
        left: vec![
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
        ],
        ..bar()
    };
    widget!(config, Workspaces).style = style.clone();
    widget!(config, Layout).style = style;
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
    for widget in config.left.iter_mut().chain(config.right.iter_mut()) {
        match widget {
            WidgetConfig::Workspaces(o) => o.style = segment(workspaces, 0x41),
            WidgetConfig::Layout(o) => o.style = segment(layout, 0x81),
            WidgetConfig::Title(o) => o.style = segment(title, 0xc1),
            _ => {}
        }
    }
    let mut engine = engine(config);
    png(&mut engine, &edp(), 1)
}

fn left_group() -> BarConfig {
    BarConfig {
        left: vec![
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
            WidgetConfig::Title(locus_config::TitleOptions::default()),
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
        right: vec![
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
        ],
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
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::IpcText {
                name: "unset".into(),
                style: segment(RIGHT, 0xc1),
                commands: ClickCommands::default(),
            },
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
        ],
        ..bar()
    };
    config.style.spacing = 0.0;
    widget!(config, Workspaces).style = segment(RIGHT, 0x41);
    widget!(config, Layout).style = segment(RIGHT, 0x81);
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
        assert!(engine.paint(&view, WIDTH, 1, None).is_some());
        assert!(engine.paint(&view, WIDTH, 2, None).is_some());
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
            engine.paint(view, WIDTH, scale, None).unwrap()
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
    let mut config = alone(WidgetConfig::Clock(locus_config::ClockOptions::default()));
    widget!(config, Clock).alt_format = Some("%Y-%m-%d %T %:z".into());
    let alt = with(|s| {
        s.clock_alt.insert(0);
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), alt], 1));
}

#[test]
fn battery_levels() {
    let battery = |percent, status| {
        with(|s| {
            s.battery.insert(
                0,
                BatteryState {
                    percent,
                    status,
                    minutes: Some(95),
                },
            );
        })
    };
    let mut config = alone(WidgetConfig::Battery(
        locus_config::BatteryOptions::default(),
    ));
    widget!(config, Battery).format = "{icon} {percent}% {time} {status}".into();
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
    let mut config = alone(WidgetConfig::Volume(locus_config::VolumeOptions::default()));
    widget!(config, Volume).icons = vec!["v0".into(), "v1".into(), "v2".into()];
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
    let mut config = alone(WidgetConfig::Network(
        locus_config::NetworkOptions::default(),
    ));
    widget!(config, Network).format_wifi = "{icon} {ssid} {strength}%".into();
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
    insta::assert_binary_snapshot!(
        ".png",
        rows(
            alone(WidgetConfig::Tray(locus_config::TrayOptions::default())),
            &[system()],
            1
        )
    );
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
    insta::assert_binary_snapshot!(
        ".png",
        rows(
            alone(WidgetConfig::Tray(locus_config::TrayOptions::default())),
            &[state],
            2
        )
    );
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
        rows(
            alone(WidgetConfig::Mpris(locus_config::MprisOptions::default())),
            &[system(), paused],
            1
        )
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
        left: vec![
            WidgetConfig::NetSpeed(locus_config::NetSpeedOptions::default()),
            WidgetConfig::Bluetooth(locus_config::BluetoothOptions::default()),
        ],
        center: Vec::new(),
        right: vec![
            WidgetConfig::Microphone(locus_config::VolumeOptions::microphone()),
            WidgetConfig::Clock(locus_config::ClockOptions::date()),
        ],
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
            WidgetConfig::Temperature(locus_config::TemperatureOptions::default()),
            WidgetConfig::Cpu(locus_config::CpuOptions::default()),
            WidgetConfig::Memory(locus_config::MemoryOptions::default()),
        ],
        ..bar()
    };
    let hot = with(|s| {
        s.temperature.insert(0, vec![96.0]);
        s.cpu.clear();
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), hot], 1));
}

#[test]
fn two_instances_of_a_kind_keep_their_own_options() {
    let cpu = |format: &str, rgb| {
        WidgetConfig::Cpu(locus_config::CpuOptions {
            format: format.into(),
            style: segment(PowerlineDirection::Left, rgb),
            ..locus_config::CpuOptions::default()
        })
    };
    let config = BarConfig {
        left: Vec::new(),
        center: Vec::new(),
        right: vec![cpu("a {usage}", 0x41), cpu("b {usage}%", 0xc1)],
        ..bar()
    };
    let busy = with(|s| {
        s.cpu.insert(1, 87.5);
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[busy], 1));
}

#[test]
fn every_system_widget_and_hidden_ones_leave_no_gap() {
    let config = BarConfig {
        left: vec![
            WidgetConfig::Mpris(locus_config::MprisOptions::default()),
            WidgetConfig::ipc_text("unset"),
            WidgetConfig::script(Command::new(["date"]).unwrap(), None),
        ],
        center: vec![WidgetConfig::Clock(locus_config::ClockOptions::default())],
        right: vec![
            WidgetConfig::Tray(locus_config::TrayOptions::default()),
            WidgetConfig::Network(locus_config::NetworkOptions::default()),
            WidgetConfig::Volume(locus_config::VolumeOptions::default()),
            WidgetConfig::Battery(locus_config::BatteryOptions::default()),
        ],
        ..bar()
    };
    let sparse = with(|s| {
        s.network = None;
        s.mpris = None;
    });
    insta::assert_binary_snapshot!(".png", rows(config, &[system(), sparse], 1));
}

fn styled_workspaces() -> WorkspacesOptions {
    let mut options = WorkspacesOptions {
        minimap: false,
        item_padding: Some(12.0),
        ..WorkspacesOptions::default()
    };
    options.workspace.active = ItemStyle {
        foreground: Some(Color::rgb(0xff, 0xff, 0xff)),
        background: Some(Color::rgb(0x40, 0x40, 0x60)),
        underline: Some(Color::rgb(0xe0, 0x60, 0x20)),
    };
    options
}

#[test]
fn item_padding_sets_the_item_width() {
    let width = |item_padding| {
        let mut engine = engine(only(WidgetConfig::Workspaces(WorkspacesOptions {
            minimap: false,
            item_padding,
            ..WorkspacesOptions::default()
        })));
        engine.place(&edp(), 640.0, 1.0).left[0].unwrap().width
    };
    let view = edp();
    #[expect(clippy::cast_precision_loss, reason = "a few items")]
    let items = (view.workspaces.len() + view.scratchpads.len()) as f32;
    let padding = BarConfig::default().style.padding;
    assert!((width(None) - width(Some(padding))).abs() < 0.01);
    let wider = width(Some(padding + 5.0)) - width(None);
    assert!((wider - 10.0 * items).abs() < 0.01, "{wider}");
}

fn padded(padding: Option<f32>) -> WidgetStyle {
    WidgetStyle {
        padding,
        ..WidgetStyle::default()
    }
}

#[test]
fn widget_padding_sets_a_label_width() {
    let width = |padding| {
        let config = only(WidgetConfig::Clock(locus_config::ClockOptions {
            style: padded(padding),
            ..locus_config::ClockOptions::default()
        }));
        let mut engine = engine(config);
        let output = OutputView::default();
        let system = system();
        let view = View {
            output: &output,
            system: &system,
        };
        engine.place(view, 640.0, 1.0).left[0].unwrap().width
    };
    let bar_padding = BarConfig::default().style.padding;
    assert!((width(None) - width(Some(bar_padding))).abs() < 0.01);
    let wider = width(Some(bar_padding + 5.0)) - width(None);
    assert!((wider - 10.0).abs() < 0.01, "{wider}");
}

#[test]
fn widget_padding_is_the_workspaces_item_padding_when_unset() {
    let width = |padding, item_padding| {
        let mut engine = engine(only(WidgetConfig::Workspaces(WorkspacesOptions {
            minimap: false,
            item_padding,
            style: padded(padding),
            ..WorkspacesOptions::default()
        })));
        engine.place(&edp(), 640.0, 1.0).left[0].unwrap().width
    };
    let view = edp();
    #[expect(clippy::cast_precision_loss, reason = "a few items")]
    let items = (view.workspaces.len() + view.scratchpads.len()) as f32;
    let bar_padding = BarConfig::default().style.padding;
    let narrower = width(None, None) - width(Some(0.0), None);
    assert!(
        (narrower - 2.0 * bar_padding * (items + 1.0)).abs() < 0.01,
        "{narrower}"
    );
    let narrower = width(None, Some(bar_padding)) - width(Some(0.0), Some(bar_padding));
    assert!((narrower - 2.0 * bar_padding).abs() < 0.01, "{narrower}");
}

#[test]
fn workspaces_at_padding_zero_beside_a_padded_widget() {
    let boxed = |padding| WidgetStyle {
        background: Some(Color::rgb(0x40, 0x40, 0x60)),
        decoration: Some(Decoration::Box { radius: 0.0 }),
        ..padded(padding)
    };
    let config = BarConfig {
        left: vec![
            WidgetConfig::Workspaces(WorkspacesOptions {
                minimap: false,
                style: boxed(Some(0.0)),
                ..WorkspacesOptions::default()
            }),
            WidgetConfig::Layout(locus_config::LayoutOptions {
                style: boxed(None),
                ..locus_config::LayoutOptions::default()
            }),
        ],
        ..bar()
    };
    let mut engine = engine(config);
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn workspaces_active_background_and_underline() {
    let mut engine = engine(only(WidgetConfig::Workspaces(styled_workspaces())));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

fn minimap_rows(options: WorkspacesOptions) -> Pixmap {
    let mut engine = engine(only(WidgetConfig::Workspaces(options)));
    engine.paint(&edp(), WIDTH, 1, None).unwrap()
}

fn count(pixmap: &Pixmap, color: Color) -> usize {
    pixmap
        .pixels()
        .iter()
        .filter(|p| (p.red(), p.green(), p.blue(), p.alpha()) == (color.r, color.g, color.b, 255))
        .count()
}

#[test]
fn workspaces_minimap_without_the_underline() {
    let options = WorkspacesOptions {
        minimap: true,
        ..styled_workspaces()
    };
    let underline = options.workspace.active.underline.unwrap();
    assert_eq!(count(&minimap_rows(options.clone()), underline), 0);
    let mut engine = engine(only(WidgetConfig::Workspaces(options)));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn workspaces_minimap_colours() {
    let background = Color::rgb(0x10, 0x80, 0x10);
    let column = Color::rgb(0x20, 0x20, 0xf0);
    let focused = Color::rgb(0xf0, 0x20, 0x20);
    let viewport = Color::rgb(0xf0, 0xf0, 0x20);
    let mut options = WorkspacesOptions {
        minimap: true,
        ..styled_workspaces()
    };
    let plain = minimap_rows(options.clone());
    for color in [background, column, focused, viewport] {
        assert_eq!(count(&plain, color), 0);
    }
    options.minimap_style = MinimapStyle {
        background: Some(background),
        column: Some(column),
        focused: Some(focused),
        viewport: Some(viewport),
        ..MinimapStyle::default()
    };
    let styled = minimap_rows(options.clone());
    for color in [background, column, focused, viewport] {
        assert!(count(&styled, color) > 0, "{color:?}");
    }
    let mut engine = engine(only(WidgetConfig::Workspaces(options)));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &edp(), 1));
}

#[test]
fn workspaces_minimap_label_gap_lifts_the_active_label() {
    let white = Color::rgb(0xff, 0xff, 0xff);
    let lowest = |pixmap: &Pixmap| {
        let width = pixmap.width() as usize;
        pixmap
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, p)| (p.red(), p.green(), p.blue()) == (white.r, white.g, white.b))
            .map(|(i, _)| i / width)
            .max()
            .unwrap()
    };
    let options = WorkspacesOptions {
        minimap: true,
        ..styled_workspaces()
    };
    let centred = lowest(&minimap_rows(options.clone()));
    let gap = 3.0;
    let mut lifted = options;
    lifted.minimap_style.label_gap = Some(gap);
    let pixmap = minimap_rows(lifted);
    let height = f32::from(u16::try_from(pixmap.height()).unwrap());
    let style = MinimapStyle::default();
    let strip_top = height - style.bottom - style.height;
    let raised = lowest(&pixmap);
    assert!(raised < centred, "{raised} < {centred}");
    let raised = f32::from(u16::try_from(raised).unwrap());
    assert!(raised + 1.0 <= strip_top, "{raised} above {strip_top}");
}

#[test]
fn workspaces_minimap_geometry() {
    let column = Color::rgb(0x20, 0x20, 0xf0);
    let rows = |height: f32, bottom: f32| {
        let mut options = WorkspacesOptions {
            minimap: true,
            ..styled_workspaces()
        };
        options.minimap_style = MinimapStyle {
            column: Some(column),
            focused: Some(column),
            height,
            bottom,
            ..MinimapStyle::default()
        };
        let pixmap = minimap_rows(options);
        let width = pixmap.width() as usize;
        let mut rows: Vec<usize> = pixmap
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, p)| (p.red(), p.green(), p.blue()) == (column.r, column.g, column.b))
            .map(|(i, _)| i / width)
            .collect();
        rows.dedup();
        rows.sort_unstable();
        rows.dedup();
        (pixmap.height() as usize, rows)
    };
    let (height, thin) = rows(1.0, 0.0);
    assert_eq!(thin, vec![height - 1]);
    let (_, thick) = rows(4.0, 1.0);
    assert_eq!(thick, (height - 5..height - 1).collect::<Vec<_>>());
}

#[test]
fn workspaces_styled_open_scratchpad() {
    let mut view = edp();
    view.workspaces.truncate(1);
    view.track = None;
    let template = view.scratchpads[0].clone();
    view.scratchpads = [ScratchpadStatus::Closed, ScratchpadStatus::Open]
        .into_iter()
        .map(|status| locus_bar::model::PadView {
            status,
            ..template.clone()
        })
        .collect();
    let mut options = styled_workspaces();
    options.scratchpad.open = options.workspace.active;
    let mut engine = engine(only(WidgetConfig::Workspaces(options)));
    insta::assert_binary_snapshot!(".png", png(&mut engine, &view, 1));
}

/// Every hover key along the bar, left to right, without repeats.
fn hover_keys(engine: &mut Engine, view: &OutputView) -> Vec<(f32, Option<HoverKey>)> {
    let mut keys: Vec<(f32, Option<HoverKey>)> = Vec::new();
    for x in 0..WIDTH {
        #[expect(clippy::cast_precision_loss, reason = "bar widths")]
        let x = x as f32 + 0.5;
        let key = engine.hover(view, 640.0, 1.0, x);
        if keys.last().map(|(_, k)| *k) != Some(key) {
            keys.push((x, key));
        }
    }
    keys
}

#[test]
fn hover_finds_the_workspace_item_under_the_pointer() {
    let mut engine = engine(bar());
    let view = edp();
    let keys = hover_keys(&mut engine, &view);
    let items = view.workspaces.len() + view.scratchpads.len();
    let found: Vec<HoverKey> = keys.iter().filter_map(|(_, key)| *key).collect();
    assert_eq!(
        found,
        (0..items)
            .map(|part| HoverKey {
                group: 0,
                widget: 0,
                part,
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(keys.first().map(|(_, key)| *key), Some(None));
    assert_eq!(keys.last().map(|(_, key)| *key), Some(None));
    assert_eq!(engine.hover(&view, 640.0, 1.0, 639.5), None);
    let layout = engine.place(&view, 640.0, 1.0).left[1].unwrap();
    assert_eq!(engine.hover(&view, 640.0, 1.0, layout.x + 1.0), None);
}

#[test]
fn workspaces_hover_over_an_inactive_item() {
    let mut options = styled_workspaces();
    options.workspace.hover = ItemStyle {
        background: Some(Color::rgb(0x30, 0x60, 0x30)),
        ..ItemStyle::default()
    };
    let mut engine = engine(only(WidgetConfig::Workspaces(options)));
    let view = edp();
    let (x, _) = hover_keys(&mut engine, &view)
        .into_iter()
        .find(|(_, key)| key.is_some_and(|key| key.part == 2))
        .unwrap();
    let hovered = png_at(&mut engine, &view, Some(x));
    assert_ne!(hovered, png_at(&mut engine, &view, None));
    insta::assert_binary_snapshot!(".png", hovered);
}

#[test]
fn without_a_hover_look_the_pointer_changes_nothing() {
    let mut engine = engine(only(WidgetConfig::Workspaces(styled_workspaces())));
    let view = edp();
    let plain = png_at(&mut engine, &view, None);
    for x in [1.0, 30.0, 80.0, 200.0, 600.0] {
        assert_eq!(png_at(&mut engine, &view, Some(x)), plain, "{x}");
    }
}
